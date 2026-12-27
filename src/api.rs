//! Everything the screens can ask for. The desktop app serves this over local HTTP, the phone app calls it directly.
use crate::{analysis, coach, proto::{self, FileType, Outgoing}, screens::{self, Menu}, store::{self, Note, Store}, talk::{self, Link, Saved}, to_goggles, workouts::{self, PlanRequest, Workout}};
use anyhow::{anyhow, ensure, Context, Result};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use futures::channel::oneshot;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Clone, Serialize)]
pub struct Found { pub name: String, pub serial: String, pub address: String, pub signal: Option<i16> }

/// What is going on with the goggles right now.
#[derive(Default, Serialize)]
pub struct Job {
    pub running: bool, pub step: String, pub progress: Option<f32>, pub message: String, pub error: String,
    pub found: Vec<Found>, pub device: Option<talk::Settings>, pub code: Option<String>,
    #[serde(skip)] pub reply: Option<oneshot::Sender<bool>>,
}

/// Bluetooth work, done in the background by whoever runs the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Task { Scan, Pair, Check, Sync { confirm: bool, sensor: bool }, Send(i64), Screens }

pub enum Reply { Json(u16, Value), File { mime: &'static str, name: String, data: Vec<u8> }, Start(Task) }

pub struct Call<'a> { pub method: &'a str, pub path: &'a str, pub body: &'a [u8], pub now: DateTime<FixedOffset> }

#[derive(Clone)]
pub struct App { store: Arc<Mutex<Store>>, job: Arc<Mutex<Job>>, platform: &'static str }

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn body<T: serde::de::DeserializeOwned>(b: &[u8]) -> Result<T> { serde_json::from_slice(b).context("LaneLog did not understand that") }

/// Undoes %20 and friends in a web address.
fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Text for a spreadsheet cell. A leading = + - @ would be run as a formula.
fn cell(s: &str) -> String {
    let guard = if s.starts_with(['=', '+', '-', '@', '\t']) { "'" } else { "" };
    format!("\"{guard}{}\"", s.replace('"', "\"\""))
}

fn with_id(id: Option<i64>, w: &Workout) -> Result<Value> {
    let mut v = serde_json::to_value(w)?;
    (v["id"], v["metres"]) = (json!(id), json!(w.metres()));
    Ok(v)
}

impl App {
    pub fn new(store: Store, platform: &'static str) -> Self { Self { store: Arc::new(Mutex::new(store)), job: Default::default(), platform } }
    pub fn store(&self) -> MutexGuard<'_, Store> { lock(&self.store) }
    pub fn job(&self) -> MutexGuard<'_, Job> { lock(&self.job) }

    /// Swims with their numbers, days of training load, and the threshold used.
    #[allow(clippy::type_complexity)]
    fn numbers(&self, now: DateTime<FixedOffset>) -> Result<(Vec<analysis::Summary>, std::collections::HashMap<String, Note>, store::Settings, Option<f64>, Option<f64>, Vec<analysis::Day>)> {
        let mut s = self.store();
        let (settings, notes, swims) = (s.settings()?, s.notes()?, s.swims()?);
        drop(s);
        let mut list = analysis::summarise(&swims);
        let shown = |x: &analysis::Summary| !notes.get(&x.id).is_some_and(|n| n.hidden);
        let visible: Vec<_> = list.iter().filter(|x| shown(x)).cloned().collect();
        let estimate = analysis::threshold(&visible, now.to_utc() - Duration::days(180)).or_else(|| analysis::threshold(&visible, DateTime::<Utc>::default()));
        let threshold = settings.threshold.or(estimate);
        for x in &mut list { x.load = threshold.zip(x.pace).map(|(t, p)| analysis::load(x.sec, p, t)) }
        let loads: Vec<_> = list.iter().filter(|x| shown(x)).filter_map(|x| Some((x.start.with_timezone(now.offset()).date_naive(), x.load?))).collect();
        let days = analysis::fitness(&loads, now.date_naive());
        Ok((list, notes, settings, threshold, estimate, days))
    }

    fn overview(&self, now: DateTime<FixedOffset>) -> Result<Value> {
        let (list, notes, settings, threshold, estimate, days) = self.numbers(now)?;
        let rows: Vec<Value> = list.iter().map(|x| {
            let mut v = serde_json::to_value(x)?;
            let n = notes.get(&x.id).cloned().unwrap_or_default();
            (v["note"], v["hidden"]) = (n.note.into(), n.hidden.into());
            Ok(v)
        }).collect::<Result<_>>()?;
        Ok(json!({ "swims": rows, "distances": analysis::DISTANCES, "threshold": threshold, "estimate": estimate, "settings": settings,
            "has_key": self.store().key()?.is_some(), "fitness": days, "platform": self.platform, "version": env!("CARGO_PKG_VERSION") }))
    }

    fn coach(&self, now: DateTime<FixedOffset>) -> Result<Value> {
        let (list, notes, _, _, _, days) = self.numbers(now)?;
        let list: Vec<_> = list.into_iter().filter(|x| !notes.get(&x.id).is_some_and(|n| n.hidden)).collect();
        let (all, next) = { let mut s = self.store(); (s.swims()?, s.workouts()?.into_iter().find(|(_, w)| w.plan && !w.done)) };
        let id = next.as_ref().map(|n| n.0);
        let a = coach::advise(&all, &list, &days, next.map(|n| n.1), now);
        let mut v = serde_json::to_value(&a)?;
        if let Some(w) = &a.workout { v["workout"] = with_id(id.filter(|_| w.plan), w)? }
        let last = list.iter().rev().find_map(|s| Some((s.id.clone(), coach::review(&all, &list, &s.id)?)));
        v["last"] = json!(last.map(|(id, r)| json!({ "id": id, "headline": r.headline, "skills": r.skills })));
        Ok(v)
    }

    fn swim(&self, id: &str, now: DateTime<FixedOffset>) -> Result<Option<Value>> {
        let (list, ..) = self.numbers(now)?;
        let (max, all) = { let mut s = self.store(); (s.settings()?.max_hr, s.swims()?) };
        let Some(x) = all.iter().find(|x| x.id == id) else { return Ok(None) };
        let mut v = serde_json::to_value(x)?;
        v["zones"] = json!(max.filter(|_| !x.hr.is_empty()).map(|m| analysis::zones(&x.hr, m)));
        v["review"] = json!(coach::review(&all, &list, id));
        Ok(Some(v))
    }

    fn csv(&self, now: DateTime<FixedOffset>) -> Result<Vec<u8>> {
        let v = self.overview(now)?;
        let mut out = String::from("start,water,distance_m,swim_time_s,pace_s_per_100m,stroke_rate,strokes_per_100m,swolf,avg_heart_rate,load,recorded_by,note\n");
        for s in v["swims"].as_array().into_iter().flatten() {
            let n = |k: &str| s[k].as_f64().map(|x| format!("{x:.1}")).unwrap_or_default();
            let t = |k: &str| cell(s[k].as_str().unwrap_or(""));
            out += &[t("start"), t("kind"), n("m"), n("sec"), n("pace"), n("rate"), n("per100"), n("swolf"), n("hr"), n("load"), t("device"), t("note")].join(",");
            out.push('\n');
        }
        Ok(out.into())
    }

    fn gpx(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let all = self.store().swims()?;
        let Some(x) = all.iter().find(|x| x.id == id && !x.track.is_empty()) else { return Ok(None) };
        let points: String = x.track.iter().map(|(a, b)| format!("<trkpt lat=\"{a:.7}\" lon=\"{b:.7}\"/>\n")).collect();
        Ok(Some(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gpx version=\"1.1\" creator=\"LaneLog\" xmlns=\"http://www.topografix.com/GPX/1/1\"><trk><name>Swim {}</name><trkseg>\n{points}</trkseg></trk></gpx>\n", x.start.format("%Y-%m-%d")).into()))
    }

