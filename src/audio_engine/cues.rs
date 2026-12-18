//! Read-only WebM hints. Symphonia still validates and performs the seek.
//! No payload searching and no inferred offsets for missing cue points.
#[path = "padding.rs"]
pub mod padding;
fn vint(bytes: &[u8], id: bool) -> Option<(u64, usize)> {
    let n = bytes.first()?.leading_zeros() as usize + 1;
    if n > if id { 4 } else { 8 } {
        return None;
    }
    let mut value = *bytes.first()? as u64;
    if !id {
        value &= 255 >> n
    }
    for &b in bytes.get(1..n)? {
        value = value * 256 + u64::from(b)
    }
    Some((value, n))
}
fn number(data: &[u8]) -> Option<u64> {
    if !(1..=8).contains(&data.len()) {
        return None;
    }
    Some(data.iter().fold(0, |n, &b| n * 256 + u64::from(b)))
}
fn header(bytes: &[u8]) -> Option<(u64, usize, usize)> {
    let (id, h) = vint(bytes, true)?;
    let (size, k) = vint(bytes.get(h..)?, false)?;
    Some((id, h + k, (h + k).checked_add(usize::try_from(size).ok()?)?))
}
fn field(mut data: &[u8], id: u64) -> Option<&[u8]> {
    for _ in 0..128 {
        let (key, start, end) = header(data)?;
        if key == id {
            return data.get(start..end);
        }
        data = data.get(end..)?;
    }
    None
}
#[derive(Default)]
pub(super) struct Cues {
    base: u64,
    offset: u64,
    scale: u64,
    points: Vec<(u64, u64)>,
}
impl Cues {
    pub fn probe(bytes: &[u8], len: u64) -> Option<Self> {
        let (0x1a45dfa3, _, skip) = header(bytes)? else {
            return None;
        };
        let segment = bytes.get(skip..)?;
        let (0x18538067, h, _) = header(segment)? else {
            return None;
        };
        let base = (skip + h) as u64;
        let data = segment.get(h..)?;
        let info = field(data, 0x1549a966)?;
        let scale = field(info, 0x2ad7b1).map_or(Some(1_000_000), number)?;
        if scale == 0 {
            return None;
        }
        let mut seek = field(data, 0x114d9b74)?;
        for _ in 0..64 {
            let (id, h, end) = header(seek)?;
            let row = seek.get(h..end)?;
            if id == 0x4dbb && number(field(row, 0x53ab)?)? == 0x1c53bb6b {
                let offset = base.checked_add(number(field(row, 0x53ac)?)?)?;
                if offset >= len {
                    return None;
                }
                let mut cues = Self {
                    base,
                    scale,
                    offset,
                    points: Vec::new(),
                };
                cues.observe(0, bytes, len);
                return Some(cues);
            }
            seek = seek.get(end..)?;
        }
        None
    }
    pub fn missing(&self) -> Option<u64> {
        self.points.is_empty().then_some(self.offset)
    }
    pub fn observe(&mut self, start: u64, data: &[u8], len: u64) {
        if self.points.is_empty()
            && let Some(from) = self.offset.checked_sub(start)
            && let Some(table) = data.get(from as usize..)
            && let Some(points) = self.parse(table, len)
        {
            self.points = points;
            crate::startup::measure("cue_points", self.points.len() as u64);
        }
    }
    fn parse(&self, table: &[u8], len: u64) -> Option<Vec<(u64, u64)>> {
        let (0x1c53bb6b, h, end) = header(table)? else {
            return None;
        };
        let mut table = table.get(h..end)?;
        let mut points = Vec::new();
        while !table.is_empty() {
            let (id, h, end) = header(table)?;
            let row = table.get(h..end)?;
            table = table.get(end..)?;
            if id != 0xbb {
                continue;
            }
            let ms = number(field(row, 0xb3)?)?.checked_mul(self.scale)? / 1_000_000;
            let pos = self
                .base
                .checked_add(number(field(field(row, 0xb7)?, 0xf1)?)?)?;
            if pos >= len
                || points.len() >= 4096
                || points.last().is_some_and(|&(t, p)| t >= ms || p >= pos)
            {
                return None;
            }
            points.push((ms, pos));
        }
        Some(points)
    }
    pub fn anchor(&self, ms: u64) -> Option<u64> {
        let i = self
            .points
            .partition_point(|&(t, _)| t <= ms.saturating_sub(80));
        i.checked_sub(1).map(|n| self.points[n].1)
    }
}

#[test]
fn malformed_ebml_never_predicts() {
    for i in 0..=255u8 {
        let data = [i; 24];
        assert!(Cues::probe(&data, 24).is_none());
        for n in 0..=16 {
            let _ = header(&data[..n]);
        }
    }
}
