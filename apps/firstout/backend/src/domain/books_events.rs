//! The history of books documents: who did what to an invoice, bill, payment or journal.

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::time::Timestamp;
use crate::text_enum;

text_enum! {
    pub enum BooksDocumentType {
        Invoice = "invoice",
        Bill = "bill",
        Payment = "payment",
        Journal = "journal",
        BankImport = "bank_import",
    }
}

text_enum! {
    pub enum BooksEventAction {
        Created = "created",
        Posted = "posted",
        Voided = "voided",
        Updated = "updated",
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = BooksEventResponse)]
pub struct BooksEvent {
    pub id: Uuid,
    pub document_type: BooksDocumentType,
    pub document_id: Uuid,
    pub action: BooksEventAction,
    pub actor_user_id: Option<Uuid>,
    pub actor_email: Option<String>,
    pub note: Option<String>,
    pub created_at: Timestamp,
}
