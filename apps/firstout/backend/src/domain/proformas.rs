//! Supplier proformas and the lightweight picker projection.

use chrono::NaiveDate;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::time::Timestamp;

#[derive(Debug, Serialize, ToSchema)]
pub struct ProformaResponse {
    pub id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub invoice_number: String,
    pub invoice_date: NaiveDate,
    pub currency: String,
    pub is_archived: bool,
    pub pdf_storage_key: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProformaOption {
    pub id: Uuid,
    pub supplier_id: Uuid,
    pub invoice_number: String,
    pub invoice_date: NaiveDate,
    pub is_archived: bool,
}

pub struct NewProforma<'a> {
    pub supplier_id: Uuid,
    pub invoice_number: &'a str,
    pub invoice_date: NaiveDate,
    pub currency: &'a str,
}
