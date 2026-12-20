//! How far a document is paid, and which part of it a payment clears. Compares in cents.

use rust_decimal::Decimal;

use super::{
    error::{Error, Result},
    money::{cents, divide, format_money, times},
};
use crate::text_enum;

text_enum! {
    pub enum SettlementStatus { Unpaid = "unpaid", PartiallyPaid = "partially_paid", Paid = "paid" }
}

/// Refuses anything but a positive amount in whole cents.
pub fn assert_payment_cents(amount: Decimal) -> Result<Decimal> {
    let rounded = cents(amount);
    if amount != rounded {
        return Err(Error::validation("Payment amount must be in cents."));
    }
    if rounded <= Decimal::ZERO {
        return Err(Error::validation("Payment amount must be more than zero."));
    }
    Ok(rounded)
}

pub fn settlement_status(amount_paid: Decimal, total: Decimal) -> SettlementStatus {
    let paid = cents(amount_paid);
    if paid <= Decimal::ZERO {
        SettlementStatus::Unpaid
    } else if paid >= cents(total) {
        SettlementStatus::Paid
    } else {
        SettlementStatus::PartiallyPaid
    }
}

/// What is left to collect once credit notes are taken off. A fully credited invoice has
/// nothing left, so it reads as paid here; "credited" is a label for display only.
pub fn invoice_settlement_status(
    amount_paid: Decimal,
    amount_credited: Decimal,
    total: Decimal,
) -> SettlementStatus {
    let credited = cents(amount_credited);
    let collectable = cents(total) - credited;
    if credited > Decimal::ZERO && collectable <= Decimal::ZERO {
        return SettlementStatus::Paid;
    }
    settlement_status(amount_paid, collectable)
}

/// Credit notes cover the whole invoice: shown as "credited", never as paid.
pub fn is_fully_credited(amount_credited: Decimal, total: Decimal) -> bool {
    let credited = cents(amount_credited);
    credited > Decimal::ZERO && credited >= cents(total)
}

/// Left to collect after payments and credit notes, in cents; negative when in credit.
/// Rounded because totals keep four decimals: a residue of 0.0049 is not owing.
pub fn invoice_balance(total: Decimal, amount_paid: Decimal, amount_credited: Decimal) -> Decimal {
    cents(total - amount_paid - amount_credited)
}

/// A delivery or pick needs an invoice that still sells something and is fully paid.
pub fn assert_invoice_fulfillable(
    invoice_number: &str,
    total: Decimal,
    amount_paid: Decimal,
    amount_credited: Decimal,
) -> Result<()> {
    if is_fully_credited(amount_credited, total) {
        return Err(Error::validation(format!(
            "{invoice_number} was credited in full, so there is nothing to fulfil."
        )));
    }
    if invoice_balance(total, amount_paid, amount_credited) > Decimal::ZERO {
        return Err(Error::validation("Invoice is not fully paid"));
    }
    Ok(())
}

/// Paid only when both the foreign amount and its rand value are.
pub fn bill_settlement_status(
    amount_paid_foreign: Decimal,
    amount_foreign: Decimal,
    amount_paid_zar: Decimal,
    amount_zar: Decimal,
) -> SettlementStatus {
    let foreign = settlement_status(amount_paid_foreign, amount_foreign);
    let zar = settlement_status(amount_paid_zar, amount_zar);
    if foreign == zar {
        foreign
    } else {
        SettlementStatus::PartiallyPaid
    }
}

pub fn overpayment_message(remaining: Decimal, currency: &str, document_number: &str) -> String {
    let shown = format_money(remaining, currency);
    format!("Payment is more than the {shown} still owing on {document_number}.")
}

/// A bill's booked amounts, for `booked_portion`.
#[derive(Debug, Clone, Copy)]
pub struct BookedBill {
    pub amount_foreign: Decimal,
    pub amount_zar: Decimal,
    pub amount_paid_foreign: Decimal,
    pub amount_paid_zar: Decimal,
}

/// The booked rand this payment clears. The final slice takes whatever is left, so cents do
/// not drift.
pub fn booked_portion(amount: Decimal, bill: &BookedBill) -> Decimal {
    let remaining_foreign = cents(bill.amount_foreign - bill.amount_paid_foreign);
    let remaining_zar = cents(bill.amount_zar - bill.amount_paid_zar);
    if amount == remaining_foreign {
        return remaining_zar;
    }
    if bill.amount_foreign.is_zero() {
        return Decimal::ZERO;
    }
    let portion = divide(times(bill.amount_zar, amount), bill.amount_foreign);
    cents(portion.unwrap_or_default()).min(remaining_zar)
}

#[cfg(test)]
mod tests {
    use SettlementStatus::{Paid, PartiallyPaid, Unpaid};

    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    #[test]
    fn test_booked_portion_keeps_the_remainder_for_the_final_slice() {
        let slice = |amount: &str, paid_foreign: &str, paid_zar: Decimal| {
            booked_portion(
                d(amount),
                &BookedBill {
                    amount_foreign: d("100.00"),
                    amount_zar: d("100.00"),
                    amount_paid_foreign: d(paid_foreign),
                    amount_paid_zar: paid_zar,
                },
            )
        };
        let first = slice("33.33", "0", d("0"));
        let second = slice("33.33", "33.33", first);
        let last = slice("33.34", "66.66", first + second);
        assert_eq!(first, d("33.33"));
        assert_eq!(second, d("33.33"));
        assert_eq!(last, d("33.34"));
        assert_eq!(first + second + last, d("100.00"));
    }

    #[test]
    fn statuses_compare_in_cents() {
        assert_eq!(settlement_status(d("0.004"), d("10")), Unpaid);
        assert_eq!(settlement_status(d("9.99"), d("10")), PartiallyPaid);
        assert_eq!(settlement_status(d("10.00"), d("10.0049")), Paid);
        assert_eq!(invoice_settlement_status(d("0"), d("10"), d("10")), Paid);
        assert_eq!(invoice_settlement_status(d("5"), d("5"), d("10")), Paid);
        assert_eq!(invoice_settlement_status(d("0"), d("5"), d("10")), Unpaid);
        let bill = |foreign, zar| bill_settlement_status(d(foreign), d("10"), d(zar), d("180"));
        assert_eq!(bill("10", "180"), Paid);
        assert_eq!(bill("0", "0"), Unpaid);
        assert_eq!(bill("10", "0"), PartiallyPaid);
    }

    #[test]
    fn payments_are_positive_whole_cents() {
        assert!(assert_payment_cents(d("1.005")).is_err());
        assert!(assert_payment_cents(d("0")).is_err());
        assert_eq!(assert_payment_cents(d("1.5")).unwrap().to_string(), "1.50");
    }

    #[test]
    fn a_credited_or_unpaid_invoice_is_not_fulfilled() {
        let check = |paid, credited| {
            assert_invoice_fulfillable("INV-0001", d("100"), d(paid), d(credited))
                .map_err(|error| error.to_string())
        };
        let credited = "INV-0001 was credited in full, so there is nothing to fulfil.";
        assert_eq!(check("0", "100"), Err(credited.into()));
        assert_eq!(check("50", "0"), Err("Invoice is not fully paid".into()));
        assert_eq!(check("60", "40"), Ok(()));
    }
}
