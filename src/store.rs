//! The swim library: the original files, and what LaneLog made of them, as plain files in one folder.
use crate::{fit::{self, Swim}, proto, screens::Menu, workouts::Workout};
use anyhow::{bail, ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io::{Cursor, Read, Write}, sync::Arc};

/// Raise this when `fit::read` changes, so libraries are read again from the original files.
const READER_VERSION: i64 = 1;
const MAX_FILE: u64 = 200 << 20;

/// Where files live. `kind` is a folder and `name` a file in it; both only ever hold safe characters.
pub trait Disk: Send {
    fn get(&self, kind: &str, name: &str) -> Result<Option<Vec<u8>>>;
    /// Must replace the file as a whole or not at all.
    fn put(&self, kind: &str, name: &str, data: &[u8]) -> Result<()>;
    fn delete(&self, kind: &str, name: &str) -> Result<()>;
    fn list(&self, kind: &str) -> Result<Vec<String>>;
}

pub struct Store { disk: Box<dyn Disk>, cache: Option<Arc<Vec<Swim>>> }

#[derive(Serialize, Deserialize)]
struct Stored { sha: String, swim: Swim }

/// Everything besides the original files, inside a backup zip.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Backup { notes: HashMap<String, Note>, workouts: Vec<Workout>, settings: Settings, key: Option<String>, screens: Option<Menu> }
const BACKUP: &str = "lanelog.json";

#[derive(Debug, Default, Serialize)]
pub struct Report { pub new: usize, pub known: usize, pub skipped: Vec<String> }

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub weekly_goal_m: Option<f64>,
    pub max_hr: Option<f64>,
    /// seconds per 100 m; empty means estimate it from the swims
    pub threshold: Option<f64>,
    /// allow sending workouts to the goggles
    pub experimental: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Note { pub note: String, pub hidden: bool }

fn read_limited(r: impl Read) -> Result<Vec<u8>> {
    let mut out = vec![];
    r.take(MAX_FILE + 1).read_to_end(&mut out)?;
    ensure!(out.len() as u64 <= MAX_FILE, "file is too large");
    Ok(out)
}

/// Files inside an uncompressed tar archive.
fn untar(mut b: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut out = vec![];
    while b.len() >= 512 && b[0] != 0 {
        let digits: String = b[124..136].iter().map(|&c| c as char).filter(char::is_ascii_digit).collect();
        let size = usize::from_str_radix(&digits, 8).context("damaged archive")?;
        let end = 512usize.checked_add(size).filter(|e| *e <= b.len()).context("archive is cut short")?;
        if matches!(b[156], 0 | b'0') { out.push(b[512..end].to_vec()) }
        b = b.get(end.next_multiple_of(512)..).unwrap_or(&[]);
    }
    Ok(out)
}

/// A file as the goggles send it: a zlib stream holding a FIT file, or a tar archive of them.
pub fn unpack(data: &[u8]) -> Result<Vec<Vec<u8>>> {
    let is_fit = |b: &[u8]| b.get(8..12) == Some(b".FIT");
    if is_fit(data) { return Ok(vec![data.to_vec()]) }
    let plain = read_limited(flate2::read::ZlibDecoder::new(data)).context("cannot unpack the file from the goggles")?;
    if is_fit(&plain) { return Ok(vec![plain]) }
    let files = untar(&plain).unwrap_or_default();
    ensure!(!files.is_empty(), "the goggles sent an unknown kind of file");
    Ok(files)
}

