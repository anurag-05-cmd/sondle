//! Offline lifecycle cost only. No player scripts, inputs, network or credentials.
use rquickjs::{Context, Runtime};
use std::time::Instant;

fn instance() -> (Runtime, Context) {
    let rt = Runtime::new().unwrap();
    rt.set_memory_limit(8 << 20);
    rt.set_max_stack_size(256 << 10);
    let ctx = Context::full(&rt).unwrap();
    (rt, ctx)
}

#[cfg(windows)]
fn sample() -> (usize, usize, usize, u64, u32) {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{ProcessStatus::*, Threading::*},
    };
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of_val(&m) as u32;
    m.cb = size;
    let mut handles = 0;
    let [mut a, mut b, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: pseudo handle for this process, initialized output structs and size.
    unsafe {
        let p = GetCurrentProcess();
        assert_ne!(K32GetProcessMemoryInfo(p, (&raw mut m).cast(), size), 0);
        assert_ne!(GetProcessHandleCount(p, &mut handles), 0);
        assert_ne!(
            GetProcessTimes(p, &mut a, &mut b, &mut kernel, &mut user),
            0
        );
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (
        m.WorkingSetSize,
        m.PrivateUsage,
        m.PeakWorkingSetSize,
        (ticks(kernel) + ticks(user)) / 10,
        handles,
    )
}

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let lanes = match mode.as_str() {
        "native" => 0,
        "persistent" | "temporary" => 1,
        "two" => 2,
        _ => panic!("unknown mode"),
    };
    let mut instances = [None, None];
    println!("iteration,elapsed_ns,working_set,private_commit,peak_ws,cpu_us,handles");
    for i in 0..=501 {
        let start = Instant::now();
        if i == 501 {
            instances = [None, None];
        } else if i > 0 && lanes > 0 {
            let (_, ctx) = instances[(i - 1) % lanes].get_or_insert_with(instance);
            // Fixed arithmetic workload. No untrusted source or hooks.
            let result = ctx
                .with(|c| {
                    c.eval::<i32, _>("(()=>{let s=0;for(let i=1;i<=128;i++)s+=i;return s})()")
                })
                .unwrap();
            assert_eq!(result, 8256);
            if mode == "temporary" {
                instances[0] = None;
            }
        }
        let elapsed = start.elapsed().as_nanos();
        let (ws, private, peak, cpu, handles) = sample();
        println!("{i},{elapsed},{ws},{private},{peak},{cpu},{handles}");
    }
}
