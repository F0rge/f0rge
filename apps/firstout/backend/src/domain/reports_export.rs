//! Spreadsheet-safe report exports using the shared CSV writer.

use crate::domain::{
    abc::SkuCriticalityReport,
    csv::{Cell, CsvWriter},
    lead_times::{SkuLeadTimesReport, SupplierLeadTimesReport},
    money::{HALF_EVEN, quantize},
    reports::{
        AgedStockReport, CashSummaryReport, JournalReport, SalesBySkuReport, SalesVatReport,
        StockValuationReport, TrialBalanceReport,
    },
    text_enum::TextEnum,
};
use rust_decimal::Decimal;

fn decimal(value: Decimal, scale: u32) -> Cell {
    quantize(value, scale, HALF_EVEN).into()
}

fn days(value: Option<f64>) -> Cell {
    Cell::Value(value.map_or_else(String::new, |value| value.to_string()))
}

fn flag(value: bool) -> Cell {
    if value { "True" } else { "False" }.into()
}

pub fn build_stock_valuation_csv(report: &StockValuationReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "location_id".into(),
        "location_name".into(),
        "sku_id".into(),
        "our_ref".into(),
        "name".into(),
        "on_hand".into(),
        "unit_cost_zar".into(),
        "value_zar".into(),
    ]);
    for line in &report.lines {
        writer.row([
            line.location_id.into(),
            line.location_name.as_str().into(),
            line.sku_id.into(),
            line.our_ref.as_str().into(),
            line.name.as_str().into(),
            line.on_hand.0.into(),
            line.unit_cost_zar
                .map(|value| quantize(value, 4, HALF_EVEN))
                .into(),
            decimal(line.value_zar, 2),
        ]);
    }
    writer.row([]);
    writer.row(["total_on_hand".into(), report.total_on_hand.0.into()]);
    writer.row(["total_value_zar".into(), decimal(report.total_value_zar, 2)]);
    writer.finish()
}

pub fn build_aged_stock_csv(report: &AgedStockReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "bucket".into(),
        "sku_id".into(),
        "our_ref".into(),
        "name".into(),
        "location_id".into(),
        "location_name".into(),
        "on_hand".into(),
        "value_zar".into(),
        "days".into(),
    ]);
    for bucket in &report.buckets {
        for line in &bucket.lines {
            writer.row([
                line.bucket.as_str().into(),
                line.sku_id.into(),
                line.our_ref.as_str().into(),
                line.name.as_str().into(),
                line.location_id.into(),
                line.location_name.as_str().into(),
                line.on_hand.0.into(),
                decimal(line.value_zar, 2),
                line.days.into(),
            ]);
        }
    }
    writer.row([]);
    writer.row(["total_qty".into(), report.total_qty.0.into()]);
    writer.row(["total_value_zar".into(), decimal(report.total_value_zar, 2)]);
    writer.finish()
}

pub fn build_sku_criticality_csv(report: &SkuCriticalityReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "from".into(),
        report.from_date.into(),
        "to".into(),
        report.to_date.into(),
    ]);
    writer.row([
        "sku_count_for_50pct".into(),
        report.sku_count_for_50pct.into(),
        "sku_count_for_80pct".into(),
        report.sku_count_for_80pct.into(),
        "top_sku_share_pct".into(),
        decimal(report.top_sku_share_pct, 2),
    ]);
    writer.row([
        "sku_id".into(),
        "our_ref".into(),
        "name".into(),
        "category".into(),
        "qty".into(),
        "value_zar".into(),
        "share_pct".into(),
        "cumulative_pct".into(),
        "abc_class".into(),
        "hits_50pct_band".into(),
        "is_a".into(),
    ]);
    for line in &report.lines {
        writer.row([
            line.sku_id.into(),
            line.our_ref.as_str().into(),
            line.name.as_str().into(),
            line.category.as_deref().into(),
            line.qty.into(),
            decimal(line.value_zar, 2),
            decimal(line.share_pct, 2),
            decimal(line.cumulative_pct, 2),
            line.abc_class.as_str().into(),
            flag(line.hits_50pct_band),
            flag(line.is_a),
        ]);
    }
    writer.row([]);
    writer.row([
        "category".into(),
        "qty".into(),
        "value_zar".into(),
        "share_pct".into(),
        "cumulative_pct".into(),
        "abc_class".into(),
    ]);
    for line in &report.categories {
        writer.row([
            line.category.as_str().into(),
            line.qty.into(),
            decimal(line.value_zar, 2),
            decimal(line.share_pct, 2),
            decimal(line.cumulative_pct, 2),
            line.abc_class.as_str().into(),
        ]);
    }
    writer.finish()
}

pub fn build_sales_by_sku_csv(report: &SalesBySkuReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "from".into(),
        report.from_date.into(),
        "to".into(),
        report.to_date.into(),
    ]);
    writer.row([
        "sku_id".into(),
        "our_ref".into(),
        "name".into(),
        "qty".into(),
        "ex_vat_zar".into(),
        "inc_vat_zar".into(),
    ]);
    for line in &report.lines {
        writer.row([
            line.sku_id.into(),
            line.our_ref.as_str().into(),
            line.name.as_str().into(),
            line.qty.into(),
            decimal(line.ex_vat_zar, 2),
            decimal(line.inc_vat_zar, 2),
        ]);
    }
    writer.row([]);
    writer.row(["total_qty".into(), report.total_qty.into()]);
    writer.row([
        "total_ex_vat_zar".into(),
        decimal(report.total_ex_vat_zar, 2),
    ]);
    writer.row([
        "total_inc_vat_zar".into(),
        decimal(report.total_inc_vat_zar, 2),
    ]);
    writer.finish()
}

