use actix_web::get;
use chrono::NaiveDate;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{PageQuery, Path, Query},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::records,
    domain::{page::Page, permissions::Require, records::*},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_customer_addresses)
        .service(list_customer_contacts)
        .service(list_purchase_history)
        .service(list_sales_history)
        .service(list_stock_by_bin)
        .service(list_supplier_addresses)
        .service(list_supplier_contacts)
        .service(list_supplier_prices);
}

#[utoipa::path(tag = "records", responses((status = 200, body = Vec<AddressResponse>)))]
#[get("/api/v1/customers/{customer_id}/addresses")]
async fn list_customer_addresses(staff: Staff, customer_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, customer_id, |tx, id| {
            records::addresses(tx, Party::Customer, id)
        })
        .await?)
}

#[utoipa::path(tag = "records", responses((status = 200, body = Vec<ContactResponse>)))]
#[get("/api/v1/customers/{customer_id}/contacts")]
async fn list_customer_contacts(staff: Staff, customer_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, customer_id, |tx, id| {
            records::contacts(tx, Party::Customer, id)
        })
        .await?)
}

#[utoipa::path(tag = "records", responses((status = 200, body = Vec<AddressResponse>)))]
#[get("/api/v1/suppliers/{supplier_id}/addresses")]
async fn list_supplier_addresses(staff: Staff, supplier_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, supplier_id, |tx, id| {
            records::addresses(tx, Party::Supplier, id)
        })
        .await?)
}

#[utoipa::path(tag = "records", responses((status = 200, body = Vec<ContactResponse>)))]
#[get("/api/v1/suppliers/{supplier_id}/contacts")]
async fn list_supplier_contacts(staff: Staff, supplier_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, supplier_id, |tx, id| {
            records::contacts(tx, Party::Supplier, id)
        })
        .await?)
}

input! {
    #[derive(Debug)]
    struct SupplierPriceQuery {
        pub supplier_id: Option<Uuid> = None;
        pub sku_id: Option<Uuid> = None;
    }
}

type SupplierPricePage = Page<SupplierPriceRow>;

#[utoipa::path(tag = "records", params(SupplierPriceQuery, PageQuery), responses((status = 200, body = SupplierPricePage)))]
#[get("/api/v1/supplier-prices")]
async fn list_supplier_prices(
    staff: Staff,
    query: Query<SupplierPriceQuery>,
    page: Query<PageQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (query, page), |tx, (query, page)| {
            records::supplier_prices(tx, Some(&page.into()), query.supplier_id, query.sku_id)
        })
        .await?)
}

input! {
    #[derive(Debug)]
    struct SalesHistoryQuery {
        pub customer_id: Option<Uuid> = None;
        pub sku_id: Option<Uuid> = None;
        pub from: Option<NaiveDate> = None;
        pub to: Option<NaiveDate> = None;
    }
}

type SalesHistoryPage = Page<SalesHistoryRow>;

#[utoipa::path(tag = "records", params(SalesHistoryQuery, PageQuery), responses((status = 200, body = SalesHistoryPage)))]
#[get("/api/v1/history/sales")]
async fn list_sales_history(
    staff: Staff,
    query: Query<SalesHistoryQuery>,
    page: Query<PageQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (query, page), |tx, (query, page)| {
            records::sales_history(
                tx,
                Some(&page.into()),
                query.customer_id,
                query.sku_id,
                &HistoryDates {
                    from: query.from,
                    to: query.to,
                },
            )
        })
        .await?)
}

input! {
    #[derive(Debug)]
    struct PurchaseHistoryQuery {
        pub supplier_id: Option<Uuid> = None;
        pub from: Option<NaiveDate> = None;
        pub to: Option<NaiveDate> = None;
    }
}

type PurchaseHistoryPage = Page<PurchaseHistoryRow>;

#[utoipa::path(tag = "records", params(PurchaseHistoryQuery, PageQuery), responses((status = 200, body = PurchaseHistoryPage)))]
#[get("/api/v1/history/purchases")]
async fn list_purchase_history(
    staff: Staff,
    query: Query<PurchaseHistoryQuery>,
    page: Query<PageQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (query, page), |tx, (query, page)| {
            records::purchase_history(
                tx,
                Some(&page.into()),
                query.supplier_id,
                &HistoryDates {
                    from: query.from,
                    to: query.to,
                },
            )
        })
        .await?)
}

input! {
    #[derive(Debug)]
    struct StockByBinQuery {
        pub location_id: Option<Uuid> = None;
    }
}

type StockByBinPage = Page<StockByBinRow>;

#[utoipa::path(tag = "records", params(StockByBinQuery, PageQuery), responses((status = 200, body = StockByBinPage)))]
#[get("/api/v1/stock/by-bin")]
async fn list_stock_by_bin(
    staff: Staff,
    query: Query<StockByBinQuery>,
    page: Query<PageQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (query, page), |tx, (query, page)| {
            records::stock_by_bin(tx, Some(&page.into()), query.location_id, None)
        })
        .await?)
}
