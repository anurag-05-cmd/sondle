//! A representation owns its cache. Global page credits include all readers.
//! Unaligned CDN replies are tracked exactly, including holes inside a page.
use std::sync::atomic::{AtomicUsize, Ordering::*};
const PAGE: usize = 32 * 1024;
const LIMIT: usize = 160; // 5 MiB, leaving room for verified prefix and transfer staging
static USED: AtomicUsize = AtomicUsize::new(0);
pub(super) fn reserved() -> usize {
    USED.load(Relaxed)
}
fn reserve(used: &AtomicUsize, n: usize) -> bool {
    used.try_update(AcqRel, Acquire, |v| (v + n <= LIMIT).then_some(v + n))
        .is_ok()
}
#[derive(Default)]
pub(super) struct Cache {
    #[cfg(test)]
    test_pool: Option<&'static AtomicUsize>,
    slab: Vec<u8>,
    full: [u64; 3],
    pages: Vec<Page>,
    tick: u64,
    pinned: Option<u64>,
    lazy_track: bool,
}
struct Page {
    id: u64,
    stamp: u64,
    bytes: Vec<u8>,
    spans: Vec<(usize, usize)>,
}
impl Drop for Cache {
    fn drop(&mut self) {
        let n = if self.slab.is_empty() {
            self.pages.len()
        } else {
            self.slab.len().div_ceil(PAGE)
        };
        self.pool().fetch_sub(n, AcqRel);
    }
}
impl Cache {
    fn pool(&self) -> &'static AtomicUsize {
        #[cfg(test)]
        if let Some(pool) = self.test_pool {
            return pool;
        }
        &USED
    }
    pub fn pin(&mut self, at: u64) {
        self.pinned = Some(at / PAGE as u64);
    }
    pub fn ordinary(&self) -> bool {
        self.lazy_track || !self.slab.is_empty()
    }
    pub fn through(&self, mut at: u64) -> u64 {
        for _ in 0..LIMIT {
            let Some(i) = self.find(at / PAGE as u64) else {
                break;
            };
            let page = &self.pages[i];
            let offset = (at % PAGE as u64) as usize;
            let Some((_, end)) = page.spans.iter().find(|&&(a, b)| a <= offset && offset < b)
            else {
                break;
            };
            at += (*end - offset) as u64;
        }
        at
    }
    pub fn initialized(&self) -> bool {
        self.lazy_track || !self.pages.is_empty()
    }
    pub fn init(&mut self, len: u64) {
        let n = len.div_ceil(PAGE as u64);
        // Avoid committing the entire slab for a long track abandoned
        // after the first range. Ordinary recordings can grow to 160 pages.
        if (33..=LIMIT as u64).contains(&n) {
            self.lazy_track = true;
        } else if n <= 32 && reserve(self.pool(), n as usize) {
            self.slab = vec![0; len as usize];
            self.pages = (0..n)
                .map(|id| Page {
                    id,
                    stamp: 0,
                    bytes: vec![],
                    spans: vec![],
                })
                .collect();
        }
    }
    fn find(&self, id: u64) -> Option<usize> {
        if self.slab.is_empty() {
            self.pages.iter().position(|p| p.id == id)
        } else {
            (id < self.pages.len() as u64).then_some(id as usize)
        }
    }
    fn slot(&mut self, id: u64, active: u64) -> Option<usize> {
        if let Some(i) = self.find(id) {
            return Some(i);
        }
        if !self.slab.is_empty() {
            return None;
        }
        // Sparse podcasts leave 1 MiB free. A predicted prefix uses a
        // separate 64 KiB staging block until foreground promotion.
        let limit = if self.lazy_track { LIMIT } else { 128 };
        if self.pages.len() < limit && reserve(self.pool(), 1) {
            self.pages.push(Page {
                id,
                stamp: 0,
                bytes: vec![0; PAGE],
                spans: vec![],
            });
            return Some(self.pages.len() - 1);
        }
        let i = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.id > 1
                    && p.id.abs_diff(active) > 1
                    && self.pinned.is_none_or(|id| p.id < id || p.id > id + 2)
            })
            .min_by_key(|(_, p)| p.stamp)?
            .0;
        let p = &mut self.pages[i];
        crate::startup::mark("page_eviction");
        p.id = id;
        p.spans.clear();
        self.full[i / 64] &= !(1 << (i % 64));
        Some(i)
    }
    pub fn put(&mut self, mut at: u64, mut data: &[u8], active: u64) {
        crate::startup::measure("reserved_pages", self.pool().load(Relaxed) as u64);
        while !data.is_empty() {
            let id = at / PAGE as u64;
            let a = at as usize % PAGE;
            let n = data.len().min(PAGE - a);
            if let Some(i) = self.slot(id, active / PAGE as u64) {
                let p = &mut self.pages[i];
                self.tick += 1;
                p.stamp = self.tick;
                if self.slab.is_empty() {
                    p.bytes[a..a + n].copy_from_slice(&data[..n]);
                } else {
                    self.slab[at as usize..at as usize + n].copy_from_slice(&data[..n]);
                }
                let (mut lo, mut hi) = (a, a + n);
                p.spans.retain(|&(l, h)| {
                    if h < lo || l > hi {
                        return true;
                    }
                    lo = lo.min(l);
                    hi = hi.max(h);
                    false
                });
                if p.spans.len() == 8 {
                    p.spans.remove(0);
                }
                p.spans.push((lo, hi));
                if lo == 0 && hi == PAGE {
                    self.full[i / 64] |= 1 << (i % 64)
                }
            }
            at += n as u64;
            data = &data[n..];
        }
    }
    pub fn get(&mut self, at: u64, out: &mut [u8]) -> usize {
        let Some(i) = self.find(at / PAGE as u64) else {
            return 0;
        };
        let p = &mut self.pages[i];
        let a = at as usize % PAGE;
        let end = if self.full[i / 64] & (1 << (i % 64)) != 0 {
            PAGE
        } else if let Some(&(_, h)) = p.spans.iter().find(|&&(l, h)| l <= a && a < h) {
            h
        } else {
            return 0;
        };
        self.tick += 1;
        p.stamp = self.tick;
        let n = out.len().min(end - a);
        let bytes = if self.slab.is_empty() {
            &p.bytes[a..a + n]
        } else {
            &self.slab[at as usize..at as usize + n]
        };
        out[..n].copy_from_slice(bytes);
        n
    }
    pub fn next(&self, at: u64) -> Option<u64> {
        self.pages
            .iter()
            .filter(|p| p.id >= at / PAGE as u64)
            .flat_map(|p| {
                p.spans.iter().map(move |&(a, b)| {
                    let start = p.id * PAGE as u64;
                    (start + a as u64, start + b as u64)
                })
            })
            .filter(|&(_, end)| end > at)
            .map(|(start, _)| start.max(at))
            .min()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arbitrary_holes_evictions_and_overlaps() {
        for len in [PAGE * 5 + 117, PAGE * 154, PAGE * 350] {
            // This stress test deliberately saturates the entire budget.
            // Do not steal the verified pages of concurrently running fixtures.
            static STRESS: AtomicUsize = AtomicUsize::new(0);
            let mut c = Cache::default();
            c.test_pool = Some(&STRESS);
            c.init(len as u64);
            let mut model = vec![0u8; len];
            let mut seed = 399u64;
            for i in 1..4000 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let at = seed as usize % len;
                let n = ((seed >> 32) as usize % (PAGE * 2) + 1).min(len - at);
                model[at..at + n].fill((i % 253 + 1) as u8);
                c.put(at as u64, &model[at..at + n], at as u64);
                let mut out = [0; 137];
                for offset in [at, at / 2, at + n - 1, at.saturating_sub(1)] {
                    let got = c.get(offset as u64, &mut out);
                    assert_eq!(&out[..got], &model[offset..offset + got]);
                    assert!(!out[..got].contains(&0));
                }
                assert!(c.pages.len() <= LIMIT);
                assert_eq!(STRESS.load(Acquire), c.pages.len());
            }
            drop(c);
            assert_eq!(STRESS.load(Acquire), 0);
        }
    }
}
