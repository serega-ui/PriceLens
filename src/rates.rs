use chrono::NaiveDate;
use pricelens::{Bank, DirectRates, Rate, RateCache, Refresh};
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::Duration,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

#[cfg(test)]
pub(crate) const NBK_USD: &[u8] = b"<rss><item><title>USD</title><description>510</description><quant>1</quant><pubDate>21.12.2026</pubDate></item></rss>";

fn today() -> NaiveDate {
    unsafe {
        let mut time = std::mem::zeroed();
        GetLocalTime(&mut time);
        NaiveDate::from_ymd_opt(time.wYear.into(), time.wMonth.into(), time.wDay.into()).unwrap()
    }
}

#[derive(Default, Clone, Copy)]
pub struct Status {
    pub updated: Option<usize>,
    pub received: [bool; 3],
    pub rates: DirectRates,
    pub suggest_manual: bool,
    pub control: bool,
}

impl Status {
    pub fn bank_rows(&self) -> [String; 3] {
        let rows = self.rate_rows();
        let rates = self.rates.values();
        std::array::from_fn(|i| {
            let bank = DirectRates::BANKS[i].name();
            let row = &rows[i];
            let waiting = self.updated.is_none() && !self.received[i];
            match (rates[i], waiting) {
                _ if self.control => row.clone(),
                (None, true) => format!("{bank} • загрузка…"),
                (None, false) => format!("{bank} • Сбой обновления, нет данных"),
                (Some(_), true) => format!("{row} • обновление…"),
                (Some(rate), false) if rate.cached() => format!("{row} • Сбой обновления"),
                (Some(_), false) => format!("{row} • обновлено"),
            }
        })
    }

    pub fn rate_rows(&self) -> [String; 3] {
        self.rates.values().map(|rate| {
            let Some(rate) = rate else {
                return "Курс недоступен".into();
            };
            let source = rate.source().unwrap_or_else(|| {
                if self.control {
                    "Контрольный"
                } else {
                    "Ручной"
                }
                .into()
            });
            let warning = match (rate.cached(), rate.stale()) {
                (true, true) => " • из кеша, старше 3 дней",
                (true, false) => " • из кеша",
                (false, true) => " • старше трёх дней",
                _ => "",
            };
            format!("{} • {source}{warning}", rate.decimal())
        })
    }

    pub fn effective(mut self, manual: DirectRates) -> Self {
        if !self.control {
            self.rates = self.rates.with_manual(manual);
            self.suggest_manual &= self.rates.is_empty();
        }
        self
    }

    pub fn from_cache(cache: &RateCache, date: NaiveDate) -> Self {
        let received = cache.received_pairs();
        let complete = received == [true; 3];
        Self {
            updated: complete.then(|| cache.updated_pairs()),
            received,
            rates: cache.rates(date),
            suggest_manual: complete && cache.suggest_manual_entry(),
            control: false,
        }
    }

    pub fn control() -> Self {
        Self {
            updated: None,
            received: [false; 3],
            rates: DirectRates {
                rub_kzt: Some(Rate::new(5, 1)),
                usd_kzt: Some(Rate::new(500, 1)),
                usd_rub: Some(Rate::new(80, 1)),
            },
            control: true,
            suggest_manual: false,
        }
    }
}

pub fn start(control: bool) -> (SyncSender<()>, Receiver<Status>) {
    let (command, commands) = mpsc::sync_channel(1);
    let (send, results) = mpsc::channel();
    if control {
        let _ = send.send(Status::control());
        return (command, results);
    }
    thread::spawn(move || {
        let dir = crate::settings::directory().join("rates");
        let mut cache = RateCache::open(dir);
        let mut trigger = Refresh::Automatic;
        loop {
            let date = today();
            if cache.due(date, &trigger) {
                let _ = send.send(Status {
                    rates: cache.rates(date),
                    ..Default::default()
                });
                cache.refresh(date, trigger, Bank::fetch, |snapshot| {
                    let _ = send.send(Status::from_cache(snapshot, date));
                });
            }
            trigger = match commands.recv_timeout(Duration::from_secs(60)) {
                Ok(()) => Refresh::Command,
                Err(RecvTimeoutError::Timeout) => Refresh::Automatic,
                Err(RecvTimeoutError::Disconnected) => break,
            };
        }
    });
    (command, results)
}
