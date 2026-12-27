use super::*;
use cpu::process_ticks;
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};

#[derive(Clone, Copy)]
pub struct CaptureStart {
    pub instant: Instant,
    pub ticks: Option<u64>,
}

pub struct CaptureTiming {
    active: Arc<AtomicBool>,
    start: CaptureStart,
    duration: Duration,
}

impl CaptureTiming {
    pub fn finish(
        self,
        window: HWND,
        started: Instant,
        report: &pricelens::OcrReport,
        shown: Option<Instant>,
    ) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        let cpu = self
            .start
            .ticks
            .and_then(|before| process_ticks()?.checked_sub(before))
            .map(|ticks| Duration::from_nanos(ticks * 100));
        let delay = self.start.instant - started;
        let elapsed = shown.unwrap_or_else(Instant::now) - self.start.instant;
        let total = shown.map(|end| end - started);
        let ms = |time: Duration| format!("{:.1} мс", time.as_secs_f64() * 1000.0);
        let kind = match report.run {
            pricelens::OcrRun::Skipped => "Без запуска OCR",
            pricelens::OcrRun::First => "Первый запрос",
            pricelens::OcrRun::Repeat => "Повторный запрос",
        };
        let total = total.map(ms).unwrap_or_else(|| "—".into());
        let cpu = cpu.map(ms).unwrap_or_else(|| "—".into());
        layout::set_diagnostic_text(
            window,
            TIMINGS,
            &format!(
                "{kind}   ·   Наведение {}   ·   До подсказки {total}\r\nПосле задержки {}   ·   CPU запроса {cpu}\r\nЗахват {}   ·   Подготовка {}   ·   Загрузка {}   ·   OCR {}",
                ms(delay),
                ms(elapsed),
                ms(self.duration),
                ms(report.preparation),
                ms(report.loading),
                ms(report.ocr)
            ),
        );
    }
}

struct Monitor {
    active: Arc<AtomicBool>,
    count: u64,
    capture: Option<CaptureTiming>,
    previous: Option<(Instant, u64)>,
}

thread_local! {
    static MONITOR: RefCell<Option<Monitor>> = const { RefCell::new(None) };
}

pub(super) fn stop() {
    if let Some(monitor) = MONITOR.take() {
        monitor.active.store(false, Ordering::Relaxed);
    }
}

pub(super) fn reset(window: HWND, enabled: bool) {
    stop();
    set_text(window, TIMINGS, "");
    if enabled {
        MONITOR.set(Some(Monitor {
            active: Arc::new(AtomicBool::new(true)),
            count: 0,
            capture: None,
            previous: None,
        }));
        sample(window);
    } else {
        set_text(window, RESOURCES, "");
    }
}

pub fn start_capture() -> Option<CaptureStart> {
    MONITOR.with_borrow(|state| {
        state.as_ref().map(|_| CaptureStart {
            instant: Instant::now(),
            ticks: process_ticks(),
        })
    })
}

pub fn record_capture(start: CaptureStart) {
    MONITOR.with_borrow_mut(|state| {
        if let Some(monitor) = state {
            monitor.capture = Some(CaptureTiming {
                active: monitor.active.clone(),
                start,
                duration: start.instant.elapsed(),
            });
        }
    });
}

pub fn take_capture() -> Option<CaptureTiming> {
    MONITOR.with_borrow_mut(|state| state.as_mut()?.capture.take())
}

pub fn monitor_request() -> Option<Arc<AtomicBool>> {
    MONITOR.with_borrow_mut(|state| {
        let monitor = state.as_mut()?;
        monitor.capture.as_ref()?;
        monitor.count += 1;
        Some(monitor.active.clone())
    })
}

pub(super) fn sample(window: HWND) {
    let line = MONITOR.with_borrow_mut(|state| {
        let monitor = state.as_mut()?;
        let cpu = process_ticks()
            .and_then(|ticks| {
                let now = Instant::now();
                let (last, previous) = monitor.previous.replace((now, ticks))?;
                let elapsed = (now - last).as_secs_f64();
                let cores = std::thread::available_parallelism().ok()?.get() as f64;
                // Windows reports kernel and user time in 100 ns units.
                let percent = ticks.checked_sub(previous)? as f64 / (100_000.0 * elapsed * cores);
                Some(format!("{:.1} %", percent.min(100.0)))
            })
            .unwrap_or_else(|| "—".into());
        let memory = unsafe {
            let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            if K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ) != 0
            {
                format!("{:.1} МиБ", counters.WorkingSetSize as f64 / 1048576.0)
            } else {
                "—".into()
            }
        };
        let model = if crate::recognition::loaded() {
            "загружена"
        } else {
            "выгружена"
        };
        Some(format!(
            "CPU {cpu}     Память {memory}     Модель {model}     Распознаваний {}",
            monitor.count
        ))
    });
    if let Some(line) = line {
        layout::set_diagnostic_text(window, RESOURCES, &line);
    }
}
