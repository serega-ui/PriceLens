use super::{metrics, price, synthetic};
#[path = "../../src/window/cpu.rs"]
mod cpu;
use pricelens::{Currency, OcrRun, OcrSession, Offer};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

#[test]
#[ignore = "run alone in release mode to measure the process"]
fn profile_ocr() {
    let cases = [
        (price((32, 15)), Some((268000, Currency::KZT))),
        (synthetic("510 ₽", 27, 12), Some((51000, Currency::RUB))),
        (synthetic("5,99 USD", 18, 12), Some((599, Currency::USD))),
        (synthetic("5 HK$", 18, 12), None),
    ];
    let active = Arc::new(AtomicBool::new(true));
    let mut session = OcrSession::default();
    let mut repeats = Vec::new();
    let (mut correct, mut rejected) = (0, 0);
    let mut samples = Vec::new();
    let start_cpu = cpu::process_ticks().unwrap();
    for (i, (frame, expected)) in cases.iter().cycle().take(1000).enumerate() {
        let start = Instant::now();
        let (offer, report) = session.measure(frame, active.clone());
        let ms = start.elapsed().as_secs_f64() * 1000.;
        match report.unwrap().run {
            OcrRun::First => println!("first_ms={ms:.2}"),
            OcrRun::Repeat => repeats.push(ms),
            OcrRun::Skipped => (),
        }
        match (offer, expected) {
            (Some(Offer::Single(r)), Some(pair))
                if (r.amount.minor, r.amount.currency) == *pair =>
            {
                correct += 1
            }
            (None, None) => rejected += 1,
            _ => (),
        }
        if (i + 1) % 100 == 0 {
            samples.push(metrics::memory());
        }
    }
    let cpu_ms = (cpu::process_ticks().unwrap() - start_cpu) as f64 / 10000.;
    session.unload();
    let unloaded = metrics::memory();
    metrics::print_latency("ocr", repeats);
    println!(
        "cpu_ms/frame={:.2} correct={correct}/750 rejected={rejected}/250",
        cpu_ms / 1000.
    );
    println!("private_MB/100={samples:.2?} unloaded_MB={unloaded:.2}");
}
