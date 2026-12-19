//! Prices the lines of till sales, quotes, sales orders, laybys and books invoices, and their
//! previews. The rule is in `domain::sale_line_pricing`; this reads what it needs.

use std::collections::HashMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{pricing::keys_of, suspect_price::average_costs, team_settings};
use crate::{
    domain::{
        customers::{Customer, PriceClassification},
        error::{Error, Result},
        money::cents,
        permissions::{SALES_PRICE_OVERRIDE, STOCK_COST_VIEW, TILL_DISCOUNT, USERS_MANAGE},
        pricing::{
            is_cin7_generated_price_list, positive, price_list_missing_note,
            resolve_classification_price,
        },
        sale_line_pricing::{
            CataloguePrice, PricingAuthority, SaleLineRequest, SalePricePreview, price_line,
            require_authorised,
        },
        skus::Sku,
        suspect_price::suspect_line_warning,
    },
    infrastructure::db::{Tx, price_lists},
};

/// What a colleague may do to a price. `None`, a portal order or a schedule, may lower nothing.
pub fn authority_of(tx: &mut Tx<'_>, user_id: Option<Uuid>) -> Result<PricingAuthority> {
    let settings = team_settings::find(tx)?;
    let keys = keys_of(tx, user_id)?;
    Ok(PricingAuthority {
        can_discount: keys.contains(TILL_DISCOUNT),
        can_exceed_cap: keys.contains(USERS_MANAGE),
        can_override: keys.contains(SALES_PRICE_OVERRIDE),
        sees_cost: keys.contains(STOCK_COST_VIEW),
        discount_cap: settings.and_then(|settings| settings.max_till_discount_percent),
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PricingOptions {
    /// Applies the list's "till must use a listed price" switch. The till and books invoices
    /// set it; other documents fall back to the classification and Retail.
    pub enforce_required_list: bool,
    /// The rate a stored document keeps. `None` takes the business's rate today.
    pub vat_rate: Option<Decimal>,
}

/// Prices one customer's sale lines for one acting colleague.
pub struct SaleLinePricing<'a> {
    customer: &'a Customer,
    authority: PricingAuthority,
    list: Option<AssignedList>,
    vat_rate: Decimal,
}

/// The customer's list, unless Cin7 made it.
struct AssignedList {
    id: Uuid,
    name: String,
    /// A SKU without a price in the list cannot be sold.
    required: bool,
}

impl<'a> SaleLinePricing<'a> {
    pub fn for_customer(
        tx: &mut Tx<'_>,
        customer: &'a Customer,
        authority: PricingAuthority,
        options: PricingOptions,
    ) -> Result<Self> {
        let vat_rate = match options.vat_rate {
            Some(rate) => rate,
            None => team_settings::current_vat_rate(tx)?,
        };
        let assigned = match customer.price_list_id {
            Some(id) => price_lists::by_id(tx, id)?,
            None => None,
        };
        let list = match assigned {
            Some(list) if !is_cin7_generated_price_list(&list.name) => {
                let required = list.till_require_listed_price && options.enforce_required_list;
                if required && list.is_archived {
                    return Err(price_conflict(format!(
                        "Assign an active price list instead of {} before selling",
                        list.name
                    )));
                }
                Some(AssignedList {
                    id: list.id,
                    name: list.name,
                    required,
                })
            }
            _ => None,
        };
        Ok(Self {
            customer,
            authority,
            list,
            vat_rate,
        })
    }

    /// Prices every line and refuses what the colleague may not do: 403 for a missing
    /// permission, 409 above the discount cap, and 409 `sale_quantity_rule` with the lines
    /// that break their SKU's selling rule.
    pub fn price(
        &self,
        tx: &mut Tx<'_>,
        lines: &[SaleLineRequest<'_>],
    ) -> Result<SalePricePreview> {
        self.run(tx, lines, true)
    }

    /// The same without refusing: each line says what blocks it in `blocked_by`.
    pub fn preview(
        &self,
        tx: &mut Tx<'_>,
        lines: &[SaleLineRequest<'_>],
    ) -> Result<SalePricePreview> {
        self.run(tx, lines, false)
    }

    fn run(
        &self,
        tx: &mut Tx<'_>,
        lines: &[SaleLineRequest<'_>],
        enforce: bool,
    ) -> Result<SalePricePreview> {
        let sku_ids: Vec<Uuid> = lines
            .iter()
            .filter_map(|line| line.sku.map(|sku| sku.id))
            .collect();
        let listed = match &self.list {
            Some(list) => price_lists::prices_for_skus(tx, list.id, &sku_ids)?,
            None => HashMap::new(),
        };
        let mut priced = Vec::with_capacity(lines.len());
        for line in lines {
            let catalogue = match line.sku {
                Some(sku) => Some(self.catalogue_price(sku, &listed)?),
                None => None,
            };
            priced.push(price_line(line, catalogue, &self.authority, self.vat_rate));
        }
        if enforce {
            require_authorised(lines, &priced, &self.authority)?;
        }
        let costs = average_costs(tx, &sku_ids)?;
        let including_vat = self.customer.price_classification == PriceClassification::Retail;
        for line in &mut priced {
            if let Some(sku_id) = line.sku_id {
                line.suspect_price_warning = suspect_line_warning(
                    line.unit_ex_vat,
                    Some(line.discount_percent),
                    costs.get(&sku_id).copied(),
                    self.authority.sees_cost,
                    including_vat.then_some(self.vat_rate),
                );
            }
        }
        let list_name = self.list.as_ref().map(|list| list.name.clone());
        Ok(SalePricePreview::new(
            self.customer,
            list_name,
            self.vat_rate,
            priced,
        ))
    }

    fn catalogue_price(
        &self,
        sku: &Sku,
        listed: &HashMap<Uuid, Decimal>,
    ) -> Result<CataloguePrice> {
        let price = listed.get(&sku.id).copied();
        let from_list = |unit: Decimal| CataloguePrice {
            unit_ex_vat: cents(unit),
            source: "price_list",
            warning: None,
        };
        if let Some(list) = self.list.as_ref().filter(|list| list.required) {
            // Never falls through to an old catalogue price.
            return price.map(from_list).ok_or_else(|| {
                price_conflict(format!(
                    "{} needs a price in {} before selling",
                    sku.our_ref, list.name
                ))
            });
        }
        if let Some(unit) = positive(price) {
            return Ok(from_list(unit));
        }
        let resolved = resolve_classification_price(sku, self.customer.price_classification)?;
        let missing = self
            .list
            .as_ref()
            .map(|list| price_list_missing_note(&list.name, &sku.our_ref));
        let notes: Vec<String> = missing.into_iter().chain(resolved.warning).collect();
        Ok(CataloguePrice {
            unit_ex_vat: cents(resolved.unit_ex_vat),
            source: resolved.source,
            warning: (!notes.is_empty()).then(|| notes.join(" ")),
        })
    }
}

/// The code tells the till to review its prices.
fn price_conflict(message: String) -> Error {
    Error::coded_conflict("till_price_conflict", message)
}
