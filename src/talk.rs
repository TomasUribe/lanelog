//! The conversation with the goggles. How the bytes travel is up to the `Link`, so this works on every system
//! and can be tested without goggles.
use crate::proto::{self, Assembly, FileType, Incoming, Outgoing};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::{future::Future, time::Duration};

pub const ANSWER: Duration = Duration::from_secs(10);
const RETRIES: usize = 5;
/// Bytes per piece when sending. The agreed message size leaves room for this.
const PIECE: usize = 231;

/// One open conversation with the goggles.
pub trait Link: Send {
    fn send(&mut self, m: Outgoing) -> impl Future<Output = Result<()>> + Send;
    /// The next message, or an error when the goggles stay silent or leave.
    fn receive(&mut self, wait: Duration) -> impl Future<Output = Result<Incoming>> + Send;
    /// Any clock that only moves forward.
    fn now(&self) -> Duration;
}

/// What happened to a file after it was handed over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Saved { Yes, No }

async fn answer<L: Link, T>(link: &mut L, mut want: impl FnMut(Incoming) -> Result<Option<T>>) -> Result<T> {
    let end = link.now() + ANSWER;
    loop {
        let left = end.saturating_sub(link.now());
        ensure!(!left.is_zero(), "the goggles did not answer");
        match link.receive(left).await? {
            Incoming::Leaving(why) => bail!("the goggles disconnected: {why}"),
            m => if let Some(t) = want(m)? { return Ok(t) },
        }
    }
}

async fn copy_file<L: Link>(link: &mut L, index: u32, progress: &mut impl FnMut(f32)) -> Result<Vec<u8>> {
    link.send(Outgoing::SendFile { index }).await?;
    let file = answer(link, |m| match m {
        Incoming::FileStart { index: i, chunk_size, size } if i == index => Assembly::new(i, chunk_size, size).map(Some),
        _ => Ok(None),
    }).await?;
    receive_file(link, file, progress).await
}

async fn receive_file<L: Link>(link: &mut L, mut file: Assembly, progress: &mut impl FnMut(f32)) -> Result<Vec<u8>> {
    let index = file.index();
    loop {
        // each chunk resets the clock: a long swim may take minutes
        match link.receive(ANSWER).await? {
            Incoming::Chunk { index, id, data } => {
                file.add(index, id, data)?;
                progress(file.progress());
            }
            Incoming::FileDone => break,
            Incoming::Leaving(why) => bail!("the goggles disconnected: {why}"),
            _ => {}
        }
    }
    for _ in 0..RETRIES {
        for id in file.missing() {
            link.send(Outgoing::SendChunk { id }).await?;
            answer(link, |m| match m {
                Incoming::Chunk { index, id: got, data } => {
                    file.add(index, got, data)?;
                    Ok((got == id).then_some(()))
                }
                _ => Ok(None),
            }).await?;
        }
        if file.missing().is_empty() {
            return file.finish();
        }
    }
    bail!("file {index} keeps arriving damaged")
}

/// Copies every file of one kind and hands each to `save`.
/// The goggles are only told a file arrived when `confirm` is set and `save` succeeded.
pub async fn copy_files<L: Link>(
    link: &mut L, kind: FileType, key: &str, confirm: bool,
    mut progress: impl FnMut(u32, u32, f32) + Send,
    mut save: impl FnMut(Vec<u8>) -> Result<Saved> + Send,
) -> Result<u32> {
    link.send(Outgoing::ListFiles { kind, key: key.into() }).await?;
    let count = answer(link, |m| Ok(match m { Incoming::FileCount(n) => Some(n), _ => None })).await?;
    ensure!(count < 10_000, "the goggles report {count} files, which cannot be right");
    for index in 1..=count {
        progress(index, count, 0.0);
        let data = copy_file(link, index, &mut |p| progress(index, count, p)).await
            .with_context(|| format!("copying file {index} of {count}"))?;
        if save(data)? == Saved::Yes && confirm {
            link.send(Outgoing::FileReceived { index }).await?;
        }
    }
    Ok(count)
}

