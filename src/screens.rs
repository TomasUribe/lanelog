//! The owner's own menu of screens for the goggles: names, and which numbers show at the top and bottom while
//! swimming, turning and resting. The goggles draw everything themselves, so only what they know can be shown.
use crate::proto::Message;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub const MOST: usize = 5;
const NAME: usize = 10;
const ROTATE: usize = 3;

const POOL: u8 = 1;
const OPEN: u8 = 2;
const WATCH: u8 = 4;
const SPA: u8 = 8;
const ALL: u8 = POOL | OPEN | WATCH | SPA;
/// only makes sense while standing still
const REST: u8 = 16;

/// One number the goggles can show.
#[derive(Serialize)]
pub struct Metric { pub key: &'static str, #[serde(skip)] code: u8, pub label: &'static str, pub group: &'static str, pub example: &'static str, pub places: u8 }
const fn m(key: &'static str, code: u8, label: &'static str, group: &'static str, example: &'static str, places: u8) -> Metric { Metric { key, code, label, group, example, places } }

/// FORM's own scores and coaching numbers are left out on purpose: they belong to FORM and its subscription.
pub const METRICS: &[Metric] = &[
    m("clock", 75, "Time of day", "Time", "7:42", ALL),
    m("total_time", 11, "Total time", "Time", "24:10", ALL),
    m("rest_time", 1, "Rest timer", "Time", "0:18", POOL | SPA | REST),
    m("interval_time", 13, "Interval time", "Time", "1:52", POOL | SPA),
    m("interval_swim_time", 23, "Interval time without rest", "Time", "1:49", POOL),
    m("interval_split", 46, "Interval split", "Time", "0:56", POOL),
    m("length_time", 2, "Length time", "Time", "0:27", POOL),
    m("two_length_time", 22, "Two lengths time", "Time", "0:55", POOL),
    m("total_distance", 10, "Total distance", "Distance", "1200", POOL | WATCH | SPA),
    m("interval_distance", 14, "Interval distance", "Distance", "200", POOL | SPA),
    m("length_count", 3, "Length count", "Distance", "48", POOL),
    m("interval_lengths", 15, "Lengths in interval", "Distance", "8", POOL),
    m("pace_length", 9, "Pace /100, length", "Pace", "1:50", POOL),
    m("pace_interval", 16, "Pace /100, interval", "Pace", "1:52", POOL),
    m("pace50_length", 20, "Pace /50, length", "Pace", "0:55", POOL),
    m("pace50_interval", 21, "Pace /50, interval", "Pace", "0:56", POOL),
    m("pace_live", 36, "Pace /100 now", "Pace", "1:51", WATCH),
    m("pace_last_100", 37, "Pace, last 100 m", "Pace", "1:52", WATCH),
    m("pace_last_250", 38, "Pace, last 250 m", "Pace", "1:53", WATCH),
    m("pace_last_500", 39, "Pace, last 500 m", "Pace", "1:54", WATCH),
    m("pace_total", 43, "Pace, whole swim", "Pace", "1:55", WATCH),
    m("rate_live", 31, "Stroke rate now", "Stroke", "58", ALL),
    m("rate_length", 7, "Stroke rate, length", "Stroke", "57", POOL),
    m("rate_interval", 17, "Stroke rate, interval", "Stroke", "57", POOL),
    m("strokes_length", 8, "Strokes, length", "Stroke", "21", POOL),
    m("reach_length", 12, "Distance per stroke, length", "Stroke", "1.1", POOL),
    m("reach_interval", 18, "Distance per stroke, interval", "Stroke", "1.1", POOL),
    m("heart", 24, "Heart rate now", "Heart", "142", ALL),
    m("heart_zone", 25, "Heart rate zone", "Heart", "Z3", ALL),
    m("heart_and_zone", 26, "Heart rate and zone", "Heart", "142 Z3", ALL),
    m("heart_length", 27, "Average heart rate, length", "Heart", "140", POOL),
    m("heart_interval", 28, "Average heart rate, interval", "Heart", "139", POOL),
    m("heart_total", 29, "Average heart rate, swim", "Heart", "136", ALL),
    m("calories", 4, "Calories", "Other", "310", ALL),
];

