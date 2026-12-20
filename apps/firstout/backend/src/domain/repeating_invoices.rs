//! Repeating invoice schedules and their occurrence dates.

use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    tax_invoices::{InvoiceResponse, RequestedLine},
    time::Timestamp,
};

#[derive(Debug)]
pub struct RepeatingInvoiceDraft {
    pub customer_id: Uuid,
    pub name: Option<String>,
    pub day_of_month: i32,
    pub next_date: NaiveDate,
    pub end_date: Option<NaiveDate>,
    pub lines: Vec<RepeatingInvoiceLine>,
}

#[derive(Debug, Default)]
pub struct RepeatingInvoiceChange {
    pub customer_id: Option<Uuid>,
    pub name: Option<Option<String>>,
    pub day_of_month: Option<i32>,
    pub next_date: Option<NaiveDate>,
    pub end_date: Option<Option<NaiveDate>>,
    pub lines: Option<Vec<RepeatingInvoiceLine>>,
    pub is_active: Option<bool>,
}

#[derive(Debug)]
pub struct RepeatingInvoiceLine {
    pub description: String,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RepeatingInvoiceLineResponse {
    pub id: Uuid,
    pub description: String,
    pub qty: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    pub sort_order: i32,
}

impl RepeatingInvoiceLineResponse {
    /// Issuance validates the legacy row as a free-text invoice line, independently of
    /// the schedule create and edit requests that normally validate it.
    pub fn into_invoice_line(self) -> Result<RequestedLine> {
        if self.description.is_empty() || self.qty <= 0 || self.unit_ex_vat <= Decimal::ZERO {
            return Err(Error::internal("Invalid stored repeating invoice line"));
        }
        Ok(RequestedLine {
            description: self.description,
            qty: self.qty.into(),
            unit_ex_vat: Some(self.unit_ex_vat),
            sku_id: None,
            discount_percent: Decimal::ZERO,
        })
    }
}

#[derive(Debug)]
pub struct RepeatingInvoice {
    pub id: Uuid,
    pub customer_id: Uuid,
    pub name: Option<String>,
    pub day_of_month: i32,
    pub next_date: NaiveDate,
    pub end_date: Option<NaiveDate>,
    pub has_issued: Option<bool>,
    pub is_active: bool,
    pub created_by: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl RepeatingInvoice {
    pub fn ended(&self, today: NaiveDate) -> bool {
        self.end_date
            .is_some_and(|end| self.next_date.max(today) > end)
    }

    pub fn periods_due(&self, today: NaiveDate) -> i32 {
        if self.ended(today) || !self.is_active || self.next_date > today {
            return 0;
        }
        let months = (today.year() - self.next_date.year()) * 12 + today.month() as i32
            - self.next_date.month() as i32;
        months + 1 - i32::from(months > 0 && today.day() < self.day_of_month as u32)
    }

    pub fn following_date(&self) -> Option<NaiveDate> {
        self.next_date
            .with_day(self.day_of_month as u32)?
            .checked_add_months(Months::new(1))
            .filter(|date| date.year() <= 9999)
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RepeatingInvoiceResponse {
    pub id: Uuid,
    pub customer_id: Uuid,
    #[schema(max_length = 255)]
    pub customer_name: Option<String>,
    pub name: Option<String>,
    pub day_of_month: i32,
    pub next_date: NaiveDate,
    pub end_date: Option<NaiveDate>,
    pub is_ended: bool,
    pub has_issued: Option<bool>,
    pub periods_due: i32,
    pub run_issue_date: NaiveDate,
    pub is_active: bool,
    pub created_by: Option<Uuid>,
    pub lines: Vec<RepeatingInvoiceLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl RepeatingInvoiceResponse {
    pub fn new(
        schedule: RepeatingInvoice,
        customer_name: Option<String>,
        lines: Vec<RepeatingInvoiceLineResponse>,
        today: NaiveDate,
    ) -> Self {
        Self {
            id: schedule.id,
            customer_id: schedule.customer_id,
            customer_name,
            is_ended: schedule.ended(today),
            periods_due: schedule.periods_due(today),
            run_issue_date: schedule.next_date.min(today),
            name: schedule.name,
            day_of_month: schedule.day_of_month,
            next_date: schedule.next_date,
            end_date: schedule.end_date,
            has_issued: schedule.has_issued,
            is_active: schedule.is_active,
            created_by: schedule.created_by,
            lines,
            created_at: schedule.created_at,
            updated_at: schedule.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RepeatingInvoiceRunResponse {
    pub schedule: RepeatingInvoiceResponse,
    pub invoice: InvoiceResponse,
}
