//! Which accounts each SKU category posts to.

use crate::{
    domain::{
        accounts::CategoryCodes,
        category_accounts::{CategoryAccountMap, CategoryPosting},
        error::{Found, Result},
    },
    infrastructure::db::{Tx, accounts},
};

/// The business's category accounts, to choose the codes of posting lines. Load it once per
/// request.
pub fn posting(tx: &mut Tx<'_>) -> Result<CategoryPosting> {
    Ok(CategoryPosting::new(list(tx)?))
}

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<CategoryAccountMap>> {
    Ok(accounts::list_category_maps(tx)?)
}

/// Sets the accounts of a category, and the spelling of its name.
pub fn upsert(tx: &mut Tx<'_>, codes: &CategoryCodes<'_>) -> Result<CategoryAccountMap> {
    for code in [
        codes.sales,
        codes.cogs,
        codes.stock_adjustment,
        codes.count_variance,
    ] {
        accounts::by_code(tx, code)?.found(&format!("Account {code} not found"))?;
    }
    let now = tx.now();
    Ok(match accounts::category_map(tx, codes.category)? {
        None => accounts::insert_category_map(tx, codes, now)?,
        Some(map) if map.codes() == *codes => map,
        Some(map) => accounts::save_category_map(tx, &map, codes, now)?,
    })
}
