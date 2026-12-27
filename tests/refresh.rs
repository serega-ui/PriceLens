use chrono::NaiveDate;
use pricelens::{Amount, Bank, Currency::USD, RateCache, Refresh};

const TEN: Amount = Amount {
    minor: 1000,
    currency: USD,
};
fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
}

fn quotes(bank: Bank) -> Option<Vec<u8>> {
    Some(match bank {
        Bank::Nbk => "<rss><item><title>USD</title><description>500</description><quant>1</quant><pubDate>21.12.2026</pubDate></item><item><title>RUB</title><description>5</description><quant>1</quant><pubDate>21.12.2026</pubDate></item></rss>",
        Bank::Cbr => r#"<ValCurs Date="22.12.2026"><Valute><CharCode>USD</CharCode><Value>80,00</Value><Nominal>1</Nominal></Valute></ValCurs>"#,
    }.as_bytes().to_vec())
}

fn directory(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pricelens-{name}-{}-{:?}",
        std::process::id(),
        std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn offline_restart_keeps_direct_rates_and_publications() {
    let dir = directory("restart");
    let mut cache = RateCache::open(dir.clone());
    cache.refresh(day(22), Refresh::Automatic, quotes, |_| {});
    let mut restarted = RateCache::open(dir.clone());
    restarted.refresh(day(23), Refresh::Automatic, |_| None, |_| {});
    assert_eq!(
        restarted.rates(day(23)).equivalents(&TEN, 2),
        [
            "5 000,00 ₸ (НБК, 21.12.2026)",
            "800,00 ₽ (Банк России, 22.12.2026)"
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn startup_daily_and_command_retry_after_offline_start() {
    let dir = directory("schedule");
    let mut cache = RateCache::open(dir.clone());
    cache.refresh(day(22), Refresh::Automatic, |_| None, |_| {});
    assert!(cache.suggest_manual_entry());
    assert_eq!(cache.updated_pairs(), 0);
    cache.refresh(
        day(22),
        Refresh::Automatic,
        |_| panic!("already tried today"),
        |_| {},
    );
    cache.refresh(
        day(22),
        Refresh::Command,
        |bank| match bank {
            Bank::Nbk => quotes(bank),
            Bank::Cbr => None,
        },
        |_| {},
    );
    assert!(!cache.suggest_manual_entry());
    assert_eq!(cache.updated_pairs(), 2);
    assert_eq!(
        cache.rates(day(22)).equivalents(&TEN, 2),
        ["5 000,00 ₸ (НБК, 21.12.2026)", "Курс недоступен"]
    );
    cache.refresh(day(23), Refresh::Automatic, quotes, |_| {});
    assert_eq!(
        cache.rates(day(23)).equivalents(&TEN, 2)[1],
        "800,00 ₽ (Банк России, 22.12.2026)"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn partial_refresh_rejects_invalid_and_older_quotes_and_warns_only_after_three_days() {
    let dir = directory("partial");
    let mut cache = RateCache::open(dir.clone());
    cache.refresh(day(24), Refresh::Automatic, quotes, |_| {});
    assert_eq!(
        cache.rates(day(24)).equivalents(&TEN, 2)[0],
        "5 000,00 ₸ (НБК, 21.12.2026)"
    );
    cache.refresh(
        day(25),
        Refresh::Automatic,
        |bank| {
            let xml = String::from_utf8(quotes(bank)?).unwrap();
            Some(
                match bank {
                    Bank::Nbk => xml
                        .replace(">500<", ">0<")
                        .replace(">5<", ">6<")
                        .replace("21.12", "25.12"),
                    Bank::Cbr => xml.replace("22.12", "20.12").replace("80,00", "75,00"),
                }
                .into_bytes(),
            )
        },
        |_| {},
    );
    assert!(!cache.rates(day(25)).rub_kzt.unwrap().cached());
    assert!(cache.rates(day(25)).usd_rub.unwrap().cached());
    let mut restarted = RateCache::open(dir.clone());
    restarted.refresh(day(25), Refresh::Automatic, |_| None, |_| {});
    let rates = restarted.rates(day(25));
    assert_eq!(
        rates.equivalents(&TEN, 2),
        [
            "5 000,00 ₸ (НБК, 21.12.2026) ⚠ Курс старше трёх дней",
            "800,00 ₽ (Банк России, 22.12.2026)"
        ]
    );
    let rub = Amount {
        currency: pricelens::Currency::RUB,
        minor: 100,
    };
    assert_eq!(rates.equivalents(&rub, 2)[0], "6,00 ₸ (НБК, 25.12.2026)");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn first_response_is_visible_and_persisted_while_other_bank_is_waiting() {
    use std::{sync::mpsc, time::Duration};
    let dir = directory("independent");
    let mut cache = RateCache::open(dir.clone());
    let (release, wait) = mpsc::channel();
    let wait = std::sync::Mutex::new(wait);
    cache.refresh(
        day(22),
        Refresh::Automatic,
        |bank| {
            if matches!(bank, Bank::Nbk) {
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap();
            }
            quotes(bank)
        },
        |snapshot| {
            let lines = snapshot.rates(day(22)).equivalents(&TEN, 2);
            if lines[0] == "Курс недоступен" {
                assert_eq!(lines[1], "800,00 ₽ (Банк России, 22.12.2026)");
                assert_eq!(
                    RateCache::open(dir.clone())
                        .rates(day(22))
                        .equivalents(&TEN, 2),
                    lines
                );
                release.send(()).unwrap();
            }
        },
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn offline_restart_rejects_wrong_bank_only_for_the_affected_pair() {
    let dir = directory("wrong-bank");
    RateCache::open(dir.clone()).refresh(day(22), Refresh::Automatic, quotes, |_| {});
    std::fs::write(dir.join("USD-RUB"), "НБК\t2026-12-22\t80\t1\n").unwrap();

    let mut restarted = RateCache::open(dir.clone());
    restarted.refresh(day(22), Refresh::Automatic, |_| None, |_| {});
    let rates = restarted.rates(day(22));
    assert_eq!(
        rates.equivalents(&TEN, 2),
        ["5 000,00 ₸ (НБК, 21.12.2026)", "Курс недоступен"]
    );
    let rub = Amount {
        minor: 100,
        currency: pricelens::Currency::RUB,
    };
    assert_eq!(
        rates.equivalents(&rub, 2),
        ["5,00 ₸ (НБК, 21.12.2026)", "Курс недоступен"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}