pub fn build_supplier_lead_times_csv(report: &SupplierLeadTimesReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "supplier_id".into(),
        "supplier_name".into(),
        "n".into(),
        "median_days".into(),
        "median_last_3_days".into(),
        "median_water_days".into(),
        "p90_days".into(),
    ]);
    for line in &report.lines {
        writer.row([
            line.supplier_id.into(),
            line.supplier_name.as_str().into(),
            line.n.into(),
            days(line.median_days.into()),
            days(line.median_last_3_days.into()),
            days(line.median_water_days),
            days(line.p90_days),
        ]);
    }
    writer.finish()
}

pub fn build_sku_lead_times_csv(report: &SkuLeadTimesReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "sku_id".into(),
        "our_ref".into(),
        "name".into(),
        "manual_lead_time_days".into(),
        "n".into(),
        "median_days".into(),
        "median_last_3_days".into(),
        "median_water_days".into(),
        "p90_days".into(),
    ]);
    for line in &report.lines {
        writer.row([
            line.sku_id.into(),
            line.our_ref.as_str().into(),
            line.name.as_str().into(),
            line.manual_lead_time_days.into(),
            line.n.into(),
            days(line.median_days.into()),
            days(line.median_last_3_days.into()),
            days(line.median_water_days),
            days(line.p90_days),
        ]);
    }
    writer.finish()
}

pub fn build_sales_vat_csv(report: &SalesVatReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "from".into(),
        report.from_date.into(),
        "to".into(),
        report.to_date.into(),
    ]);
    writer.row(["field".into(), "value".into()]);
    writer.row(["invoice_count".into(), report.invoice_count.into()]);
    writer.row(["subtotal_ex_vat".into(), decimal(report.subtotal_ex_vat, 2)]);
    writer.row(["vat_amount".into(), decimal(report.vat_amount, 2)]);
    writer.row(["total_inc_vat".into(), decimal(report.total_inc_vat, 2)]);
    writer.row(["amount_paid".into(), decimal(report.amount_paid, 2)]);
    writer.finish()
}

pub fn build_trial_balance_csv(report: &TrialBalanceReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row(["as_of".into(), report.as_of.into()]);
    writer.row([
        "code".into(),
        "name".into(),
        "debit_zar".into(),
        "credit_zar".into(),
    ]);
    for line in &report.lines {
        writer.row([
            line.code.as_str().into(),
            line.name.as_str().into(),
            decimal(line.debit_zar, 2),
            decimal(line.credit_zar, 2),
        ]);
    }
    writer.row([]);
    writer.row(["total_debit_zar".into(), decimal(report.total_debit_zar, 2)]);
    writer.row([
        "total_credit_zar".into(),
        decimal(report.total_credit_zar, 2),
    ]);
    writer.finish()
}

pub fn build_journals_csv(report: &JournalReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "from".into(),
        report.from_date.into(),
        "to".into(),
        report.to_date.into(),
    ]);
    writer.row([
        "entry_date".into(),
        "journal_number".into(),
        "document_type".into(),
        "source".into(),
        "memo".into(),
        "status".into(),
        "account_code".into(),
        "account_name".into(),
        "debit_zar".into(),
        "credit_zar".into(),
    ]);
    for entry in &report.entries {
        for line in &entry.lines {
            writer.row([
                entry.entry_date.into(),
                entry.journal_number.as_deref().into(),
                entry.document_type.as_str().into(),
                entry.source.as_deref().into(),
                entry.memo.as_deref().into(),
                entry.status.as_str().into(),
                line.account_code.as_str().into(),
                line.account_name.as_str().into(),
                decimal(line.debit_zar, 2),
                decimal(line.credit_zar, 2),
            ]);
        }
    }
    writer.finish()
}

pub fn build_cash_summary_csv(report: &CashSummaryReport) -> String {
    let mut writer = CsvWriter::new();
    writer.row([
        "from".into(),
        report.from_date.into(),
        "to".into(),
        report.to_date.into(),
    ]);
    writer.row([
        "code".into(),
        "name".into(),
        "cash_in_zar".into(),
        "cash_out_zar".into(),
        "net_zar".into(),
    ]);
    for account in &report.accounts {
        writer.row([
            account.code.as_str().into(),
            account.name.as_str().into(),
            decimal(account.cash_in_zar, 2),
            decimal(account.cash_out_zar, 2),
            decimal(account.net_zar, 2),
        ]);
    }
    writer.row([]);
    writer.row([
        "total_cash_in_zar".into(),
        decimal(report.total_cash_in_zar, 2),
    ]);
    writer.row([
        "total_cash_out_zar".into(),
        decimal(report.total_cash_out_zar, 2),
    ]);
    writer.row(["total_net_zar".into(), decimal(report.total_net_zar, 2)]);
    writer.finish()
}
