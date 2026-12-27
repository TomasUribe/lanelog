//! Workouts and a simple plan generator. All sessions here were written for LaneLog.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Effort { Easy, Steady, Threshold, Fast }

impl Effort {
    /// Time per 100 m as a share of threshold pace.
    pub fn share(self) -> f64 { match self { Self::Easy => 1.12, Self::Steady => 1.06, Self::Threshold => 1.0, Self::Fast => 0.93 } }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub section: String,
    pub reps: u32,
    pub metres: u32,
    pub stroke: String,
    pub effort: Effort,
    pub rest: u32,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Workout {
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub steps: Vec<Step>,
    /// belongs to a plan, so the coach offers it in turn
    #[serde(default)]
    pub plan: bool,
    #[serde(default)]
    pub done: bool,
}

impl Workout {
    pub fn metres(&self) -> u32 { self.steps.iter().map(|s| s.reps * s.metres).sum() }

    /// Rough duration for a swimmer with this threshold pace.
    pub fn seconds(&self, pace: f64) -> f64 {
        self.steps.iter().map(|s| f64::from(s.reps) * (f64::from(s.metres) / 100.0 * pace * s.effort.share() + f64::from(s.rest))).sum()
    }

    pub fn check(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty() && self.name.len() <= 100, "give the workout a name");
        ensure!((1..=60).contains(&self.steps.len()), "a workout needs 1 to 60 steps");
        for s in &self.steps {
            ensure!((1..=100).contains(&s.reps) && (10..=10_000).contains(&s.metres) && s.rest <= 1800, "check the repeats, distance and rest of each step");
        }
        Ok(())
    }
}

fn step(section: &str, reps: u32, metres: u32, effort: Effort, rest: u32, note: &str) -> Step {
    Step { section: section.into(), reps, metres, stroke: "freestyle".into(), effort, rest, note: note.into() }
}

/// The main set of each kind of session: name, repeat length, effort, rest, hint.
const KINDS: [(&str, u32, Effort, u32, &str); 4] = [
    ("Endurance", 400, Effort::Steady, 30, "Hold the same pace from the first to the last repeat"),
    ("Threshold", 200, Effort::Threshold, 20, "Hard but even. The last one should match the first"),
    ("Speed", 50, Effort::Fast, 40, "Fast with full recovery. Stop if your stroke falls apart"),
    ("Technique", 100, Effort::Easy, 20, "Count strokes and try to use one fewer per length"),
];

/// About `target` metres: warm-up, main set, easy finish. Every distance fits a 25 m and a 50 m pool.
pub fn session(kind: usize, target: u32) -> Workout {
    let (name, metres, effort, rest, hint) = KINDS[kind % KINDS.len()];
    let warm = (target / 5).next_multiple_of(100).min(600);
    let cool = (target / 10).next_multiple_of(100).min(300);
    let mut main = target.saturating_sub(warm + cool);
    let mut steps = vec![step("Warm-up", 1, warm, Effort::Easy, 30, "")];
    if effort == Effort::Fast {
        // fast metres are tiring: a third of the main set, the rest is easy swimming
        let fast = (main / 3 / metres).max(4);
        steps.push(step("Main set", fast, metres, effort, rest, hint));
        main = main.saturating_sub(fast * metres);
        if main >= 200 { steps.push(step("Main set", main / 200, 200, Effort::Steady, 20, "Relaxed and long")) }
    } else {
        steps.push(step("Main set", (main / metres).max(1), metres, effort, rest, hint));
    }
    steps.push(step("Cool-down", 1, cool, Effort::Easy, 0, ""));
    let mut w = Workout { name: name.into(), note: String::new(), steps, plan: false, done: false };
    w.name = format!("{name} {} m", w.metres());
    w
}

