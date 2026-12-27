use pricelens::{Amount, Currency::*, DirectRates, Rate};

const RATES: DirectRates = DirectRates {
    rub_kzt: Some(Rate::new(5, 1)),
    usd_kzt: Some(Rate::new(500, 1)),
    usd_rub: Some(Rate::new(80, 1)),
};

#[test]
fn savings_are_converted_before_rounding_either_price() {
    for (currency, before, after, difference, expected) in [
        (KZT, 2_000_000, 1_500_000, 500_000, ["1 000,00 ₽", "$10.00"]),
        // $1.005 and $1.004875 display as $1.01 and $1.00.
        (RUB, 8040, 8039, 1, ["0,05 ₸", "< $0.01"]),
    ] {
        let price = |minor| Amount { currency, minor };
        let savings = price(before).savings(&price(after)).unwrap();
        assert_eq!(savings, price(difference));
        assert_eq!(RATES.equivalents(&savings, 2), expected);
    }
}

#[test]
fn equivalents_follow_direct_rates_in_display_order() {
    for (currency, minor, expected) in [
        (KZT, 1_000_000, ["2 000,00 ₽", "$20.00"]),
        (RUB, 80_000, ["4 000,00 ₸", "$10.00"]),
        (USD, 1_000, ["5 000,00 ₸", "800,00 ₽"]),
    ] {
        assert_eq!(RATES.equivalents(&Amount { minor, currency }, 2), expected);
    }
}

#[test]
fn positive_amounts_that_round_to_zero_show_the_smallest_display_unit() {
    for (minor, precision, expected) in [
        (100, 2, ["0,20 ₽", "< $0.01"]),
        (0, 2, ["0,00 ₽", "$0.00"]),
        (100, 3, ["0,200 ₽", "$0.002"]),
        (100, 0, ["< 1 ₽", "< $1"]),
        (250, 2, ["0,50 ₽", "$0.01"]),
        (49_999, 2, ["100,00 ₽", "$1.00"]),
    ] {
        let amount = Amount {
            minor,
            currency: KZT,
        };
        assert_eq!(RATES.equivalents(&amount, precision), expected);
    }
}

#[test]
fn unavailable_direct_rate_affects_only_its_own_equivalent_in_both_directions() {
    for usd_rub in [
        None,
        Some(Rate::new(0, 1)),
        Some(Rate::new(-80, 1)),
        Some(Rate::new(80, 0)),
    ] {
        let rates = DirectRates { usd_rub, ..RATES };
        let dollars = Amount {
            minor: 1000,
            currency: USD,
        };
        let rubles = Amount {
            minor: 80_000,
            currency: RUB,
        };
        assert_eq!(
            rates.equivalents(&dollars, 2),
            ["5 000,00 ₸", "Курс недоступен"]
        );
        assert_eq!(
            rates.equivalents(&rubles, 2),
            ["4 000,00 ₸", "Курс недоступен"]
        );
    }
}

#[test]
fn changing_rub_kzt_preserves_usd_rub_and_rounds_fractional_rates_only_at_display() {
    let rubles = Amount {
        minor: 30_000,
        currency: RUB,
    };
    assert_eq!(RATES.equivalents(&rubles, 2), ["1 500,00 ₸", "$3.75"]);
    let rates = DirectRates {
        rub_kzt: Some(Rate::new(51_234, 10_000)),
        ..RATES
    };
    assert_eq!(rates.equivalents(&rubles, 2), ["1 537,02 ₸", "$3.75"]);
    let tenge = Amount {
        minor: 153_702,
        currency: KZT,
    };
    assert_eq!(rates.equivalents(&tenge, 2), ["300,00 ₽", "$3.07"]);
}