/// What shows at one moment. The top number stays; the bottom ones take turns, `seconds` each.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Panel { pub shown: bool, pub top: Vec<String>, pub bottom: Vec<String>, pub seconds: u8 }

/// One entry of the menu.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Screen {
    pub name: String,
    /// show the finish time for a moment at the end of an interval
    pub finish_time: bool,
    /// keep the heart rate visible all the time
    pub heart: bool,
    pub rest: Option<Panel>, pub turn: Option<Panel>, pub swim: Option<Panel>,
}

/// The goggles replace every list at once, so all five are always kept and sent together.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Menu { pub pool: Vec<Screen>, pub open: Vec<Screen>, pub watch: Vec<Screen>, pub spa_branded: Vec<Screen>, pub spa: Vec<Screen> }

fn panel(top: &str, bottom: &[&str], seconds: u8) -> Option<Panel> {
    Some(Panel { shown: true, top: vec![top.into()], bottom: bottom.iter().map(|b| b.to_string()).collect(), seconds })
}
fn screen(name: &str, rest: Option<Panel>, turn: Option<Panel>, swim: Option<Panel>) -> Screen {
    Screen { name: name.into(), finish_time: rest.is_some(), heart: false, rest, turn, swim }
}

/// Ready-made pool screens to start from.
pub fn ideas() -> Vec<Screen> {
    let rest = |b| panel("rest_time", b, 3);
    let mut quiet = screen("Quiet", rest(&["total_distance", "clock"]), panel("total_distance", &[], 5), panel("total_time", &[], 3));
    if let Some(p) = &mut quiet.swim { p.shown = false }
    vec![
        screen("Simple", rest(&["total_distance"]), panel("length_time", &["total_distance"], 5), panel("total_time", &["total_distance"], 3)),
        screen("Sets", rest(&["interval_distance", "interval_time"]), panel("pace_length", &["interval_distance"], 5), panel("interval_time", &["interval_distance"], 3)),
        screen("Clock", rest(&["clock", "total_time"]), panel("clock", &["total_distance"], 5), panel("clock", &["total_time"], 3)),
        screen("Heart", rest(&["heart_and_zone", "heart_interval"]), panel("heart_length", &["pace_length"], 5), panel("heart", &["heart_zone"], 3)),
        screen("Stroke", rest(&["rate_interval", "reach_interval"]), panel("strokes_length", &["rate_length"], 5), panel("rate_live", &["interval_time"], 3)),
        quiet,
    ]
}

impl Default for Menu {
    fn default() -> Self {
        let spa = || vec![screen("Spa", panel("rest_time", &["interval_time"], 3), None, panel("total_time", &["calories"], 3))];
        Self {
            pool: ideas().into_iter().take(3).collect(),
            open: vec![screen("Open water", None, None, panel("total_time", &["rate_live", "heart_zone"], 3))],
            watch: vec![screen("GPS", None, None, panel("total_time", &["total_distance", "pace_live", "rate_live"], 3))],
            spa_branded: spa(), spa: spa(),
        }
    }
}

fn code(key: &str, place: u8, resting: bool) -> Result<u8> {
    let m = METRICS.iter().find(|m| m.key == key).with_context(|| format!("LaneLog does not know \"{key}\""))?;
    ensure!(m.places & place != 0, "\"{}\" does not work in this kind of swim", m.label);
    ensure!(m.places & REST == 0 || resting, "\"{}\" only works while resting", m.label);
    Ok(m.code)
}

impl Panel {
    fn encode(&self, kind: u64, heart: bool, place: u8) -> Result<Message> {
        ensure!(self.top.len() <= 1, "only one number fits at the top");
        ensure!(self.bottom.len() <= ROTATE, "at most {ROTATE} numbers can take turns at the bottom");
        ensure!(!self.shown || !(self.top.is_empty() && self.bottom.is_empty()), "choose at least one number, or hide this part");
        ensure!((1..=10).contains(&self.seconds), "use 1 to 10 seconds");
        let mut numbers = Message::default();
        for (field, list) in [(1, &self.top), (2, &self.bottom)] {
            let codes = list.iter().map(|k| code(k, place, kind == 1)).collect::<Result<Vec<_>>>()?;
            if !codes.is_empty() { numbers = numbers.bytes(field, &codes) }
        }
        let mut out = Message::default().int(1, kind).int(2, self.seconds.into());
        if self.shown { out = out.int(3, 1) }
        out = out.message(4, numbers);
        Ok(if heart { out.int(5, 1) } else { out })
    }
}

