use crate::{rates, settings::Tooltip};

pub enum Role {
    Source,
    Equivalent,
    Notice,
}

fn notice(status: &rates::Status) -> Option<&'static str> {
    if status.control {
        Some("Контрольные курсы")
    } else if status.suggest_manual {
        Some("Нет курсов. Выберите «Ручной», введите курс и нажмите «Применить».")
    } else {
        None
    }
}

pub fn control_text(status: &rates::Status) -> String {
    let mut text = "Задержите указатель на сумме в Steam. Это окно можно свернуть.".to_owned();
    if let Some(message) = notice(status) {
        text.push_str("\r\n");
        text.push_str(message);
    }
    text
}

struct PriceLine<'a> {
    amount: pricelens::ExactAmount,
    warning: Option<&'a pricelens::Warning>,
    calculated: bool,
}

impl<'a> PriceLine<'a> {
    fn read(reading: &'a pricelens::Reading) -> Self {
        Self {
            amount: reading.amount.exact(),
            warning: reading.warning.as_ref(),
            calculated: false,
        }
    }
}

pub fn preview(
    style: Tooltip,
    currency: pricelens::Currency,
    discount: bool,
) -> Vec<(Role, String)> {
    use pricelens::Currency::*;
    let before = match currency {
        KZT => 2_000_000,
        RUB => 400_000,
        USD => 4_000,
    };
    let price = |minor| pricelens::Reading {
        amount: pricelens::Amount { minor, currency },
        warning: None,
    };
    let offer = if discount {
        pricelens::Offer::Discount {
            before: price(before),
            after: price(before * 3 / 4),
            savings: price(before / 4).amount,
        }
    } else {
        pricelens::Offer::Single(price(before))
    };
    offer_lines(&offer, &rates::Status::control(), style)
}

pub fn offer_lines(
    offer: &pricelens::Offer,
    status: &rates::Status,
    style: Tooltip,
) -> Vec<(Role, String)> {
    use pricelens::{Offer, PriceRole};
    let (before, after, savings) = match offer {
        Offer::Single(reading) => return lines(reading, status, style.precision),
        Offer::Recovered {
            reading,
            role,
            calculated,
            savings,
            ..
        } => {
            let known = PriceLine::read(reading);
            let estimate = PriceLine {
                amount: *calculated,
                warning: None,
                calculated: true,
            };
            match role {
                PriceRole::Before => (known, estimate, *savings),
                PriceRole::After => (estimate, known, *savings),
            }
        }
        Offer::Discount {
            before,
            after,
            savings,
        } => (
            PriceLine::read(before),
            PriceLine::read(after),
            savings.exact(),
        ),
    };
    let mut result = Vec::new();
    for (
        title,
        PriceLine {
            amount,
            warning,
            calculated,
        },
    ) in [
        ("До скидки", before),
        ("Со скидкой", after),
        (
            "Экономия",
            PriceLine {
                amount: savings,
                warning: None,
                calculated: false,
            },
        ),
    ]
    .into_iter()
    .take(if style.savings { 3 } else { 2 })
    {
        let mark = if calculated {
            " (расчётная)"
        } else {
            ""
        };
        result.push((
            Role::Source,
            format!("{title}{mark}  {}", amount.formatted(style.precision)),
        ));
        if let Some(warning) = warning {
            result.push((Role::Notice, warning.to_string()));
        }
        equivalents(&mut result, amount, status, style.precision);
    }
    finish(result, status)
}

pub fn lines(
    reading: &pricelens::Reading,
    status: &rates::Status,
    precision: u8,
) -> Vec<(Role, String)> {
    let mut source = reading.amount.formatted(precision);
    if let Some(warning) = &reading.warning {
        source.push_str(&format!("  {warning}"));
    }
    let mut result = vec![(Role::Source, source)];
    equivalents(&mut result, reading.amount.exact(), status, precision);
    finish(result, status)
}

fn equivalents(
    lines: &mut Vec<(Role, String)>,
    amount: pricelens::ExactAmount,
    status: &rates::Status,
    precision: u8,
) {
    for (currency, line) in status.rates.exact_lines(amount, precision) {
        lines.push((Role::Equivalent, format!("{currency:?}  {line}")));
    }
}

