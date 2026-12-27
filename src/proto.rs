//! The small part of the goggles' message format that LaneLog needs. See docs/PROTOCOL.md.
use anyhow::{bail, ensure, Result};

/// One Protocol Buffers field.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(u64),
    Bytes(Vec<u8>),
    Fixed(Vec<u8>),
}

fn put_varint(out: &mut Vec<u8>, mut n: u64) {
    while n > 127 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn varint(b: &[u8], i: &mut usize) -> Result<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let Some(&c) = b.get(*i) else { bail!("message ends inside a number") };
        *i += 1;
        n |= u64::from(c & 0x7f) << shift;
        if c < 0x80 {
            return Ok(n);
        }
    }
    bail!("number too long")
}

pub fn parse(b: &[u8]) -> Result<Vec<(u64, Value)>> {
    let (mut i, mut out) = (0, vec![]);
    while i < b.len() {
        let key = varint(b, &mut i)?;
        let take = match key & 7 {
            0 => {
                out.push((key >> 3, Value::Int(varint(b, &mut i)?)));
                continue;
            }
            1 => 8,
            5 => 4,
            2 => usize::try_from(varint(b, &mut i)?)?,
            t => bail!("unknown field type {t}"),
        };
        ensure!(take <= b.len() - i, "message is cut short");
        let data = b[i..i + take].to_vec();
        i += take;
        out.push((key >> 3, if key & 7 == 2 { Value::Bytes(data) } else { Value::Fixed(data) }));
    }
    Ok(out)
}

pub fn int(fields: &[(u64, Value)], n: u64) -> u64 {
    fields.iter().rev().find_map(|(k, v)| match v { Value::Int(x) if *k == n => Some(*x), _ => None }).unwrap_or(0)
}

pub fn bytes(fields: &[(u64, Value)], n: u64) -> &[u8] {
    fields.iter().rev().find_map(|(k, v)| match v { Value::Bytes(x) if *k == n => Some(x.as_slice()), _ => None }).unwrap_or(&[])
}

