//! Amounts in Brazilian reais, kept as whole centavos.

use serde::{Deserialize, Serialize};
use std::{fmt, iter::Sum, ops};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Money = Money(0);

    /// Converts an amount in reais, as most store APIs send it.
    pub fn from_reais(reais: f64) -> Money {
        Money((reais * 100.0).round() as i64)
    }

    /// Reads a price such as "R$ 1.234,56", "R$ 1,234.56", "27,08" or "27.08".
    pub fn parse(text: &str) -> Option<Money> {
        let text = text.trim().trim_start_matches("R$").trim();
        let (whole, cents) = match text.rfind([',', '.']) {
            Some(i) if text.len() - i <= 3 => (&text[..i], &text[i + 1..]),
            _ => (text, ""),
        };
        let digits: String = whole.chars().filter(|c| !matches!(c, '.' | ',')).collect();
        let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if digits.is_empty() || !all_digits(&digits) || !all_digits(cents) {
            return None;
        }
        let cents = match cents.len() {
            0 => 0,
            1 => cents.parse::<i64>().ok()? * 10,
            _ => cents.parse().ok()?,
        };
        digits
            .parse::<i64>()
            .ok()?
            .checked_mul(100)?
            .checked_add(cents)
            .map(Money)
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let reais = (self.0.unsigned_abs() / 100).to_string();
        let mut grouped = String::with_capacity(reais.len() + reais.len() / 3);
        for (i, digit) in reais.chars().enumerate() {
            if i > 0 && (reais.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        write!(f, "{sign}R$ {grouped}.{:02}", self.0.unsigned_abs() % 100)
    }
}

impl ops::Add for Money {
    type Output = Money;
    fn add(self, other: Money) -> Money {
        Money(self.0 + other.0)
    }
}

impl ops::AddAssign for Money {
    fn add_assign(&mut self, other: Money) {
        self.0 += other.0;
    }
}

impl ops::Sub for Money {
    type Output = Money;
    fn sub(self, other: Money) -> Money {
        Money(self.0 - other.0)
    }
}

impl ops::Mul<u32> for Money {
    type Output = Money;
    fn mul(self, times: u32) -> Money {
        Money(self.0 * i64::from(times))
    }
}

impl Sum for Money {
    fn sum<I: Iterator<Item = Money>>(amounts: I) -> Money {
        amounts.fold(Money::ZERO, ops::Add::add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_prices() {
        let cases = [
            ("R$ 1.234,56", Some(123456)),
            ("R$ 1,234.56", Some(123456)),
            ("27,08", Some(2708)),
            ("27.08", Some(2708)),
            ("9,9", Some(990)),
            ("1.234", Some(123400)),
            ("50", Some(5000)),
            ("R$\u{a0}31,49", Some(3149)),
            ("", None),
            ("abc", None),
            ("1,2x", None),
            ("-5", None),
        ];
        for (text, cents) in cases {
            assert_eq!(Money::parse(text), cents.map(Money), "{text}");
        }
    }

    #[test]
    fn rounds_reais_to_the_nearest_centavo() {
        assert_eq!(Money::from_reais(4.89), Money(489));
        assert_eq!(Money::from_reais(1.15), Money(115));
    }

    #[test]
    fn prints_the_english_format() {
        assert_eq!(Money(123456789).to_string(), "R$ 1,234,567.89");
        assert_eq!(Money(5).to_string(), "R$ 0.05");
        assert_eq!(Money(-990).to_string(), "-R$ 9.90");
    }
}
