use pricelens::{Amount, Currency::*, DirectRates};

const FEED: &str = r#"<rss version="2.0"><channel>
    <title>Official exchange rates</title>
    <item><title>USD</title><pubDate>01.03.2024</pubDate>
        <description>500.00</description><quant>1</quant></item>
    <item><title>RUB</title><pubDate>29.02.2024</pubDate>
        <description>50.00</description><quant>10</quant></item>
</channel></rss>"#;

#[test]
fn official_rates_use_each_nominal_and_effective_date_in_both_directions() {
    let rates = DirectRates::from_nbk_rss(FEED.as_bytes());
    for (currency, minor, expected) in [
        (
            KZT,
            1_000_000,
            ["2 000,00 ₽ (НБК, 29.02.2024)", "$20.00 (НБК, 01.03.2024)"],
        ),
        (
            RUB,
            80_000,
            ["4 000,00 ₸ (НБК, 29.02.2024)", "Курс недоступен"],
        ),
        (
            USD,
            1_000,
            ["5 000,00 ₸ (НБК, 01.03.2024)", "Курс недоступен"],
        ),
    ] {
        assert_eq!(rates.equivalents(&Amount { currency, minor }, 2), expected);
    }
}

#[test]
fn broken_official_rub_rate_leaves_only_the_dollar_equivalent_and_its_source() {
    let source = Amount {
        currency: KZT,
        minor: 1_000_000,
    };
    for (old, bad) in [
        ("50.00", "0"),
        ("50.00", "-1"),
        ("50.00", "NaN"),
        ("50.00", "5."),
        ("50.00", "5.0.0"),
        ("50.00", "999999999999999999999"),
        ("<quant>10", "<quant>0"),
        ("<quant>10", "<quant>-10"),
        ("<quant>10", "<quant>ten"),
        ("29.02.2024", "29.02.2023"),
        ("<pubDate>29.02.2024</pubDate>", ""),
    ] {
        let rates = DirectRates::from_nbk_rss(FEED.replace(old, bad).as_bytes());
        assert_eq!(
            rates.equivalents(&source, 2),
            ["Курс недоступен", "$20.00 (НБК, 01.03.2024)"],
            "{bad}"
        );
    }
}

#[test]
fn damaged_dollar_item_does_not_hide_the_official_rub_rate() {
    let source = Amount {
        currency: KZT,
        minor: 1_000_000,
    };
    for bad in ["500<bad/>.00", "500</wrong>", "500 &"] {
        let rates = DirectRates::from_nbk_rss(FEED.replace("500.00", bad).as_bytes());
        assert_eq!(
            rates.equivalents(&source, 2),
            ["2 000,00 ₽ (НБК, 29.02.2024)", "Курс недоступен"],
            "{bad}"
        );
    }
}

#[test]
fn unreadable_bytes_only_affect_the_damaged_official_rate() {
    let mut bytes = FEED.as_bytes().to_vec();
    bytes[FEED.find("500.00").unwrap()] = 0xff;
    let rates = DirectRates::from_nbk_rss(&bytes);
    let source = Amount {
        currency: KZT,
        minor: 1_000_000,
    };
    assert_eq!(
        rates.equivalents(&source, 2),
        ["2 000,00 ₽ (НБК, 29.02.2024)", "Курс недоступен"]
    );
}