pub fn text(fields: &[(u64, Value)], n: u64) -> Option<String> {
    Some(String::from_utf8_lossy(bytes(fields, n)).into_owned()).filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FileType {
    Swims = 1,
    Sensor = 6,
}

/// Files LaneLog may put on the goggles. Subscription, entitlement and firmware files do not exist here on purpose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FormFile { Screens = 3, Workout = 5, UpNext = 15 }

impl FormFile {
    pub fn wrap(self, data: &[u8]) -> Vec<u8> { Message::default().int(1, self as u64).bytes(2, data).0 }
}

/// Writes Protocol Buffers fields one after another.
#[derive(Default)]
pub struct Message(pub Vec<u8>);
impl Message {
    pub fn int(mut self, field: u64, n: u64) -> Self { put_varint(&mut self.0, field << 3); put_varint(&mut self.0, n); self }
    pub fn bytes(mut self, field: u64, b: &[u8]) -> Self {
        put_varint(&mut self.0, field << 3 | 2);
        put_varint(&mut self.0, b.len() as u64);
        self.0.extend(b);
        self
    }
    pub fn text(self, field: u64, t: &str) -> Self { self.bytes(field, t.as_bytes()) }
    pub fn message(self, field: u64, m: Self) -> Self { self.bytes(field, &m.0) }
}

/// Everything LaneLog can say to the goggles. Reset and firmware messages do not exist here on purpose.
#[derive(Debug, Clone, PartialEq)]
pub enum Outgoing {
    SyncStart,
    SyncComplete,
    AskSettings,
    /// The list of workouts in the training plan on the goggles. Reading it changes nothing.
    AskPlan,
    ListFiles { kind: FileType, key: String },
    SendFile { index: u32 },
    SendChunk { id: u32 },
    /// Tells the goggles we have the file. They may then delete it.
    FileReceived { index: u32 },
    /// The four steps of handing a file to the goggles. Pieces are numbered from 0 in this direction.
    OfferFile { piece: u32, size: u32 },
    Piece { id: u32, data: Vec<u8> },
    AllSent,
}

impl Outgoing {
    pub fn encode(&self) -> Vec<u8> {
        if let Self::Piece { id, data } = self {
            let mut m = Message::default().int(1, 9);
            if *id > 0 { m = m.int(3, (*id).into()) }
            return Message::default().message(2, m.bytes(5, data)).0;
        }
        let mut m = vec![];
        let mut num = |field: u64, n: u64| {
            put_varint(&mut m, field << 3);
            put_varint(&mut m, n);
        };
        match self {
            Self::SyncStart => num(1, 1),
            Self::SyncComplete => num(1, 2),
            Self::AskSettings => num(1, 5),
            Self::AskPlan => num(1, 38),
            Self::OfferFile { piece, size } => {
                num(1, 22);
                num(3, (*piece).into());
                num(5, (*size).into());
                num(7, 8);
            }
            Self::AllSent => num(1, 23),
            Self::Piece { .. } => unreachable!("handled above"),
            Self::FileReceived { index } => {
                num(1, 25);
                num(2, (*index).into());
            }
            Self::SendFile { index } => {
                num(1, 28);
                num(2, (*index).into());
            }
            Self::SendChunk { id } => {
                num(1, 34);
                num(4, (*id).into());
            }
            Self::ListFiles { kind, key } => {
                num(1, 27);
                num(7, *kind as u64);
                if *kind != FileType::Sensor {
                    num(8, 1);
                }
                m.push(9 << 3 | 2);
                put_varint(&mut m, key.len() as u64);
                m.extend(key.as_bytes());
            }
        }
        let mut out = vec![0x08, 1, 0x12];
        put_varint(&mut out, m.len() as u64);
        out.extend(m);
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    FileStart { index: u32, chunk_size: u32, size: u32 },
    Chunk { index: u32, id: u32, data: Vec<u8> },
    FileDone,
    FileCount(u32),
    /// Answers while they receive a file from us.
    Ready,
    Received,
    Refused,
    Again(u32),
    /// The goggles are about to drop the connection.
    Leaving(&'static str),
    Other { command: bool, kind: u64 },
}

pub fn decode(b: &[u8]) -> Result<Incoming> {
    let outer = parse(b)?;
    let command = int(&outer, 1) != 0;
    let m = parse(bytes(&outer, 2))?;
    let n = |f| u32::try_from(int(&m, f));
    let kind = int(&m, 1);
    Ok(match (command, kind) {
        (true, 22) => Incoming::FileStart { index: n(2)?, chunk_size: n(3)?, size: n(5)? },
        (true, 23) => Incoming::FileDone,
        (true, 24) => Incoming::Ready,
        (true, 25) => Incoming::Received,
        (true, 26 | 41) => Incoming::Refused,
        (true, 34) => Incoming::Again(n(4)?),
        (true, 42) => Incoming::Leaving("a swim was started"),
        (true, 43) => Incoming::Leaving("they are shutting down"),
        (true, 44) => Incoming::Leaving("the sync took too long"),
        (true, 45) => Incoming::Leaving("an update took too long"),
        (true, 46) => Incoming::Leaving("their connection is turned off"),
        (false, 9) => Incoming::Chunk { index: n(2)?, id: n(3)?, data: bytes(&m, 5).to_vec() },
        (false, 10) => Incoming::FileCount(u32::try_from(int(&parse(bytes(&m, 5))?, 1))?),
        _ => Incoming::Other { command, kind },
    })
}

/// Puts one file back together from its numbered chunks.
pub struct Assembly {
    index: u32,
    size: usize,
    chunk_size: usize,
    chunks: Vec<Option<Vec<u8>>>,
}

const MAX_FILE: u32 = 64 << 20;

impl Assembly {
    pub fn new(index: u32, chunk_size: u32, size: u32) -> Result<Self> {
        ensure!(chunk_size > 0 && size <= MAX_FILE, "unbelievable file: {size} bytes in chunks of {chunk_size}");
        let count = size.div_ceil(chunk_size) as usize;
        Ok(Self { index, size: size as usize, chunk_size: chunk_size as usize, chunks: vec![None; count] })
    }

    pub fn add(&mut self, index: u32, id: u32, data: Vec<u8>) -> Result<()> {
        ensure!(index == self.index, "got a piece of file {index} while reading file {}", self.index);
        let count = self.chunks.len();
        let Some(slot) = (id as usize).checked_sub(1).and_then(|i| self.chunks.get_mut(i)) else {
            bail!("got piece {id} of {count}")
        };
        let want = if id as usize == count { self.size - (count - 1) * self.chunk_size } else { self.chunk_size };
        // a wrong length counts as missing, so it is asked for again
        if data.len() == want {
            *slot = Some(data);
        }
        Ok(())
    }

    /// Numbers of the chunks still needed.
    pub fn missing(&self) -> Vec<u32> {
        (1..).zip(&self.chunks).filter(|(_, c)| c.is_none()).map(|(i, _)| i).collect()
    }

    pub fn index(&self) -> u32 { self.index }

    pub fn progress(&self) -> f32 {
        let have = self.chunks.iter().flatten().count();
        have as f32 / self.chunks.len().max(1) as f32
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        ensure!(self.missing().is_empty(), "file is incomplete");
        Ok(self.chunks.into_iter().flatten().flatten().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_match_known_bytes() {
        assert_eq!(Outgoing::SyncStart.encode(), [8, 1, 18, 2, 8, 1]);
        assert_eq!(Outgoing::AskSettings.encode(), [8, 1, 18, 2, 8, 5]);
        assert_eq!(Outgoing::FileReceived { index: 1 }.encode(), [8, 1, 18, 4, 8, 25, 16, 1]);
        let list = Outgoing::ListFiles { kind: FileType::Swims, key: "abcdefgh".into() }.encode();
        assert_eq!(list, [&[8u8, 1, 18, 16, 8, 27, 56, 1, 64, 1, 74, 8][..], b"abcdefgh"].concat());
    }

    #[test]
    fn reads_answers() {
        assert_eq!(decode(&[18, 2, 8, 10]).unwrap(), Incoming::FileCount(0));
        assert_eq!(decode(&[18, 6, 8, 10, 42, 2, 8, 3]).unwrap(), Incoming::FileCount(3));
        assert_eq!(decode(&[8, 1, 18, 9, 8, 22, 16, 1, 24, 231, 1, 40, 77]).unwrap(),
            Incoming::FileStart { index: 1, chunk_size: 231, size: 77 });
        assert_eq!(decode(&[8, 1, 18, 2, 8, 42]).unwrap(), Incoming::Leaving("a swim was started"));
    }

    #[test]
    fn broken_messages_are_errors_not_crashes() {
        for b in [&[8u8][..], &[18, 200], &[18, 5, 8, 9], &[255; 20], &[11], &[18, 255, 255, 255, 255, 255, 255, 255, 255, 127]] {
            assert!(decode(b).is_err(), "{b:?}");
        }
        for seed in 0..5000u64 {
            let b: Vec<u8> = (0..seed % 40).map(|i| (seed.wrapping_mul(6364136223846793005).rotate_left(i as u32) >> 7) as u8).collect();
            let _ = decode(&b);
        }
    }

    #[test]
    fn assembles_out_of_order_and_reports_gaps() {
        let mut a = Assembly::new(1, 3, 7).unwrap();
        a.add(1, 3, vec![7]).unwrap();
        a.add(1, 1, vec![1, 2, 3]).unwrap();
        a.add(1, 2, vec![4]).unwrap(); // cut short
        assert_eq!(a.missing(), [2]);
        assert!(a.add(1, 4, vec![0]).is_err() && a.add(1, 0, vec![0]).is_err() && a.add(2, 1, vec![0]).is_err());
        a.add(1, 2, vec![4, 5, 6]).unwrap();
        assert_eq!(a.finish().unwrap(), [1, 2, 3, 4, 5, 6, 7]);
        assert!(Assembly::new(1, 0, 7).is_err() && Assembly::new(1, 1, u32::MAX).is_err());
    }
}
