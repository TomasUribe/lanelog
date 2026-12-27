//! Turns a FIT file from any swim device into `Swim`s.
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Utc};
use fitparser::{de::{from_bytes_with_options, DecodeOption}, profile::MesgNum, FitDataRecord, Value};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Length {
    pub active: bool,
    pub secs: f64,
    pub strokes: Option<f64>,
    /// strokes per minute (FORM) or arm cycles per minute (most watches)
    pub rate: Option<f64>,
    pub stroke: Option<String>,
    pub start: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Swim {
    pub id: String,
    pub device: String,
    pub start: DateTime<Utc>,
    pub elapsed: f64,
    pub timer: f64,
    pub metres: f64,
    pub pool: Option<f64>,
    pub open_water: bool,
    pub calories: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub lengths: Vec<Length>,
    /// seconds since the start, beats per minute
    pub hr: Vec<(f64, f64)>,
    /// latitude, longitude
    pub track: Vec<(f64, f64)>,
}

fn get<'a>(r: &'a FitDataRecord, name: &str) -> Option<&'a Value> {
    r.fields().iter().find(|f| f.name() == name).map(|f| f.value()).filter(|v| !matches!(v, Value::Invalid))
}
fn num(r: &FitDataRecord, name: &str) -> Option<f64> {
    match get(r, name)? {
        Value::Array(a) => a.first()?.clone().try_into().ok(),
        v => v.clone().try_into().ok(),
    }.filter(|n: &f64| n.is_finite())
}
fn text(r: &FitDataRecord, name: &str) -> Option<String> { get(r, name).map(|v| v.to_string()) }
fn time(r: &FitDataRecord, name: &str) -> Option<DateTime<Utc>> {
    match get(r, name)? { Value::Timestamp(t) => Some(t.with_timezone(&Utc)), _ => None }
}

pub fn read(data: &[u8]) -> Result<Vec<Swim>> {
    ensure!(data.get(8..12) == Some(b".FIT"), "not a FIT file");
    // a flipped bit in one message should not cost the whole swim
    let opts = [DecodeOption::SkipDataCrcValidation, DecodeOption::SkipHeaderCrcValidation].into_iter().collect();
    let all = from_bytes_with_options(data, &opts).context("damaged FIT file")?;
    let of = |k: MesgNum| all.iter().filter(move |r| r.kind() == k);

    let maker = of(MesgNum::FileId).find_map(|r| text(r, "manufacturer")).unwrap_or_default();
    let mut device: String = maker.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if device.is_empty() { device = "unknown".into() }

    let mut swims: Vec<Swim> = vec![];
    for s in of(MesgNum::Session) {
        if !matches!(text(s, "sport").as_deref(), None | Some("swimming")) { continue }
        let Some(start) = time(s, "start_time") else { continue };
        let mut id = format!("{}_{device}", start.format("%Y-%m-%d_%H%M%S"));
        if swims.iter().any(|x| x.id == id) { id += &format!("_{}", swims.len() + 1) }
        swims.push(Swim {
            id, start, device: device.clone(),
            elapsed: num(s, "total_elapsed_time").unwrap_or(0.0),
            timer: num(s, "total_timer_time").unwrap_or(0.0),
            metres: num(s, "total_distance").unwrap_or(0.0),
            pool: num(s, "pool_length").filter(|p| (5.0..=200.0).contains(p)),
            open_water: text(s, "sub_sport").as_deref() == Some("open_water"),
            calories: num(s, "total_calories"),
            avg_hr: num(s, "avg_heart_rate"), max_hr: num(s, "max_heart_rate"),
            ..Default::default()
        });
    }
    let sessions = of(MesgNum::Session).count();
    ensure!(!swims.is_empty(), if sessions > 0 { "not a swim" } else { "no swim in this file" });

    // a triathlon file also holds bike and run data: keep what lies inside a swim
    let single = sessions == 1;
    let owner = |t: Option<DateTime<Utc>>, swims: &[Swim]| -> Option<usize> {
        if single { return Some(0) }
        let t = t?;
        swims.iter().position(|s| t >= s.start && (t - s.start).num_milliseconds() as f64 <= s.elapsed * 1000.0)
    };
    for l in of(MesgNum::Length) {
        let start = time(l, "start_time");
        let Some(i) = owner(start.or(time(l, "timestamp")), &swims) else { continue };
        swims[i].lengths.push(Length {
            active: text(l, "length_type").as_deref() == Some("active"),
            secs: num(l, "total_timer_time").unwrap_or(0.0),
            strokes: num(l, "total_strokes"), rate: num(l, "avg_swimming_cadence"), stroke: text(l, "swim_stroke"), start,
        });
    }
    const DEGREES: f64 = 180.0 / 2147483648.0;
    for r in of(MesgNum::Record) {
        let Some(t) = time(r, "timestamp") else { continue };
        let Some(i) = owner(Some(t), &swims) else { continue };
        let s = &mut swims[i];
        if let Some(hr) = num(r, "heart_rate").filter(|h| (25.0..250.0).contains(h)) {
            s.hr.push(((t - s.start).num_milliseconds() as f64 / 1000.0, hr));
        }
        if let (Some(a), Some(b)) = (num(r, "position_lat"), num(r, "position_long")) {
            s.track.push((a * DEGREES, b * DEGREES));
        }
    }
    Ok(swims)
}
