//! Ledger accounts, and the chart of accounts every business starts with.

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    time::Timestamp,
};
use crate::text_enum;

text_enum! {
    pub enum AccountType {
        Asset = "asset",
        Liability = "liability",
        Equity = "equity",
        Income = "income",
        Expense = "expense",
    }
}

text_enum! {
    pub enum TaxTreatment { None = "none", Vat15 = "vat15" }
}

impl AccountType {
    pub fn default_tax_treatment(self) -> TaxTreatment {
        match self {
            Self::Income | Self::Expense => TaxTreatment::Vat15,
            Self::Asset | Self::Liability | Self::Equity => TaxTreatment::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub kind: AccountType,
    pub is_system: bool,
    pub is_archived: bool,
    pub is_bank: bool,
    pub tax_treatment: TaxTreatment,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Account {
    /// New postings never go to an archived account.
    pub fn require_postable(&self) -> Result<()> {
        if self.is_archived {
            return Err(Error::conflict(format!(
                "Account {} is archived",
                self.code
            )));
        }
        Ok(())
    }

    /// Why bank coding may not post here, when it may not.
    pub fn control_account_reason(&self) -> Option<String> {
        CONTROL_ACCOUNT_CODES
            .contains(&self.code.as_str())
            .then(|| {
                format!(
                    "{} {} is a control account. Use Match to settle an invoice or bill.",
                    self.code, self.name
                )
            })
    }

    /// The one check for bank rules, recode and journals posted from a bank line.
    pub fn require_bank_coding(&self) -> Result<()> {
        match self.control_account_reason() {
            Some(reason) => Err(Error::validation(reason)),
            None => Ok(()),
        }
    }
}

/// Why an account cannot be archived, when it cannot.
pub fn archive_block_reason(is_system: bool, balance: Decimal) -> Option<&'static str> {
    if is_system {
        Some("System posting accounts are protected")
    } else if !balance.is_zero() {
        Some("Clear the account balance before archiving it")
    } else {
        None
    }
}

pub fn require_bank_flag_allowed(kind: AccountType, is_bank: bool) -> Result<()> {
    if is_bank && kind != AccountType::Asset {
        return Err(Error::validation(
            "Only asset accounts can be bank reconciliation targets",
        ));
    }
    Ok(())
}

/// What a PATCH may change. `None` leaves the field alone.
#[derive(Debug, Clone, Default)]
pub struct AccountChange {
    pub name: Option<String>,
    pub is_archived: Option<bool>,
    pub tax_treatment: Option<TaxTreatment>,
    pub is_bank: Option<bool>,
}

/// An account with its balance: debits less credits, so a credit balance is negative.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AccountResponse {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub r#type: AccountType,
    pub is_system: bool,
    pub is_archived: bool,
    pub is_bank: bool,
    pub tax_treatment: TaxTreatment,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl AccountResponse {
    pub fn new(account: Account, balance_zar: Decimal) -> Self {
        Self {
            id: account.id,
            code: account.code,
            name: account.name,
            r#type: account.kind,
            is_system: account.is_system,
            is_archived: account.is_archived,
            is_bank: account.is_bank,
            tax_treatment: account.tax_treatment,
            balance_zar,
            created_at: account.created_at,
            updated_at: account.updated_at,
        }
    }
}

/// What an account picker shows.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AccountOption {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub r#type: AccountType,
    pub is_bank: bool,
    pub tax_treatment: TaxTreatment,
    pub is_archived: bool,
}

impl From<Account> for AccountOption {
    fn from(account: Account) -> Self {
        Self {
            id: account.id,
            code: account.code,
            name: account.name,
            r#type: account.kind,
            is_bank: account.is_bank,
            tax_treatment: account.tax_treatment,
            is_archived: account.is_archived,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    pub code: String,
    pub name: String,
    pub kind: AccountType,
    pub is_system: bool,
    pub is_bank: bool,
    pub tax_treatment: TaxTreatment,
}

impl NewAccount {
    /// An account the system needs: it cannot be renamed or removed by staff.
    pub fn system(code: &str, name: &str, kind: AccountType, is_bank: bool) -> Self {
        Self {
            code: code.to_owned(),
            name: name.to_owned(),
            kind,
            is_system: true,
            is_bank,
            tax_treatment: kind.default_tax_treatment(),
        }
    }
}

/// The accounts one SKU category posts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryCodes<'a> {
    pub category: &'a str,
    pub sales: &'a str,
    pub cogs: &'a str,
    pub stock_adjustment: &'a str,
    pub count_variance: &'a str,
}

pub const CODE_BANK: &str = "1100";
pub const CODE_CREDIT_CARD: &str = "1110";
pub const CODE_PETTY_CASH: &str = "1120";
pub const CODE_INVENTORY_CLEARING: &str = "1130";
pub const CODE_SUPPLIER_CLEARING: &str = "1140";
pub const CODE_STOREFRONT_CLEARING: &str = "1150";
pub const CODE_AR: &str = "1200";
pub const CODE_INVENTORY: &str = "1300";
pub const CODE_AP: &str = "2100";
pub const CODE_VAT: &str = "2200";
pub const CODE_DEPOSITS: &str = "2300";
pub const CODE_OPENING: &str = "3000";
pub const CODE_SALES: &str = "4000";
pub const CODE_COGS: &str = "5000";
pub const CODE_FX: &str = "6100";

/// Invoices, bills and VAT returns own these balances. Bank coding never posts to them.
pub const CONTROL_ACCOUNT_CODES: [&str; 3] = [CODE_AR, CODE_AP, CODE_VAT];

type Entry = (&'static str, &'static str, AccountType);

pub const CHART_OF_ACCOUNTS: [Entry; 11] = [
    (CODE_BANK, "Bank", AccountType::Asset),
    (
        CODE_STOREFRONT_CLEARING,
        "Storefront gateway clearing",
        AccountType::Asset,
    ),
    (CODE_AR, "Accounts receivable", AccountType::Asset),
    (CODE_INVENTORY, "Inventory", AccountType::Asset),
    (CODE_AP, "Accounts payable", AccountType::Liability),
    (CODE_VAT, "VAT control", AccountType::Liability),
    (CODE_DEPOSITS, "Customer deposits", AccountType::Liability),
    (CODE_OPENING, "Opening balances", AccountType::Equity),
    (CODE_SALES, "Sales", AccountType::Income),
    (CODE_COGS, "Cost of goods sold", AccountType::Expense),
    (CODE_FX, "Foreign exchange gain/loss", AccountType::Expense),
];

/// Profit and loss accounts per furniture category. 4000 and 5000 stay as fallbacks.
pub const CATEGORY_ACCOUNTS: [Entry; 28] = [
    ("4010", "Sales – Seating", AccountType::Income),
    ("4020", "Sales – Tables", AccountType::Income),
    ("4030", "Sales – Storage", AccountType::Income),
    ("4040", "Sales – Decor", AccountType::Income),
    ("4050", "Sales – Bedroom", AccountType::Income),
    ("4060", "Sales – Dining", AccountType::Income),
    ("4070", "Sales – Outdoor", AccountType::Income),
    ("5010", "COGS – Seating", AccountType::Expense),
    ("5020", "COGS – Tables", AccountType::Expense),
    ("5030", "COGS – Storage", AccountType::Expense),
    ("5040", "COGS – Decor", AccountType::Expense),
    ("5050", "COGS – Bedroom", AccountType::Expense),
    ("5060", "COGS – Dining", AccountType::Expense),
    ("5070", "COGS – Outdoor", AccountType::Expense),
    ("5110", "Stock adj – Seating", AccountType::Expense),
    ("5120", "Stock adj – Tables", AccountType::Expense),
    ("5130", "Stock adj – Storage", AccountType::Expense),
    ("5140", "Stock adj – Decor", AccountType::Expense),
    ("5150", "Stock adj – Bedroom", AccountType::Expense),
    ("5160", "Stock adj – Dining", AccountType::Expense),
    ("5170", "Stock adj – Outdoor", AccountType::Expense),
    ("5210", "Count var – Seating", AccountType::Expense),
    ("5220", "Count var – Tables", AccountType::Expense),
    ("5230", "Count var – Storage", AccountType::Expense),
    ("5240", "Count var – Decor", AccountType::Expense),
    ("5250", "Count var – Bedroom", AccountType::Expense),
    ("5260", "Count var – Dining", AccountType::Expense),
    ("5270", "Count var – Outdoor", AccountType::Expense),
];

pub const CATEGORY_MAPS: [CategoryCodes<'static>; 7] = [
    CategoryCodes {
        category: "Seating",
        sales: "4010",
        cogs: "5010",
        stock_adjustment: "5110",
        count_variance: "5210",
    },
    CategoryCodes {
        category: "Tables",
        sales: "4020",
        cogs: "5020",
        stock_adjustment: "5120",
        count_variance: "5220",
    },
    CategoryCodes {
        category: "Storage",
        sales: "4030",
        cogs: "5030",
        stock_adjustment: "5130",
        count_variance: "5230",
    },
    CategoryCodes {
        category: "Decor",
        sales: "4040",
        cogs: "5040",
        stock_adjustment: "5140",
        count_variance: "5240",
    },
    CategoryCodes {
        category: "Bedroom",
        sales: "4050",
        cogs: "5050",
        stock_adjustment: "5150",
        count_variance: "5250",
    },
    CategoryCodes {
        category: "Dining",
        sales: "4060",
        cogs: "5060",
        stock_adjustment: "5160",
        count_variance: "5260",
    },
    CategoryCodes {
        category: "Outdoor",
        sales: "4070",
        cogs: "5070",
        stock_adjustment: "5170",
        count_variance: "5270",
    },
];

pub const BANK_ACCOUNT_SEEDS: [(&str, &str); 4] = [
    (CODE_CREDIT_CARD, "Credit card"),
    (CODE_PETTY_CASH, "Petty cash"),
    (CODE_INVENTORY_CLEARING, "Inventory clearing"),
    (CODE_SUPPLIER_CLEARING, "Supplier clearing"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn account(code: &str, name: &str, is_archived: bool) -> Account {
        let now = Timestamp::new("2026-01-01T00:00:00".parse().unwrap());
        Account {
            id: Uuid::nil(),
            code: code.into(),
            name: name.into(),
            kind: AccountType::Asset,
            is_system: false,
            is_archived,
            is_bank: false,
            tax_treatment: TaxTreatment::None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn system_accounts_and_open_balances_cannot_be_archived() {
        let cent = Decimal::new(1, 2);
        assert_eq!(
            archive_block_reason(true, cent),
            Some("System posting accounts are protected")
        );
        for balance in [cent, -cent] {
            assert_eq!(
                archive_block_reason(false, balance),
                Some("Clear the account balance before archiving it")
            );
        }
        assert_eq!(archive_block_reason(false, Decimal::new(0, 2)), None);
    }

    #[test]
    fn bank_coding_refuses_control_accounts_and_posting_refuses_archived_ones() {
        let receivable = account(CODE_AR, "Accounts receivable", true);
        assert_eq!(
            receivable.require_bank_coding().unwrap_err().to_string(),
            "1200 Accounts receivable is a control account. Use Match to settle an invoice or bill."
        );
        assert_eq!(
            receivable.require_postable().unwrap_err().to_string(),
            "Account 1200 is archived"
        );
        let bank = account(CODE_BANK, "Bank", false);
        assert!(bank.require_bank_coding().is_ok() && bank.require_postable().is_ok());
        assert!(require_bank_flag_allowed(AccountType::Asset, true).is_ok());
        assert!(require_bank_flag_allowed(AccountType::Income, false).is_ok());
        assert!(require_bank_flag_allowed(AccountType::Income, true).is_err());
    }
}
