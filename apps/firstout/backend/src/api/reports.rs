//! Staff report routes and spreadsheet downloads.

use actix_web::{HttpResponse, get, http::header::CONTENT_DISPOSITION};
use chrono::NaiveDate;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::Query,
    input::{Fault, pattern},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::{reports, sales_staff},
    domain::{
        abc::SkuCriticalityReport,
        lead_times::{SkuLeadTimesReport, SupplierLeadTimesReport},
        permissions::Require,
        reports::{
            AgedReport, AgedStockReport, BalanceSheetReport, CashSummaryReport, JournalReport,
            ProfitLossReport, SalesBySkuReport, SalesVatReport, StockValuationReport,
            TrialBalanceReport,
        },
        reports_export::*,
        sales_staff::CommissionReport,
    },
    input,
};

input! {
    #[derive(Debug)]
    pub(super) struct RangeQuery {
        pub from: NaiveDate;
        pub to: NaiveDate;
    }
}

input! {
    #[derive(Debug)]
    pub(super) struct AsOfQuery {
        pub as_of: NaiveDate;
    }
}

input! {
    #[derive(Debug)]
    pub(super) struct OptionalRangeQuery {
        pub from: Option<NaiveDate> = None;
        pub to: Option<NaiveDate> = None;
    }
}

input! {
    #[derive(Debug)]
    pub(super) struct JournalReportQuery {
        pub from: NaiveDate;
        pub to: NaiveDate;
        pub source: Option<String> = None;
    }
}

input! {
    #[derive(Debug)]
    pub(super) struct SkuReportQuery {
        pub sku_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub(super) struct CommissionQuery {
        pub month: String, [commission_month];
    }
}

fn commission_month(value: String) -> Result<String, Fault> {
    pattern(value, r"^\d{4}-\d{2}$", |value| {
        let portion = |text: &str, count| {
            text.chars().count() == count
                && text.chars().all(crate::domain::reports::is_decimal_digit)
        };
        value
            .split_once('-')
            .is_some_and(|(year, month)| portion(year, 4) && portion(month, 2))
    })
}

pub(super) fn download(
    filename: &str,
    media_type: &str,
    content: impl actix_web::body::MessageBody + 'static,
) -> Reply {
    Ok(HttpResponse::Ok()
        .insert_header((
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        ))
        .content_type(media_type)
        .body(content))
}

#[utoipa::path(tag = "reports", params(("month" = String, Query, pattern = r"^\d{4}-\d{2}$")), responses((status = 200, body = CommissionReport)))]
#[get("/api/v1/reports/commission")]
async fn commission_report(staff: Staff, query: Query<CommissionQuery>) -> Reply {
    ok(staff
        .run(Require::COMMISSION_VIEW, query, |tx, query| {
            let month = crate::domain::reports::normalize_commission_month(&query.month)?;
            sales_staff::commission_report(tx, &month)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(AsOfQuery), responses((status = 200, body = AgedReport)))]
#[get("/api/v1/reports/aged-ar")]
async fn aged_ar(staff: Staff, query: Query<AsOfQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::aged_ar(tx, query.as_of)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(AsOfQuery), responses((status = 200, body = AgedReport)))]
#[get("/api/v1/reports/aged-ap")]
async fn aged_ap(staff: Staff, query: Query<AsOfQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::aged_ap(tx, query.as_of)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = ProfitLossReport)))]
#[get("/api/v1/reports/profit-loss")]
async fn profit_loss(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::profit_loss(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(AsOfQuery), responses((status = 200, body = BalanceSheetReport)))]
#[get("/api/v1/reports/balance-sheet")]
async fn balance_sheet(staff: Staff, query: Query<AsOfQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::balance_sheet(tx, query.as_of)
        })
        .await?)
}

#[utoipa::path(tag = "reports", responses((status = 200, body = StockValuationReport)))]
#[get("/api/v1/reports/stock-valuation")]
async fn stock_valuation(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| reports::stock_valuation(tx))
        .await?)
}

#[utoipa::path(tag = "reports", responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/stock-valuation/csv")]
async fn stock_valuation_csv(staff: Staff) -> Reply {
    let (report, today) = staff
        .run(Require::STAFF, (), |tx, ()| {
            Ok((reports::stock_valuation(tx)?, tx.today()))
        })
        .await?;
    let filename = format!("stock-valuation-{}.csv", today);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_stock_valuation_csv(&report),
    )
}

#[utoipa::path(tag = "reports", responses((status = 200, body = AgedStockReport)))]
#[get("/api/v1/reports/aged-stock")]
async fn aged_stock(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| reports::aged_stock(tx))
        .await?)
}

#[utoipa::path(tag = "reports", responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/aged-stock/csv")]
async fn aged_stock_csv(staff: Staff) -> Reply {
    let (report, today) = staff
        .run(Require::STAFF, (), |tx, ()| {
            Ok((reports::aged_stock(tx)?, tx.today()))
        })
        .await?;
    let filename = format!("aged-stock-{}.csv", today);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_aged_stock_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = SalesBySkuReport)))]
#[get("/api/v1/reports/sales-by-sku")]
async fn sales_by_sku(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sales_by_sku(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/sales-by-sku/csv")]
async fn sales_by_sku_csv(staff: Staff, query: Query<RangeQuery>) -> Reply {
    let report = staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sales_by_sku(tx, query.from, query.to)
        })
        .await?;
    let filename = format!(
        "sales-by-sku-{}-to-{}.csv",
        report.from_date, report.to_date
    );
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_sales_by_sku_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(OptionalRangeQuery), responses((status = 200, body = SkuCriticalityReport)))]
#[get("/api/v1/reports/sku-criticality")]
async fn sku_criticality(staff: Staff, query: Query<OptionalRangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sku_criticality(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(OptionalRangeQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/sku-criticality/csv")]
async fn sku_criticality_csv(staff: Staff, query: Query<OptionalRangeQuery>) -> Reply {
    let report = staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sku_criticality(tx, query.from, query.to)
        })
        .await?;
    let filename = format!(
        "sku-criticality-{}-to-{}.csv",
        report.from_date, report.to_date
    );
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_sku_criticality_csv(&report),
    )
}

