use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::time::UtcTimestamp;

crate::text_enum! {
    pub enum AuditSource: Literal { Books = "books", Cost = "cost", Mcp = "mcp" }
}

crate::text_enum! {
    pub enum AuditOrigin: Literal { Firstout = "firstout", Mcp = "mcp" }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuditEventItem {
    pub id: Uuid,
    pub at: UtcTimestamp,
    #[schema(inline)]
    pub source: AuditSource,
    pub actor: String,
    pub summary: String,
    pub href: Option<String>,
    #[schema(inline)]
    pub origin: Option<AuditOrigin>,
    pub token_id: Option<Uuid>,
    pub operation_id: Option<Uuid>,
    pub record_id: Option<Uuid>,
}
