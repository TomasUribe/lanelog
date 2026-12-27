//! All numbers LaneLog shows. Every formula here is a widely published one.
use crate::fit::{Length, Swim};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

pub const DISTANCES: [u32; 8] = [50, 100, 200, 400, 800, 1000, 1500, 2000];
/// A length swum in under this share of the swimmer's usual time is a counting mistake.
const TOO_FAST: f64 = 0.6;

pub fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    Some(if v.is_empty() { return None } else if v.len() % 2 == 1 { v[m] } else { (v[m - 1] + v[m]) / 2.0 })
}

/// For each swim: the ids of recordings of the same swim by other devices, and whether to count this one.
pub fn duplicates(swims: &[Swim]) -> HashMap<String, (Vec<String>, bool)> {
    let mut order: Vec<&Swim> = swims.iter().collect();
    order.sort_by_key(|s| s.start);
    let mut same: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut group: Vec<usize> = (0..order.len()).collect();
    for (i, a) in order.iter().enumerate() {
        for (j, b) in order.iter().enumerate().skip(i + 1) {
            let gap = (b.start - a.start).num_milliseconds() as f64 / 1000.0;
            if gap >= a.elapsed { break }
            let shared = a.elapsed.min(gap + b.elapsed) - gap;
            if a.device == b.device || shared < 0.5 * a.elapsed.min(b.elapsed) { continue }
            same.entry(&a.id).or_default().push(&b.id);
            same.entry(&b.id).or_default().push(&a.id);
            let (from, to) = (group[j], group[i]);
            group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
        }
    }
    let mut totals: HashMap<usize, BTreeMap<&str, f64>> = HashMap::new();
    for (g, s) in group.iter().zip(&order) {
        *totals.entry(*g).or_default().entry(&s.device).or_default() += s.metres;
    }
    group.iter().zip(&order).map(|(g, s)| {
        // one device may have split a swim over several files, so compare its total.
        // Goggles count strokes better: prefer them unless they missed over a tenth of the swim.
        let t = &totals[g];
        let (mut best, most) = t.iter().fold(("", -1.0), |b, (d, m)| if *m > b.1 { (d, *m) } else { b });
        if t.get("form").is_some_and(|f| *f >= 0.9 * most) { best = "form" }
        let others = same.get(s.id.as_str()).map(|v| v.iter().map(|x| x.to_string()).collect()).unwrap_or_default();
        (s.id.clone(), (others, s.device == best))
    }).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub id: String,
    pub start: DateTime<Utc>,
    pub device: String,
    pub kind: &'static str,
    pub m: f64,
    pub sec: f64,
    pub pool: Option<f64>,
    /// seconds per 100 m
    pub pace: Option<f64>,
    pub fast: usize,
    pub rate: Option<f64>,
    pub per100: Option<f64>,
    /// seconds plus strokes for one pool length
    pub swolf: Option<f64>,
    pub hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub calories: Option<f64>,
    pub best: BTreeMap<u32, f64>,
    pub load: Option<f64>,
    pub also: Vec<String>,
    pub track: bool,
}

/// Fastest non-stop freestyle over each distance.
fn best_times(lengths: &[Length], pool: f64, floor: f64) -> BTreeMap<u32, f64> {
    let (mut runs, mut run, mut end) = (vec![], vec![], None::<DateTime<Utc>>);
    for l in lengths {
        let good = l.active && l.stroke.as_deref() == Some("freestyle") && l.secs > 0.0 && l.secs >= floor;
        let joined = matches!((end, l.start), (Some(e), Some(s)) if (s - e).num_milliseconds().abs() <= 3000);
        if !(good && joined) && !run.is_empty() { runs.push(std::mem::take(&mut run)) }
        if good { run.push(l.secs) }
        end = l.start.map(|s| s + Duration::milliseconds((l.secs * 1000.0) as i64));
    }
    runs.push(run);
    DISTANCES.iter().filter_map(|&d| {
        let n = f64::from(d) / pool;
        if n.fract() != 0.0 || n < 1.0 { return None }
        let best = runs.iter().flat_map(|r| r.windows(n as usize)).map(|w| w.iter().sum::<f64>()).min_by(f64::total_cmp)?;
        Some((d, (best * 10.0).round() / 10.0))
    }).collect()
}

