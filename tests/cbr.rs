use pricelens::{Amount, Currency::*, DirectRates, Rate};

const FEED: &str = r#"<?xml version="1.0" encoding="windows-1251"?>
<ValCurs Date="29.02.2024" name="Foreign Currency Market">
    <Valute ID="R01239"><CharCode>EUR</CharCode><Nominal>1</Nominal><Value>95,0000</Value></Valute>
    <Valute ID="R01235"><CharCode>USD</CharCode><Nominal>10</Nominal><Value>801,2340</Value></Valute>
</ValCurs>"#;

fn rates(xml: &str) -> DirectRates {
    DirectRates {
        usd_rub: Rate::from_cbr_daily(xml.as_bytes()),
        usd_kzt: Some(Rate::new(500, 1)),
        rub_kzt: Some(Rate::new(5, 1)),
    }
}

#[test]
fn both_directions_use_the_same_official_rate_even_when_kzt_implies_100_rub_per_usd() {
    let rates = rates(FEED);
    for (currency, minor, expected) in [
        (
            USD,
            1_000,
            ["5 000,00 ₸", "801,23 ₽ (Банк России, 29.02.2024)"],
        ),
        (
            RUB,
            80_123,
            ["4 006,15 ₸", "$10.00 (Банк России, 29.02.2024)"],
        ),
    ] {
        assert_eq!(rates.equivalents(&Amount { currency, minor }, 2), expected);
    }
}

#[test]
fn missing_or_invalid_usd_record_never_falls_back_to_kzt() {
    for (old, bad) in [
        ("USD", "CAD"),
        ("29.02.2024", "29.02.2023"),
        ("29.02.2024", "unknown"),
        ("29.02.2024", "29.02.24"),
        ("<Nominal>10", "<Nominal>0"),
        ("<Nominal>10", "<Nominal>many"),
        ("801,2340", "0"),
        ("801,2340", "-1"),
        ("801,2340", "NaN"),
        ("801,2340", "+,5"),
        ("801,2340", "80,1,2"),
        ("801,2340", "80<bad/>1"),
        ("801,2340", "999999999999999999999"),
        ("ValCurs", "Other"),
        ("EUR", "USD"),
        ("</ValCurs>", ""),
    ] {
        let rates = rates(&FEED.replace(old, bad));
        for (currency, minor, kzt) in [(USD, 1_000, "5 000,00 ₸"), (RUB, 80_000, "4 000,00 ₸")]
        {
            assert_eq!(
                rates.equivalents(&Amount { currency, minor }, 2),
                [kzt, "Курс недоступен"],
                "{old} -> {bad}"
            );
        }
    }
}