    /// Answers one request. `path` is what follows /api/.
    pub fn handle(&self, c: &Call) -> Reply {
        self.answer(c).unwrap_or_else(|e| Reply::Json(400, json!({ "error": format!("{e:#}") })))
    }

    fn answer(&self, c: &Call) -> Result<Reply> {
        let ok = |v: Value| Ok(Reply::Json(200, v));
        let done = || Ok(Reply::Json(200, json!({})));
        let missing = || Ok(Reply::Json(404, json!({ "error": "not found" })));
        let (path, query) = c.path.split_once('?').unwrap_or((c.path, ""));
        let parts: Vec<String> = path.split('/').map(decode).collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        match (c.method, parts.as_slice()) {
            ("GET", ["overview"]) => ok(self.overview(c.now)?),
            ("GET", ["coach"]) => ok(self.coach(c.now)?),
            ("GET", ["swims", id]) => match self.swim(id, c.now)? { Some(v) => ok(v), None => missing() },
            ("PUT", ["swims", id]) => {
                let n: Note = body(c.body)?;
                let mut s = self.store();
                if !s.swims()?.iter().any(|x| x.id == *id) { return missing() }
                s.set_note(id, &n)?;
                done()
            }
            ("GET", ["swims", id, "fit"]) => match self.store().original(id)? {
                Some(data) => Ok(Reply::File { mime: "application/octet-stream", name: format!("{id}.fit"), data }), None => missing() },
            ("GET", ["swims", id, "gpx"]) => match self.gpx(id)? {
                Some(data) => Ok(Reply::File { mime: "application/gpx+xml", name: format!("{id}.gpx"), data }), None => missing() },
            ("GET", ["swims.csv"]) => Ok(Reply::File { mime: "text/csv; charset=utf-8", name: "swims.csv".into(), data: self.csv(c.now)? }),
            ("GET", ["backup"]) => Ok(Reply::File { mime: "application/zip", name: format!("lanelog-backup-{}.zip", c.now.format("%Y-%m-%d")), data: self.store().backup()? }),
            ("POST", ["import"]) => ok(json!(self.store().import(&decode(query.strip_prefix("name=").unwrap_or("file")), c.body)?)),
            ("PUT", ["settings"]) => {
                let s: store::Settings = body(c.body)?;
                let within = |v: Option<f64>, lo, hi| v.is_none_or(|x| (lo..=hi).contains(&x));
                ensure!(within(s.weekly_goal_m, 0.0, 200_000.0) && within(s.max_hr, 100.0, 240.0) && within(s.threshold, 45.0, 400.0), "one of these numbers is out of range");
                self.store().set_settings(&s)?;
                done()
            }
            ("GET", ["workouts"]) => {
                let saved = self.store().workouts()?.iter().map(|(id, w)| with_id(Some(*id), w)).collect::<Result<Vec<_>>>()?;
                let ideas = workouts::library().iter().map(|w| with_id(None, w)).collect::<Result<Vec<_>>>()?;
                ok(json!({ "saved": saved, "ideas": ideas }))
            }
            ("POST", ["workouts"]) => ok(json!({ "id": self.store().save_workout(None, &body(c.body)?)? })),
            ("PUT", ["workouts", id]) => ok(json!({ "id": self.store().save_workout(Some(id.parse()?), &body(c.body)?)? })),
            ("DELETE", ["workouts", id]) => { self.store().delete_workout(id.parse()?)?; done() }
            ("POST", ["plan"]) => {
                let all = workouts::plan(&body::<PlanRequest>(c.body)?)?;
                let s = self.store();
                for w in &all { s.save_workout(None, w)?; }
                ok(json!({ "added": all.len() }))
            }
            ("GET", ["screens"]) => ok(json!({ "menu": self.store().screens()?, "standard": Menu::default(), "ideas": screens::ideas(), "metrics": screens::METRICS, "most": screens::MOST })),
            ("PUT", ["screens"]) => {
                let m: Menu = body(c.body)?;
                m.encode()?;
                self.store().set_screens(&m)?;
                done()
            }
            ("POST", ["goggles", "screens"]) => { self.store().screens()?.encode()?; self.begin(Task::Screens, "Connecting") }
            ("GET", ["goggles"]) => ok(json!(&*self.job())),
            ("PUT", ["goggles", "key"]) => {
                // either the key itself or a phone's Bluetooth recording that contains it
                let typed = std::str::from_utf8(c.body).map(str::trim).ok().filter(|t| t.len() <= 64);
                let key = match typed { Some(t) => t.to_string(), None => store::find_key(c.body)? };
                self.store().set_key(&key)?;
                done()
            }
            ("POST", ["goggles", "code"]) => {
                let same: bool = body(c.body)?;
                let mut j = self.job();
                j.code = None;
                match j.reply.take() { Some(r) => { let _ = r.send(same); done() } None => missing() }
            }
            ("POST", ["goggles", "scan"]) => self.begin(Task::Scan, "Looking for goggles"),
            ("POST", ["goggles", "pair"]) => self.begin(Task::Pair, "Pairing"),
            ("POST", ["goggles", "check"]) => self.begin(Task::Check, "Connecting"),
            ("POST", ["goggles", "sync"]) => {
                let o: Value = body(c.body)?;
                self.begin(Task::Sync { confirm: o["confirm"] == true, sensor: o["sensor"] == true }, "Connecting")
            }
            ("POST", ["goggles", "send", id]) => {
                ensure!(self.store().settings()?.experimental, "turn on sending workouts in Settings first");
                self.begin(Task::Send(id.parse()?), "Connecting")
            }
            _ => missing(),
        }
    }

