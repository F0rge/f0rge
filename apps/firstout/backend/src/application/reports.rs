//! Read financial, stock and sales reports in the request's business.

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    application::ledger::journal_scope,
    domain::{
        abc::{self, AbcSkuInput, SkuCriticalityReport},
        error::{Error, Result},
        lead_times::{self, SkuLeadTimesReport, SupplierLeadTimesReport},
        reports::*,
    },
    infrastructure::db::{
        Tx,
        accounts::{self, BalanceFilter},
        purchase_orders, reports, team_settings,
    },
};

pub fn aged_ar(tx: &mut Tx<'_>, as_of: NaiveDate) -> Result<AgedReport> {
    Ok(aged_report(as_of, reports::aged_documents(tx, true)?, true))
}

pub fn aged_ap(tx: &mut Tx<'_>, as_of: NaiveDate) -> Result<AgedReport> {
    Ok(aged_report(
        as_of,
        reports::aged_documents(tx, false)?,
        false,
    ))
}

pub fn profit_loss(tx: &mut Tx<'_>, from: NaiveDate, to: NaiveDate) -> Result<ProfitLossReport> {
    abc::check_range(from, to)?;
    let team = tx.team_id()?;
    let balances = accounts::balances(
        tx,
        &BalanceFilter {
            from: Some(from),
            as_of: Some(to),
            ..Default::default()
        },
    )?;
    Ok(project_profit_loss(
        &accounts::list(tx, team)?,
        &balances,
        from,
        to,
    ))
}

pub fn balance_sheet(tx: &mut Tx<'_>, as_of: NaiveDate) -> Result<BalanceSheetReport> {
    let team = tx.team_id()?;
    let balances = accounts::balances(
        tx,
        &BalanceFilter {
            as_of: Some(as_of),
            ..Default::default()
        },
    )?;
    let accounts = accounts::list(tx, team)?;
    let month =
        team_settings::by_team(tx, team)?.map_or(3, |settings| settings.financial_year_start_month);
    let year_start = financial_year_start(as_of, month)
        .filter(|year| chrono::Datelike::year(year) > 0)
        .ok_or_else(|| Error::internal(std::io::Error::other("Invalid financial year start")))?;
    let earlier = accounts::balances(
        tx,
        &BalanceFilter {
            as_of: year_start.pred_opt(),
            ..Default::default()
        },
    )?;
    Ok(project_balance_sheet(
        accounts, &balances, &earlier, as_of, year_start,
    ))
}

pub fn trial_balance(tx: &mut Tx<'_>, as_of: NaiveDate) -> Result<TrialBalanceReport> {
    let team = tx.team_id()?;
    let balances = accounts::balances(
        tx,
        &BalanceFilter {
            as_of: Some(as_of),
            ..Default::default()
        },
    )?;
    Ok(project_trial_balance(
        accounts::list(tx, team)?,
        &balances,
        as_of,
    ))
}

pub fn journal_report(
    tx: &mut Tx<'_>,
    from_date: NaiveDate,
    to_date: NaiveDate,
    source: Option<String>,
) -> Result<JournalReport> {
    abc::check_range(from_date, to_date)?;
    let scope = journal_scope(tx);
    let entries = reports::posted_journals(tx, from_date, to_date, source.as_deref(), scope)?
        .into_iter()
        .map(|journal| JournalReportEntry {
            entry_date: journal.entry_date,
            journal_number: journal.journal_number,
            document_type: journal.document_type,
            source: journal.source,
            memo: journal.memo,
            status: journal.status,
            lines: journal
                .lines
                .into_iter()
                .map(|line| JournalReportLine {
                    account_code: line.account_code,
                    account_name: line.account_name,
                    debit_zar: line.debit_zar,
                    credit_zar: line.credit_zar,
                })
                .collect(),
        })
        .collect();
    Ok(JournalReport {
        from_date,
        to_date,
        source,
        entries,
    })
}