/// One entry per real swim, oldest first.
pub fn summarise(swims: &[Swim]) -> Vec<Summary> {
    let twins = duplicates(swims);
    let main: Vec<&Swim> = swims.iter().filter(|s| twins[&s.id].1).collect();
    let typical = median(main.iter().filter_map(|s| s.pool.map(|p| (s, p)))
        .flat_map(|(s, p)| s.lengths.iter().filter(|l| l.active && l.secs > 0.0).map(move |l| l.secs / p)).collect());
    let mut out: Vec<Summary> = main.into_iter().filter(|s| s.metres > 0.0).map(|s| {
        let active: Vec<&Length> = s.lengths.iter().filter(|l| l.active).collect();
        let floor = typical.zip(s.pool).map_or(0.0, |(t, p)| TOO_FAST * t * p);
        let good: Vec<&&Length> = active.iter().filter(|l| l.secs >= floor).collect();
        let sum = active.iter().map(|l| l.secs).sum::<f64>();
        let sec = if sum > 0.0 { sum } else { s.timer };
        let pace = match s.pool {
            Some(p) if !active.is_empty() && good.len() * 2 >= active.len() =>
                Some(good.iter().map(|l| l.secs).sum::<f64>() / (good.len() as f64 * p) * 100.0),
            None if s.metres >= 100.0 && sec > 0.0 => Some(sec / s.metres * 100.0)
                // for example a watch left running on the beach
                .filter(|v| typical.is_none_or(|t| (0.6..=2.0).contains(&(v / 100.0 / t)))),
            _ => None,
        }.filter(|p| *p > 0.0);
        let free: Vec<&&&Length> = good.iter().filter(|l| l.stroke.as_deref() == Some("freestyle")
            && l.strokes.is_some_and(|n| n > 0.0) && l.rate.is_some_and(|n| n > 0.0)).collect();
        // watches count arm cycles, goggles count strokes: never put both on one scale
        let pool = s.pool.filter(|_| s.device == "form" && free.len() >= 4);
        let strokes = || free.iter().filter_map(|l| l.strokes).sum::<f64>();
        Summary {
            id: s.id.clone(), start: s.start, device: s.device.clone(), m: s.metres, sec, pool: s.pool, pace,
            kind: if s.open_water { "open" } else { match s.pool { Some(50.0) => "pool50", Some(25.0) => "pool25", _ => "other" } },
            fast: active.len() - good.len(),
            rate: pool.and_then(|_| median(free.iter().filter_map(|l| l.rate).collect())),
            per100: pool.map(|p| strokes() / (free.len() as f64 * p) * 100.0),
            swolf: pool.map(|_| (strokes() + free.iter().map(|l| l.secs).sum::<f64>()) / free.len() as f64),
            hr: s.avg_hr, max_hr: s.max_hr, calories: s.calories,
            best: s.pool.map(|p| best_times(&s.lengths, p, floor)).unwrap_or_default(),
            load: None, also: twins[&s.id].0.clone(), track: !s.track.is_empty(),
        }
    }).collect();
    out.sort_by_key(|s| s.start);
    out
}

/// Critical swim speed as seconds per 100 m, from the best 200 m and 400 m since `from`.
/// Longer swims are left out: in training they are rarely all-out and would make it too slow.
pub fn threshold(list: &[Summary], from: DateTime<Utc>) -> Option<f64> {
    let best = |d| list.iter().filter(|s| s.start >= from).filter_map(|s| s.best.get(&d)).copied().min_by(f64::total_cmp);
    let (t200, t400) = (best(200)?, best(400)?);
    // it lies a little below 400 m pace. Anything else means one of the two was not a real effort
    Some((t400 - t200) / 2.0).filter(|p| (1.0..=1.15).contains(&(p / (t400 / 4.0))))
}