    fn begin(&self, task: Task, step: &str) -> Result<Reply> {
        let mut j = self.job();
        ensure!(!j.running, "already busy with the goggles");
        *j = Job { running: true, step: step.into(), device: j.device.take(), found: std::mem::take(&mut j.found), ..Default::default() };
        Ok(Reply::Start(task))
    }

    pub fn finish(&self, r: Result<String>) {
        let mut j = self.job();
        (j.running, j.progress, j.code, j.reply) = (false, None, None, None);
        match r { Ok(m) => j.message = m, Err(e) => j.error = format!("{e:#}") }
    }

    pub fn step(&self, text: String, progress: Option<f32>) {
        let mut j = self.job();
        (j.step, j.progress) = (text, progress);
    }

    /// Carries out a task on an open connection and says how it went.
    pub async fn run<L: Link>(&self, link: &mut L, task: Task, now: i64) -> Result<String> {
        link.send(Outgoing::SyncStart).await?;
        let sent = matches!(task, Task::Screens | Task::Send(_));
        let r = self.work(link, task, now).await;
        let _ = link.send(Outgoing::SyncComplete).await;
        // give them a moment to put new files in place before hanging up
        if sent && r.is_ok() { let _ = link.receive(std::time::Duration::from_secs(2)).await; }
        r
    }