fn finish(mut lines: Vec<(Role, String)>, status: &rates::Status) -> Vec<(Role, String)> {
    if let Some(message) = notice(status) {
        lines.push((Role::Notice, message.to_owned()));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rates::NBK_USD;
    use pricelens::{Amount, Currency, Rate, Reading, Warning};

    #[test]
    fn preview_uses_direct_control_rates_for_each_source() {
        for (currency, source, first, second, sale, sale_lines, saving, saving_lines) in [
            (
                Currency::KZT,
                "20 000,00 ₸",
                "RUB  4 000,00 ₽",
                "USD  $40.00",
                "15 000,00 ₸",
                ["RUB  3 000,00 ₽", "USD  $30.00"],
                "5 000,00 ₸",
                ["RUB  1 000,00 ₽", "USD  $10.00"],
            ),
            (
                Currency::RUB,
                "4 000,00 ₽",
                "KZT  20 000,00 ₸",
                "USD  $50.00",
                "3 000,00 ₽",
                ["KZT  15 000,00 ₸", "USD  $37.50"],
                "1 000,00 ₽",
                ["KZT  5 000,00 ₸", "USD  $12.50"],
            ),
            (
                Currency::USD,
                "$40.00",
                "KZT  20 000,00 ₸",
                "RUB  3 200,00 ₽",
                "$30.00",
                ["KZT  15 000,00 ₸", "RUB  2 400,00 ₽"],
                "$10.00",
                ["KZT  5 000,00 ₸", "RUB  800,00 ₽"],
            ),
        ] {
            let rows = |discount, savings| {
                preview(
                    Tooltip {
                        savings,
                        ..Tooltip::default()
                    },
                    currency,
                    discount,
                )
                .into_iter()
                .map(|(_, text)| text)
                .collect::<Vec<_>>()
            };
            assert_eq!(
                rows(false, true),
                [source, first, second, "Контрольные курсы"]
            );
            let full = rows(true, true);
            assert_eq!(full[0], format!("До скидки  {source}"));
            assert_eq!(&full[1..3], &[first, second]);
            assert_eq!(full[3], format!("Со скидкой  {sale}"));
            assert_eq!(full[4..6], sale_lines);
            assert_eq!(full[6], format!("Экономия  {saving}"));
            assert_eq!(full[7..9], saving_lines);
            let compact = rows(true, false);
            assert_eq!(compact.len(), 7);
            assert_eq!(&compact[..6], &full[..6]);
        }
    }

    #[test]
    fn only_the_missing_price_is_marked_as_calculated() {
        use pricelens::PriceRole::*;
        for (role, minor, before, after) in [
            (
                After,
                1_500_000,
                "До скидки (расчётная)  20 000,00 ₸",
                "Со скидкой  15 000,00 ₸",
            ),
            (
                Before,
                2_000_000,
                "До скидки  20 000,00 ₸",
                "Со скидкой (расчётная)  15 000,00 ₸",
            ),
        ] {
            let offer = pricelens::Offer::from_percent(kzt(minor), role, 25);
            let text = offer_lines(&offer, &rates::Status::control(), Tooltip::default());
            assert_eq!(text[0].1, before);
            assert_eq!(text[3].1, after);
            assert_eq!(text[6].1, "Экономия  5 000,00 ₸");
            assert_eq!(text[7].1, "RUB  1 000,00 ₽");
            assert_eq!(text[8].1, "USD  $10.00");
        }
    }

    #[test]
    fn full_discount_only_works_forward_and_invalid_percentages_are_ignored() {
        use pricelens::{Offer, PriceRole::*};
        for percent in [0, 100, 101] {
            assert_eq!(
                Offer::from_percent(kzt(0), After, percent),
                Offer::Single(kzt(0))
            );
        }
        let offer = Offer::from_percent(kzt(100), Before, 100);
        let text = offer_lines(&offer, &rates::Status::control(), Tooltip::default());
        assert_eq!(text[3].1, "Со скидкой (расчётная)  0,00 ₸");
        assert_eq!(text[6].1, "Экономия  1,00 ₸");
    }

    #[test]
    fn savings_keep_fractions_of_a_cent_until_display() {
        use pricelens::{Offer, PriceRole::*};
        for (role, expected) in [(Before, "KZT  1,25 ₸"), (After, "KZT  1,67 ₸")] {
            let cent = Reading {
                amount: Amount {
                    minor: 1,
                    currency: Currency::USD,
                },
                warning: None,
            };
            let offer = Offer::from_percent(cent, role, 25);
            let text = offer_lines(&offer, &rates::Status::control(), Tooltip::default());
            assert_eq!(text[6].1, "Экономия  < $0.01");
            assert_eq!(text[7].1, expected);
        }
    }

    #[test]
    fn precision_changes_the_threshold_without_rounding_savings_before_conversion() {
        let cent = Reading {
            amount: Amount {
                minor: 1,
                currency: Currency::USD,
            },
            warning: None,
        };
        let offer = pricelens::Offer::from_percent(cent, pricelens::PriceRole::Before, 25);
        for (precision, source, equivalent) in [
            (1, "< $0.1", "1,3 ₸"),
            (2, "< $0.01", "1,25 ₸"),
            (3, "$0.003", "1,250 ₸"),
        ] {
            let style = crate::settings::Tooltip {
                precision,
                ..Default::default()
            };
            let rows = offer_lines(&offer, &rates::Status::control(), style);
            assert_eq!(rows[6].1, format!("Экономия  {source}"));
            assert_eq!(rows[7].1, format!("KZT  {equivalent}"));
            let single = offer_lines(
                &pricelens::Offer::Single(kzt(100)),
                &rates::Status::control(),
                style,
            );
            assert_eq!(
                single[2].1,
                match precision {
                    1 => "USD  < $0.1",
                    2 => "USD  < $0.01",
                    _ => "USD  $0.002",
                }
            );
        }
    }

    fn kzt(minor: u64) -> Reading {
        Reading {
            amount: Amount {
                minor,
                currency: Currency::KZT,
            },
            warning: None,
        }
    }

    fn doubtful_ten_usd() -> Reading {
        Reading {
            amount: Amount {
                minor: 1000,
                currency: Currency::USD,
            },
            warning: Some(Warning::FaintDigit),
        }
    }

    fn visible_text(reading: &Reading, status: &rates::Status) -> String {
        lines(reading, status, 2)
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    #[test]
    fn discount_shows_all_three_amounts_and_their_equivalents() {
        let offer = pricelens::Offer::Discount {
            before: kzt(2_000_000),
            after: kzt(1_500_000),
            savings: kzt(500_000).amount,
        };
        let compact = offer_lines(
            &offer,
            &rates::Status::control(),
            Tooltip {
                savings: false,
                ..Default::default()
            },
        );
        assert_eq!(compact.len(), 7);
        assert_eq!(compact[6].1, "Контрольные курсы");
        let text: Vec<_> = offer_lines(&offer, &rates::Status::control(), Tooltip::default())
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert!(compact[..6].iter().map(|row| &row.1).eq(&text[..6]));
        assert_eq!(
            text,
            [
                "До скидки  20 000,00 ₸",
                "RUB  4 000,00 ₽",
                "USD  $40.00",
                "Со скидкой  15 000,00 ₸",
                "RUB  3 000,00 ₽",
                "USD  $30.00",
                "Экономия  5 000,00 ₸",
                "RUB  1 000,00 ₽",
                "USD  $10.00",
                "Контрольные курсы",
            ]
        );
    }

    #[test]
    fn verification_shows_source_and_both_equivalents_as_control_rates() {
        let (_, updates) = rates::start(true);
        let status = updates.try_recv().unwrap();
        for (currency, minor, expected) in [
            (
                Currency::KZT,
                1_000_000,
                "10 000,00 ₸\r\nRUB  2 000,00 ₽\r\nUSD  $20.00",
            ),
            (
                Currency::RUB,
                80_000,
                "800,00 ₽\r\nKZT  4 000,00 ₸\r\nUSD  $10.00",
            ),
            (
                Currency::USD,
                1_000,
                "$10.00\r\nKZT  5 000,00 ₸\r\nRUB  800,00 ₽",
            ),
        ] {
            let reading = Reading {
                amount: Amount { minor, currency },
                warning: None,
            };
            assert_eq!(
                visible_text(&reading, &status),
                format!("{expected}\r\nКонтрольные курсы")
            );
        }
    }

    #[test]
    fn keeps_warning_and_target_currency_when_one_direct_rate_is_missing() {
        let reading = doubtful_ten_usd();
        let mut status = rates::Status::default();
        status.rates.usd_kzt = Some(Rate::new(500, 1));
        let first = "$10.00  ⚠ Проверьте сумму (бледная цифра)\r\nKZT  5 000,00 ₸";
        assert_eq!(
            visible_text(&reading, &status),
            format!("{first}\r\nRUB  Курс недоступен")
        );
        status.rates.usd_rub = Some(Rate::new(80, 1));
        assert_eq!(
            visible_text(&reading, &status),
            format!("{first}\r\nRUB  800,00 ₽")
        );
    }

    #[test]
    fn new_day_warns_about_cached_rate_before_network_reply_even_with_missing_pair() {
        use chrono::NaiveDate;
        use pricelens::{Bank, RateCache, Refresh};
        use std::sync::atomic::{AtomicBool, Ordering};

        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let dir = std::env::temp_dir().join(format!("pricelens-tooltip-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut cache = RateCache::open(dir.clone());
        cache.refresh(
            day(24),
            Refresh::Automatic,
            |bank| match bank {
                Bank::Nbk => Some(NBK_USD.to_vec()),
                Bank::Cbr => None,
            },
            |_| {},
        );
        let reading = doubtful_ten_usd();
        let started = AtomicBool::new(false);
        let mut before_fetch = None;
        cache.refresh(
            day(25),
            Refresh::Automatic,
            |_| {
                started.store(true, Ordering::SeqCst);
                None
            },
            |snapshot| {
                if !started.load(Ordering::SeqCst) {
                    let status = rates::Status::from_cache(snapshot, day(25));
                    before_fetch = Some(visible_text(&reading, &status));
                }
            },
        );
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            before_fetch.as_deref(),
            Some(concat!(
                "$10.00  ⚠ Проверьте сумму (бледная цифра)\r\n",
                "KZT  5 100,00 ₸ (НБК, 21.12.2026) ⚠ Курс старше трёх дней\r\n",
                "RUB  Курс недоступен"
            ))
        );
    }

    #[test]
    fn official_rate_distinguishes_a_tiny_equivalent_from_zero() {
        let status = rates::Status {
            rates: pricelens::DirectRates::from_nbk_rss(NBK_USD),
            ..Default::default()
        };
        for (minor, expected) in [
            (100, "1,00 ₸\r\nRUB  Курс недоступен\r\nUSD  < $0.01"),
            (0, "0,00 ₸\r\nRUB  Курс недоступен\r\nUSD  $0.00"),
        ] {
            let reading = Reading {
                amount: Amount {
                    minor,
                    currency: Currency::KZT,
                },
                warning: None,
            };
            assert_eq!(
                visible_text(&reading, &status),
                format!("{expected} (НБК, 21.12.2026)")
            );
        }
    }

    #[test]
    fn disabling_manual_rates_restores_partial_reload_and_stale_warning() {
        use pricelens::{Bank, RateCache, Refresh};
        let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let dir = std::env::temp_dir().join(format!("pricelens-switch-{}", std::process::id()));
        let mut cache = RateCache::open(dir.clone());
        cache.refresh(
            day(25),
            Refresh::Command,
            |bank| match bank {
                Bank::Nbk => Some(NBK_USD.to_vec()),
                Bank::Cbr => None,
            },
            |_| {},
        );
        let status = rates::Status::from_cache(&cache, day(25));
        let mut manual = rates::Status::control().rates;
        let reading = doubtful_ten_usd();
        let text = visible_text(&reading, &status.effective(manual));
        assert!(text.contains("5 000,00 ₸") && text.contains("800,00 ₽"));
        manual.usd_kzt = None;
        let mixed = status.effective(manual);
        assert_eq!(
            mixed.rate_rows()[1],
            "510 • НБК, 21.12.2026 • старше трёх дней"
        );
        assert_eq!(mixed.rate_rows()[2], "80 • Ручной");
        assert!(visible_text(&reading, &mixed).contains("800,00 ₽"));
        cache.refresh(day(25), Refresh::Command, |_| None, |_| {});
        let offline = rates::Status::from_cache(&cache, day(25)).effective(manual);
        assert_eq!(
            offline.rate_rows()[1],
            "510 • НБК, 21.12.2026 • из кеша, старше 3 дней"
        );
        assert_eq!(offline.rate_rows()[2], "80 • Ручной");
        manual.usd_rub = None;
        assert!(visible_text(&reading, &status.effective(manual)).contains("RUB  Курс недоступен"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn suggests_manual_entry_only_after_unsuccessful_startup() {
        let mut status = rates::Status::default();
        assert!(!control_text(&status).contains("Ручной"));
        status.suggest_manual = true;
        assert!(
            control_text(&status)
                .contains("Нет курсов. Выберите «Ручной», введите курс и нажмите «Применить».")
        );
    }
}