/// Finds the owner's key in their own Bluetooth recording: a btsnoop log, a bug report zip, or LaneLog's text form.
pub fn find_key(data: &[u8]) -> Result<String> {
    if data.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(Cursor::new(data))?;
        for i in 0..z.len() {
            let f = z.by_index(i)?;
            if f.name()?.to_lowercase().contains("btsnoop") {
                if let Ok(k) = find_key(&read_limited(f)?) { return Ok(k) }
            }
        }
        bail!("no Bluetooth recording with a sync in this zip")
    }
    let key = |b: &[u8]| -> Option<String> {
        // command envelope, then command kind 27: "list files"
        let end = 4 + usize::from(*b.get(3)?);
        let m = proto::parse(b.get(4..end)?).ok()?;
        proto::text(&m, 9).filter(|k| proto::int(&m, 1) == 27 && k.len() <= 64 && k.chars().all(|c| c.is_ascii_graphic()))
    };
    let hex = b"080112";
    for i in 0..data.len() {
        let rest = &data[i..];
        if rest.starts_with(&[8, 1, 0x12]) {
            if let Some(k) = key(&rest[..rest.len().min(200)]) { return Ok(k) }
        } else if rest.starts_with(hex) {
            let text = &rest[..rest.iter().take(400).take_while(|c| c.is_ascii_hexdigit()).count() & !1];
            let b: Vec<u8> = text.chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
            if let Some(k) = key(&b) { return Ok(k) }
        }
    }
    bail!("no sync with goggles in this recording")
}

impl Store {
    pub fn new(disk: Box<dyn Disk>) -> Result<Self> {
        let mut s = Self { disk, cache: None };
        if s.read::<i64>("settings", "reader")? != Some(READER_VERSION) { s.rebuild()? }
        Ok(s)
    }

    fn read<T: DeserializeOwned>(&self, kind: &str, name: &str) -> Result<Option<T>> {
        self.disk.get(kind, name)?.map(|b| serde_json::from_slice(&b).with_context(|| format!("{kind}/{name} is damaged"))).transpose()
    }
    fn write(&self, kind: &str, name: &str, v: &impl Serialize) -> Result<()> { self.disk.put(kind, name, &serde_json::to_vec(v)?) }

    fn rebuild(&mut self) -> Result<()> {
        for sha in self.disk.list("files")? {
            // an unreadable original keeps the swim as it was
            let Some(swims) = self.disk.get("files", &sha)?.and_then(|d| fit::read(&d).ok()) else { continue };
            self.put_swims(&sha, swims)?;
        }
        self.cache = None;
        self.write("settings", "reader", &READER_VERSION)
    }

    fn put_swims(&self, sha: &str, swims: Vec<Swim>) -> Result<()> {
        for swim in swims { self.write("swims", &swim.id.clone(), &Stored { sha: sha.into(), swim })?; }
        Ok(())
    }

    /// Adds one FIT file. True when it was new.
    pub fn add_fit(&mut self, data: &[u8]) -> Result<bool> {
        let sha: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
        if self.disk.get("files", &sha)?.is_some() { return Ok(false) }
        // the original goes last: if saving stops half-way, adding the file again repairs it
        self.put_swims(&sha, fit::read(data)?)?;
        self.disk.put("files", &sha, data)?;
        self.cache = None;
        Ok(true)
    }

    /// Adds a .fit file, every .fit file in a .zip, or a LaneLog backup.
    pub fn import(&mut self, name: &str, data: &[u8]) -> Result<Report> {
        let mut r = Report::default();
        let mut one = |s: &mut Self, name: &str, data: &[u8]| match s.add_fit(data) {
            Ok(true) => r.new += 1,
            Ok(false) => r.known += 1,
            Err(e) => r.skipped.push(format!("{name}: {e:#}")),
        };
        if data.starts_with(b"PK") {
            let mut z = zip::ZipArchive::new(Cursor::new(data)).context("damaged zip file")?;
            let mut rest = None;
            for i in 0..z.len() {
                let f = z.by_index(i)?;
                let name = f.name()?.to_string();
                if f.is_dir() { continue }
                if name == BACKUP { rest = Some(serde_json::from_slice(&read_limited(f)?).context("damaged backup")?); continue }
                if !name.to_lowercase().ends_with(".fit") { one(self, &name, &[]); continue }
                let data = read_limited(f)?;
                one(self, &name, &data);
            }
            if let Some(b) = rest { self.restore(b)? }
        } else { one(self, name, data) }
        Ok(r)
    }

