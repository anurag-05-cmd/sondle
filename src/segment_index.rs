//! Single-track fragmented AAC. Preserve original file offsets, including
//! absolute tfhd anchors, when skipping to a validated SIDX subsegment.
use super::seek_cache::SharedInput;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use veloce::startup::{mark, measure};

const MAX_METADATA: usize = 64 * 1024;

fn integer(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
fn wide(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}
fn bounds(bytes: &[u8]) -> Option<(usize, usize)> {
    let (header, size) = match integer(bytes, 0)? {
        1 => (16, usize::try_from(wide(bytes, 8)?).ok()?),
        n => (8, n as usize),
    };
    (size >= header).then_some((header, size))
}
fn atom(data: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (h, end) = bounds(data)?;
    Some((data.get(4..8)?, data.get(h..end)?, data.get(end..)?))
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
fn decode_time(tfdt: &[u8]) -> Option<u64> {
    match tfdt.first()? {
        0 => Some(integer(tfdt, 4)?.into()),
        1 => wide(tfdt, 4),
        _ => None,
    }
}
fn first_time(mut data: &[u8]) -> Option<u64> {
    while !data.is_empty() {
        let (kind, body, rest) = atom(data)?;
        if kind == b"moof" {
            return decode_time(child(child(body, b"traf")?, b"tfdt")?);
        }
        data = rest;
    }
    None
}
fn edit_start(trak: &[u8]) -> Option<u64> {
    let Some(edts) = child(trak, b"edts") else {
        return Some(0);
    };
    let edit = child(edts, b"elst")?;
    if integer(edit, 4)? != 1 {
        return None;
    }
    let (start, rate) = match edit.first()? {
        0 => (
            u64::from(u32::try_from(integer(edit, 12)? as i32).ok()?),
            16,
        ),
        1 => (wide(edit, 16)?, 24),
        _ => return None,
    };
    (start <= i64::MAX as u64 && integer(edit, rate)? == 65536).then_some(start)
}

// A single unit-rate edit expresses its end in the movie timescale.
// A zero length is common for open-ended fragmented presentations.
fn edit_duration(movie: &[u8], trak: &[u8]) -> Option<f64> {
    let edit = child(child(trak, b"edts")?, b"elst")?;
    let mvhd = child(movie, b"mvhd")?;
    let scale = integer(mvhd, if *mvhd.first()? == 1 { 20 } else { 12 })?;
    let duration = if *edit.first()? == 1 {
        wide(edit, 8)?
    } else {
        u64::from(integer(edit, 8)?)
    };
    (duration > 0 && scale > 0).then(|| duration as f64 / f64::from(scale))
}
pub(super) struct Index {
    presentation: Option<f64>,
    header: Arc<[u8]>,
    points: Vec<(u64, u64)>,
    duration: u64,
    last_end: u64,
    scale: u32,
    media: u32,
    track: u32,
    origin: u64,
    pub(super) priming: u64,
    pub(super) length: u64,
}
fn reject(stage: &'static str) -> io::Error {
    mark(stage);
    io::Error::new(io::ErrorKind::Unsupported, stage)
}
impl Index {
    pub(super) fn parse(prefix: &[u8], length: u64) -> Option<Self> {
        let (b"ftyp", _, mut rest) = atom(prefix)? else {
            return None;
        };
        let mut movie = None;
        let (sidx, end) = loop {
            let (name, body, next) = atom(rest)?;
            match name {
                b"moov" if movie.is_none() => movie = Some(body),
                b"free" | b"skip" | b"styp" | b"pssh" => {}
                b"sidx" => break (body, prefix.len() - next.len()),
                _ => return None,
            }
            rest = next;
        };
        let trak = child(movie?, b"trak")?;
        let tkhd = child(trak, b"tkhd")?;
        let track = integer(tkhd, if tkhd.first() == Some(&1) { 20 } else { 12 })?;
        if track == 0 || track != integer(sidx, 4)? {
            mark("sidx_reference_track");
            return None;
        }
        let mdhd = child(child(trak, b"mdia")?, b"mdhd")?;
        let media = integer(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 })?;
        let scale = integer(sidx, 8)?;
        if scale == 0 || media == 0 {
            mark("sidx_zero_scale");
            return None;
        }
        let (first, offset, pos) = match *sidx.first()? {
            0 => (
                u64::from(integer(sidx, 12)?),
                u64::from(integer(sidx, 16)?),
                20,
            ),
            1 => (wide(sidx, 12)?, wide(sidx, 20)?, 28),
            _ => {
                mark("sidx_version");
                return None;
            }
        };
        let count = (integer(sidx, pos)? & 0xffff) as usize;
        if !(1..=8192).contains(&count) || sidx.len() != pos + 4 + 12 * count {
            mark("sidx_reference_count");
            return None;
        }
        let mut start = (end as u64).checked_add(offset)?;
        let Some(edit) = edit_start(trak) else {
            mark("sidx_complex_edit");
            return None;
        };
        let origin = prefix.get(start as usize..).and_then(first_time).unwrap_or(
            u64::try_from(u128::from(first) * u128::from(media) / u128::from(scale)).ok()?,
        );
        let priming = edit.saturating_sub(origin);
        if priming > u64::from(media) {
            mark("sidx_long_edit");
            return None;
        }
        for (key, n) in [
            ("sidx_scale", u64::from(scale)),
            ("media_scale", media.into()),
            ("sidx_first", first),
            ("first_dts", origin),
            ("edit_start", edit),
            ("sidx_track", track.into()),
        ] {
            measure(key, n)
        }
        let mut ts = 0;
        let mut points = Vec::with_capacity(count);
        for row in sidx[pos + 4..].as_chunks::<12>().0 {
            let size = integer(row, 0)?;
            let ticks = integer(row, 4)?;
            if !(16..=0x7fff_ffff).contains(&size) || ticks == 0 {
                mark("sidx_invalid_reference");
                return None;
            }
            points.push((ts, start));
            start = start.checked_add(u64::from(size))?;
            if start > length {
                mark("sidx_out_of_file");
                return None;
            }
            ts += u64::from(ticks);
        }
        Some(Self {
            presentation: edit_duration(movie?, trak).filter(|s| {
                let diff = ts as f64 / f64::from(scale) - s;
                (0.0..=1.0).contains(&diff)
            }),
            header: Arc::from(&prefix[..end]),
            points,
            duration: ts,
            last_end: start,
            scale,
            media,
            track,
            origin,
            priming,
            length,
        })
    }
    pub(super) fn duration(&self) -> f64 {
        self.presentation
            .unwrap_or(self.duration as f64 / f64::from(self.scale))
    }
    pub(super) fn presentation(&self) -> Option<f64> {
        self.presentation
    }
    pub(super) fn anchor(&self, ms: u64) -> usize {
        let limit = ms.saturating_mul(u64::from(self.scale)) / 1000;
        self.points
            .partition_point(|&(ts, _)| ts <= limit)
            .saturating_sub(1)
    }
    pub(super) fn offset(&self, i: usize) -> u64 {
        self.points[i].1
    }
    // Use the validated SIDX extent, never an estimated byte position.
    // Deep jumps can otherwise require a second RTT inside the same fragment.
    pub(super) fn seek_span(&self, i: usize, ms: u64) -> u64 {
        let (ts, start) = self.points[i];
        let end = self.points.get(i + 1).map_or(self.last_end, |p| p.1);
        let elapsed = ms.saturating_sub(ts.saturating_mul(1000) / u64::from(self.scale));
        let len = end.saturating_sub(start);
        if elapsed >= 1500 && len <= 224 * 1024 {
            (len + 32 * 1024).max(64 * 1024)
        } else {
            64 * 1024
        }
    }
    pub(super) fn trim(&self) -> f64 {
        self.priming as f64 / f64::from(self.media)
    }

    fn validate(
        &self,
        body: &[u8],
        i: usize,
        moof: u64,
        after_moof: u64,
        end: u64,
    ) -> io::Result<f64> {
        let traf = child(body, b"traf").ok_or_else(|| reject("sidx_traf_count"))?;
        let tfhd = child(traf, b"tfhd").ok_or_else(|| reject("sidx_tfhd_missing"))?;
        let flags = integer(tfhd, 0).ok_or_else(|| reject("sidx_tfhd_short"))?;
        let id = integer(tfhd, 4).ok_or_else(|| reject("sidx_tfhd_short"))?;
        measure("tfhd_flags", flags.into());
        measure("tfhd_track", id.into());
        if id != self.track {
            return Err(reject("sidx_track_mismatch"));
        }
        let base = if flags & 1 != 0 {
            wide(tfhd, 8).ok_or_else(|| reject("sidx_base_short"))?
        } else {
            moof
        };
        measure("tfhd_base", base);
        let mut children = traf;
        let mut runs = 0;
        let mut dts = None;
        while !children.is_empty() {
            let (name, data, rest) = atom(children).ok_or_else(|| reject("sidx_traf_malformed"))?;
            children = rest;
            if name == b"tfdt" {
                if dts.is_some() {
                    return Err(reject("sidx_tfdt_duplicate"));
                }
                dts = Some(decode_time(data).ok_or_else(|| reject("sidx_tfdt_malformed"))?);
            }
            if name != b"trun" {
                continue;
            }
            let flags = integer(data, 0).ok_or_else(|| reject("sidx_trun_short"))?;
            let count = integer(data, 4).ok_or_else(|| reject("sidx_trun_short"))?;
            if count == 0 || count > 65536 {
                return Err(reject("sidx_sample_count"));
            }
            let stride = 4 * ((flags >> 8) & 15).count_ones() as usize;
            let header = 8 + 4 * (flags & 5).count_ones() as usize;
            if data.len() != header + count as usize * stride {
                return Err(reject("sidx_run_length"));
            }
            if flags & 0x800 != 0
                && data[header..]
                    .chunks_exact(stride)
                    .any(|row| integer(row, stride - 4) != Some(0))
            {
                return Err(reject("sidx_composition_offset"));
            }
            if flags & 1 != 0 || runs == 0 {
                let delta = if flags & 1 != 0 {
                    integer(data, 8).ok_or_else(|| reject("sidx_trun_short"))? as i32
                } else {
                    0
                };
                let pos = base
                    .checked_add_signed(delta.into())
                    .ok_or_else(|| reject("sidx_offset_overflow"))?;
                measure("trun_data", pos);
                // At minimum the mdat header must fit between moof and the sample.
                if pos.saturating_sub(after_moof) < 8 || pos >= end {
                    return Err(reject("sidx_data_bounds"));
                }
            }
            runs += 1;
        }
        if runs == 0 {
            return Err(reject("sidx_no_run"));
        }
        let expected = self.points[i].0 as f64 / f64::from(self.scale);
        let Some(actual) = dts else {
            mark("sidx_time_from_index");
            return Ok(expected);
        };
        measure("tfdt", actual);
        let secs = actual
            .checked_sub(self.origin)
            .ok_or_else(|| reject("sidx_time_before_origin"))? as f64
            / f64::from(self.media);
        // SIDX uses presentation time. A single unit-rate edit may trim
        // the first access unit. Symphonia returns local decode timestamps.
        let tolerance = 1. / f64::from(self.scale) + 1. / f64::from(self.media);
        let diff = secs - expected;
        if diff.abs() > tolerance && (diff - self.trim()).abs() > tolerance {
            measure("sidx_delta_us", (diff.abs() * 1e6) as u64);
            return Err(reject("sidx_timeline_mismatch"));
        }
        Ok(secs)
    }

    pub(super) fn window(&self, mut input: SharedInput, i: usize) -> io::Result<(Window, f64)> {
        let start = self.points[i].1;
        let end = self.points.get(i + 1).map_or(self.last_end, |p| p.1);
        let mut pos = start;
        measure("sidx_target", start);
        input.seek(SeekFrom::Start(pos))?;
        let mut boxes = 0;
        let seconds = loop {
            boxes += 1;
            if boxes > 32 {
                return Err(reject("sidx_box_limit"));
            }
            if pos - start >= MAX_METADATA as u64 || end - pos < 8 {
                return Err(reject("sidx_metadata_limit"));
            }
            let mut head = [0; 16];
            input.read_exact(&mut head[..8])?;
            if integer(&head, 0) == Some(1) {
                input.read_exact(&mut head[8..])?
            }
            let (h, size) = bounds(&head).ok_or_else(|| reject("sidx_box_header"))?;
            if size as u64 > end - pos || size as u64 + (pos - start) > MAX_METADATA as u64 {
                return Err(reject("sidx_box_size"));
            }
            match &head[4..8] {
                b"moof" => {
                    measure("moof_offset", pos);
                    measure("moof_size", size as u64);
                    let mut body = vec![0; size - h];
                    input.read_exact(&mut body)?;
                    break self.validate(&body, i, pos, pos + size as u64, end)?;
                }
                b"free" | b"skip" | b"styp" | b"emsg" | b"prft" | b"uuid" | b"pssh" => {
                    pos += size as u64;
                    input.seek(SeekFrom::Start(pos))?;
                }
                _ => {
                    measure("sidx_box_type", u64::from(integer(&head, 4).unwrap()));
                    return Err(reject("sidx_unexpected_box"));
                }
            }
        };
        // Replace omitted fragments with a sparse free box of identical
        // length. The probe stops at SIDX. Once seekable, Symphonia skips
        // the gap locally. All moof, tfhd and trun positions remain absolute.
        let gap = pos - self.header.len() as u64;
        let mut free = [0; 16];
        if gap != 0 && gap < 8 {
            return Err(reject("sidx_gap_short"));
        }
        if let Ok(size) = u32::try_from(gap) {
            free[..4].copy_from_slice(&size.to_be_bytes())
        } else {
            free[..4].copy_from_slice(&1u32.to_be_bytes());
            free[8..].copy_from_slice(&gap.to_be_bytes())
        }
        free[4..8].copy_from_slice(b"free");
        input.seek(SeekFrom::Start(pos))?;
        Ok((
            Window {
                input,
                header: self.header.clone(),
                free,
                start: pos,
                pos: 0,
                len: self.length,
            },
            seconds,
        ))
    }
}

pub(super) struct Window {
    input: SharedInput,
    header: Arc<[u8]>,
    free: [u8; 16],
    start: u64,
    pos: u64,
    len: u64,
}
impl Read for Window {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = if self.pos < self.header.len() as u64 {
            (&self.header[self.pos as usize..]).read(out)?
        } else if self.pos < self.start {
            let n = out.len().min((self.start - self.pos) as usize);
            let at = (self.pos - self.header.len() as u64) as usize;
            out[..n].fill(0);
            if let Some(bytes) = self.free.get(at..) {
                let m = n.min(bytes.len());
                out[..m].copy_from_slice(&bytes[..m]);
            }
            n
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
        if pos >= self.start || self.pos >= self.start {
            self.input.seek(SeekFrom::Start(pos.max(self.start)))?;
        }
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

#[cfg(test)]
#[test]
fn reads_split_headers_and_checks_absolute_trun() {
    struct Split(io::Cursor<Vec<u8>>);
    impl Read for Split {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let n = out.len().min(3);
            self.0.read(&mut out[..n])
        }
    }
    impl Seek for Split {
        fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
            self.0.seek(from)
        }
    }
    fn boxed(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [
            ((8 + data.len()) as u32).to_be_bytes().as_slice(),
            name,
            data,
        ]
        .concat()
    }
    let make = |base: u64| {
        let tfhd = boxed(
            b"tfhd",
            &[
                1u32.to_be_bytes().as_slice(),
                &7u32.to_be_bytes(),
                &base.to_be_bytes(),
            ]
            .concat(),
        );
        let trun = boxed(
            b"trun",
            &[1u32, 1, (-4i32) as u32].map(u32::to_be_bytes).concat(),
        );
        let moof = boxed(b"moof", &boxed(b"traf", &[tfhd, trun].concat()));
        SharedInput::new(Box::new(Split(io::Cursor::new(
            [vec![0; 20], moof, boxed(b"mdat", &[42])].concat(),
        ))))
    };
    let index = Index {
        presentation: None,
        header: Arc::from([0; 8]),
        points: vec![(0, 20)],
        duration: 1,
        last_end: 89,
        scale: 1,
        media: 44100,
        track: 7,
        origin: 0,
        priming: 0,
        length: 89,
    };
    let (mut view, _) = index.window(make(92), 0).unwrap();
    let mut data = [0; 89];
    view.read_exact(&mut data).unwrap();
    assert_eq!(&data[12..16], b"free");
    assert_eq!(data[88], 42);
    assert!(index.window(make(90), 0).is_err());
    let index = Index {
        points: vec![(0, 20), (10, 163860)],
        last_end: 600000,
        ..index
    };
    assert_eq!(index.seek_span(0, 300), 65536);
    assert_eq!(index.seek_span(0, 8319), 196608);
    assert_eq!(index.seek_span(1, 19000), 65536);
}
