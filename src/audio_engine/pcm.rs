//! Only the engine owns the producer. Only the device owns the read cursor.
//! Playback time is published by the consumer with a sequence stamp.
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering::*},
};

pub const FRAMES: usize = 512;
pub const CAPACITY: usize = 48;
// The high bit arms one natural boundary. Queue edits can revoke it
// atomically until the consumer reaches the first frame of the new item.
const ARMED: u64 = 1 << 63;
pub struct Block {
    pub epoch: u64,
    pub start_us: u64,
    pub end_us: u64,
    pub len: usize,
    pub data: [[f32; 2]; FRAMES],
}
impl Block {
    pub fn new(epoch: u64, start_us: u64) -> Self {
        Self {
            epoch,
            start_us,
            end_us: start_us,
            len: 0,
            data: [[0.; 2]; FRAMES],
        }
    }
}
#[derive(Default)]
pub struct Clock {
    pub epoch: AtomicU64,
    next: AtomicU64,
    pub paused: AtomicBool,
    pub running: AtomicBool,
    pub underruns: AtomicU64,
    pub starved_epoch: AtomicU64,
    pub first_pull_us: AtomicU64,
    pub starved_frames: AtomicU64,
    pub queued: AtomicU64,
    seq: AtomicU64,
    audible: AtomicU64,
    time: AtomicU64,
}
impl Clock {
    pub fn position(&self, epoch: u64) -> Option<u64> {
        let seq = self.seq.load(SeqCst);
        let id = self.audible.load(SeqCst);
        let time = self.time.load(SeqCst);
        (seq.is_multiple_of(2) && id == epoch && seq == self.seq.load(SeqCst)).then_some(time)
    }
    pub fn invalidate(&self) -> u64 {
        self.running.store(false, Release);
        let id = self.reserve();
        self.epoch.store(id, Release);
        id
    }
    pub fn reserve(&self) -> u64 {
        self.next.fetch_add(1, Relaxed) + 1
    }
    pub fn arm(&self, old: u64) -> bool {
        self.epoch
            .compare_exchange(old, old | ARMED, AcqRel, Acquire)
            .is_ok()
    }
    pub fn revoke(&self, old: u64) -> bool {
        self.epoch
            .compare_exchange(old | ARMED, old, AcqRel, Acquire)
            .is_ok()
    }
    pub fn armed(&self) -> bool {
        self.epoch.load(Acquire) & ARMED != 0
    }
}
pub struct Reader {
    rx: Consumer<Block>,
    clock: Arc<Clock>,
    block: Option<Block>,
    pos: usize,
}
pub fn ring(clock: Arc<Clock>) -> (Producer<Block>, Reader) {
    veloce::startup::micros(); // initialize the monotonic origin outside CPAL
    let (tx, rx) = RingBuffer::new(CAPACITY);
    (
        tx,
        Reader {
            rx,
            clock,
            block: None,
            pos: 0,
        },
    )
}
impl Reader {
    // Called with a pre-silenced device slice. Bound stale work even when
    // the engine is rapidly switching epochs from a different CPU.
    pub fn render(&mut self, frames: usize, mut write: impl FnMut(usize, [f32; 2])) -> usize {
        let c = &self.clock;
        let mut done = 0;
        let mut budget = CAPACITY + 1;
        while done < frames && budget != 0 {
            budget -= 1;
            if self.block.is_none() {
                self.block = self.rx.pop().ok();
                self.pos = 0;
            }
            let Some(b) = &self.block else {
                if c.running.load(Acquire) && !c.paused.load(Acquire) {
                    c.starved_epoch
                        .store(c.epoch.load(Acquire) & !ARMED, Relaxed);
                    c.starved_frames.fetch_add((frames - done) as u64, Relaxed);
                    c.underruns.fetch_add(1, Release);
                }
                break;
            };
            let current = c.epoch.load(Acquire);
            if current & ARMED != 0 && b.epoch > (current & !ARMED) {
                if c.paused.load(Acquire) || !c.running.load(Acquire) {
                    break;
                }
                let _ = c.epoch.compare_exchange(current, b.epoch, AcqRel, Acquire);
            }
            if b.epoch != c.epoch.load(Acquire) & !ARMED {
                self.block = None;
                c.queued.fetch_sub(1, Release);
                continue;
            }
            if !c.running.load(Acquire) || c.paused.load(Acquire) {
                break;
            }
            let before = done;
            let n = (b.len - self.pos).min(frames - done);
            for frame in &b.data[self.pos..self.pos + n] {
                if c.epoch.load(Acquire) & !ARMED != b.epoch
                    || c.paused.load(Acquire)
                    || !c.running.load(Acquire)
                {
                    break;
                }
                write(done, *frame);
                done += 1;
                self.pos += 1;
            }
            if done == before {
                break;
            }
            let t = b.start_us + (b.end_us - b.start_us) * self.pos as u64 / b.len as u64;
            c.seq.fetch_add(1, SeqCst);
            if c.audible.load(Relaxed) != b.epoch {
                c.first_pull_us.store(veloce::startup::micros(), Release);
            }
            c.audible.store(b.epoch, SeqCst);
            c.time.store(t, SeqCst);
            c.seq.fetch_add(1, SeqCst);
            if self.pos == b.len {
                self.block = None;
                c.queued.fetch_sub(1, Release);
            }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn send(p: &mut Producer<Block>, c: &Clock, id: u64) {
        let mut b = Block::new(id, id * 1000);
        b.len = 4;
        b.end_us += 400;
        b.data[..4].fill([id as f32; 2]);
        c.queued.fetch_add(1, Relaxed);
        assert!(p.push(b).is_ok());
    }
    #[test]
    fn prime_before_first_variable_callback() {
        let c = Arc::new(Clock::default());
        let (mut tx, mut rx) = ring(c.clone());
        let epoch = c.invalidate();
        for _ in 0..3 {
            send(&mut tx, &c, epoch);
            assert_eq!(rx.render(9, |_, _| panic!()), 0);
            assert_eq!(c.position(epoch), None);
        }
        c.running.store(true, Release);
        assert_eq!(rx.render(9, |_, s| assert_eq!(s, [1.; 2])), 9);
        assert_eq!(c.underruns.load(Acquire), 0);
        assert_eq!(c.queued.load(Acquire), 1);
    }
    #[test]
    fn partial_pause_and_stale_suffix() {
        let c = Arc::new(Clock::default());
        let (mut tx, mut rx) = ring(c.clone());
        send(&mut tx, &c, c.invalidate());
        c.running.store(true, Release);
        assert_eq!(rx.render(2, |_, f| assert_eq!(f, [1.; 2])), 2);
        assert_eq!(c.position(1), Some(1200));
        c.paused.store(true, Release);
        send(&mut tx, &c, c.invalidate());
        c.running.store(true, Release);
        assert_eq!(rx.render(6, |_, _| panic!()), 0);
        assert_eq!(c.position(2), None);
        c.paused.store(false, Release);
        assert_eq!(rx.render(7, |_, f| assert_eq!(f, [2.; 2])), 4);
        assert_eq!(c.position(2), Some(2400));
        assert_eq!(c.queued.load(Acquire), 0);
        assert_eq!(c.underruns.load(Relaxed), 1);
    }
    #[test]
    fn continuous_boundary_and_cancelled_successor() {
        let c = Arc::new(Clock::default());
        let (mut tx, mut rx) = ring(c.clone());
        let a = c.invalidate();
        let b = c.reserve();
        send(&mut tx, &c, a);
        assert!(c.arm(a));
        send(&mut tx, &c, b);
        c.running.store(true, Release);
        assert_eq!(rx.render(3, |_, v| assert_eq!(v, [1.; 2])), 3);
        assert!(c.armed());
        c.paused.store(true, Release);
        assert_eq!(rx.render(7, |_, _| panic!()), 0);
        c.paused.store(false, Release);
        let mut frames = vec![];
        assert_eq!(rx.render(5, |_, v| frames.push(v[0])), 5);
        assert_eq!(frames, [1., 2., 2., 2., 2.]);
        assert_eq!(c.position(b), Some(2400));
        assert_eq!(c.underruns.load(Relaxed), 0);
        assert!(c.arm(b));
        send(&mut tx, &c, c.reserve());
        assert!(c.revoke(b));
        send(&mut tx, &c, c.invalidate());
        c.running.store(true, Release);
        assert_eq!(rx.render(4, |_, v| assert_eq!(v, [4.; 2])), 4);
    }
    #[test]
    fn concurrent_switches_never_reverse_output() {
        let c = Arc::new(Clock::default());
        let (mut tx, mut rx) = ring(c.clone());
        let other = c.clone();
        let worker = std::thread::spawn(move || {
            let mut last = 0.;
            while last < 10000. {
                rx.render(3, |_, f| {
                    assert!(f[0] >= last);
                    last = f[0]
                });
                std::thread::yield_now();
            }
        });
        for _ in 0..10000 {
            while tx.is_full() {
                std::thread::yield_now()
            }
            send(&mut tx, &other, other.invalidate());
            other.running.store(true, Release);
        }
        worker.join().unwrap();
    }
}