/// Ready-made sessions beyond the four basic kinds.
pub fn library() -> Vec<Workout> {
    use Effort::{Easy, Fast, Steady, Threshold};
    let w = |name: &str, note: &str, steps: Vec<Step>| Workout { name: name.into(), note: note.into(), steps, plan: false, done: false };
    let other = |mut s: Step, stroke: &str| { s.stroke = stroke.into(); s };
    let warm = |m| step("Warm-up", 1, m, Easy, 30, "");
    let cool = |m| step("Cool-down", 1, m, Easy, 0, "");
    let set = |r, m, e, rest, n| step("Main set", r, m, e, rest, n);
    let mut out: Vec<Workout> = (0..KINDS.len()).map(|k| session(k, 2000)).collect();
    out.extend([
        w("Pace test", "Your best 200 m and 400 m give LaneLog your threshold pace. Rest fully in between.", vec![warm(400), set(4, 50, Steady, 20, "Loosen up"), set(1, 400, Fast, 300, "As fast as you can hold evenly"), set(1, 200, Fast, 60, "All out, evenly"), cool(200)]),
        w("Pyramid", "", vec![warm(300), set(1, 100, Steady, 15, ""), set(1, 200, Steady, 20, ""), set(1, 300, Threshold, 30, "The top of the pyramid"), set(1, 200, Threshold, 20, "Keep the pace of the 300 m"), set(1, 100, Fast, 30, "Finish strong"), cool(200)]),
        w("Get faster", "Each round of 100s is quicker than the last.", vec![warm(300), set(4, 100, Easy, 15, ""), set(4, 100, Steady, 15, ""), set(4, 100, Threshold, 20, ""), set(2, 50, Fast, 40, ""), cool(200)]),
        w("Short on time", "About 25 minutes.", vec![warm(200), set(8, 50, Threshold, 10, "Short rests keep it honest"), set(1, 200, Steady, 20, ""), cool(100)]),
        w("Open water", "Practise settling into a rhythm and lifting your eyes now and then.", vec![warm(300), set(3, 500, Steady, 30, "Look forward every eighth stroke"), set(4, 50, Fast, 20, "Like a crowded start"), cool(200)]),
        w("Kick and pull", "", vec![warm(200), other(set(6, 50, Steady, 20, "Small, quick kicks from the hip"), "kick"), other(set(4, 100, Steady, 20, "Buoy between the legs"), "pull"), set(4, 100, Steady, 15, "Put it back together"), cool(200)]),
        w("All four strokes", "", vec![warm(300), other(set(4, 50, Easy, 20, "Long body, steady hips"), "backstroke"), other(set(4, 50, Easy, 20, "Glide after every kick"), "breaststroke"), other(set(4, 25, Steady, 30, "Two kicks per stroke"), "butterfly"), set(4, 100, Steady, 15, ""), cool(200)]),
        w("One hour steady", "Find a pace you could keep all day.", vec![warm(200), set(4, 600, Steady, 40, "Same time on every 600 m"), cool(200)]),
    ]);
    out
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Goal { #[default] Balanced, Speed, Distance, Technique }

#[derive(Debug, Deserialize)]
pub struct PlanRequest { pub weeks: u32, pub per_week: u32, pub metres: u32, #[serde(default)] pub goal: Goal }

/// Weeks grow by 7 % from today's volume, and every fourth week is a third lighter.
pub fn plan(p: &PlanRequest) -> Result<Vec<Workout>> {
    ensure!((1..=16).contains(&p.weeks) && (1..=7).contains(&p.per_week) && (500..=8000).contains(&p.metres),
        "choose 1 to 16 weeks, 1 to 7 swims a week and 500 to 8000 m per swim");
    // which kinds of session to go through, in order
    let turns: &[usize] = match p.goal { Goal::Balanced => &[0, 1, 2, 3], Goal::Speed => &[2, 1, 3, 2, 0], Goal::Distance => &[0, 1, 0, 3], Goal::Technique => &[3, 0, 3, 1] };
    let mut size = f64::from(p.metres);
    let (mut out, mut turn) = (vec![], 0);
    for week in 1..=p.weeks {
        let easy = week % 4 == 0;
        let target = if easy { size * 0.67 } else { size };
        for n in 0..p.per_week {
            let mut w = session(turns[turn % turns.len()], target as u32);
            turn += 1;
            w.name = format!("Week {week}, swim {}: {}", n + 1, w.name);
            w.plan = true;
            if easy { w.note = "Recovery week: shorter on purpose".into() }
            out.push(w);
        }
        if !easy { size *= 1.07 }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_fit_the_pool_and_the_target() {
        for kind in 0..4 {
            for target in (500..=8000).step_by(130) {
                let w = session(kind, target);
                w.check().unwrap();
                assert!(w.steps.iter().all(|s| s.metres % 50 == 0), "{w:?}");
                assert!(w.metres() <= target + 300 && w.metres() + 400 >= target, "{} for {target}", w.metres());
            }
        }
    }

    #[test]
    fn every_library_session_is_valid() {
        for w in library() { w.check().unwrap(); assert!(w.steps.iter().all(|s| s.metres % 25 == 0), "{}", w.name) }
    }

    #[test]
    fn plans_grow_and_recover() {
        let p = plan(&PlanRequest { weeks: 5, per_week: 2, metres: 2000, goal: Goal::Balanced }).unwrap();
        assert_eq!(p.len(), 10);
        assert!(p[4].metres() >= p[0].metres() && p[6].metres() < p[4].metres());
        assert!(plan(&PlanRequest { weeks: 0, per_week: 2, metres: 2000, goal: Goal::Balanced }).is_err());
    }
}
