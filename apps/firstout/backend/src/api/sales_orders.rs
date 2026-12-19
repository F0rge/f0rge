use actix_web::{get, post};
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, PageQuery, Path, Query},
    input::gt,
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::sales_orders,
    domain::{
        page::Page,
        permissions::Require,
        sales_orders::{
            ConfirmOrder, DepositPayment, SalesOrderListItem, SalesOrderResponse, SalesOrderStatus,
            SalesOrderTender,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_sales_orders)
        .service(get_sales_order)
        .service(confirm_sales_order)
        .service(add_sales_order_payment)
        .service(remainder_invoice)
        .service(cancel_sales_order);
}

input! {
    pub struct SalesOrderPaymentCreate {
        pub amount: Decimal, [gt(0)];
        pub tender: SalesOrderTender;
    }
}

impl From<SalesOrderPaymentCreate> for DepositPayment {
    fn from(payment: SalesOrderPaymentCreate) -> Self {
        Self {
            amount: payment.amount,
            tender: payment.tender,
        }
    }
}

input! {
    pub struct SalesOrderConfirm {
        pub location_id: Option<Uuid> = None;
        pub hold_stock: bool = false;
        pub deposit: Option<SalesOrderPaymentCreate> = None;
    }
}

input! {
    pub struct SalesOrderFilter {
        pub status: Option<SalesOrderStatus> = None;
    }
}

type SalesOrderPage = Page<SalesOrderListItem>;

#[utoipa::path(tag = "sales-orders", params(PageQuery, SalesOrderFilter), responses((status = 200, body = SalesOrderPage)))]
#[get("/api/v1/orders")]
async fn list_sales_orders(
    staff: Staff,
    page: Query<PageQuery>,
    filter: Query<SalesOrderFilter>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, filter), |tx, (page, filter)| {
            sales_orders::list(tx, &page.into(), filter.status, None)
        })
        .await?)
}

#[utoipa::path(tag = "sales-orders", responses((status = 200, body = SalesOrderResponse)))]
#[get("/api/v1/orders/{sales_order_id}")]
async fn get_sales_order(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, id, |tx, id| {
            let user = tx.user_id()?;
            sales_orders::get(tx, id, Some(user))
        })
        .await?)
}

#[utoipa::path(tag = "sales-orders", responses((status = 200, body = SalesOrderResponse)))]
#[post("/api/v1/orders/{sales_order_id}/confirm")]
async fn confirm_sales_order(staff: Staff, id: Path<Uuid>, body: Json<SalesOrderConfirm>) -> Reply {
    ok(staff
        .run(Require::ORDERS, (id, body), |tx, (id, body)| {
            let user = tx.user_id()?;
            let paid = sales_orders::stage_confirm(
                tx,
                id,
                ConfirmOrder {
                    location_id: body.location_id,
                    hold_stock: body.hold_stock,
                    deposit: body.deposit.map(Into::into),
                },
                user,
            )?;
            tx.checkpoint()?;
            sales_orders::after_payment(tx, paid, user)
        })
        .await?)
}

#[utoipa::path(tag = "sales-orders", responses((status = 201, body = SalesOrderResponse)))]
#[post("/api/v1/orders/{sales_order_id}/payments")]
async fn add_sales_order_payment(
    staff: Staff,
    id: Path<Uuid>,
    body: Json<SalesOrderPaymentCreate>,
) -> Reply {
    created(
        staff
            .run(Require::ORDERS, (id, body), |tx, (id, body)| {
                let user = tx.user_id()?;
                let paid = sales_orders::stage_add_payment(tx, id, body.into())?;
                tx.checkpoint()?;
                sales_orders::after_payment(tx, paid, user)
            })
            .await?,
    )
}

#[utoipa::path(tag = "sales-orders", responses((status = 200, body = SalesOrderResponse)))]
#[post("/api/v1/orders/{sales_order_id}/invoice")]
async fn remainder_invoice(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::ORDERS, id, |tx, id| {
            let user = tx.user_id()?;
            sales_orders::stage_invoice(tx, id, user)?;
            tx.checkpoint()?;
            sales_orders::get(tx, id, Some(user))
        })
        .await?)
}

#[utoipa::path(tag = "sales-orders", responses((status = 200, body = SalesOrderResponse)))]
#[post("/api/v1/orders/{sales_order_id}/cancel")]
async fn cancel_sales_order(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::ORDERS, id, |tx, id| {
            let user = tx.user_id()?;
            sales_orders::stage_cancel(tx, id, user)?;
            tx.checkpoint()?;
            sales_orders::get(tx, id, Some(user))
        })
        .await?)
}