#[utoipa::path(tag = "reports", responses((status = 200, body = SupplierLeadTimesReport)))]
#[get("/api/v1/reports/supplier-lead-times")]
async fn supplier_lead_times(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| {
            reports::supplier_lead_times(tx)
        })
        .await?)
}

#[utoipa::path(tag = "reports", responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/supplier-lead-times/csv")]
async fn supplier_lead_times_csv(staff: Staff) -> Reply {
    let (report, today) = staff
        .run(Require::STAFF, (), |tx, ()| {
            Ok((reports::supplier_lead_times(tx)?, tx.today()))
        })
        .await?;
    let filename = format!("supplier-lead-times-{}.csv", today);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_supplier_lead_times_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(SkuReportQuery), responses((status = 200, body = SkuLeadTimesReport)))]
#[get("/api/v1/reports/sku-lead-times")]
async fn sku_lead_times(staff: Staff, query: Query<SkuReportQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sku_lead_times(tx, query.sku_id)
        })
        .await?)
}

#[utoipa::path(tag = "reports", responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/sku-lead-times/csv")]
async fn sku_lead_times_csv(staff: Staff) -> Reply {
    let (report, today) = staff
        .run(Require::STAFF, (), |tx, ()| {
            Ok((reports::sku_lead_times(tx, None)?, tx.today()))
        })
        .await?;
    let filename = format!("sku-lead-times-{}.csv", today);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_sku_lead_times_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = SalesVatReport)))]
#[get("/api/v1/reports/sales-vat")]
async fn sales_vat(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sales_vat(tx, query.from, query.to)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/sales-vat/csv")]
async fn sales_vat_csv(staff: Staff, query: Query<RangeQuery>) -> Reply {
    let report = staff
        .run(Require::STAFF, query, |tx, query| {
            reports::sales_vat(tx, query.from, query.to)
        })
        .await?;
    let filename = format!("sales-vat-{}-to-{}.csv", report.from_date, report.to_date);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_sales_vat_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(AsOfQuery), responses((status = 200, body = TrialBalanceReport)))]
#[get("/api/v1/reports/trial-balance")]
async fn trial_balance(staff: Staff, query: Query<AsOfQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::trial_balance(tx, query.as_of)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(AsOfQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/trial-balance/csv")]
async fn trial_balance_csv(staff: Staff, query: Query<AsOfQuery>) -> Reply {
    let report = staff
        .run(Require::STAFF, query, |tx, query| {
            reports::trial_balance(tx, query.as_of)
        })
        .await?;
    let filename = format!("trial-balance-{}.csv", report.as_of);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_trial_balance_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(JournalReportQuery), responses((status = 200, body = JournalReport)))]
#[get("/api/v1/reports/journals")]
async fn journal_report(staff: Staff, query: Query<JournalReportQuery>) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::STAFF, query, |tx, query| {
            reports::journal_report(tx, query.from, query.to, query.source)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(JournalReportQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/journals/csv")]
async fn journal_report_csv(staff: Staff, query: Query<JournalReportQuery>) -> Reply {
    let report = staff
        .snapshot()
        .run(Require::STAFF, query, |tx, query| {
            reports::journal_report(tx, query.from, query.to, query.source)
        })
        .await?;
    let filename = format!("journals-{}-to-{}.csv", report.from_date, report.to_date);
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_journals_csv(&report),
    )
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, body = CashSummaryReport)))]
#[get("/api/v1/reports/cash-summary")]
async fn cash_summary(staff: Staff, query: Query<RangeQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            reports::cash_summary(tx, query.from, query.to, None)
        })
        .await?)
}

#[utoipa::path(tag = "reports", params(RangeQuery), responses((status = 200, description = "Successful Response", body = serde_json::Value)))]
#[get("/api/v1/reports/cash-summary/csv")]
async fn cash_summary_csv(staff: Staff, query: Query<RangeQuery>) -> Reply {
    let report = staff
        .run(Require::STAFF, query, |tx, query| {
            reports::cash_summary(tx, query.from, query.to, None)
        })
        .await?;
    let filename = format!(
        "cash-summary-{}-to-{}.csv",
        report.from_date, report.to_date
    );
    download(
        &filename,
        "text/csv; charset=utf-8",
        build_cash_summary_csv(&report),
    )
}

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(commission_report)
        .service(aged_ar)
        .service(aged_ap)
        .service(profit_loss)
        .service(balance_sheet)
        .service(stock_valuation)
        .service(stock_valuation_csv)
        .service(aged_stock)
        .service(aged_stock_csv)
        .service(sales_by_sku)
        .service(sales_by_sku_csv)
        .service(sku_criticality)
        .service(sku_criticality_csv)
        .service(supplier_lead_times)
        .service(supplier_lead_times_csv)
        .service(sku_lead_times)
        .service(sku_lead_times_csv)
        .service(sales_vat)
        .service(sales_vat_csv)
        .service(trial_balance)
        .service(trial_balance_csv)
        .service(journal_report)
        .service(journal_report_csv)
        .service(cash_summary)
        .service(cash_summary_csv);
}