    async fn work<L: Link>(&self, link: &mut L, task: Task, now: i64) -> Result<String> {
        self.step("Reading the goggles' settings".into(), None);
        let info = talk::Settings::parse(&talk::ask(link, Outgoing::AskSettings).await?)?;
        self.job().device = Some(info.clone());
        match task {
            Task::Check => {
                // a longer list that arrives in many pieces, just like a swim does
                let begun = link.now();
                let list = talk::ask(link, Outgoing::AskPlan).await?;
                proto::parse(&list)?;
                Ok(format!("Connection works. Firmware {}, battery {}%. Received {} bytes in {:.1} s, complete", info.firmware.unwrap_or_default(), info.battery.unwrap_or(0), list.len(), (link.now() - begun).as_secs_f32()))
            }
            Task::Send(id) => {
                let w = self.store().workouts()?.into_iter().find(|w| w.0 == id).context("this workout no longer exists")?.1;
                let pace = self.store().settings()?.threshold.unwrap_or(120.0);
                self.step(format!("Sending {}", w.name), None);
                talk::send_workout(link, &to_goggles::encode(&w, pace, now)?).await?;
                Ok(format!("The goggles accepted \"{}\". Look for it as the next workout", w.name))
            }
            Task::Screens => {
                let menu = self.store().screens()?;
                let version: Vec<u32> = info.firmware.iter().flat_map(|f| f.split('.')).map_while(|p| p.parse().ok()).collect();
                ensure!(!menu.uses("clock") || version >= vec![3, 11], "showing the time of day needs goggles firmware 3.11 or newer");
                self.step("Sending your screens".into(), None);
                talk::send_screens(link, &menu.encode()?).await?;
                Ok(format!("The goggles accepted your screens: {}. Start a swim to see the first one, and press the rear button for the next", menu.pool.iter().map(|s| s.name.trim()).collect::<Vec<_>>().join(", ")))
            }
            Task::Sync { confirm, sensor } => self.sync(link, confirm, sensor).await,
            Task::Scan | Task::Pair => Ok("Connected".into()),
        }
    }

