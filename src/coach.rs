//! The coach: looks at how a swim was paced and what to do next. All rules, words and sessions are LaneLog's own.
//! It compares a swimmer only with their own earlier swims, on the same device and pool length.
use crate::{analysis::{self, Day, Summary}, fit::{Length, Swim}, workouts::{self, Workout}};
use chrono::{DateTime, Datelike, Duration, FixedOffset};
use serde::Serialize;

#[derive(Debug, Clone, Default)]
struct Measure { fade: Option<f64>, even: Option<f64>, swolf: Option<f64>, drift: Option<f64>, rest: Option<f64> }

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Skill {
    pub key: &'static str,
    pub title: &'static str,
    pub value: f64,
    pub unit: &'static str,
    /// median of up to ten earlier swims
    pub usual: Option<f64>,
    pub verdict: &'static str,
    pub meaning: &'static str,
    pub tip: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Review { pub headline: String, pub skills: Vec<Skill> }

/// Freestyle swum without stopping. Lengths too quick to be real end a block.
fn blocks(s: &Swim) -> Vec<Vec<&Length>> {
    let typical = analysis::median(s.lengths.iter().filter(|l| l.active).map(|l| l.secs).collect()).unwrap_or(0.0);
    let (mut out, mut run): (Vec<Vec<&Length>>, Vec<&Length>) = (vec![], vec![]);
    for l in &s.lengths {
        if l.active && l.stroke.as_deref() == Some("freestyle") && l.secs > 0.6 * typical && l.secs < 2.0 * typical { run.push(l) }
        else if !run.is_empty() { out.push(std::mem::take(&mut run)) }
    }
    out.push(run);
    out
}

fn mean(v: &[f64]) -> f64 { v.iter().sum::<f64>() / v.len().max(1) as f64 }

fn measure(s: &Swim, swolf: Option<f64>) -> Measure {
    // the first length of a block starts with a stronger push, so it is left out
    let long: Vec<Vec<&Length>> = blocks(s).into_iter().filter(|b| b.len() >= 5).map(|b| b[1..].to_vec()).collect();
    let weighed = |f: &dyn Fn(&[&Length]) -> Option<f64>| {
        let got: Vec<(f64, f64)> = long.iter().filter_map(|b| Some((f(b)?, b.len() as f64))).collect();
        let w: f64 = got.iter().map(|g| g.1).sum();
        (w > 0.0).then(|| got.iter().map(|g| g.0 * g.1).sum::<f64>() / w)
    };
    let change = |v: Vec<f64>| { let h = v.len() / 2; (h > 0).then_some((mean(&v[v.len() - h..]) / mean(&v[..h]) - 1.0) * 100.0) };
    let swim: f64 = s.lengths.iter().filter(|l| l.active).map(|l| l.secs).sum();
    let rest: f64 = s.lengths.iter().filter(|l| !l.active).map(|l| l.secs).sum();
    Measure {
        fade: weighed(&|b| change(b.iter().map(|l| l.secs).collect())),
        even: weighed(&|b| {
            let v: Vec<f64> = b.iter().map(|l| l.secs).collect();
            let m = mean(&v);
            Some((v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt() / m * 100.0)
        }),
        drift: weighed(&|b| {
            let v: Vec<f64> = b.iter().filter_map(|l| l.rate.filter(|r| *r > 0.0)).collect();
            (v.len() == b.len()).then(|| change(v)).flatten()
        }),
        swolf,
        rest: (swim > 0.0 && rest > 0.0).then_some(rest / (rest + swim) * 100.0),
    }
}

/// How far from ideal a value is, and how much of a difference counts.
type Rule = (&'static str, &'static str, &'static str, fn(&Measure) -> Option<f64>, fn(f64) -> f64, f64, &'static str, &'static str);
const RULES: [Rule; 5] = [
    ("fade", "Holding pace", "%", |m| m.fade, |v| v.max(0.0), 1.5,
        "How much slower the second half of your long repeats was than the first.",
        "Start the first quarter easier than feels natural. Aim to finish each repeat at the pace you began."),
    ("even", "Even lengths", "%", |m| m.even, |v| v, 1.0,
        "How much your lengths vary around their average. Lower is steadier.",
        "Pick one pace and check it at every wall. Small corrections early beat a big one later."),
    ("swolf", "Efficiency (SWOLF)", "", |m| m.swolf, |v| v, 2.0,
        "Seconds plus strokes for one length. Lower means you travel further with each stroke.",
        "Count strokes on easy lengths and try to use one fewer without slowing down."),
    ("drift", "Stroke rate hold", "%", |m| m.drift, f64::abs, 2.0,
        "How your stroke rate changed from the first to the second half of long repeats. Near zero is steady.",
        "When you tire, keep the rhythm. A rushed or dying stroke is usually the first thing that costs pace."),
    ("rest", "Time at the wall", "%", |m| m.rest, |_| 0.0, 1.0,
        "Share of the session spent resting. Neither high nor low is wrong: fast work needs more.", ""),
];

pub fn review(all: &[Swim], list: &[Summary], id: &str) -> Option<Review> {
    let s = all.iter().find(|s| s.id == id)?;
    let sum = list.iter().find(|x| x.id == id)?;
    let now = measure(s, sum.swolf);
    let before: Vec<Measure> = list.iter().rev().filter(|x| x.start < s.start && x.pool == sum.pool && x.device == sum.device)
        .take(10).filter_map(|x| Some(measure(all.iter().find(|s| s.id == x.id)?, x.swolf))).collect();
    let skills: Vec<Skill> = RULES.iter().filter_map(|&(key, title, unit, get, cost, step, meaning, tip)| {
        let value = get(&now)?;
        let past: Vec<f64> = before.iter().filter_map(get).collect();
        let usual = if past.len() >= 3 { analysis::median(past) } else { None };
        let verdict = match usual {
            _ if key == "rest" => "",
            None => "new",
            Some(u) => { let d = cost(value) - cost(u); if d > step { "worse" } else if d < -step { "better" } else { "usual" } }
        };
        Some(Skill { key, title, value, unit, usual, verdict, meaning, tip })
    }).collect();
    if skills.iter().all(|s| s.key == "rest") { return None }
    let named = |v: &str| skills.iter().filter(|s| s.verdict == v).map(|s| s.title.to_lowercase().replace("swolf", "SWOLF")).collect::<Vec<_>>().join(" and ");
    let (good, bad) = (named("better"), named("worse"));
    let headline = match (good.is_empty(), bad.is_empty()) {
        (false, true) => format!("Better than usual: {good}."),
        (true, false) => format!("Off your usual: {bad}. One swim is not a trend."),
        (false, false) => format!("Better than usual: {good}. Off your usual: {bad}."),
        _ if skills.iter().any(|s| s.verdict == "usual") => "A typical swim for you, in a good way: consistent.".into(),
        _ => "First swims in this pool. The coach compares once there are a few more.".into(),
    };
    Some(Review { headline, skills })
}

#[derive(Debug, Clone, Serialize)]
pub struct Drill { pub name: &'static str, pub how: &'static str }
#[derive(Debug, Clone, Serialize)]
pub struct Focus { pub title: &'static str, pub why: String, pub tip: &'static str, pub drills: Vec<Drill> }
#[derive(Debug, Clone, Serialize)]
pub struct Advice {
    pub headline: &'static str,
    pub reason: String,
    pub workout: Option<Workout>,
    pub focus: Option<Focus>,
    /// distance, expected seconds
    pub predictions: Vec<(u32, f64)>,
    pub week_m: f64,
    pub week_swims: usize,
    /// weeks in a row with at least one swim
    pub streak: usize,
}

fn drills(key: &str) -> Vec<Drill> {
    let d = |name, how| Drill { name, how };
    match key {
        "fade" => vec![d("Build by quarters", "4 x 100 m: swim each 25 m slightly quicker than the one before."),
            d("Back half first", "4 x 200 m: decide the pace of the last 100 m, then hold the first 100 m to it.")],
        "even" => vec![d("Metronome in your head", "8 x 50 m: say a steady count with each arm entry and keep it to the wall."),
            d("Guess the time", "6 x 50 m: guess your time before looking. Aim to be within a second.")],
        "drift" => vec![d("Same count, same time", "6 x 100 m: keep strokes per length identical on all four lengths."),
            d("Six kicks, one stroke", "4 x 50 m: lie on your side for six kicks between strokes, then swim 50 m normally.")],
        _ => vec![d("Closed fists", "4 x 50 m: 25 m with fists, 25 m with open hands. Feel the forearm hold the water."),
            d("Catch-up", "4 x 50 m: one hand waits in front until the other touches it."),
            d("One stroke fewer", "6 x 50 m: remove one stroke per length by gliding a little longer.")],
    }
}

/// Straight line through the best 200 m and 400 m: distance = speed x time + reserve.
fn predictions(list: &[Summary], since: DateTime<FixedOffset>) -> Vec<(u32, f64)> {
    let best = |d| list.iter().filter(|s| s.start >= since).filter_map(|s| s.best.get(&d)).copied().min_by(f64::total_cmp);
    let (Some(a), Some(b)) = (best(200), best(400)) else { return vec![] };
    let speed = 200.0 / (b - a);
    let reserve = 200.0 - speed * a;
    if b <= a || !(0.0..=60.0).contains(&reserve) { return vec![] }
    [100, 200, 400, 800, 1000, 1500].into_iter().map(|d| {
        // nobody holds threshold for ever: allow about 2 % for each doubling beyond 800 m
        let tire = 1.0 + 0.02 * (f64::from(d) / 800.0).log2().max(0.0);
        (d, (f64::from(d) - reserve) / speed * tire)
    }).collect()
}

pub fn advise(all: &[Swim], list: &[Summary], days: &[Day], next_in_plan: Option<Workout>, now: DateTime<FixedOffset>) -> Advice {
    let monday = now.date_naive() - Duration::days(now.weekday().num_days_from_monday().into());
    let local = |s: &Summary| s.start.with_timezone(now.offset()).date_naive();
    let week: Vec<&Summary> = list.iter().filter(|s| local(s) >= monday).collect();
    let streak = (0..).take_while(|w| {
        let (a, b) = (monday - Duration::weeks(*w), monday - Duration::weeks(w - 1));
        // the running week may still be empty without ending the streak
        *w == 0 || list.iter().any(|s| (a..b).contains(&local(s)))
    }).count() - usize::from(week.is_empty());

    // the skill that was off most often lately
    let recent: Vec<Review> = list.iter().rev().filter(|s| s.pool.is_some() && now.signed_duration_since(s.start) < Duration::days(60)).take(6)
        .filter_map(|s| review(all, list, &s.id)).collect();
    // of equals the last one wins, so the most important comes last
    let weakest = ["drift", "swolf", "even", "fade"].into_iter().map(|k| {
        let hits: Vec<&Skill> = recent.iter().flat_map(|r| &r.skills).filter(|s| s.key == k).collect();
        let worse = hits.iter().filter(|s| s.verdict == "worse").count();
        // a clear fade matters even when it is the swimmer's habit
        let habit = k == "fade" && analysis::median(hits.iter().map(|s| s.value).collect()).is_some_and(|v| v > 4.0);
        (worse + 2 * usize::from(habit), k, hits.first().map(|s| (*s).clone()), hits.len(), worse)
    }).filter(|x| x.0 > 0).max_by_key(|x| x.0);
    let focus = weakest.and_then(|(_, k, s, of, worse)| {
        let s = s?;
        let why = if worse > 0 { format!("It was off your usual in {worse} of your last {of} pool swims. {}", s.meaning) }
            else { format!("Your long repeats usually slow down by more than 4 %. {}", s.meaning) };
        Some(Focus { title: s.title, why, tip: s.tip, drills: drills(k) })
    });

    let usual = analysis::median(list.iter().rev().map(|s| s.m).filter(|m| *m >= 500.0).take(8).collect()).unwrap_or(1500.0).clamp(800.0, 6000.0);
    let away = list.last().map(|s| (now.date_naive() - local(s)).num_days());
    let (fit, tired) = days.last().map_or((0.0, 0.0), |d| (d.fitness, d.fatigue));
    let round = |m: f64| (m / 100.0).round() as u32 * 100;
    let trained = |fast: f64, within: i64| list.iter().filter(|s| now.signed_duration_since(s.start) < Duration::days(within))
        .any(|s| s.best.get(&50).zip(s.pace).is_some_and(|(b, p)| b * 2.0 < p * fast));
    let (headline, reason, workout) = match away {
        None => ("Start easy", "No swims yet. Begin with a relaxed session to give the coach something to work with.".into(), workouts::session(3, 1000)),
        Some(0) => ("Done for today", "You already swam today. Rest is when training works. This is a good one for next time.".into(), workouts::session(0, round(usual))),
        Some(d) if d >= 10 => ("Ease back in", format!("Your last swim was {d} days ago. A shorter, relaxed session brings the feel for the water back."), workouts::session(3, round(usual * 0.6))),
        Some(_) if fit > 5.0 && tired > 1.5 * fit => ("Take it easy", "This week was much harder than your last six on average. Swim short and relaxed, or take a day off.".into(), workouts::session(3, round(usual * 0.6))),
        Some(_) => match &focus {
            Some(f) if f.title == RULES[0].1 || f.title == RULES[1].1 => ("Train your pacing", "Holding pace is what your recent swims need most.".into(), workouts::session(1, round(usual))),
            Some(_) => ("Work on your stroke", "Your stroke is the easiest place to gain speed right now.".into(), workouts::session(3, round(usual))),
            None if !trained(0.85, 14) => ("Wake up your speed", "No fast 50 m in the last two weeks. A little speed keeps the slower paces easy.".into(), workouts::session(2, round(usual))),
            None => ("Build endurance", "You are fresh and your stroke is steady. A good day for longer repeats.".into(), workouts::session(0, round(usual * 1.05))),
        },
    };
    let rest = matches!(headline, "Take it easy" | "Ease back in" | "Start easy");
    let (reason, workout) = match next_in_plan.filter(|_| !rest) {
        Some(w) => (format!("Next in your plan: {}.", w.name), w),
        None => (reason, workout),
    };
    Advice { headline, reason, workout: Some(workout), focus, predictions: predictions(list, now - Duration::days(180)),
        week_m: week.iter().map(|s| s.m).sum(), week_swims: week.len(), streak }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn swim(day: u32, secs: &[f64]) -> Swim {
        let start = Utc.with_ymd_and_hms(2026, 5, day, 12, 0, 0).unwrap();
        let mut t = start;
        let lengths = secs.iter().map(|&x| {
            let l = Length { active: x > 0.0, secs: x.abs(), strokes: Some(20.0), rate: Some(40.0), stroke: Some("freestyle".into()), start: Some(t) };
            t += Duration::milliseconds((x.abs() * 1000.0) as i64);
            l
        }).collect();
        Swim { id: format!("s{day:02}"), device: "form".into(), start, elapsed: 3600.0, timer: 3600.0, metres: secs.iter().filter(|x| **x > 0.0).count() as f64 * 25.0, pool: Some(25.0), lengths, ..Default::default() }
    }
    fn at(day: u32) -> DateTime<FixedOffset> { Utc.with_ymd_and_hms(2026, 5, day, 20, 0, 0).unwrap().fixed_offset() }

    #[test]
    fn sees_a_fade_against_the_swimmers_own_usual() {
        let mut all: Vec<Swim> = (1..=4).map(|d| swim(d, &[30.0; 9])).collect();
        all.push(swim(5, &[30.0, 30.0, 30.0, 30.0, 30.0, 36.0, 36.0, 36.0, 36.0]));
        let list = analysis::summarise(&all);
        let r = review(&all, &list, "s05").unwrap();
        let fade = r.skills.iter().find(|s| s.key == "fade").unwrap();
        assert!((fade.value - 20.0).abs() < 0.01 && fade.verdict == "worse" && fade.usual == Some(0.0));
        assert!(r.headline.contains("holding pace"));
        assert_eq!(review(&all, &list, "s04").unwrap().skills[0].verdict, "usual");
        assert_eq!(review(&all, &list, "s01").unwrap().skills[0].verdict, "new");
        let a = advise(&all, &list, &[], None, at(7));
        assert_eq!((a.headline, a.focus.unwrap().title), ("Train your pacing", "Holding pace"));
    }

    #[test]
    fn rests_break_blocks_and_open_water_has_no_review() {
        assert_eq!(blocks(&swim(1, &[30.0, 30.0, -20.0, 30.0, 5.0, 30.0])).iter().map(Vec::len).collect::<Vec<_>>(), [2, 1, 1]);
        let mut open = swim(1, &[]);
        open.metres = 1000.0;
        let all = [open];
        assert!(review(&all, &analysis::summarise(&all), "s01").is_none());
    }

    #[test]
    fn advice_follows_time_away_tiredness_and_the_plan() {
        assert_eq!(advise(&[], &[], &[], None, at(1)).headline, "Start easy");
        let all: Vec<Swim> = [1, 8, 10].iter().map(|d| swim(*d, &[30.0; 40])).collect();
        let list = analysis::summarise(&all);
        assert_eq!(advise(&all, &list, &[], None, at(10)).headline, "Done for today");
        assert_eq!(advise(&all, &list, &[], None, at(25)).headline, "Ease back in");
        let tired = [Day { day: at(12).date_naive(), load: 0.0, fitness: 20.0, fatigue: 40.0 }];
        let mut plan = workouts::session(0, 2000);
        plan.name = "Mine".into();
        assert_eq!(advise(&all, &list, &tired, Some(plan.clone()), at(12)).headline, "Take it easy");
        let a = advise(&all, &list, &[], Some(plan), at(12));
        assert!(a.reason.contains("Mine") && a.workout.unwrap().name == "Mine");
        assert_eq!((a.week_swims, a.streak), (0, 2));
    }

    #[test]
    fn predictions_match_the_efforts_they_come_from() {
        let mut list = analysis::summarise(&[swim(1, &[30.0; 9])]);
        list[0].best = [(200, 180.0), (400, 375.0)].into();
        let p = predictions(&list, at(1) - Duration::days(5));
        assert!((p[1].1 - 180.0).abs() < 0.01 && (p[2].1 - 375.0).abs() < 0.01 && p[5].1 > 1450.0);
    }
}
