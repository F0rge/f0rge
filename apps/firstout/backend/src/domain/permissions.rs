//! The permission catalogue, the role presets and what each kind of route requires.

use super::text::strip;
use std::collections::BTreeSet;

pub const USERS_MANAGE: &str = "users.manage";
pub const SETTINGS_MUTATE: &str = "settings.mutate";
pub const CATALOGUE_MUTATE: &str = "catalogue.mutate";
pub const PO_RAISE: &str = "po.raise";
pub const STOCK_RECEIVE: &str = "stock.receive";
pub const STOCK_TRANSFER: &str = "stock.transfer";
pub const STOCK_ADJUST: &str = "stock.adjust";
pub const STOCK_COST_VIEW: &str = "stock.cost.view";
pub const TILL_SELL: &str = "till.sell";
pub const TILL_DISCOUNT: &str = "till.discount";
pub const SALES_RETURNS: &str = "sales.returns";
pub const SALES_REFUNDS: &str = "sales.refunds";
pub const SALES_LAYBYS: &str = "sales.laybys";
pub const SALES_QUOTES: &str = "sales.quotes";
pub const SALES_ORDERS: &str = "sales.orders";
pub const SALES_DELIVERIES: &str = "sales.deliveries";
pub const SALES_CUSTOMERS: &str = "sales.customers";
/// A unit price other than the one Sale line pricing resolved (ADR 0002).
pub const SALES_PRICE_OVERRIDE: &str = "sales.price_override";
pub const BOOKS_MUTATE: &str = "books.mutate";
pub const BOOKS_JOURNALS: &str = "books.journals";

/// Every key, in display order.
pub const PERMISSION_CATALOG: [&str; 20] = [
    USERS_MANAGE,
    SETTINGS_MUTATE,
    CATALOGUE_MUTATE,
    PO_RAISE,
    STOCK_RECEIVE,
    STOCK_TRANSFER,
    STOCK_ADJUST,
    STOCK_COST_VIEW,
    TILL_SELL,
    TILL_DISCOUNT,
    SALES_RETURNS,
    SALES_REFUNDS,
    SALES_LAYBYS,
    SALES_QUOTES,
    SALES_ORDERS,
    SALES_DELIVERIES,
    SALES_CUSTOMERS,
    SALES_PRICE_OVERRIDE,
    BOOKS_MUTATE,
    BOOKS_JOURNALS,
];

pub const SLUG_OWNER: &str = "owner";
pub const SLUG_BUYER: &str = "buyer";
pub const SLUG_WAREHOUSE: &str = "warehouse";
pub const SLUG_TILL: &str = "till";
pub const SLUG_BOOKS: &str = "books";

/// A caller needs one of these keys. Empty means any signed-in colleague.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Require(pub &'static [&'static str]);