/// A bank's period movements or the activity of all bank accounts, including historic postings.
pub fn cash_summary(
    tx: &mut Tx<'_>,
    from_date: NaiveDate,
    to_date: NaiveDate,
    account_id: Option<Uuid>,
) -> Result<CashSummaryReport> {
    abc::check_range(from_date, to_date)?;
    let team = tx.team_id()?;
    let bank_accounts = if let Some(id) = account_id {
        vec![
            accounts::by_id(tx, team, id)?
                .filter(|account| account.is_bank)
                .ok_or_else(|| Error::not_found("Bank account not found"))?,
        ]
    } else {
        accounts::list(tx, team)?
            .into_iter()
            .filter(|account| account.is_bank)
            .collect()
    };
    let ids: Vec<_> = bank_accounts.iter().map(|account| account.id).collect();
    let activity = reports::cash_activity(tx, from_date, to_date, &ids)?;
    let accounts: Vec<_> = bank_accounts
        .into_iter()
        .filter_map(|account| {
            let cash = activity.get(&account.id);
            if cash.is_none() && account.is_archived {
                return None;
            }
            let (cash_in_zar, cash_out_zar) = cash.copied().unwrap_or_default();
            Some(CashSummaryAccount {
                code: account.code,
                name: account.name,
                cash_in_zar,
                cash_out_zar,
                net_zar: cash_in_zar - cash_out_zar,
            })
        })
        .collect();
    let total_cash_in_zar = accounts.iter().map(|entry| entry.cash_in_zar).sum();
    let total_cash_out_zar = accounts.iter().map(|entry| entry.cash_out_zar).sum();
    Ok(CashSummaryReport {
        from_date,
        to_date,
        accounts,
        total_cash_in_zar,
        total_cash_out_zar,
        total_net_zar: total_cash_in_zar - total_cash_out_zar,
    })
}

pub fn stock_valuation(tx: &mut Tx<'_>) -> Result<StockValuationReport> {
    Ok(project_stock(reports::stock(tx, false)?))
}

pub fn aged_stock(tx: &mut Tx<'_>) -> Result<AgedStockReport> {
    let now = tx.now();
    Ok(project_aged_stock(reports::stock(tx, true)?, now))
}

pub fn sales_by_sku(
    tx: &mut Tx<'_>,
    from_date: NaiveDate,
    to_date: NaiveDate,
) -> Result<SalesBySkuReport> {
    abc::check_range(from_date, to_date)?;
    let lines: Vec<_> = reports::sku_sales(tx, from_date, to_date)?
        .into_iter()
        .map(|row| SalesBySkuLine {
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            qty: row.qty,
            ex_vat_zar: row.ex_vat,
            inc_vat_zar: row.inc_vat,
        })
        .collect();
    Ok(SalesBySkuReport {
        from_date,
        to_date,
        total_qty: lines.iter().map(|line| line.qty).sum(),
        total_ex_vat_zar: lines.iter().map(|line| line.ex_vat_zar).sum(),
        total_inc_vat_zar: lines.iter().map(|line| line.inc_vat_zar).sum(),
        lines,
    })
}

pub fn sales_vat(tx: &mut Tx<'_>, from: NaiveDate, to: NaiveDate) -> Result<SalesVatReport> {
    abc::check_range(from, to)?;
    Ok(reports::sales_vat(tx, from, to)?)
}

pub fn sku_criticality(
    tx: &mut Tx<'_>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
) -> Result<SkuCriticalityReport> {
    let (from, to) = abc::resolve_range(from, to, tx.today())?;
    let rows = reports::sku_sales(tx, from, to)?
        .into_iter()
        .map(|row| AbcSkuInput {
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            category: row.category,
            qty: row.qty,
            value_zar: row.ex_vat,
        })
        .collect();
    Ok(abc::build_abc_report(rows, from, to))
}

pub fn supplier_lead_times(tx: &mut Tx<'_>) -> Result<SupplierLeadTimesReport> {
    Ok(lead_times::supplier_report(
        purchase_orders::list_received_dated(tx)?,
    ))
}

pub fn sku_lead_times(tx: &mut Tx<'_>, id: Option<Uuid>) -> Result<SkuLeadTimesReport> {
    Ok(lead_times::sku_report(
        purchase_orders::list_received_sku_lines(tx, id)?,
    ))
}

/// Keep the submitted month in the response while sharing the parties calculation.
pub fn commission(
    tx: &mut Tx<'_>,
    month: String,
) -> Result<crate::domain::sales_staff::CommissionReport> {
    let normalized = normalize_commission_month(&month)?;
    let mut report = crate::application::sales_staff::commission_report(tx, &normalized)?;
    report.month = month;
    Ok(report)
}
