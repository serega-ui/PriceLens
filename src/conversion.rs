pub mod cache;

use crate::{
    Amount,
    Currency::{self, *},
};

/// Exact fraction of a read amount, retained through currency conversion.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct ExactAmount {
    minor: u64,
    currency: Currency,
    factor: u8,
    divisor: u8,
}

impl ExactAmount {
    pub fn formatted(self, precision: u8) -> String {
        self.convert(1, 1, self.currency, precision)
    }

    fn convert(self, n: u128, d: u128, currency: Currency, precision: u8) -> String {
        // Split before scaling: minor * rate fits in u128, but multiplying
        // that product by the percentage numerator can overflow.
        let n = u128::from(self.minor) * n;
        let d = 100 * d * u128::from(self.divisor);
        let factor = u128::from(self.factor);
        display(n / d * factor, n % d * factor, d, currency, precision)
    }
}

impl Amount {
    pub(crate) fn share(&self, factor: u8, divisor: u8) -> ExactAmount {
        ExactAmount {
            minor: self.minor,
            currency: self.currency,
            factor,
            divisor,
        }
    }

    pub fn exact(&self) -> ExactAmount {
        self.share(1, 1)
    }

    pub fn formatted(&self, precision: u8) -> String {
        self.exact().formatted(precision)
    }

    pub fn savings(&self, discounted: &Self) -> Option<Self> {
        (self.currency == discounted.currency && self.minor > discounted.minor).then(|| Self {
            minor: self.minor - discounted.minor,
            currency: self.currency,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Rate {
    numerator: i64,
    denominator: u32,
    publication: Option<(crate::Bank, chrono::NaiveDate)>,
    stale: bool,
    cached: bool,
}

impl Rate {
    pub fn cached(self) -> bool {
        self.cached
    }

    pub fn source(self) -> Option<String> {
        self.publication
            .map(|(bank, date)| format!("{}, {}", bank.name(), date.format("%d.%m.%Y")))
    }

    pub fn stale(self) -> bool {
        self.stale
    }

    pub fn decimal(self) -> String {
        if self.denominator == 0 || self.numerator <= 0 {
            return "Курс недоступен".into();
        }
        let d = i64::from(self.denominator);
        let mut text = (self.numerator / d).to_string();
        let mut remainder = self.numerator % d;
        if remainder != 0 {
            text.push(',');
            for _ in 0..10 {
                remainder *= 10;
                text.push(char::from(b'0' + (remainder / d) as u8));
                remainder %= d;
                if remainder == 0 {
                    return text;
                }
            }
            text.push('…');
        }
        text
    }

    /// Units of the second currency per unit of the first, e.g. 523/100 for 5.23.
    pub const fn new(numerator: i64, denominator: u32) -> Self {
        Self {
            numerator,
            denominator,
            publication: None,
            stale: false,
            cached: false,
        }
    }

    pub(crate) fn published(mut self, bank: crate::Bank, date: chrono::NaiveDate) -> Self {
        self.publication = Some((bank, date));
        self
    }
}

#[derive(Clone, Copy, Default)]
pub struct DirectRates {
    pub rub_kzt: Option<Rate>,
    pub usd_kzt: Option<Rate>,
    pub usd_rub: Option<Rate>,
}

enum Direction {
    Direct,
    Inverse,
}

impl DirectRates {
    /// Settings file and form order: RUB/KZT, USD/KZT, USD/RUB.
    pub fn values(self) -> [Option<Rate>; 3] {
        [self.rub_kzt, self.usd_kzt, self.usd_rub]
    }

    pub fn from_values([rub_kzt, usd_kzt, usd_rub]: [Option<Rate>; 3]) -> Self {
        Self {
            rub_kzt,
            usd_kzt,
            usd_rub,
        }
    }

    pub fn with_manual(self, manual: Self) -> Self {
        Self {
            rub_kzt: manual.rub_kzt.or(self.rub_kzt),
            usd_kzt: manual.usd_kzt.or(self.usd_kzt),
            usd_rub: manual.usd_rub.or(self.usd_rub),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.values().iter().all(Option::is_none)
    }

    /// Returns the other two currencies in KZT, RUB, USD order.
    /// Rounds half up at the requested number of decimal places.
    /// Missing, non-positive or undefined rates affect only their own line.
    pub fn equivalents(&self, source: &Amount, precision: u8) -> [String; 2] {
        self.lines(source, precision).map(|(_, text)| text)
    }

    pub fn lines(&self, source: &Amount, precision: u8) -> [(Currency, String); 2] {
        self.exact_lines(source.exact(), precision)
    }

    pub fn exact_lines(&self, source: ExactAmount, precision: u8) -> [(Currency, String); 2] {
        use Direction::{Direct, Inverse};

        let convert = |rate: Option<Rate>, target: Currency, direction: Direction| {
            let Some(rate) = rate.filter(|r| r.numerator > 0 && r.denominator > 0) else {
                return (target, "Курс недоступен".to_owned());
            };
            let (mut n, mut d) = (rate.numerator as u128, u128::from(rate.denominator));
            if let Inverse = direction {
                std::mem::swap(&mut n, &mut d);
            }
            let mut line = source.convert(n, d, target, precision);
            if let Some(source) = rate.source() {
                line.push_str(&format!(" ({source})"));
                if rate.stale {
                    line.push_str(" ⚠ Курс старше трёх дней");
                }
            }
            (target, line)
        };
        match source.currency {
            KZT => [
                convert(self.rub_kzt, RUB, Inverse),
                convert(self.usd_kzt, USD, Inverse),
            ],
            RUB => [
                convert(self.rub_kzt, KZT, Direct),
                convert(self.usd_rub, USD, Inverse),
            ],
            USD => [
                convert(self.usd_kzt, KZT, Direct),
                convert(self.usd_rub, RUB, Direct),
            ],
        }
    }
}

fn display(base: u128, n: u128, d: u128, currency: Currency, precision: u8) -> String {
    // Long division keeps the exact remainder without scaling the amount by 10^precision.
    let mut whole = base + n / d;
    let mut remainder = n % d;
    let mut digits = vec![0u8; usize::from(precision)];
    for digit in &mut digits {
        remainder *= 10;
        *digit = (remainder / d) as u8;
        remainder %= d;
    }

    let tiny = n > 0 && whole == 0 && digits.iter().all(|&x| x == 0) && remainder * 2 < d;
    if tiny || remainder * 2 >= d {
        let mut carry = true;
        for digit in digits.iter_mut().rev() {
            if *digit < 9 {
                *digit += 1;
                carry = false;
                break;
            }
            *digit = 0;
        }
        whole += u128::from(carry);
    }

    let mut number = whole.to_string();
    if currency != USD {
        for i in (4..=number.len()).rev().step_by(3) {
            number.insert(i - 3, ' ');
        }
    }
    if precision > 0 {
        number.push(if currency == USD { '.' } else { ',' });
        number.extend(digits.into_iter().map(|digit| char::from(b'0' + digit)));
    }
    let prefix = if tiny { "< " } else { "" };
    match currency {
        USD => format!("{prefix}${number}"),
        KZT => format!("{prefix}{number} ₸"),
        RUB => format!("{prefix}{number} ₽"),
    }
}