/// One hour at threshold pace is 100. Swimming effort grows with the cube of speed.
pub fn load(sec: f64, pace: f64, threshold: f64) -> f64 {
    sec / 3600.0 * (threshold / pace).min(1.3).powi(3) * 100.0
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Day { pub day: NaiveDate, pub load: f64, pub fitness: f64, pub fatigue: f64 }

/// Fitness is the 42-day and fatigue the 7-day weighted average of daily load.
pub fn fitness(loads: &[(NaiveDate, f64)], until: NaiveDate) -> Vec<Day> {
    let mut per_day: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for (d, l) in loads { *per_day.entry(*d).or_default() += l }
    let Some(first) = per_day.keys().next().copied() else { return vec![] };
    let (mut fit, mut tired) = (0.0, 0.0);
    first.iter_days().take_while(|d| *d <= until).map(|day| {
        let load = per_day.get(&day).copied().unwrap_or(0.0);
        fit += (load - fit) / 42.0;
        tired += (load - tired) / 7.0;
        Day { day, load, fitness: fit, fatigue: tired }
    }).collect()
}

/// Seconds in each fifth of the range from 50 % of maximum heart rate upwards. Below 50 % is left out.
pub fn zones(hr: &[(f64, f64)], max: f64) -> [f64; 5] {
    let mut out = [0.0; 5];
    for w in hr.windows(2) {
        let share = w[0].1 / max;
        // a long gap means the sensor was off
        let secs = (w[1].0 - w[0].0).clamp(0.0, 30.0);
        if share >= 0.5 { out[(((share - 0.5) * 10.0 + 1e-9) as usize).min(4)] += secs }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(sec: i64) -> DateTime<Utc> { Utc.timestamp_opt(1_700_000_000 + sec, 0).unwrap() }
    fn swim(device: &str, at: i64, lengths: usize, secs: f64) -> Swim {
        Swim {
            id: format!("{at}_{device}"), device: device.into(), start: t(at), elapsed: lengths as f64 * secs, timer: lengths as f64 * secs,
            metres: lengths as f64 * 50.0, pool: Some(50.0),
            lengths: (0..lengths).map(|i| Length { active: true, secs, strokes: Some(40.0), rate: Some(40.0),
                stroke: Some("freestyle".into()), start: Some(t(at + (i as f64 * secs) as i64)) }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn counts_a_swim_recorded_twice_once() {
        let l = summarise(&[swim("garmin", 0, 20, 60.0), swim("form", 30, 19, 60.0), swim("form", 90_000, 4, 60.0)]);
        assert_eq!(l.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["30_form", "90000_form"]);
        assert_eq!(l[0].also, ["0_garmin"]);
        // goggles stopped halfway: the watch has the better record
        let l = summarise(&[swim("garmin", 0, 20, 60.0), swim("form", 30, 10, 60.0)]);
        assert_eq!((l.len(), l[0].device.as_str()), (1, "garmin"));
    }

    #[test]
    fn pace_ignores_impossible_lengths_and_records_need_no_stops() {
        let mut s = swim("form", 0, 10, 60.0);
        s.lengths[9].secs = 10.0;
        let r = &summarise(&[s.clone()])[0];
        assert_eq!((r.pace, r.fast, r.best.get(&400), r.best.get(&800)), (Some(120.0), 1, Some(&480.0), None));
        assert_eq!((r.per100, r.swolf), (Some(80.0), Some(100.0)));
        for l in &mut s.lengths[4..] { l.start = l.start.map(|x| x + Duration::seconds(30)) }
        assert_eq!(summarise(&[s])[0].best.get(&400), None);
    }

    #[test]
    fn threshold_and_load() {
        let mut l = summarise(&[swim("form", 0, 8, 50.0)]);
        l[0].best = [(200, 180.0), (400, 380.0), (1500, 2500.0)].into();
        assert_eq!(threshold(&l, t(-1)), Some(100.0));
        assert_eq!(threshold(&l, t(10)), None);
        l[0].best = [(200, 200.0), (400, 380.0)].into(); // 400 m faster than 200 m: not an effort
        assert_eq!(threshold(&l, t(-1)), None);
        l[0].best = [(200, 180.0)].into();
        assert_eq!(threshold(&l, t(-1)), None);
        assert_eq!(load(3600.0, 100.0, 100.0), 100.0);
        assert_eq!(load(3600.0, 200.0, 100.0), 12.5);
    }

    #[test]
    fn fitness_rises_and_fades() {
        let d = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let f = fitness(&[(d, 40.0), (d, 44.0)], d + Duration::days(9));
        assert_eq!((f.len(), f[0].load, f[0].fitness, f[0].fatigue), (10, 84.0, 2.0, 12.0));
        assert!(f[9].fatigue < f[0].fatigue && f[9].fitness < f[0].fitness);
        assert!(fitness(&[], d).is_empty());
    }

    #[test]
    fn heart_rate_zones() {
        let z = zones(&[(0.0, 80.0), (10.0, 100.0), (20.0, 120.0), (30.0, 200.0), (500.0, 200.0)], 200.0);
        assert_eq!(z, [10.0, 10.0, 0.0, 0.0, 30.0]);
    }
}
