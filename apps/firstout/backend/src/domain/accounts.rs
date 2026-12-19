//! The chart of accounts every business starts with, and how it posts by SKU category.
//!
//! Lane i-ledger owns posting; the constants live here because every tenant is seeded with
//! them.

use uuid::Uuid;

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
pub struct CategoryCodes {
    pub category: &'static str,
    pub sales: &'static str,
    pub cogs: &'static str,
    pub stock_adjustment: &'static str,
    pub count_variance: &'static str,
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

pub const CATEGORY_MAPS: [CategoryCodes; 7] = [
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
