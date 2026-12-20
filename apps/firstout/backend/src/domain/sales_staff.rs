//! Sales colleagues and the commission they earn in a month.
//!
//! Commission is on invoice lines excluding VAT after discount, in the month the invoice was
//! issued. Lines marked as excluded (delivery, installation) earn nothing. A credit note takes
//! off what it credits, in its own month, from the colleague of the original invoice.
//! Imported invoices never count.

use std::collections::HashMap;

use chrono::{Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    money::cents,
    text::words,
    time::Timestamp,
};

/// Someone credited with sales. Not a sign-in: colleagues share till accounts.
#[derive(Debug, Clone, PartialEq)]
pub struct SalesColleague {
    pub id: Uuid,
    pub name: String,
    pub short_name: Option<String>,
    /// Percent.
    pub commission_rate: Decimal,
    pub is_active: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl SalesColleague {
    /// The name on a printed document: the short name, else the first name.
    pub fn served_by(&self) -> &str {
        match self.short_name.as_deref() {
            Some(short_name) if !short_name.is_empty() => short_name,
            _ => words(&self.name).next().unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewSalesColleague {
    pub name: String,
    pub short_name: Option<String>,
    pub commission_rate: Decimal,
    pub is_active: bool,
}

/// The fields an edit sends. The outer `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct SalesColleagueChange {
    pub name: Option<Option<String>>,
    pub short_name: Option<Option<String>>,
    pub commission_rate: Option<Option<Decimal>>,
    pub is_active: Option<Option<bool>>,
}

impl SalesColleagueChange {
    pub fn apply(self, colleague: &mut SalesColleague) -> Result<()> {
        fn required<T>(value: Option<T>, field: &str) -> Result<T> {
            value.ok_or_else(|| Error::validation(format!("{field} must not be null")))
        }
        if let Some(name) = self.name {
            colleague.name = required(name, "name")?;
        }
        if let Some(short_name) = self.short_name {
            colleague.short_name = short_name;
        }
        if let Some(rate) = self.commission_rate {
            colleague.commission_rate = required(rate, "commission_rate")?;
        }
        if let Some(is_active) = self.is_active {
            colleague.is_active = required(is_active, "is_active")?;
        }
        Ok(())
    }
}

/// The first and last day of a month written as `2026-12`.
pub fn month_bounds(month: &str) -> Result<(NaiveDate, NaiveDate)> {
    let parse = || {
        let (year, number) = month.split_once('-')?;
        let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        if year.len() != 4 || !(1..=2).contains(&number.len()) || !digits(year) || !digits(number) {
            return None;
        }
        // Python has no year 0.
        let year = year.parse().ok().filter(|year| *year > 0)?;
        let start = NaiveDate::from_ymd_opt(year, number.parse().ok()?, 1)?;
        Some((start, start.checked_add_months(Months::new(1))?.pred_opt()?))
    };
    parse().ok_or_else(|| Error::validation("month must be YYYY-MM"))
}

/// An invoice (adds) or credit note (takes off) counted in the month.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct CommissionDocument {
    /// `invoice` or `credit_note`.
    #[schema(value_type = String)]
    pub kind: &'static str,
    pub id: Uuid,
    pub number: String,
    pub invoice_id: Uuid,
    pub invoice_number: String,
    pub issue_date: NaiveDate,
    pub customer_name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commissionable_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub excluded_ex_vat: Decimal,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct CommissionRow {
    /// `None`: documents of invoices that name no colleague.
    pub sales_staff_id: Option<Uuid>,
    pub name: String,
    pub short_name: Option<String>,
    pub is_active: bool,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commission_rate: Decimal,
    pub invoice_count: usize,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commissionable_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub excluded_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_deductions: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_commissionable: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commission: Decimal,
    pub documents: Vec<CommissionDocument>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct CommissionReport {
    pub month: String,
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub rows: Vec<CommissionRow>,
    pub unattributed: CommissionRow,
    pub invoice_count: usize,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commissionable_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub excluded_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_deductions: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_commissionable: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub commission: Decimal,
}

/// An invoice line with how many of its units a credit note credits.
#[derive(Debug, Clone, PartialEq)]
pub struct CreditedLine {
    pub ex_vat: Decimal,
    pub quantity: i32,
    pub credited_quantity: i32,
    pub exclude_from_commission: bool,
}

/// What a credit note credits: (earning commission, excluded).
pub fn credited_split(lines: &[CreditedLine]) -> (Decimal, Decimal) {
    let (mut commissionable, mut excluded) = (zero(), zero());
    for line in lines {
        // In proportion, as the return's credit note itself.
        let amount = if line.credited_quantity == line.quantity {
            line.ex_vat
        } else {
            cents(
                line.ex_vat * Decimal::from(line.credited_quantity) / Decimal::from(line.quantity),
            )
        };
        if line.exclude_from_commission {
            excluded += amount;
        } else {
            commissionable += amount;
        }
    }
    (commissionable, excluded)
}

/// Zero as Python starts its sums: `0.00`.
fn zero() -> Decimal {
    Decimal::new(0, 2)
}

/// One row per colleague who is active or has a document in the month, in the given order.
pub fn commission_report(
    (from_date, to_date): (NaiveDate, NaiveDate),
    colleagues: Vec<SalesColleague>,
    documents: Vec<(Option<Uuid>, CommissionDocument)>,
) -> CommissionReport {
    let mut by_colleague: HashMap<Option<Uuid>, Vec<CommissionDocument>> = HashMap::new();
    for (colleague_id, document) in documents {
        by_colleague.entry(colleague_id).or_default().push(document);
    }
    let mut rows = Vec::new();
    for colleague in colleagues {
        let documents = by_colleague.remove(&Some(colleague.id));
        if colleague.is_active || documents.is_some() {
            rows.push(CommissionRow::new(
                Some(colleague),
                documents.unwrap_or_default(),
            ));
        }
    }
    let unattributed = CommissionRow::new(None, by_colleague.remove(&None).unwrap_or_default());
    let everyone = || rows.iter().chain([&unattributed]);
    let sum = |amount: fn(&CommissionRow) -> Decimal| everyone().map(amount).fold(zero(), add);
    let commission = rows.iter().map(|row| row.commission).fold(zero(), add);
    CommissionReport {
        month: from_date.format("%Y-%m").to_string(),
        from_date,
        to_date,
        invoice_count: everyone().map(|row| row.invoice_count).sum(),
        commissionable_ex_vat: sum(|row| row.commissionable_ex_vat),
        excluded_ex_vat: sum(|row| row.excluded_ex_vat),
        credit_deductions: sum(|row| row.credit_deductions),
        net_commissionable: sum(|row| row.net_commissionable),
        commission: if commission.is_zero() {
            zero()
        } else {
            commission
        },
        rows,
        unattributed,
    }
}

fn add(left: Decimal, right: Decimal) -> Decimal {
    left + right
}

impl CommissionRow {
    fn new(colleague: Option<SalesColleague>, documents: Vec<CommissionDocument>) -> Self {
        let sum = |kind: &str, amount: fn(&CommissionDocument) -> Decimal| {
            let of_kind = documents.iter().filter(|document| document.kind == kind);
            of_kind.map(amount).fold(zero(), add)
        };
        let commissionable_ex_vat = sum("invoice", |document| document.commissionable_ex_vat);
        let credit_deductions = sum("credit_note", |document| document.commissionable_ex_vat);
        let net_commissionable = commissionable_ex_vat - credit_deductions;
        let rate = colleague
            .as_ref()
            .map_or_else(zero, |colleague| colleague.commission_rate);
        let mut commission = cents(net_commissionable * rate / Decimal::ONE_HUNDRED);
        // Decimal multiplication by zero loses the sign that Python retains. The
        // same sign is needed when a tiny negative result rounds to zero cents.
        if commission.is_zero() {
            commission
                .set_sign_negative((net_commissionable < Decimal::ZERO) ^ (rate < Decimal::ZERO));
        }
        let invoices = documents
            .iter()
            .filter(|document| document.kind == "invoice");
        Self {
            sales_staff_id: colleague.as_ref().map(|colleague| colleague.id),
            is_active: colleague
                .as_ref()
                .is_none_or(|colleague| colleague.is_active),
            invoice_count: invoices.count(),
            commissionable_ex_vat,
            excluded_ex_vat: sum("invoice", |document| document.excluded_ex_vat),
            credit_deductions,
            net_commissionable,
            commission,
            commission_rate: rate,
            short_name: colleague
                .as_ref()
                .and_then(|colleague| colleague.short_name.clone()),
            name: colleague.map_or_else(|| "Unattributed".into(), |colleague| colleague.name),
            documents,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credit_only_month_keeps_negative_zero_on_the_commission_row() {
        let day = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        let credit = CommissionDocument {
            kind: "credit_note",
            id: Uuid::nil(),
            number: "CN-1".into(),
            invoice_id: Uuid::nil(),
            invoice_number: "INV-1".into(),
            issue_date: day,
            customer_name: "Synthetic buyer".into(),
            commissionable_ex_vat: Decimal::ONE,
            excluded_ex_vat: zero(),
        };
        let report = commission_report((day, day), vec![], vec![(None, credit)]);
        let value = serde_json::to_value(report).unwrap();
        assert_eq!(value["unattributed"]["commission"], "-0.00");
        assert_eq!(value["commission"], "0.00");
    }

    #[test]
    fn months_are_read_as_python_reads_them() {
        let bounds = |month| month_bounds(month).ok().map(|(_, end)| end.to_string());
        assert_eq!(bounds("2026-02").as_deref(), Some("2026-02-28"));
        assert_eq!(bounds("2028-2").as_deref(), Some("2028-02-29"));
        for wrong in [
            "",
            "2026",
            "2026-13",
            "26-01",
            "2026-001",
            "2026-01-01",
            "+026-01",
            "0000-01",
        ] {
            assert_eq!(bounds(wrong), None, "{wrong}");
        }
    }

    /// Two of three units of R100.00 came back; the delivery line was never commissionable.
    #[test]
    fn a_credit_note_takes_off_its_share() {
        let line =
            |ex_vat: i64, quantity, credited_quantity, exclude_from_commission| CreditedLine {
                ex_vat: Decimal::new(ex_vat, 2),
                quantity,
                credited_quantity,
                exclude_from_commission,
            };
        let (earned, excluded) =
            credited_split(&[line(10000, 3, 2, false), line(5000, 1, 1, true)]);
        assert_eq!(
            (earned.to_string(), excluded.to_string()),
            ("66.67".into(), "50.00".into())
        );
    }
}
