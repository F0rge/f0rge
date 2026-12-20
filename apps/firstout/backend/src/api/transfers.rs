use actix_web::{get, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{ge, gt, min_length},
    reply::{Reply, created, ok, pdf},
    session::Staff,
    stored_files::BinaryDownload,
};
use crate::{
    application::{picks, transfers},
    domain::{
        permissions::Require,
        quantity::Quantity,
        transfers::{TransferDraft, TransferLineDraft, TransferResponse, TransferStatus},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_transfers)
        .service(create_transfer)
        .service(get_transfer)
        .service(dispatch_transfer)
        .service(get_transfer_pdf)
        .service(receive_transfer)
        .service(cancel_transfer);
}

input! {
    pub struct TransferListQuery {
        pub status: Option<TransferStatus> = None;
        pub to_location_id: Option<Uuid> = None;
    }
}

input! {
    pub struct TransferLineCreate {
        pub sku_id: Uuid;
        pub qty: Quantity, [gt(0)];
        pub from_bin_id: Option<Uuid> = None;
        pub to_bin_id: Option<Uuid> = None;
    }
}

input! {
    pub struct TransferCreate {
        pub from_location_id: Uuid;
        pub to_location_id: Uuid;
        pub notes: Option<String> = None;
        /// Omit when creating a standalone transfer. Complete the pick to create its linked transfers.
        pub pick_id: Option<Uuid> = None;
        pub lines: Vec<TransferLineCreate>, [min_length(1)];
    }
}

input! {
    pub struct TransferReceiveLine {
        pub line_id: Uuid;
        pub qty_received: Quantity, [ge(0)];
    }
}

input! {
    pub struct TransferReceive {
        pub lines: Vec<TransferReceiveLine>, [min_length(1)];
    }
}

#[utoipa::path(tag = "transfers", params(TransferListQuery), responses((status = 200, body = Vec<TransferResponse>)))]
#[get("/api/v1/transfers")]
async fn list_transfers(staff: Staff, query: Query<TransferListQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            transfers::list(tx, query.status, query.to_location_id, tx.user_id()?)
        })
        .await?)
}

#[utoipa::path(tag = "transfers", responses((status = 201, body = TransferResponse)))]
#[post("/api/v1/transfers")]
async fn create_transfer(staff: Staff, input: Json<TransferCreate>) -> Reply {
    created(
        staff
            .run(Require::TRANSFER, input, |tx, body| {
                transfers::create(
                    tx,
                    TransferDraft {
                        from_location_id: body.from_location_id,
                        to_location_id: body.to_location_id,
                        notes: body.notes,
                        pick_id: body.pick_id,
                        lines: body
                            .lines
                            .into_iter()
                            .map(|line| TransferLineDraft {
                                sku_id: line.sku_id,
                                qty: line.qty.0,
                                from_bin_id: line.from_bin_id,
                                to_bin_id: line.to_bin_id,
                            })
                            .collect(),
                    },
                    tx.user_id()?,
                )
            })
            .await?,
    )
}

#[utoipa::path(tag = "transfers", responses((status = 200, body = TransferResponse)))]
#[get("/api/v1/transfers/{transfer_id}")]
async fn get_transfer(staff: Staff, transfer_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, transfer_id, |tx, id| {
            transfers::get(tx, id, tx.user_id()?)
        })
        .await?)
}

#[utoipa::path(tag = "transfers", responses((status = 200, body = TransferResponse)))]
#[post("/api/v1/transfers/{transfer_id}/dispatch")]
async fn dispatch_transfer(staff: Staff, transfer_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::TRANSFER, transfer_id, |tx, id| {
            transfers::stage_dispatch(tx, id, tx.user_id()?, true)
        })
        .await?)
}

#[utoipa::path(tag = "transfers", responses((status = 200, body = inline(BinaryDownload), content_type = "application/pdf")))]
#[get("/api/v1/transfers/{transfer_id}/pdf")]
async fn get_transfer_pdf(staff: Staff, transfer_id: Path<Uuid>) -> Reply {
    pdf(staff
        .run(Require::STAFF, transfer_id, transfers::build_pdf)
        .await?)
}

#[utoipa::path(tag = "transfers", responses((status = 200, body = TransferResponse)))]
#[post("/api/v1/transfers/{transfer_id}/receive")]
async fn receive_transfer(
    staff: Staff,
    transfer_id: Path<Uuid>,
    input: Json<TransferReceive>,
) -> Reply {
    ok(staff
        .run_steps(
            Require::TRANSFER_RECEIVE,
            (transfer_id, input),
            |steps, (id, body)| {
                let lines = body
                    .lines
                    .into_iter()
                    .map(|line| (line.line_id, line.qty_received.0))
                    .collect();
                let receipt =
                    steps.tx(|tx| transfers::stage_receipt(tx, id, lines, tx.user_id()?))?;
                if let Some(pick_id) = receipt.pick_id
                    && steps.tx(|tx| picks::stage_after_transfer_received(tx, pick_id))?
                {
                    steps.tx(|tx| picks::ensure_delivery(tx, pick_id, tx.user_id()?))?;
                }
                Ok(receipt)
            },
        )
        .await?)
}

#[utoipa::path(tag = "transfers", responses((status = 200, body = TransferResponse)))]
#[post("/api/v1/transfers/{transfer_id}/cancel")]
async fn cancel_transfer(staff: Staff, transfer_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::TRANSFER, transfer_id, |tx, id| {
            transfers::cancel(tx, id, tx.user_id()?)
        })
        .await?)
}
