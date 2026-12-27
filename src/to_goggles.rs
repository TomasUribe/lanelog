//! Turns a LaneLog workout into the form the goggles read. EXPERIMENTAL: the layout was worked out from three
//! workouts in the owner's own Bluetooth recording. Only values seen there are ever written.
use crate::{proto::Message, workouts::{Effort, Step, Workout}};
use anyhow::{ensure, Result};
use sha2::{Digest, Sha256};

pub struct Encoded { pub id: String, pub workout: Vec<u8>, pub up_next: Vec<u8> }

fn m() -> Message { Message::default() }
fn pause(secs: u32) -> Message { if secs > 0 { m().int(1, 2).int(2, secs.into()) } else { m().int(1, 2) } }

/// The effort appears in two shapes: a simple one for the swim itself and a fuller one for the goal.
fn effort(e: Effort) -> (Message, Message) {
    let simple = |n| m().int(3, n);
    match e {
        Effort::Easy => (simple(1), simple(1)),
        Effort::Steady => (simple(2), simple(2)),
        Effort::Threshold => (simple(2), simple(5).int(13, 2).int(23, 9)),
        Effort::Fast => (simple(9), simple(9)),
    }
}

fn set(s: &Step, number: u32) -> Message {
    let (swim, goal) = effort(s.effort);
    let stroke = if s.stroke.trim().eq_ignore_ascii_case("freestyle") { 4 } else { 6 };
    let mut one = m().message(1, m().int(1, stroke).message(2, swim));
    if s.reps > 1 && s.rest > 0 { one = one.message(2, pause(s.rest)) }
    let one = one.int(3, 25).message(4, m().int(1, (s.metres / 25).into())).message(6, goal);
    m().message(2, one).message(1, m().int(1, s.reps.into())).message(3, pause(if s.rest > 0 { s.rest } else { 30 }))
        .message(9, effort(s.effort).1).int(11, number.into())
}

fn section(name: &str) -> u64 {
    let n = name.to_lowercase();
    if n.contains("warm") { 1 } else if n.contains("cool") || n.contains("down") { 2 } else { 4 }
}

pub fn encode(w: &Workout, pace: f64, now: i64) -> Result<Encoded> {
    w.check()?;
    ensure!(w.steps.iter().all(|s| s.metres % 25 == 0), "the goggles need distances in steps of 25 m");
    ensure!(w.name.chars().count() <= 40, "use a name of at most 40 letters for the goggles");
    let hash = Sha256::digest(format!("{now}{}", serde_json::to_string(w)?));
    let h: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    let id = format!("{}-{}-4{}-8{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32]);
    let first = u32::from_be_bytes([0, hash[20], hash[21], hash[22]]) + 1;

    let mut out = m().text(1, "2.0.0").text(2, &id).text(3, w.name.trim());
    let groups: Vec<&[Step]> = w.steps.chunk_by(|a, b| section(&a.section) == section(&b.section)).collect();
    let mut number = first;
    for (i, g) in groups.iter().enumerate() {
        let mut part = m().int(1, section(&g[0].section)).message(2, m().int(1, 1));
        for s in *g { part = part.message(3, set(s, number)); number += 1 }
        out = out.message(4, part.message(4, pause(if i + 1 < groups.len() { 45 } else { 0 })));
    }
    let hard = w.steps.iter().filter(|s| matches!(s.effort, Effort::Threshold | Effort::Fast)).count();
    let out = out.bytes(5, &[2, 3, 1]).text(6, if hard > 0 { "Endurance" } else { "Technique" }).int(7, if hard > 0 { 2 } else { 1 })
        .message(8, m().int(1, now as u64)).int(9, 1).int(10, 4);
    let up_next = m().message(1, m().text(1, &id).int(2, 3).int(3, w.seconds(pace) as u64));
    Ok(Encoded { id, workout: out.0, up_next: up_next.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{proto::{bytes, int, parse, text}, workouts::session};

    #[test]
    fn writes_every_section_and_set() {
        let w = session(1, 2000);
        let e = encode(&w, 120.0, 1_800_000_000).unwrap();
        let p = parse(&e.workout).unwrap();
        assert_eq!((text(&p, 1).unwrap().as_str(), text(&p, 2).unwrap(), text(&p, 3).unwrap()), ("2.0.0", e.id.clone(), w.name.clone()));
        let sections: Vec<_> = p.iter().filter(|(n, _)| *n == 4).map(|(_, v)| match v { crate::proto::Value::Bytes(b) => parse(b).unwrap(), _ => panic!() }).collect();
        assert_eq!(sections.iter().map(|s| int(s, 1)).collect::<Vec<_>>(), [1, 4, 2]);
        let total: u64 = sections.iter().flat_map(|s| s.iter().filter(|(n, _)| *n == 3)).map(|(_, v)| {
            let crate::proto::Value::Bytes(b) = v else { panic!() };
            let set = parse(b).unwrap();
            let one = parse(bytes(&set, 2)).unwrap();
            int(&parse(bytes(&set, 1)).unwrap(), 1) * int(&parse(bytes(&one, 4)).unwrap(), 1) * 25
        }).sum();
        assert_eq!(total, u64::from(w.metres()));
        let next = parse(bytes(&parse(&e.up_next).unwrap(), 1)).unwrap();
        assert_eq!(text(&next, 1).unwrap(), e.id);
        assert!(e.id.len() == 36 && int(&next, 3) > 1000);
    }

    #[test]
    fn refuses_what_the_goggles_cannot_count() {
        let mut w = session(0, 1000);
        w.steps[0].metres = 110;
        assert!(encode(&w, 120.0, 0).is_err());
    }
}
