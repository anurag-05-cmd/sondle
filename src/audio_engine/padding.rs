//! Symphonia MKV 0.5.5 reads DiscardPadding but does not pass it to
//! libopus. Observe definite-size EBML elements along the verified cursor.
//! Never search encoded payloads for magic bytes or issue additional reads.
use super::{field, header, number, vint};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub struct Padding {
    result: Arc<AtomicU64>,
    at: u64,
    next: u64,
    cluster: u64,
    time: Option<u64>,
    buf: Vec<u8>,
}
impl Padding {
    pub fn new(result: Arc<AtomicU64>) -> Self {
        Self {
            result,
            ..Default::default()
        }
    }
    pub fn seek(&mut self, at: u64) {
        if self.at != at {
            self.buf.clear();
            self.cluster = 0;
            self.time = None;
            self.at = at;
            // On a seek we only resume at a complete cluster header.
            self.next = at;
        }
    }
    pub fn observe(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.next > self.at {
                let n = (self.next - self.at).min(data.len() as u64) as usize;
                data = &data[n..];
                self.at += n as u64;
                continue;
            }
            let start = self.at - self.buf.len() as u64;
            if self.buf.is_empty() && start >= self.cluster {
                self.time = None
            }
            let Some((id, h, end)) = header(&self.buf) else {
                if self.buf.len() >= 12 {
                    self.next = u64::MAX;
                    return;
                }
                self.buf.push(data[0]);
                self.at += 1;
                data = &data[1..];
                continue;
            };
            let Some(until) = start.checked_add(end as u64) else {
                self.next = u64::MAX;
                return;
            };
            if start < self.cluster && until > self.cluster {
                self.next = u64::MAX;
                return;
            }
            match id {
                0x18538067 if self.cluster == 0 => self.next = self.at,
                0x1f43b675 if start >= self.cluster => {
                    self.cluster = until;
                    self.next = self.at;
                }
                0xe7 | 0xa0 if start < self.cluster && end <= 8192 => {
                    let n = (end - self.buf.len()).min(data.len());
                    self.buf.extend_from_slice(&data[..n]);
                    data = &data[n..];
                    self.at += n as u64;
                    if self.buf.len() < end {
                        return;
                    }
                    let payload = &self.buf[h..];
                    if id == 0xe7 {
                        self.time = number(payload)
                    } else if until == self.cluster
                        && let Some(code) = self.final_block(payload)
                    {
                        self.result.store(code, Ordering::Release);
                    }
                    self.next = until;
                }
                _ => self.next = until,
            }
            self.buf.clear();
        }
    }
    fn final_block(&self, row: &[u8]) -> Option<u64> {
        let trim = field(row, 0x75a2)?;
        if trim.first()? & 128 != 0 {
            return None;
        }
        let frames = (number(trim)?.checked_mul(48000)?.checked_add(500_000_000)?) / 1_000_000_000;
        if !(1..=5760).contains(&frames) {
            return None;
        }
        let block = field(row, 0xa1)?;
        let (track, h) = vint(block, false)?;
        if track > 255 || block.get(h + 2)? & 6 != 0 {
            return None;
        }
        let rel = i16::from_be_bytes(block.get(h..h + 2)?.try_into().ok()?);
        let ts = self.time?.checked_add_signed(i64::from(rel))?;
        (ts < 1 << 40).then_some((ts << 24) | (track << 16) | frames)
    }
}
#[test]
fn split_group_and_opaque_payload() {
    let mut p = Padding::default();
    // Segment, cluster, timestamp, unlaced BlockGroup with 1 ms padding.
    let bytes = [
        0x18, 0x53, 0x80, 0x67, 0x98, 0x1f, 0x43, 0xb6, 0x75, 0x93, 0xe7, 0x81, 10, 0xa0, 0x8e,
        0xa1, 0x86, 0x81, 0, 2, 0, 0, 0, 0x75, 0xa2, 0x83, 0x0f, 0x42, 0x40,
    ];
    for b in bytes {
        p.observe(&[b]);
    }
    assert_eq!(
        p.result.load(Ordering::Acquire),
        (12 << 24) | (1 << 16) | 48
    );
}
