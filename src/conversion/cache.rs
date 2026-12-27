use super::{DirectRates, Rate};
use crate::Bank;
use chrono::NaiveDate;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub enum Refresh {
    Automatic,
    Command,
}

pub struct RateCache {
    dir: PathBuf,
    rates: DirectRates,
    attempted: Option<NaiveDate>,
    received: [bool; 3],
}

impl DirectRates {
    /// Bank for each pair in the same order as DirectRates::values.
    pub const BANKS: [Bank; 3] = [Bank::Nbk, Bank::Nbk, Bank::Cbr];

    fn pairs(&mut self) -> [(&'static str, Bank, &mut Option<Rate>); 3] {
        let [rub_kzt, usd_kzt, usd_rub] = Self::BANKS;
        [
            ("RUB-KZT", rub_kzt, &mut self.rub_kzt),
            ("USD-KZT", usd_kzt, &mut self.usd_kzt),
            ("USD-RUB", usd_rub, &mut self.usd_rub),
        ]
    }
}

impl RateCache {
    pub fn open(dir: PathBuf) -> Self {
        let mut rates = DirectRates::default();
        for (pair, bank, rate) in rates.pairs() {
            *rate = load(&dir.join(pair), bank);
        }
        Self {
            dir,
            rates,
            attempted: None,
            received: [false; 3],
        }
    }

    pub fn rates(&self, today: NaiveDate) -> DirectRates {
        let mut rates = self.rates;
        for rate in [&mut rates.rub_kzt, &mut rates.usd_kzt, &mut rates.usd_rub]
            .into_iter()
            .flatten()
        {
            rate.stale = rate
                .publication
                .is_some_and(|(_, date)| (today - date).num_days() > 3);
        }
        rates
    }

    /// True once the pair's bank request finishes, including failed requests.
    pub fn received_pairs(&self) -> [bool; 3] {
        self.received
    }

    pub fn suggest_manual_entry(&self) -> bool {
        self.attempted.is_some() && self.rates.is_empty()
    }

    pub fn updated_pairs(&self) -> usize {
        self.rates
            .values()
            .into_iter()
            .flatten()
            .filter(|r| !r.cached)
            .count()
    }

    pub fn due(&self, today: NaiveDate, trigger: &Refresh) -> bool {
        matches!(trigger, Refresh::Command) || self.attempted != Some(today)
    }

    pub fn refresh(
        &mut self,
        today: NaiveDate,
        trigger: Refresh,
        fetch: impl Fn(Bank) -> Option<Vec<u8>> + Sync,
        mut publish: impl FnMut(&Self),
    ) {
        if !self.due(today, &trigger) {
            return;
        }
        // Only accepted bank responses clear the cached flag for their own pair.
        for (_, _, current) in self.rates.pairs() {
            if let Some(rate) = current {
                rate.cached = true;
            }
        }
        // A cached rate may have crossed the three-day boundary while Steam was open.
        // Startup already shows the cache before the first refresh.
        self.received = [false; 3];
        if self.attempted.is_some_and(|date| date != today) && !self.rates.is_empty() {
            publish(self);
        }
        std::thread::scope(|scope| {
            let (send, replies) = std::sync::mpsc::channel();
            let fetch = &fetch;
            for bank in [Bank::Nbk, Bank::Cbr] {
                let send = send.clone();
                scope.spawn(move || {
                    let _ = send.send((bank, fetch(bank)));
                });
            }
            drop(send);
            for (bank, response) in replies {
                if let Some(bytes) = response {
                    self.update(bank.parse_rates(&bytes));
                }
                for (received, source) in self.received.iter_mut().zip(DirectRates::BANKS) {
                    *received |= source == bank;
                }
                if self.received != [true; 3] {
                    publish(self);
                }
            }
        });
        self.attempted = Some(today);
        publish(self);
    }

    fn update(&mut self, mut incoming: DirectRates) {
        for ((pair, _, current), (_, _, new)) in
            self.rates.pairs().into_iter().zip(incoming.pairs())
        {
            let Some(rate) = *new else { continue };
            let Some((bank, date)) = rate.publication else {
                continue;
            };
            if current
                .and_then(|r| r.publication)
                .is_some_and(|(_, old)| old > date)
            {
                continue;
            }
            *current = Some(rate);
            save(&self.dir, pair, bank, date, rate);
        }
    }
}

fn save(dir: &Path, pair: &str, bank: Bank, date: NaiveDate, rate: Rate) {
    // Keep the last complete record if writing the replacement fails.
    let temp = dir.join(format!("{pair}.{}.tmp", std::process::id()));
    let bank = bank.name();
    let record = format!("{bank}\t{date}\t{}\t{}\n", rate.numerator, rate.denominator);
    let _ = fs::create_dir_all(dir)
        .and_then(|_| fs::write(&temp, record))
        .and_then(|_| fs::rename(temp, dir.join(pair)));
}

fn load(path: &Path, bank: Bank) -> Option<Rate> {
    let record = fs::read_to_string(path).ok()?;
    let mut fields = record.strip_suffix('\n')?.split('\t');
    if fields.next()? != bank.name() {
        return None;
    }
    let date = fields.next()?.parse().ok()?;
    let n = fields.next()?.parse().ok()?;
    let d = fields.next()?.parse().ok()?;
    (n > 0 && d > 0 && fields.next().is_none()).then(|| {
        let mut rate = Rate::new(n, d).published(bank, date);
        rate.cached = true;
        rate
    })
}
