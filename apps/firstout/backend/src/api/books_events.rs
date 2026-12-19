//! The history of a books document.

use actix_web::get;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::Query,
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::books_events,
    domain::{
        books_events::{BooksDocumentType, BooksEvent},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_books_events);
}

input! {
    #[derive(Debug)]
    pub struct BooksEventQuery {
        pub document_type: BooksDocumentType;
        pub document_id: Uuid;
    }
}

#[utoipa::path(
    tag = "books-events",
    params(BooksEventQuery),
    responses((status = 200, body = Vec<BooksEvent>))
)]
#[get("/api/v1/books-events")]
async fn list_books_events(staff: Staff, query: Query<BooksEventQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            books_events::list(tx, query.document_type, query.document_id)
        })
        .await?)
}