/// Declares the constants and `Require::ALL` from one list.
macro_rules! requirements {
    ($($(#[$meta:meta])* $name:ident = [$($key:expr),*];)+) => {
        /// The names match Python's `require_*` dependencies in `app/dependencies/auth.py`.
        impl Require {
            $($(#[$meta])* pub const $name: Self = Self(&[$($key),*]);)+

            /// Every requirement with its name, for tests that check them all.
            pub const ALL: &'static [(&'static str, Self)] = &[$((stringify!($name), Self::$name)),+];
        }
    };
}

requirements! {
    /// Any signed-in colleague, Python's bare `get_current_user_id`.
    STAFF = [];
    TILL = [TILL_SELL];
    LAYBYS = [SALES_LAYBYS];
    QUOTES = [SALES_QUOTES];
    ORDERS = [SALES_ORDERS];
    STOREFRONT_REFUNDS = [SALES_REFUNDS];
    STOREFRONT_HANDOFF_READ = [SALES_ORDERS, SALES_REFUNDS, SALES_DELIVERIES];
    OWNER = [USERS_MANAGE];
    SETTINGS = [SETTINGS_MUTATE];
    LOCATION_MUTATE = [STOCK_RECEIVE];
    CATALOGUE_MUTATE = [CATALOGUE_MUTATE];
    PO_LINE_EDIT = [CATALOGUE_MUTATE, USERS_MANAGE];
    RETURNS_MUTATE = [SALES_RETURNS];
    DELIVERIES_MUTATE = [SALES_DELIVERIES];
    RECEIVE = [STOCK_RECEIVE];
    TRANSFER = [STOCK_TRANSFER];
    TRANSFER_RECEIVE = [STOCK_TRANSFER, TILL_SELL];
    BOOKS_MUTATE = [BOOKS_MUTATE];
    CUSTOMERS_MUTATE = [SALES_CUSTOMERS];
    CUSTOMERS_PATCH = [SALES_CUSTOMERS, USERS_MANAGE, PO_RAISE];
    HOME_PERFORMANCE = [BOOKS_MUTATE, CATALOGUE_MUTATE, PO_RAISE];
    COST_AUDIT_VIEW = [STOCK_COST_VIEW];
    PICKS_MUTATE = [STOCK_TRANSFER, TILL_SELL, SALES_DELIVERIES];
    /// Commission amounts are pay information: books or staff managers only.
    COMMISSION_VIEW = [BOOKS_MUTATE, USERS_MANAGE];
    /// Names of active sales colleagues for the till and invoice screens.
    SALES_STAFF_OPTIONS = [TILL_SELL, SALES_QUOTES, BOOKS_MUTATE, USERS_MANAGE];
}

pub struct RolePreset {
    pub slug: &'static str,
    pub name: &'static str,
    pub keys: &'static [&'static str],
}

/// The built-in roles, in seeding order.
pub const ROLE_PRESETS: [RolePreset; 5] = [
    RolePreset {
        slug: SLUG_OWNER,
        name: "Owner",
        keys: &PERMISSION_CATALOG,
    },
    RolePreset {
        slug: SLUG_BUYER,
        name: "Buyer",
        keys: &[CATALOGUE_MUTATE, PO_RAISE, STOCK_COST_VIEW],
    },
    RolePreset {
        slug: SLUG_WAREHOUSE,
        name: "Warehouse",
        keys: &[
            STOCK_RECEIVE,
            STOCK_TRANSFER,
            STOCK_ADJUST,
            SALES_RETURNS,
            SALES_QUOTES,
            SALES_DELIVERIES,
            // Discounts quotes, as its role slug used to allow; no till.sell (ADR 0002).
            TILL_DISCOUNT,
        ],
    },
    RolePreset {
        slug: SLUG_TILL,
        name: "Till",
        keys: &[
            TILL_SELL,
            TILL_DISCOUNT,
            SALES_RETURNS,
            SALES_LAYBYS,
            SALES_QUOTES,
            SALES_ORDERS,
            SALES_DELIVERIES,
            SALES_CUSTOMERS,
        ],
    },
    RolePreset {
        slug: SLUG_BOOKS,
        name: "Books",
        keys: &[
            BOOKS_MUTATE,
            BOOKS_JOURNALS,
            SALES_CUSTOMERS,
            STOCK_COST_VIEW,
            SALES_REFUNDS,
        ],
    },
];

pub fn role_preset(slug: &str) -> Option<&'static RolePreset> {
    ROLE_PRESETS.iter().find(|preset| preset.slug == slug)
}

/// The keys sorted and without duplicates, or the sentence that names the unknown ones.
pub fn validate_permission_keys(keys: &[String]) -> Result<BTreeSet<String>, String> {
    let unknown: BTreeSet<&str> = keys
        .iter()
        .map(String::as_str)
        .filter(|key| !PERMISSION_CATALOG.contains(key))
        .collect();
    if unknown.is_empty() {
        return Ok(keys.iter().cloned().collect());
    }
    let names: Vec<&str> = unknown.into_iter().collect();
    Err(format!("Unknown permission keys: {}", names.join(", ")))
}

pub fn slugify_role_name(name: &str, suffix: Option<u32>) -> String {
    let mut slug = String::new();
    for ch in strip(name).to_lowercase().chars() {
        if ch.is_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let trimmed = slug.trim_matches('-');
    let base = if trimmed.is_empty() { "role" } else { trimmed };
    let full = match suffix {
        Some(number) => format!("{base}-{number}"),
        None => base.to_owned(),
    };
    full.chars().take(32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_requirement_names_catalogue_keys() {
        for (name, require) in Require::ALL {
            assert_eq!(require.0.is_empty(), *name == "STAFF", "{name}");
            assert!(
                require.0.iter().all(|key| PERMISSION_CATALOG.contains(key)),
                "{name}"
            );
        }
    }

    #[test]
    fn role_names_become_slugs() {
        assert_eq!(slugify_role_name("  Showroom till ", None), "showroom-till");
        assert_eq!(slugify_role_name("Till & stock!", Some(2)), "till-stock-2");
        assert_eq!(slugify_role_name("!!!", None), "role");
        assert_eq!(slugify_role_name(&"a".repeat(40), None).len(), 32);
    }

    #[test]
    fn unknown_keys_are_named_once_in_order() {
        let keys = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            validate_permission_keys(&keys(&["z", TILL_SELL, "a", "z"])),
            Err("Unknown permission keys: a, z".into())
        );
        let sorted = validate_permission_keys(&keys(&[TILL_SELL, PO_RAISE, TILL_SELL])).unwrap();
        assert_eq!(
            sorted.into_iter().collect::<Vec<_>>(),
            [PO_RAISE, TILL_SELL]
        );
    }
}
