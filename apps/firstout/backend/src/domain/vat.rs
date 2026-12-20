//! VAT conversions at an explicit rate (Firstout ADR 0003: no hard-coded rate).
//!
//! A sale document converts at the rate it stores; anything priced today converts at the
//! business's setting, read with `application::team_settings::current_vat_rate`.

use rust_decimal::Decimal;

use super::{
    error::{Error, Result},
    money::{DOWN, HALF_EVEN, cents, divide, quantize, times},
};

pub fn ex_to_inc(ex: Decimal, vat_rate: Decimal) -> Decimal {
    cents(times(ex, Decimal::ONE + vat_rate))
}

pub fn inc_to_ex(inc: Decimal, vat_rate: Decimal) -> Decimal {
    cents(without_vat(inc, vat_rate))
}

/// Keeps the catalogue's retail cents: four decimals ex VAT when two do not convert back.
pub fn retail_inc_to_ex(inc: Decimal, vat_rate: Decimal) -> Decimal {
    let net = inc_to_ex(inc, vat_rate);
    // The old conversion stays for old inputs with fractions of a cent.
    if inc != cents(inc) || ex_to_inc(net, vat_rate) == inc {
        return net;
    }
    // Cutting off keeps the net price on the same side of a half-cent boundary for
    // invoicing. With VAT at most 100%, this loses under 0.0002 of gross.
    quantize(without_vat(inc, vat_rate), 4, DOWN)
}

/// A rate is never below zero, so there is always a quotient.
fn without_vat(inc: Decimal, vat_rate: Decimal) -> Decimal {
    divide(inc, Decimal::ONE + vat_rate).unwrap_or_default()
}

/// 0.15 as 15.00, printed and returned beside the rate. Rounds half to even, unlike the rest.
pub fn vat_percent(vat_rate: Decimal) -> Decimal {
    quantize(vat_rate * Decimal::ONE_HUNDRED, 2, HALF_EVEN)
}

pub fn validate_non_negative_price(value: Decimal, field_name: &str) -> Result<()> {
    if value < Decimal::ZERO {
        return Err(Error::validation(format!(
            "{field_name} must not be negative"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    /// Expected values from `app/services/vat.py`.
    #[test]
    fn conversions_match_python() {
        let rate = d("0.1500");
        assert_eq!(ex_to_inc(d("99.99"), rate).to_string(), "114.99");
        assert_eq!(ex_to_inc(d("0.1"), rate).to_string(), "0.12");
        assert_eq!(inc_to_ex(d("100"), rate).to_string(), "86.96");
        assert_eq!(retail_inc_to_ex(d("115.00"), rate).to_string(), "100.00");
        assert_eq!(retail_inc_to_ex(d("0.04"), rate).to_string(), "0.0347");
        assert_eq!(retail_inc_to_ex(d("1.045"), rate).to_string(), "0.91");
        assert_eq!(vat_percent(rate).to_string(), "15.00");
        assert_eq!(vat_percent(d("0.15125")).to_string(), "15.12");
    }

    /// The gross price survives for every cent value, at today's and at other rates.
    #[test]
    fn retail_prices_convert_back() {
        for rate in ["0.15", "0.14", "0.155", "0", "1"].map(d) {
            for cents in 1..20_000 {
                let inc = Decimal::new(cents, 2);
                assert_eq!(ex_to_inc(retail_inc_to_ex(inc, rate), rate), inc);
            }
        }
    }
}
