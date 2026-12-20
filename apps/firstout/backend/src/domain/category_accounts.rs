//! Which accounts a SKU posts to, by its category.

use std::collections::HashMap;

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    accounts::{CODE_COGS, CODE_SALES, CategoryCodes},
    text::strip,
    time::Timestamp,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CategoryAccountMapResponse)]
pub struct CategoryAccountMap {
    pub id: Uuid,
    pub category: String,
    pub sales_code: String,
    pub cogs_code: String,
    pub stock_adj_code: String,
    pub count_var_code: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl CategoryAccountMap {
    pub fn codes(&self) -> CategoryCodes<'_> {
        CategoryCodes {
            category: &self.category,
            sales: &self.sales_code,
            cogs: &self.cogs_code,
            stock_adjustment: &self.stock_adj_code,
            count_variance: &self.count_var_code,
        }
    }
}

/// Every category's accounts, for choosing the codes of a journal's lines. Pass each function
/// the SKU's category; without a SKU, a category or a map the general account is used.
/// Load it with `application::category_accounts::posting`.
#[derive(Debug, Clone, Default)]
pub struct CategoryPosting(HashMap<String, CategoryAccountMap>);

impl CategoryPosting {
    pub fn new(maps: Vec<CategoryAccountMap>) -> Self {
        let by_name = maps
            .into_iter()
            .map(|map| (map.category.to_lowercase(), map));
        Self(by_name.collect())
    }

    pub fn map_for(&self, category: Option<&str>) -> Option<&CategoryAccountMap> {
        self.0.get(&strip(category?).to_lowercase())
    }

    pub fn sales_code(&self, category: Option<&str>) -> &str {
        self.map_for(category)
            .map_or(CODE_SALES, |map| &map.sales_code)
    }

    pub fn cogs_code(&self, category: Option<&str>) -> &str {
        self.map_for(category)
            .map_or(CODE_COGS, |map| &map.cogs_code)
    }

    pub fn stock_adj_code(&self, category: Option<&str>) -> &str {
        self.map_for(category)
            .map_or(CODE_COGS, |map| &map.stock_adj_code)
    }

    pub fn count_var_code(&self, category: Option<&str>) -> &str {
        self.map_for(category)
            .map_or(CODE_COGS, |map| &map.count_var_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_the_category_whatever_its_capitals_else_the_general_accounts() {
        let now = Timestamp::new("2026-01-01T00:00:00".parse().unwrap());
        let posting = CategoryPosting::new(vec![CategoryAccountMap {
            id: Uuid::nil(),
            category: "Seating".into(),
            sales_code: "4010".into(),
            cogs_code: "5010".into(),
            stock_adj_code: "5110".into(),
            count_var_code: "5210".into(),
            created_at: now,
            updated_at: now,
        }]);
        let codes = |category| {
            [
                posting.sales_code(category),
                posting.cogs_code(category),
                posting.stock_adj_code(category),
                posting.count_var_code(category),
            ]
        };
        assert_eq!(codes(Some(" SEATING ")), ["4010", "5010", "5110", "5210"]);
        for unmapped in [None, Some("  "), Some("Lamps")] {
            assert_eq!(codes(unmapped), ["4000", "5000", "5000", "5000"]);
        }
    }
}
