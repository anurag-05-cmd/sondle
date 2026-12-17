//! Bounded DASH index for single-track, moof-relative fragmented MP4.
//! Symphonia 0.5 reads sidx but normally enumerates every intervening fragment.
use super::seek_cache::SharedInput;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

fn integer(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
fn wide(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}
fn atom(data: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let end = integer(data, 0)? as usize;
    Some((data.get(4..8)?, data.get(8..end)?, data.get(end..)?))
}
fn child<'a>(mut bytes: &'a [u8], kind: &[u8]) -> Option<&'a [u8]> {
    let mut found = None;
    while !bytes.is_empty() {
        let (name, body, rest) = atom(bytes)?;
        if name == kind && found.replace(body).is_some() {
            return None;
        }
        bytes = rest;
    }
    found
}

pub(super) struct Index {
    header: Arc<[u8]>,
    points: Vec<(u64, u64)>,
    timescale: u32,
    track: u32,
    pub(super) length: u64,
}

impl Index {
    pub(super) fn parse(prefix: &[u8], length: u64) -> Option<Self> {
        let (b"ftyp", _, mut rest) = atom(prefix)? else {
            return None;
        };
        let mut movie = None;
        let (sidx, header_len, end) = loop {
            let (name, body, next) = atom(rest)?;
            match name {
                b"moov" if movie.is_none() => movie = Some(body),
                b"free" | b"skip" => {}
                b"sidx" => break (body, prefix.len() - rest.len(), prefix.len() - next.len()),
                _ => return None,
            }
            rest = next;
        };
        let trak = child(movie?, b"trak")?;
        let mdhd = child(child(trak, b"mdia")?, b"mdhd")?;
        let timescale = integer(sidx, 8)?;
        if timescale == 0
            || timescale != integer(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 })?
        {
            return None;
        }
        let track = integer(sidx, 4)?;
        let (first, offset, pos) = match *sidx.first()? {
            0 => (
                u64::from(integer(sidx, 12)?),
                u64::from(integer(sidx, 16)?),
                20,
            ),
            1 => (wide(sidx, 12)?, wide(sidx, 20)?, 28),
            _ => return None,
        };
        if first != 0 {
            return None;
        }
        let count = (integer(sidx, pos)? & 0xffff) as usize;
        if !(2..=8192).contains(&count) || sidx.len() != pos + 4 + 12 * count {
            return None;
        }
        let mut start = (end as u64).checked_add(offset)?;
        let mut ts = 0;
        let mut points = Vec::with_capacity(count);
        for row in sidx[pos + 4..].as_chunks::<12>().0 {
            let size = integer(row, 0)?;
            let ticks = integer(row, 4)?;
            if !(16..=0x7fff_ffff).contains(&size) || ticks == 0 {
                return None;
            }
            points.push((ts, start));
            start = start.checked_add(u64::from(size))?;
            if start > length {
                return None;
            }
            ts += u64::from(ticks);
        }
        Some(Self {
            header: Arc::from(&prefix[..header_len]),
            points,
            timescale,
            track,
            length,
        })
    }
    pub(super) fn anchor(&self, ms: u64) -> (u64, u64) {
        let limit = ms.saturating_mul(u64::from(self.timescale)) / 1000;
        self.points[self
            .points
            .partition_point(|&(ts, _)| ts <= limit)
            .saturating_sub(1)]
    }
    pub(super) fn seconds(&self, ts: u64) -> f64 {
        ts as f64 / f64::from(self.timescale)
    }
    fn relative(&self, bytes: &[u8], ts: u64) -> Option<()> {
        let (b"moof", body, _) = atom(bytes)? else {
            return None;
        };
        let traf = child(body, b"traf")?;
        let tfhd = child(traf, b"tfhd")?;
        // An absolute base-data-offset cannot be relocated.
        if integer(tfhd, 0)? & 1 != 0 || integer(tfhd, 4)? != self.track {
            return None;
        }
        let time = child(traf, b"tfdt")?;
        let actual = match time.first()? {
            0 => u64::from(integer(time, 4)?),
            1 => wide(time, 4)?,
            _ => return None,
        };
        (actual == ts).then_some(())
    }
    pub(super) fn window(
        &self,
        mut input: SharedInput,
        (ts, start): (u64, u64),
    ) -> io::Result<Option<(Window, u64)>> {
        input.seek(SeekFrom::Start(start))?;
        let mut bytes = [0u8; 8192];
        let n = input.read(&mut bytes)?;
        if self.relative(&bytes[..n], ts).is_none() {
            return Ok(None);
        }
        input.seek(SeekFrom::Start(start))?;
        let len = self.header.len() as u64 + self.length - start;
        Ok(Some((
            Window {
                input,
                header: self.header.clone(),
                start,
                pos: 0,
                len,
            },
            len,
        )))
    }
}

// Only verified init metadata and the selected suffix are exposed. The reader
// retains ownership of representation checks, cancellation and the range cache.
pub(super) struct Window {
    input: SharedInput,
    header: Arc<[u8]>,
    start: u64,
    pos: u64,
    len: u64,
}
impl Read for Window {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = if self.pos < self.header.len() as u64 {
            (&self.header[self.pos as usize..]).read(out)?
        } else {
            self.input.read(out)?
        };
        self.pos += n as u64;
        Ok(n)
    }
}
impl Seek for Window {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let pos = match from {
            SeekFrom::Start(v) => Some(v),
            SeekFrom::Current(v) => self.pos.checked_add_signed(v),
            SeekFrom::End(v) => self.len.checked_add_signed(v),
        }
        .filter(|&p| p <= self.len)
        .ok_or_else(|| io::Error::other("invalid segment offset"))?;
        self.input.seek(SeekFrom::Start(
            self.start + pos.saturating_sub(self.header.len() as u64),
        ))?;
        self.pos = pos;
        Ok(pos)
    }
}

#[cfg(test)]
#[test]
fn rejects_short_or_overflowing_box_headers() {
    for data in [
        &b""[..],
        b"\0\0\0\0ftyp",
        b"\xff\xff\xff\xffftyp",
        b"\0\0\0\x08ftyp\0\0\0\x07sidx",
    ] {
        assert!(Index::parse(data, 100).is_none());
    }
}
