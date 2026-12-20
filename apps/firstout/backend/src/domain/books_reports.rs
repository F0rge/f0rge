//! Books workspace read models.
use crate::domain::{
    accounts::{
        Account, AccountType, CATEGORY_ACCOUNTS, CODE_COGS, CODE_INVENTORY,
        CODE_INVENTORY_CLEARING, CODE_STOREFRONT_CLEARING, CODE_SUPPLIER_CLEARING, TaxTreatment,
    },
    category_accounts::CategoryAccountMap,
    journals::{JournalDocumentType, JournalStatus},
    reports::{ProfitLossLine, project_profit_loss},
    time::Timestamp,
    vat201::{Vat201PeriodEventAction, VatDocument},
};
use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LedgerAccount {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub r#type: AccountType,
    pub is_bank: bool,
    pub tax_treatment: TaxTreatment,
    pub is_archived: bool,
    pub is_system: bool,
    #[schema(inline)]
    pub created_at: Timestamp,
    #[schema(inline)]
    pub updated_at: Timestamp,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub opening: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub movement: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub closing: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub debit: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub credit: Option<Decimal>,
    pub active: bool,
    #[schema(value_type = Vec<crate::domain::money::DecimalText>, inline)]
    pub month_ends: Vec<Decimal>,
    pub clearing_since: Option<NaiveDate>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BooksMonth {
    pub month: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub sales: Decimal,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub net_profit: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BooksProfit {
    pub income: Vec<ProfitLossLine>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub sales: Decimal,
    pub cost_of_sales: Option<Vec<ProfitLossLine>>,
    pub operating_expenses: Option<Vec<ProfitLossLine>>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub gross_profit: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub net_profit: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BooksLedger {
    pub accounts: Vec<LedgerAccount>,
    pub profit: BooksProfit,
    pub months: Vec<BooksMonth>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReconciliationProgress {
    pub code: String,
    pub name: String,
    pub last_imported: Option<NaiveDate>,
    pub first_unmatched: Option<NaiveDate>,
    pub matched_through: Option<NaiveDate>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PreLockSummary {
    pub late_count: i64,
    pub late_journals: Vec<Uuid>,
    pub banks: Vec<ReconciliationProgress>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VatHistoryItem {
    pub id: Uuid,
    pub action: Vat201PeriodEventAction,
    pub actor: String,
    #[schema(inline)]
    pub created_at: Timestamp,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VatSources {
    pub documents: Vec<VatDocument>,
    pub events: Vec<VatHistoryItem>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AccountLedgerRow {
    pub line_id: Uuid,
    pub entry_id: Uuid,
    pub entry_date: NaiveDate,
    pub journal_number: Option<String>,
    pub document_type: JournalDocumentType,
    pub document_id: Uuid,
    pub document_number: Option<String>,
    pub source: Option<String>,
    pub party: Option<String>,
    pub memo: Option<String>,
    pub status: JournalStatus,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
    pub reconciled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AccountLedger {
    pub account_id: Uuid,
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub opening_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub closing_zar: Decimal,
    pub items: Vec<AccountLedgerRow>,
}

pub struct LedgerMonth {
    pub account_id: Uuid,
    pub month: NaiveDate,
    pub net: Decimal,
    pub period_debit: Option<Decimal>,
    pub period_credit: Option<Decimal>,
}

pub struct ClearingDay {
    pub account_id: Uuid,
    pub date: NaiveDate,
    pub net: Decimal,
}

pub const CLEARING: [&str; 3] = [
    CODE_INVENTORY_CLEARING,
    CODE_SUPPLIER_CLEARING,
    CODE_STOREFRONT_CLEARING,
];

pub struct CostCodes {
    cogs: HashSet<String>,
    pub restricted: HashSet<String>,
}

impl CostCodes {
    pub fn from_maps(maps: Vec<CategoryAccountMap>) -> Self {
        let cogs: HashSet<_> = std::iter::once(CODE_COGS.to_owned())
            .chain(
                CATEGORY_ACCOUNTS
                    .iter()
                    .filter(|(code, _, _)| code.starts_with("50"))
                    .map(|(code, _, _)| (*code).into()),
            )
            .chain(maps.iter().map(|map| map.cogs_code.clone()))
            .collect();
        let restricted = std::iter::once(CODE_INVENTORY.to_owned())
            .chain(cogs.iter().cloned())
            .chain(
                CATEGORY_ACCOUNTS
                    .iter()
                    .filter(|(_, _, kind)| *kind == AccountType::Expense)
                    .map(|(code, _, _)| (*code).into()),
            )
            .chain(
                maps.into_iter()
                    .flat_map(|map| [map.stock_adj_code, map.count_var_code]),
            )
            .collect();
        Self { cogs, restricted }
    }
}

/// First day of a month at an offset before the statement end.
pub fn month_start(end: NaiveDate, months_before: u32) -> NaiveDate {
    end.with_day(1)
        .and_then(|month| month.checked_sub_months(Months::new(months_before)))
        .unwrap_or(end)
}

pub fn project_ledger(
    accounts: Vec<Account>,
    costs: CostCodes,
    totals: Vec<LedgerMonth>,
    clearing_days: Vec<ClearingDay>,
    start: NaiveDate,
    end: NaiveDate,
    hide_cost: bool,
) -> BooksLedger {
    let month_starts: Vec<_> = (0..12)
        .rev()
        .map(|offset| month_start(end, offset))
        .collect();
    let mut debits = HashMap::<_, Decimal>::new();
    let mut credits = HashMap::<_, Decimal>::new();
    let mut monthly = HashMap::<_, HashMap<_, Decimal>>::new();
    let mut clearing_running = HashMap::<_, Decimal>::new();
    let mut since = HashMap::new();
    for row in totals {
        monthly
            .entry(row.month)
            .or_default()
            .insert(row.account_id, row.net);
        if let (Some(debit), Some(credit)) = (row.period_debit, row.period_credit) {
            *debits.entry(row.account_id).or_default() += debit;
            *credits.entry(row.account_id).or_default() += credit;
        }
    }
    let before_chart = month_start(end, 12);
    for row in clearing_days {
        let running = clearing_running.entry(row.account_id).or_default();
        *running += row.net;
        if running.is_zero() {
            since.remove(&row.account_id);
        } else {
            since.entry(row.account_id).or_insert(row.date);
        }
    }

    let movement: HashMap<_, _> = debits
        .iter()
        .map(|(&id, &debit)| (id, debit - credits[&id]))
        .collect();
    let pl = project_profit_loss(&accounts, &movement, start, end);
    let (cost_of_sales, operating_expenses, gross_profit, net_profit) = if hide_cost {
        (None, None, None, None)
    } else {
        let (cost, operating): (Vec<_>, Vec<_>) = pl
            .expenses
            .into_iter()
            .partition(|line| costs.cogs.contains(&line.code));
        let gross = pl.total_income_zar - cost.iter().map(|line| line.amount_zar).sum::<Decimal>();
        (
            Some(cost),
            Some(operating),
            Some(gross),
            Some(pl.net_profit_zar),
        )
    };
    let profit = BooksProfit {
        income: pl.income,
        sales: pl.total_income_zar,
        cost_of_sales,
        operating_expenses,
        gross_profit,
        net_profit,
    };

    let months = month_starts
        .iter()
        .map(|&month| {
            let report =
                project_profit_loss(&accounts, monthly.entry(month).or_default(), month, end);
            BooksMonth {
                month,
                sales: report.total_income_zar,
                net_profit: (!hide_cost).then_some(report.net_profit_zar),
            }
        })
        .collect();
    let accounts = accounts
        .into_iter()
        .map(|account| {
            let id = account.id;
            let hidden = hide_cost && costs.restricted.contains(&account.code);
            let mut closing = monthly
                .get(&before_chart)
                .and_then(|opening| opening.get(&id))
                .copied()
                .unwrap_or_default();
            let month_ends = if hidden {
                Vec::new()
            } else {
                month_starts
                    .iter()
                    .map(|month| {
                        closing += monthly[month].get(&id).copied().unwrap_or_default();
                        closing
                    })
                    .collect()
            };
            let delta = movement.get(&id).copied().unwrap_or_default();
            LedgerAccount {
                id,
                code: account.code,
                name: account.name,
                r#type: account.kind,
                is_bank: account.is_bank,
                is_archived: account.is_archived,
                is_system: account.is_system,
                tax_treatment: account.tax_treatment,
                created_at: account.created_at,
                updated_at: account.updated_at,
                opening: (!hidden).then_some(closing - delta),
                movement: (!hidden).then_some(delta),
                closing: (!hidden).then_some(closing),
                debit: (!hidden).then(|| debits.get(&id).copied().unwrap_or_default()),
                credit: (!hidden).then(|| credits.get(&id).copied().unwrap_or_default()),
                active: !hidden && movement.contains_key(&id),
                month_ends,
                clearing_since: since.get(&id).copied().filter(|_| !hidden),
            }
        })
        .collect();
    BooksLedger {
        accounts,
        profit,
        months,
    }
}

pub fn account_summary(
    account_id: Uuid,
    from_date: NaiveDate,
    to_date: NaiveDate,
    opening_zar: Decimal,
    mut items: Vec<AccountLedgerRow>,
) -> AccountLedger {
    let mut running = Decimal::ZERO;
    let mut debit_zar = Decimal::ZERO;
    let mut credit_zar = Decimal::ZERO;
    for item in &mut items {
        debit_zar += item.debit_zar;
        credit_zar += item.credit_zar;
        running += item.debit_zar - item.credit_zar;
        item.balance_zar = opening_zar + running;
    }
    AccountLedger {
        account_id,
        from_date,
        to_date,
        opening_zar,
        debit_zar,
        credit_zar,
        closing_zar: opening_zar + debit_zar - credit_zar,
        items,
    }
}
