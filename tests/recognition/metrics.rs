use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};

pub fn price(pointer: (usize, usize)) -> pricelens::Frame {
    pricelens::Frame {
        pointer,
        width: 100,
        pixels: include_str!("../price.txt")
            .lines()
            .flat_map(|line| {
                assert_eq!(line.len(), 100);
                line.chars().map(|c| c.to_digit(16).unwrap() as u8 * 17)
            })
            .collect(),
    }
}

pub fn print_latency(name: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let n = times.len();
    assert!(n > 0, "no repeat measurements");
    let median = (times[(n - 1) / 2] + times[n / 2]) / 2.;
    let p95 = times[(95 * n).div_ceil(100) - 1];
    println!("{name} repeats={n} median_ms={median:.2} p95_ms={p95:.2}");
}

pub fn memory() -> f64 {
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        assert_ne!(
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut counters).cast(),
                size_of_val(&counters) as u32
            ),
            0
        );
        counters.PrivateUsage as f64 / 1e6
    }
}