/// Asks for a list or status that comes back as one small file. Nothing is lost by confirming those.
pub async fn ask<L: Link>(link: &mut L, question: Outgoing) -> Result<Vec<u8>> {
    link.send(question).await?;
    let (index, chunk_size, size) = answer(link, |m| Ok(match m {
        Incoming::FileStart { index, chunk_size, size } => Some((index, chunk_size, size)),
        _ => None,
    })).await?;
    let data = receive_file(link, Assembly::new(index, chunk_size, size)?, &mut |_| ()).await?;
    link.send(Outgoing::FileReceived { index: 1 }).await?;
    Ok(data)
}

/// Hands one file to the goggles, piece by piece, until they say it arrived.
pub async fn send_file<L: Link>(link: &mut L, kind: proto::FormFile, data: &[u8]) -> Result<()> {
    let file = kind.wrap(data);
    let pieces: Vec<&[u8]> = file.chunks(PIECE).collect();
    link.send(Outgoing::OfferFile { piece: PIECE as u32, size: file.len() as u32 }).await?;
    answer(link, |m| match m {
        Incoming::Ready => Ok(Some(())),
        Incoming::Refused => bail!("the goggles do not want this file"),
        _ => Ok(None),
    }).await?;
    for (id, p) in (0..).zip(&pieces) { link.send(Outgoing::Piece { id, data: p.to_vec() }).await? }
    link.send(Outgoing::AllSent).await?;
    for _ in 0..=pieces.len() * RETRIES {
        let again = answer(link, |m| match m {
            Incoming::Received => Ok(Some(None)),
            Incoming::Refused => bail!("the goggles could not use this file"),
            Incoming::Again(id) => Ok(Some(Some(id))),
            _ => Ok(None),
        }).await?;
        let Some(id) = again else { return Ok(()) };
        let data = pieces.get(id as usize).context("the goggles asked for a piece that does not exist")?.to_vec();
        link.send(Outgoing::Piece { id, data }).await?;
    }
    bail!("the file keeps arriving damaged")
}

/// Puts one workout on the goggles as the next one to swim. The workout lists already there are left alone.
/// Whether the goggles let the owner swim it is up to the goggles.
pub async fn send_workout<L: Link>(link: &mut L, w: &crate::to_goggles::Encoded) -> Result<()> {
    send_file(link, proto::FormFile::Workout, &w.workout).await?;
    send_file(link, proto::FormFile::UpNext, &w.up_next).await
}

/// Replaces the screens on the goggles. All kinds of swim travel together.
pub async fn send_screens<L: Link>(link: &mut L, screens: &[u8]) -> Result<()> { send_file(link, proto::FormFile::Screens, screens).await }

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Settings { pub serial: Option<String>, pub firmware: Option<String>, pub battery: Option<u64> }