    /// Adds what is missing. Never replaces something already here.
    fn restore(&mut self, b: Backup) -> Result<()> {
        let (known, notes): (Vec<String>, _) = (self.swims()?.iter().map(|s| s.id.clone()).collect(), self.notes()?);
        for (id, n) in b.notes { if known.contains(&id) && !notes.contains_key(&id) { self.set_note(&id, &n)? } }
        let have: Vec<Workout> = self.workouts()?.into_iter().map(|(_, w)| w).collect();
        for w in b.workouts { if !have.contains(&w) { self.save_workout(None, &w)?; } }
        if let (Some(m), None) = (&b.screens, self.disk.get("settings", "screens")?) { if m.encode().is_ok() { self.set_screens(m)? } }
        if self.disk.get("settings", "settings")?.is_none() { self.set_settings(&b.settings)? }
        if let (None, Some(k)) = (self.key()?, b.key) { self.set_key(&k)? }
        Ok(())
    }

    /// One zip with everything, to move to another device.
    pub fn backup(&self) -> Result<Vec<u8>> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for sha in self.disk.list("files")? {
            z.start_file(format!("{sha}.fit"), opt)?;
            z.write_all(&self.disk.get("files", &sha)?.unwrap_or_default())?;
        }
        z.start_file(BACKUP, opt)?;
        let b = Backup { notes: self.notes()?, workouts: self.workouts()?.into_iter().map(|(_, w)| w).collect(), settings: self.settings()?, key: self.key()?, screens: self.read("settings", "screens")? };
        z.write_all(&serde_json::to_vec(&b)?)?;
        Ok(z.finish()?.into_inner())
    }

    pub fn original(&self, id: &str) -> Result<Option<Vec<u8>>> {
        if !self.disk.list("swims")?.iter().any(|x| x == id) { return Ok(None) }
        let Some(s) = self.read::<Stored>("swims", id)? else { return Ok(None) };
        self.disk.get("files", &s.sha)
    }

    pub fn save_sensor(&self, data: &[u8]) -> Result<()> {
        let sha: String = Sha256::digest(data).iter().take(8).map(|b| format!("{b:02x}")).collect();
        self.disk.put("sensor", &sha, data)
    }

    pub fn swims(&mut self) -> Result<Arc<Vec<Swim>>> {
        if let Some(c) = &self.cache { return Ok(c.clone()) }
        let mut names = self.disk.list("swims")?;
        names.sort();
        let all = names.iter().filter_map(|n| self.read::<Stored>("swims", n).transpose()).map(|s| Ok(s?.swim)).collect::<Result<Vec<_>>>()?;
        Ok(self.cache.insert(Arc::new(all)).clone())
    }

    pub fn notes(&self) -> Result<HashMap<String, Note>> {
        self.disk.list("notes")?.into_iter().filter_map(|n| self.read("notes", &n).transpose().map(|v| Ok((n, v?)))).collect()
    }
    /// The caller checks that the swim exists.
    pub fn set_note(&self, id: &str, n: &Note) -> Result<()> { self.write("notes", id, n) }

    pub fn settings(&self) -> Result<Settings> { Ok(self.read("settings", "settings")?.unwrap_or_default()) }
    pub fn set_settings(&self, s: &Settings) -> Result<()> { self.write("settings", "settings", s) }
    pub fn screens(&self) -> Result<Menu> { Ok(self.read("settings", "screens")?.unwrap_or_default()) }
    pub fn set_screens(&self, m: &Menu) -> Result<()> { self.write("settings", "screens", m) }
    pub fn key(&self) -> Result<Option<String>> { self.read("settings", "goggles_key") }
    pub fn set_key(&self, k: &str) -> Result<()> {
        ensure!((1..=64).contains(&k.len()) && k.chars().all(|c| c.is_ascii_graphic()), "that does not look like a key");
        self.write("settings", "goggles_key", &k)
    }

    pub fn workouts(&self) -> Result<Vec<(i64, Workout)>> {
        let mut all = self.disk.list("workouts")?.into_iter().filter_map(|n| Some((n.parse().ok()?, self.read("workouts", &n).transpose()?)))
            .map(|(id, w): (i64, Result<Workout>)| Ok((id, w?))).collect::<Result<Vec<_>>>()?;
        all.sort_by_key(|(id, _)| *id);
        Ok(all)
    }
    pub fn save_workout(&self, id: Option<i64>, w: &Workout) -> Result<i64> {
        w.check()?;
        let id = match id { Some(i) => i, None => self.disk.list("workouts")?.iter().filter_map(|n| n.parse::<i64>().ok()).max().unwrap_or(0) + 1 };
        self.write("workouts", &id.to_string(), w)?;
        Ok(id)
    }
    pub fn delete_workout(&self, id: i64) -> Result<()> { self.disk.delete("workouts", &id.to_string()) }
}