impl Screen {
    fn encode(&self, place: u8) -> Result<Message> {
        let name = self.name.trim();
        ensure!((1..=NAME).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '),
            "\"{name}\": a name needs 1 to {NAME} plain letters or digits");
        ensure!(self.swim.is_some(), "{name}: the swimming part is missing");
        let mut out = Message::default().text(1, name);
        for (kind, p, part) in [(3, &self.swim, "swimming"), (2, &self.turn, "turning"), (1, &self.rest, "resting")] {
            if let Some(p) = p { out = out.message(2, p.encode(kind, self.heart, place).with_context(|| format!("{name}, {part}"))?) }
        }
        Ok(if self.finish_time && self.rest.is_some() { out.int(3, 1) } else { out })
    }
}

impl Menu {
    /// Checks everything and writes it the way the goggles read it.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Message::default();
        for (field, list, place) in [(1, &self.pool, POOL), (2, &self.open, OPEN), (3, &self.watch, WATCH), (4, &self.spa_branded, SPA), (5, &self.spa, SPA)] {
            ensure!((1..=MOST).contains(&list.len()), "each kind of swim needs 1 to {MOST} screens");
            for s in list { out = out.message(field, s.encode(place)?) }
        }
        Ok(out.0)
    }

    pub fn uses(&self, key: &str) -> bool {
        [&self.pool, &self.open, &self.watch, &self.spa_branded, &self.spa].into_iter().flatten()
            .flat_map(|s| [&s.rest, &s.turn, &s.swim]).flatten().any(|p| p.top.iter().chain(&p.bottom).any(|k| k == key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{bytes, int, parse, text, Value};

    #[test]
    fn every_ready_made_screen_can_be_sent() {
        let mut m = Menu::default();
        m.encode().unwrap();
        for i in ideas() { m.pool = vec![i]; m.encode().unwrap(); }
    }

    #[test]
    fn writes_all_lists_in_the_expected_shape() {
        let m = Menu::default();
        let p = parse(&m.encode().unwrap()).unwrap();
        assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), [1, 1, 1, 2, 3, 4, 5]);
        let Value::Bytes(first) = &p[0].1 else { panic!() };
        let first = parse(first).unwrap();
        assert_eq!((text(&first, 1).unwrap().as_str(), int(&first, 3)), ("Simple", 1));
        let Value::Bytes(swim) = &first[1].1 else { panic!() };
        let swim = parse(swim).unwrap();
        assert_eq!((int(&swim, 1), int(&swim, 2), int(&swim, 3)), (3, 3, 1));
        assert_eq!(bytes(&swim, 4), [10, 1, 11, 18, 1, 10]);
    }

    #[test]
    fn refuses_what_the_goggles_do_not_know() {
        let bad = |f: &dyn Fn(&mut Menu)| { let mut m = Menu::default(); f(&mut m); m.encode().is_err() };
        assert!(bad(&|m| m.pool[0].name = "Eleven chars".into()));
        assert!(bad(&|m| m.pool[0].name = "Ñandú".into()));
        assert!(bad(&|m| m.pool.clear()));
        assert!(bad(&|m| m.open.clear()));
        assert!(bad(&|m| m.pool = vec![m.pool[0].clone(); 6]));
        assert!(bad(&|m| m.open[0].swim = panel("length_time", &[], 3)));
        assert!(bad(&|m| m.pool[0].swim = panel("rest_time", &[], 3)));
        assert!(bad(&|m| m.pool[0].swim = panel("form_score", &[], 3)));
        assert!(bad(&|m| m.pool[0].swim = panel("clock", &["heart"; 4], 3)));
        assert!(bad(&|m| m.pool[0].swim = None));
        let codes: std::collections::HashSet<_> = METRICS.iter().map(|m| m.code).collect();
        assert_eq!(codes.len(), METRICS.len());
    }
}