impl Settings {
    pub fn parse(file: &[u8]) -> Result<Self> {
        let outer = proto::parse(file)?;
        ensure!(proto::int(&outer, 1) == 2, "expected device settings");
        let s = proto::parse(proto::bytes(&outer, 2))?;
        Ok(Self { serial: proto::text(&s, 2), firmware: proto::text(&s, 3), battery: Some(proto::int(&s, 4)).filter(|b| (1..=100).contains(b)) })
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;
    use std::collections::VecDeque;

    /// Pretend goggles that hold files, lose some chunks, and remember what they were told.
    struct Fake { files: Vec<Vec<u8>>, lose: Vec<u32>, leave: bool, out: VecDeque<Incoming>, sent: Vec<Outgoing>, now: u32, got: std::collections::BTreeMap<u32, Vec<u8>>, lost_once: bool }

    impl Fake {
        fn new(files: Vec<Vec<u8>>) -> Self { Self { files, lose: vec![], leave: false, out: VecDeque::new(), sent: vec![], now: 0, got: Default::default(), lost_once: false } }
        fn chunk(&self, id: u32) -> Incoming {
            let data = self.files[self.now as usize - 1].chunks(4).nth(id as usize - 1).unwrap().to_vec();
            Incoming::Chunk { index: self.now, id, data }
        }
        fn told_received(&self) -> bool { self.sent.iter().any(|m| matches!(m, Outgoing::FileReceived { .. })) }
    }

    impl Link for Fake {
        async fn send(&mut self, m: Outgoing) -> Result<()> {
            self.sent.push(m.clone());
            match m {
                Outgoing::ListFiles { .. } => self.out.push_back(Incoming::FileCount(self.files.len() as u32)),
                Outgoing::SendFile { index } => {
                    self.now = index;
                    let size = self.files[index as usize - 1].len() as u32;
                    self.out.push_back(Incoming::Other { command: true, kind: 99 });
                    self.out.push_back(Incoming::FileStart { index, chunk_size: 4, size });
                    for id in 1..=size.div_ceil(4) {
                        if !self.lose.contains(&id) { self.out.push_back(self.chunk(id)) }
                    }
                    self.out.push_back(if self.leave { Incoming::Leaving("a swim was started") } else { Incoming::FileDone });
                }
                Outgoing::SendChunk { id } => self.out.push_back(self.chunk(id)),
                Outgoing::OfferFile { .. } => self.out.push_back(if self.leave { Incoming::Refused } else { Incoming::Ready }),
                Outgoing::Piece { id, data } => {
                    if !self.lose.contains(&id) { self.got.insert(id, data); }
                    else if self.lost_once { self.got.insert(id, data); self.out.push_back(Incoming::Received); }
                }
                Outgoing::AllSent => {
                    self.lost_once = true;
                    self.out.push_back(self.lose.first().map_or(Incoming::Received, |id| Incoming::Again(*id)));
                }
                _ => {}
            }
            Ok(())
        }
        async fn receive(&mut self, _: Duration) -> Result<Incoming> { self.out.pop_front().context("silence") }
        fn now(&self) -> Duration { Duration::ZERO }
    }

    fn run(f: &mut Fake, confirm: bool, saved: Saved) -> (Result<u32>, Vec<Vec<u8>>) {
        let mut got = vec![];
        let r = block_on(copy_files(f, FileType::Swims, "k", confirm, |_, _, _| {}, |d| { got.push(d); Ok(saved) }));
        (r, got)
    }

    #[test]
    fn copies_everything_and_confirms_nothing_by_default() {
        let files = vec![(0..30).collect::<Vec<u8>>(), vec![9; 8]];
        let mut f = Fake::new(files.clone());
        f.lose = vec![2, 5];
        let (r, got) = run(&mut f, false, Saved::Yes);
        assert_eq!((r.unwrap(), got), (2, files));
        assert!(!f.told_received());
    }

    #[test]
    fn confirms_only_saved_files() {
        let mut f = Fake::new(vec![vec![1; 5]]);
        run(&mut f, true, Saved::No).0.unwrap();
        assert!(!f.told_received());
        run(&mut f, true, Saved::Yes).0.unwrap();
        assert!(f.told_received());
    }

    #[test]
    fn stops_cleanly() {
        let mut f = Fake::new(vec![vec![1; 5]]);
        f.leave = true;
        let (r, got) = run(&mut f, true, Saved::Yes);
        assert!(format!("{:#}", r.unwrap_err()).contains("a swim was started") && got.is_empty() && !f.told_received());
        assert_eq!(run(&mut Fake::new(vec![]), false, Saved::Yes).0.unwrap(), 0);
    }

    #[test]
    fn sends_a_file_and_repeats_lost_pieces() {
        let data: Vec<u8> = (0..1000u32).map(|n| n as u8).collect();
        let mut f = Fake::new(vec![]);
        f.lose = vec![3];
        block_on(send_file(&mut f, proto::FormFile::Workout, &data)).unwrap();
        let whole: Vec<u8> = f.got.into_values().flatten().collect();
        let m = proto::parse(&whole).unwrap();
        assert_eq!((proto::int(&m, 1), proto::bytes(&m, 2)), (5, data.as_slice()));
        let mut f = Fake::new(vec![]);
        f.leave = true;
        assert!(block_on(send_file(&mut f, proto::FormFile::Workout, &data)).is_err() && f.got.is_empty());
    }

    #[test]
    fn reads_settings() {
        let s = Settings::parse(&[8, 2, 18, 10, 18, 2, b'Y', b'1', 26, 2, b'3', b'2', 32, 26]).unwrap();
        assert_eq!(s, Settings { serial: Some("Y1".into()), firmware: Some("32".into()), battery: Some(26) });
        assert!(Settings::parse(&[8, 9]).is_err());
    }
}
