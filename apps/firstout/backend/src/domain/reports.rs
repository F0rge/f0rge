//! Financial, inventory and sales report projections.
use crate::domain::{
    accounts::{Account, AccountType},
    journals::{JournalDocumentType, JournalStatus},
    money::{HALF_EVEN, quantize},
    quantity::Quantity,
    time::Timestamp,
};
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::HashMap;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AgedBucket {
    pub label: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AgedLine {
    pub document_id: Uuid,
    pub contact_id: Uuid,
    pub document_number: String,
    pub contact_name: String,
    pub issue_date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
    pub days_outstanding: i64,
    pub bucket: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AgedReport {
    pub as_of: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_zar: Decimal,
    pub buckets: Vec<AgedBucket>,
    pub lines: Vec<AgedLine>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProfitLossLine {
    pub code: String,
    pub name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProfitLossReport {
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub income: Vec<ProfitLossLine>,
    pub expenses: Vec<ProfitLossLine>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_income_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_expenses_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_profit_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BalanceSheetLine {
    pub code: String,
    pub name: String,
    #[schema(inline)]
    pub r#type: AccountType,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BalanceSheetReport {
    pub as_of: NaiveDate,
    pub assets: Vec<BalanceSheetLine>,
    pub liabilities: Vec<BalanceSheetLine>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub equity_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_assets_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_liabilities_zar: Decimal,
    pub equity: Vec<BalanceSheetLine>,
    pub financial_year_start: Option<NaiveDate>,
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$", default = "0")]
    pub profit_this_year_zar: Decimal,
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$", default = "0")]
    pub profit_earlier_years_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TrialBalanceLine {
    pub code: String,
    pub name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TrialBalanceReport {
    pub as_of: NaiveDate,
    pub lines: Vec<TrialBalanceLine>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_credit_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JournalReportLine {
    pub account_code: String,
    pub account_name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JournalReportEntry {
    pub entry_date: NaiveDate,
    pub journal_number: Option<String>,
    pub document_type: JournalDocumentType,
    pub source: Option<String>,
    pub memo: Option<String>,
    pub status: JournalStatus,
    pub lines: Vec<JournalReportLine>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JournalReport {
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub source: Option<String>,
    pub entries: Vec<JournalReportEntry>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CashSummaryAccount {
    pub code: String,
    pub name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub cash_in_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub cash_out_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CashSummaryReport {
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub accounts: Vec<CashSummaryAccount>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_cash_in_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_cash_out_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_net_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StockValuationLine {
    pub location_id: Uuid,
    pub location_name: String,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    #[schema(inline)]
    pub on_hand: Quantity,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub unit_cost_zar: Option<Decimal>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StockValuationReport {
    pub lines: Vec<StockValuationLine>,
    #[schema(inline)]
    pub total_on_hand: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_value_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AgedStockLine {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub location_id: Uuid,
    pub location_name: String,
    #[schema(inline)]
    pub on_hand: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
    pub days: i64,
    pub bucket: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AgedStockBucket {
    pub bucket: String,
    pub label: String,
    #[schema(inline)]
    pub qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
    pub lines: Vec<AgedStockLine>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AgedStockReport {
    pub buckets: Vec<AgedStockBucket>,
    #[schema(inline)]
    pub total_qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_value_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesBySkuLine {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub qty: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub ex_vat_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub inc_vat_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesBySkuReport {
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub lines: Vec<SalesBySkuLine>,
    pub total_qty: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_ex_vat_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SalesVatReport {
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub invoice_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid: Decimal,
}

pub struct AgingDocument {
    pub document_id: Uuid,
    pub contact_id: Uuid,
    pub document_number: String,
    pub contact_name: String,
    pub issue_date: NaiveDate,
    pub balance: Decimal,
}

pub fn aged_report(as_of: NaiveDate, rows: Vec<AgingDocument>, receivables: bool) -> AgedReport {
    let labels = [
        "Current",
        "1–30 days",
        "31–60 days",
        "61–90 days",
        "90+ days",
    ];
    let keys = ["current", "1-30", "31-60", "61-90", "90+"];
    let mut totals = [Decimal::ZERO; 5];
    let lines = rows
        .into_iter()
        .filter_map(|row| {
            let balance_zar = if receivables {
                round_money(row.balance)
            } else {
                row.balance
            };
            if balance_zar.is_zero() {
                return None;
            }
            let days = (as_of - row.issue_date).num_days();
            let index = match days {
                ..=0 => 0,
                1..=30 => 1,
                31..=60 => 2,
                61..=90 => 3,
                _ => 4,
            };
            totals[index] += balance_zar;
            Some(AgedLine {
                document_id: row.document_id,
                contact_id: row.contact_id,
                document_number: row.document_number,
                contact_name: row.contact_name,
                issue_date: row.issue_date,
                balance_zar,
                days_outstanding: days,
                bucket: keys[index].into(),
            })
        })
        .collect();
    AgedReport {
        as_of,
        total_zar: totals.into_iter().sum(),
        buckets: labels
            .into_iter()
            .zip(totals)
            .map(|(label, amount_zar)| AgedBucket {
                label: label.into(),
                amount_zar,
            })
            .collect(),
        lines,
    }
}

/// Decimal's unary minus in Python keeps a zero balance unsigned.
pub fn negate(value: Decimal) -> Decimal {
    Decimal::ZERO - value
}

pub fn round_money(value: Decimal) -> Decimal {
    quantize(value, 2, HALF_EVEN)
}

pub fn project_profit_loss(
    accounts: &[Account],
    balances: &HashMap<Uuid, Decimal>,
    from_date: NaiveDate,
    to_date: NaiveDate,
) -> ProfitLossReport {
    let mut income = Vec::new();
    let mut expenses = Vec::new();
    let mut total_income_zar = Decimal::ZERO;
    let mut total_expenses_zar = Decimal::ZERO;
    for account in accounts {
        let Some(&balance) = balances.get(&account.id) else {
            continue;
        };
        let (lines, total, amount_zar) = match account.kind {
            AccountType::Income => (&mut income, &mut total_income_zar, negate(balance)),
            AccountType::Expense => (&mut expenses, &mut total_expenses_zar, balance),
            _ => continue,
        };
        *total += amount_zar;
        lines.push(ProfitLossLine {
            code: account.code.clone(),
            name: account.name.clone(),
            amount_zar,
        });
    }
    ProfitLossReport {
        from_date,
        to_date,
        income,
        expenses,
        total_income_zar,
        total_expenses_zar,
        net_profit_zar: total_income_zar - total_expenses_zar,
    }
}

pub fn financial_year_start(as_of: NaiveDate, start_month: i32) -> Option<NaiveDate> {
    let month = u32::try_from(start_month).ok()?;
    let year = as_of.year() - i32::from(as_of.month() < month);
    NaiveDate::from_ymd_opt(year, month, 1)
}

pub fn project_balance_sheet(
    accounts: Vec<Account>,
    balances: &HashMap<Uuid, Decimal>,
    earlier: &HashMap<Uuid, Decimal>,
    as_of: NaiveDate,
    year_start: NaiveDate,
) -> BalanceSheetReport {
    let mut assets = Vec::new();
    let mut liabilities = Vec::new();
    let mut equity = Vec::new();
    let mut profit_total = Decimal::ZERO;
    let mut profit_earlier = Decimal::ZERO;
    for account in accounts {
        let Some(&balance) = balances.get(&account.id) else {
            continue;
        };
        let (lines, balance_zar) = match account.kind {
            AccountType::Asset => (&mut assets, balance),
            AccountType::Liability => (&mut liabilities, negate(balance)),
            AccountType::Equity => (&mut equity, negate(balance)),
            _ => {
                profit_total -= balance;
                profit_earlier -= earlier.get(&account.id).copied().unwrap_or_default();
                continue;
            }
        };
        lines.push(BalanceSheetLine {
            code: account.code,
            name: account.name,
            r#type: account.kind,
            balance_zar,
        });
    }
    BalanceSheetReport {
        as_of,
        equity_zar: profit_total + equity.iter().map(|line| line.balance_zar).sum::<Decimal>(),
        total_assets_zar: assets.iter().map(|line| line.balance_zar).sum(),
        total_liabilities_zar: liabilities.iter().map(|line| line.balance_zar).sum(),
        assets,
        liabilities,
        equity,
        financial_year_start: Some(year_start),
        profit_this_year_zar: profit_total - profit_earlier,
        profit_earlier_years_zar: profit_earlier,
    }
}

pub fn project_trial_balance(
    accounts: Vec<Account>,
    balances: &HashMap<Uuid, Decimal>,
    as_of: NaiveDate,
) -> TrialBalanceReport {
    let lines: Vec<_> = accounts
        .into_iter()
        .filter_map(|account| {
            let &net = balances.get(&account.id)?;
            let (debit_zar, credit_zar) = if net > Decimal::ZERO {
                (net, Decimal::ZERO)
            } else {
                (Decimal::ZERO, negate(net))
            };
            Some(TrialBalanceLine {
                code: account.code,
                name: account.name,
                debit_zar,
                credit_zar,
            })
        })
        .collect();
    TrialBalanceReport {
        as_of,
        total_debit_zar: lines.iter().map(|line| line.debit_zar).sum(),
        total_credit_zar: lines.iter().map(|line| line.credit_zar).sum(),
        lines,
    }
}

pub struct StockRow {
    pub location_id: Uuid,
    pub location_name: String,
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub on_hand: Decimal,
    pub unit_cost_zar: Option<Decimal>,
    pub updated_at: Timestamp,
}

impl StockRow {
    fn value(&self) -> Decimal {
        self.unit_cost_zar
            .filter(|_| self.on_hand > Decimal::ZERO)
            .map_or(Decimal::ZERO, |cost| round_money(self.on_hand * cost))
    }
}

pub fn project_stock(rows: Vec<StockRow>) -> StockValuationReport {
    let lines: Vec<_> = rows
        .into_iter()
        .map(|row| StockValuationLine {
            value_zar: row.value(),
            location_id: row.location_id,
            location_name: row.location_name,
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            on_hand: Quantity(row.on_hand),
            unit_cost_zar: row.unit_cost_zar,
        })
        .collect();
    StockValuationReport {
        total_on_hand: Quantity(lines.iter().map(|line| line.on_hand.0).sum()),
        total_value_zar: round_money(lines.iter().map(|line| line.value_zar).sum()),
        lines,
    }
}

pub fn project_aged_stock(rows: Vec<StockRow>, now: Timestamp) -> AgedStockReport {
    let mut buckets: Vec<_> = [
        ("0-90", "0–90 days"),
        ("91-180", "91–180 days"),
        ("180+", "180+ days"),
    ]
    .into_iter()
    .map(|(bucket, label)| AgedStockBucket {
        bucket: bucket.into(),
        label: label.into(),
        qty: Quantity::default(),
        value_zar: Decimal::ZERO,
        lines: Vec::new(),
    })
    .collect();
    for row in rows {
        let days = (*now - *row.updated_at).num_days().max(0);
        let bucket = &mut buckets[match days {
            ..=89 => 0,
            90..=179 => 1,
            _ => 2,
        }];
        let value_zar = row.value();
        bucket.qty.0 += row.on_hand;
        bucket.value_zar += value_zar;
        bucket.lines.push(AgedStockLine {
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            location_id: row.location_id,
            location_name: row.location_name,
            on_hand: Quantity(row.on_hand),
            value_zar,
            days,
            bucket: bucket.bucket.clone(),
        });
    }
    for bucket in &mut buckets {
        bucket.value_zar = round_money(bucket.value_zar);
    }
    AgedStockReport {
        total_qty: Quantity(buckets.iter().map(|bucket| bucket.qty.0).sum()),
        total_value_zar: round_money(buckets.iter().map(|bucket| bucket.value_zar).sum()),
        buckets,
    }
}

/// The decimal digit class used by the legacy query pattern.
pub fn is_decimal_digit(value: char) -> bool {
    use unicode_general_category::{GeneralCategory, get_general_category};
    get_general_category(value) == GeneralCategory::DecimalNumber
}

/// Python parses decimal digits in the year and ASCII digits in the month.
pub fn normalize_commission_month(month: &str) -> super::error::Result<String> {
    let (year, number) = month
        .split_once('-')
        .ok_or_else(|| super::error::Error::validation("month must be YYYY-MM"))?;
    let mut normalized = String::new();
    for digit in year.chars() {
        if !is_decimal_digit(digit) {
            return Err(super::error::Error::validation("month must be YYYY-MM"));
        }
        let code = u32::from(digit);
        let mut start = code;
        while start
            .checked_sub(1)
            .and_then(char::from_u32)
            .is_some_and(is_decimal_digit)
        {
            start -= 1;
        }
        let value = (code - start) % 10;
        normalized.push(char::from(b'0' + value as u8));
    }
    normalized.push('-');
    normalized.push_str(number);
    Ok(normalized)
}