/// Keeps files in memory, for tests.
#[cfg(test)]
type Files = HashMap<(String, String), Vec<u8>>;
#[cfg(test)]
#[derive(Default)]
pub struct Memory(std::sync::Mutex<Files>);
#[cfg(test)]
impl Disk for Memory {
    fn get(&self, k: &str, n: &str) -> Result<Option<Vec<u8>>> { Ok(self.0.lock().unwrap().get(&(k.into(), n.into())).cloned()) }
    fn put(&self, k: &str, n: &str, d: &[u8]) -> Result<()> { self.0.lock().unwrap().insert((k.into(), n.into()), d.into()); Ok(()) }
    fn delete(&self, k: &str, n: &str) -> Result<()> { self.0.lock().unwrap().remove(&(k.into(), n.into())); Ok(()) }
    fn list(&self, k: &str) -> Result<Vec<String>> { Ok(self.0.lock().unwrap().keys().filter(|x| x.0 == k).map(|x| x.1.clone()).collect()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zlib(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(vec![], Default::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn unpacks_what_goggles_send() {
        let fit = [&[14u8, 0, 0, 0, 0, 0, 0, 0][..], b".FIT", b"rest"].concat();
        assert_eq!(unpack(&fit).unwrap(), std::slice::from_ref(&fit));
        assert_eq!(unpack(&zlib(&fit)).unwrap(), std::slice::from_ref(&fit));
        let mut tar = vec![0u8; 512];
        tar[0] = b'a';
        tar[124..135].copy_from_slice(format!("{:011o}", fit.len()).as_bytes());
        tar[156] = b'0';
        tar[257..262].copy_from_slice(b"ustar");
        tar.extend(&fit);
        tar.resize(2048, 0);
        assert_eq!(unpack(&zlib(&tar)).unwrap(), [fit]);
        assert!(unpack(&zlib(b"hello")).is_err() && unpack(b"junk").is_err() && untar(&[b'1'; 600]).is_err());
    }

    #[test]
    fn finds_the_key_in_a_recording() {
        let m = proto::Outgoing::ListFiles { kind: proto::FileType::Swims, key: "TESTkey1".into() }.encode();
        let raw = [b"btsnoop\0 noise \x08\x01\x12".as_slice(), &m, b"tail"].concat();
        assert_eq!(find_key(&raw).unwrap(), "TESTkey1");
        let hex: String = m.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(find_key(format!("{{\"data\": \"{hex}\"}}").as_bytes()).unwrap(), "TESTkey1");
        assert!(find_key(b"nothing here").is_err() && find_key(&[8, 1, 0x12]).is_err());
    }

    #[test]
    fn a_backup_moves_everything_and_replaces_nothing() {
        let a = Store::new(Box::<Memory>::default()).unwrap();
        a.set_key("KEY1").unwrap();
        a.set_settings(&Settings { max_hr: Some(180.0), ..Default::default() }).unwrap();
        a.save_workout(None, &crate::workouts::session(0, 1000)).unwrap();
        let zip = a.backup().unwrap();
        let mut b = Store::new(Box::<Memory>::default()).unwrap();
        b.import("b.zip", &zip).unwrap();
        b.import("b.zip", &zip).unwrap();
        assert_eq!((b.key().unwrap().unwrap().as_str(), b.settings().unwrap().max_hr, b.workouts().unwrap().len()), ("KEY1", Some(180.0), 1));
        let mut c = Store::new(Box::<Memory>::default()).unwrap();
        c.set_key("MINE").unwrap();
        c.import("b.zip", &zip).unwrap();
        assert_eq!(c.key().unwrap().unwrap(), "MINE");
    }
}