    /// Copies swims (and sensor files if asked) from the goggles into the library.
    async fn sync<L: Link>(&self, link: &mut L, confirm: bool, sensor: bool) -> Result<String> {
        let key = self.store().key()?.ok_or_else(|| anyhow!("LaneLog needs your goggles key first"))?;
        self.step("Looking for swims".into(), None);
        let (mut new, mut known, mut bad) = (0, 0, vec![]);
        talk::copy_files(link, FileType::Swims, &key, confirm,
            |i, n, p| self.step(format!("Copying swim {i} of {n}"), Some(p)),
            |data| {
                let mut s = self.store();
                let mut ok = true;
                // one unreadable swim must not stop the others, and must never be confirmed
                match store::unpack(&data) {
                    Ok(files) => for f in files {
                        match s.add_fit(&f) { Ok(true) => new += 1, Ok(false) => known += 1, Err(e) => { ok = false; bad.push(format!("{e:#}")) } }
                    },
                    Err(e) => { ok = false; bad.push(format!("{e:#}")) }
                }
                Ok(if ok { Saved::Yes } else { Saved::No })
            }).await?;
        let mut m = match (new, known) { (0, 0) => "No swims waiting on the goggles".into(), (n, k) => format!("{n} new, {k} already in your library") };
        if sensor {
            let n = talk::copy_files(link, FileType::Sensor, &key, false,
                |i, n, p| self.step(format!("Copying sensor file {i} of {n}"), Some(p)),
                |data| self.store().save_sensor(&data).map(|()| Saved::Yes)).await?;
            m += &format!(". {n} sensor files");
        }
        if !bad.is_empty() { m += &format!(". {} could not be read and stay on the goggles: {}", bad.len(), bad.join("; ")) }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Memory;

    fn app() -> App { App::new(Store::new(Box::<Memory>::default()).unwrap(), "test") }
    fn call(a: &App, method: &str, path: &str, body: &str) -> (u16, Value) {
        match a.handle(&Call { method, path, body: body.as_bytes(), now: Utc::now().fixed_offset() }) {
            Reply::Json(s, v) => (s, v),
            Reply::File { data, .. } => (200, json!(data.len())),
            Reply::Start(t) => (200, json!(format!("{t:?}"))),
        }
    }

    #[test]
    fn empty_library_and_bad_input_work() {
        let a = app();
        let v = call(&a, "GET", "overview", "").1;
        assert_eq!((v["swims"].as_array().unwrap().len(), v["has_key"].as_bool()), (0, Some(false)));
        assert_eq!(call(&a, "GET", "coach", "").1["headline"], "Start easy");
        assert_eq!(call(&a, "GET", "swims/nope", "").0, 404);
        assert_eq!(call(&a, "PUT", "swims/..%2Fx", "{}").0, 404);
        assert_eq!(call(&a, "GET", "swims/..%2Fx/fit", "").0, 404);
        assert_eq!(call(&a, "PUT", "settings", "{\"max_hr\": 9}").0, 400);
        let (s, v) = call(&a, "POST", "import?name=x%20y.fit", "junk");
        assert_eq!((s, v["skipped"][0].as_str().unwrap().starts_with("x y.fit")), (200, true));
        assert_eq!(cell("=1+1\""), "\"'=1+1\"\"\"");
        assert_eq!(decode("%zz%é%4"), "%zz%é%4");
    }

    #[test]
    fn workouts_are_kept_and_the_coach_follows_the_plan() {
        let a = app();
        assert_eq!(call(&a, "POST", "plan", "{\"weeks\":2,\"per_week\":6,\"metres\":2000,\"goal\":\"speed\"}").1["added"], 12);
        let v = call(&a, "GET", "workouts", "").1;
        let ids: Vec<i64> = v["saved"].as_array().unwrap().iter().map(|w| w["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, (1..=12).collect::<Vec<_>>());
        for w in v["ideas"].as_array().unwrap() { assert_eq!(call(&a, "POST", "workouts", &w.to_string()).0, 200) }
        assert_eq!(call(&a, "PUT", "workouts/1", &v["saved"][0].to_string()).1["id"], 1);
        assert_eq!(call(&a, "DELETE", "workouts/1", "").0, 200);
        assert_eq!(call(&a, "POST", "workouts", "{\"name\":\"x\",\"steps\":[]}").0, 400);
    }

    #[test]
    fn screens_are_checked_kept_and_backed_up() {
        let a = app();
        let mut m = call(&a, "GET", "screens", "").1["menu"].clone();
        m["pool"][0]["name"] = "Mine".into();
        assert_eq!(call(&a, "PUT", "screens", &m.to_string()).0, 200);
        let mut bad = m.clone();
        bad["pool"][0]["name"] = "far too long a name".into();
        assert_eq!(call(&a, "PUT", "screens", &bad.to_string()).0, 400);
        assert_eq!(call(&a, "GET", "screens", "").1["menu"], m);
        let zip = a.store().backup().unwrap();
        let b = app();
        b.store().import("b.zip", &zip).unwrap();
        assert_eq!(call(&b, "GET", "screens", "").1["menu"], m);
        assert_eq!(call(&a, "POST", "goggles/screens", "").1, "Screens");
    }

    #[test]
    fn one_goggles_task_at_a_time_and_codes_are_answered_once() {
        let a = app();
        assert_eq!(call(&a, "POST", "goggles/send/1", "").0, 400); // off by default
        assert_eq!(call(&a, "POST", "goggles/sync", "{}").1, "Sync { confirm: false, sensor: false }");
        assert_eq!(call(&a, "POST", "goggles/scan", "").0, 400);
        let (tx, mut rx) = oneshot::channel();
        { let mut j = a.job(); (j.code, j.reply) = (Some("051853".into()), Some(tx)); }
        assert_eq!(call(&a, "GET", "goggles", "").1["code"], "051853");
        assert_eq!(call(&a, "POST", "goggles/code", "true").0, 200);
        assert_eq!(rx.try_recv().unwrap(), Some(true));
        assert_eq!(call(&a, "POST", "goggles/code", "true").0, 404);
        a.finish(Ok("fine".into()));
        assert_eq!(call(&a, "GET", "goggles", "").1["message"], "fine");
    }
}
