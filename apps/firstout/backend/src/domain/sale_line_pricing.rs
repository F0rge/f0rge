//! The one rule that prices a line on every sale document (Firstout ADR 0001 and 0002).
//!
//! `price_line` and `preview` are the rule; `application::sale_line_pricing` reads what they
//! need. Readers of stored lines use `line_amounts` and `document_totals`.

use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    customers::{Customer, PriceClassification},
    error::{Error, Result},
    identity::hex,
    money::{cents, times, total},
    permissions::{SALES_PRICE_OVERRIDE, TILL_DISCOUNT, USERS_MANAGE},
    skus::Sku,
    vat::ex_to_inc,
};

/// `blocked_by` for a line whose quantity breaks its SKU's selling rule.
pub const QUANTITY_RULE: &str = "quantity_rule";

/// The refusal when `quantity` is below the SKU's `min_sell_qty` or not a multiple of its
/// `sell_multiple`. It states the whole rule.
pub fn quantity_rule_message(
    name: &str,
    sell_multiple: i32,
    min_sell_qty: i32,
    quantity: impl Into<i64>,
) -> Option<String> {
    let (multiple, minimum) = (sell_multiple.max(1).into(), min_sell_qty.max(1).into());
    let quantity: i64 = quantity.into();
    if quantity % multiple == 0 && quantity >= minimum {
        return None;
    }
    Some(if multiple == 1 {
        format!("{name} has a minimum quantity of {minimum}.")
    } else if minimum > multiple {
        format!("{name} is sold in multiples of {multiple}, minimum {minimum}.")
    } else {
        format!("{name} is sold in multiples of {multiple}.")
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineAmounts {
    pub ex_vat: Decimal,
    pub vat: Decimal,
    pub inc_vat: Decimal,
}

/// Rounds once per line, half up, and takes VAT from the rounded amount.
///
/// No discount given is a line from before discounts were kept: its unit is already net.
pub fn line_amounts(
    unit_ex_vat: Decimal,
    quantity: impl Into<i64>,
    discount_percent: Option<Decimal>,
    vat_rate: Decimal,
) -> LineAmounts {
    let quantity: i64 = quantity.into();
    let share = Decimal::ONE_HUNDRED - discount_percent.unwrap_or_default();
    let before_discount = times(unit_ex_vat, quantity.into());
    let percent = Decimal::new(1, 2);
    let ex_vat = cents(times(times(before_discount, share), percent));
    let inc_vat = ex_to_inc(ex_vat, vat_rate);
    LineAmounts {
        ex_vat,
        vat: total([inc_vat, -ex_vat]),
        inc_vat,
    }
}

/// The sum of (unit, quantity, discount) lines.
pub fn document_totals(
    lines: impl IntoIterator<Item = (Decimal, i32, Option<Decimal>)>,
    vat_rate: Decimal,
) -> LineAmounts {
    lines.into_iter().fold(
        LineAmounts::default(),
        |total, (unit, quantity, discount)| {
            let line = line_amounts(unit, quantity, discount, vat_rate);
            LineAmounts {
                ex_vat: total.ex_vat + line.ex_vat,
                vat: total.vat + line.vat,
                inc_vat: total.inc_vat + line.inc_vat,
            }
        },
    )
}

/// What the acting colleague may do to a price.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricingAuthority {
    pub can_discount: bool,
    pub can_exceed_cap: bool,
    /// A unit other than the resolved one, and a quantity that breaks the selling rule.
    pub can_override: bool,
    pub sees_cost: bool,
    pub discount_cap: Option<Decimal>,
}

impl PricingAuthority {
    /// Firstout itself repricing what staff already authorised. Always said, never assumed
    /// because a user is missing.
    pub const fn system() -> Self {
        Self {
            can_discount: true,
            can_exceed_cap: true,
            can_override: true,
            sees_cost: false,
            discount_cap: None,
        }
    }
}

/// A line as its document stores it. Its price and discount were authorised then.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedLine {
    pub quantity: i32,
    pub unit_ex_vat: Decimal,
    pub discount_percent: Decimal,
    pub price_warning: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SaleLineRequest<'a> {
    /// `None`: a free-text books line, charged at `unit_ex_vat`.
    pub sku: Option<&'a Sku>,
    /// As asked for: more than a document's integer column holds can still be priced.
    pub quantity: i64,
    pub discount_percent: Decimal,
    /// A price override for a SKU; the unit of a free-text line.
    pub unit_ex_vat: Option<Decimal>,
    /// The document's stored line for the same customer. Its unit and discount need no new
    /// authority while the quantity does not grow. `None` when the customer changed.
    pub saved: Option<SavedLine>,
    /// The quantity the document stores for this line, when `saved` is not given. It is not
    /// checked again, so a tighter selling rule never blocks finishing a saved document.
    pub saved_quantity: Option<i32>,
}

impl<'a> SaleLineRequest<'a> {
    pub fn of(sku: &'a Sku, quantity: impl Into<i64>) -> Self {
        Self {
            sku: Some(sku),
            quantity: quantity.into(),
            discount_percent: Decimal::ZERO,
            unit_ex_vat: None,
            saved: None,
            saved_quantity: None,
        }
    }

    pub fn free_text(quantity: impl Into<i64>, unit_ex_vat: Decimal) -> Self {
        Self {
            sku: None,
            quantity: quantity.into(),
            discount_percent: Decimal::ZERO,
            unit_ex_vat: Some(unit_ex_vat),
            saved: None,
            saved_quantity: None,
        }
    }
}

/// One priced line of a sale document, exactly as saving it would store it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SaleLinePrice {
    /// `None` for a free-text line.
    pub sku_id: Option<Uuid>,
    pub qty: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub discount_percent: Decimal,
    /// What the line charges before its discount: the resolved price, a kept saved price or
    /// an override.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub unit_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_inc_vat: Decimal,
    /// The SKU's price today; `None` for a free-text line.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub resolved_unit_ex_vat: Option<Decimal>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub before_discount_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub inc_vat: Decimal,
    /// `price_list`, `stockist`, `wholesale`, `decorator`, `retail`, `retail_fallback`,
    /// `saved`, `override` or `manual` (free text).
    #[schema(value_type = String)]
    pub source: &'static str,
    pub price_warning: Option<String>,
    pub suspect_price_warning: Option<String>,
    /// What the caller lacks for this line: `till.discount`, `users.manage` (above the cap),
    /// `sales.price_override` or `quantity_rule`.
    #[schema(value_type = Option<String>)]
    pub blocked_by: Option<&'static str>,
    /// The sentence when the quantity breaks the selling rule, also when the caller may.
    pub quantity_rule: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SalePricePreview {
    #[schema(value_type = String)]
    pub classification: PriceClassification,
    pub price_list_name: Option<String>,
    pub prices_include_vat: bool,
    /// The document stores it: 0.15 is 15%.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub vat_rate: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub before_discount_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub before_discount_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    /// One per request line, in the same order.
    pub lines: Vec<SaleLinePrice>,
    pub price_revision: String,
}

/// A SKU's price before any override, in cents.
#[derive(Debug, Clone, PartialEq)]
pub struct CataloguePrice {
    pub unit_ex_vat: Decimal,
    pub source: &'static str,
    pub warning: Option<String>,
}

/// Prices one line. A change the colleague may not make is named in `blocked_by` and left out
/// of the amounts, so no cost warning can follow an input they may not set.
///
/// `catalogue` is the SKU's price, `None` for a free-text line.
pub fn price_line(
    request: &SaleLineRequest<'_>,
    catalogue: Option<CataloguePrice>,
    authority: &PricingAuthority,
    vat_rate: Decimal,
) -> SaleLinePrice {
    // Saved values stay authorised only while the quantity does not grow.
    let saved = request.saved.as_ref();
    let keep = saved.filter(|saved| request.quantity <= i64::from(saved.quantity));
    let mut blocked_by = None;
    let resolved_unit_ex_vat = catalogue.as_ref().map(|price| price.unit_ex_vat);
    let mut charged = catalogue.unwrap_or_else(|| CataloguePrice {
        unit_ex_vat: cents(request.unit_ex_vat.unwrap_or_default()),
        source: "manual",
        warning: None,
    });
    if request.sku.is_some() {
        let kept = keep.map(|saved| (cents(saved.unit_ex_vat), &saved.price_warning));
        // Without a unit in the request, the saved one stays while it may be kept.
        let asked = request
            .unit_ex_vat
            .map(cents)
            .or(kept.map(|(unit, _)| unit));
        if let Some(asked) = asked.filter(|asked| *asked != charged.unit_ex_vat) {
            match kept {
                Some((unit, warning)) if unit == asked => {
                    charged = CataloguePrice {
                        unit_ex_vat: asked,
                        source: "saved",
                        warning: warning.clone(),
                    };
                }
                _ if authority.can_override => {
                    charged = CataloguePrice {
                        unit_ex_vat: asked,
                        source: "override",
                        warning: None,
                    };
                }
                _ => blocked_by = Some(SALES_PRICE_OVERRIDE),
            }
        }
    }

    let mut discount = cents(request.discount_percent);
    let kept = keep.is_some_and(|saved| discount == cents(saved.discount_percent));
    if discount > Decimal::ZERO && !kept {
        let over_cap = authority.discount_cap.is_some_and(|cap| discount > cap);
        let refusal = if !authority.can_discount {
            Some(TILL_DISCOUNT)
        } else if over_cap && !authority.can_exceed_cap {
            Some(USERS_MANAGE)
        } else {
            None
        };
        if refusal.is_some() {
            blocked_by = blocked_by.or(refusal);
            discount = cents(Decimal::ZERO);
        }
    }

    // A kit line is checked against the kit itself; a free-text line has no rule.
    let kept_quantity = request.saved_quantity.or(saved.map(|saved| saved.quantity));
    let quantity_rule = request
        .sku
        .filter(|_| kept_quantity.map(i64::from) != Some(request.quantity))
        .and_then(|sku| {
            quantity_rule_message(
                &sku.name,
                sku.sell_multiple,
                sku.min_sell_qty,
                request.quantity,
            )
        });
    // An override holder may also break the rule: one replacement chair.
    if quantity_rule.is_some() && !authority.can_override {
        blocked_by = blocked_by.or(Some(QUANTITY_RULE));
    }

    let unit_ex_vat = charged.unit_ex_vat;
    let amounts = line_amounts(unit_ex_vat, request.quantity, Some(discount), vat_rate);
    SaleLinePrice {
        sku_id: request.sku.map(|sku| sku.id),
        qty: request.quantity,
        discount_percent: discount,
        unit_ex_vat,
        unit_inc_vat: ex_to_inc(unit_ex_vat, vat_rate),
        resolved_unit_ex_vat,
        // `cents` only for a zero: rust_decimal drops its decimals, and Python shows `0.00`.
        before_discount_ex_vat: cents(unit_ex_vat * Decimal::from(request.quantity)),
        ex_vat: amounts.ex_vat,
        vat_amount: amounts.vat,
        inc_vat: amounts.inc_vat,
        source: charged.source,
        price_warning: charged.warning,
        suspect_price_warning: None,
        blocked_by,
        quantity_rule,
    }
}

/// Refuses the first line with a discount or price the colleague may not give, then every
/// line that breaks its selling rule together.
pub fn require_authorised(
    requests: &[SaleLineRequest<'_>],
    priced: &[SaleLinePrice],
    authority: &PricingAuthority,
) -> Result<()> {
    let pairs = || requests.iter().zip(priced);
    for (request, line) in pairs() {
        let our_ref = request.sku.map_or("this line", |sku| &sku.our_ref);
        match line.blocked_by {
            Some(USERS_MANAGE) => {
                let cap = authority.discount_cap.unwrap_or_default();
                return Err(Error::conflict(format!(
                    "Discount exceeds maximum allowed ({cap}%)"
                )));
            }
            Some(TILL_DISCOUNT) => {
                return Err(Error::forbidden(format!(
                    "Discount permission (till.discount) required for {our_ref}"
                )));
            }
            Some(SALES_PRICE_OVERRIDE) => {
                return Err(Error::forbidden(format!(
                    "Price override permission (sales.price_override) required for {our_ref}"
                )));
            }
            _ => {}
        }
    }
    let broken: Vec<(&Sku, i64, &String)> = pairs()
        .filter(|(_, line)| line.blocked_by == Some(QUANTITY_RULE))
        .filter_map(|(request, line)| Some((request.sku?, line.qty, line.quantity_rule.as_ref()?)))
        .collect();
    if broken.is_empty() {
        return Ok(());
    }
    let messages: Vec<&str> = broken.iter().map(|(_, _, text)| text.as_str()).collect();
    let lines: Vec<_> = broken
        .iter()
        .map(|(sku, quantity, message)| {
            json!({
                "sku_id": sku.id,
                "our_ref": sku.our_ref,
                "name": sku.name,
                "qty": quantity,
                "sell_multiple": sku.sell_multiple,
                "min_sell_qty": sku.min_sell_qty,
                "message": message,
            })
        })
        .collect();
    Err(Error::conflict(json!({
        "code": "sale_quantity_rule",
        "message": messages.join(" "),
        "lines": lines,
    })))
}

impl SalePricePreview {
    /// Adds the lines up and stamps the result.
    pub fn new(
        customer: &Customer,
        price_list_name: Option<String>,
        vat_rate: Decimal,
        lines: Vec<SaleLinePrice>,
    ) -> Self {
        let sum = |amount: fn(&SaleLinePrice) -> Decimal| lines.iter().map(amount).sum::<Decimal>();
        let subtotal_ex_vat = sum(|line| line.ex_vat);
        let vat_amount = sum(|line| line.vat_amount);
        let classification = customer.price_classification;
        let mut preview = Self {
            classification,
            price_list_name,
            prices_include_vat: classification == PriceClassification::Retail,
            vat_rate,
            before_discount_ex_vat: sum(|line| line.before_discount_ex_vat),
            before_discount_inc_vat: lines
                .iter()
                .map(|line| ex_to_inc(line.before_discount_ex_vat, vat_rate))
                .sum(),
            subtotal_ex_vat,
            vat_amount,
            total_inc_vat: subtotal_ex_vat + vat_amount,
            lines,
            price_revision: String::new(),
        };
        preview.price_revision = preview.revision(customer);
        preview
    }

    /// Identifies the agreed calculation; the till works it out again when it posts the sale.
    /// What depends on the viewer stays out, so it cannot fail a sale. Byte for byte the text
    /// Python hashed: a held sale from before the port still matches.
    fn revision(&self, customer: &Customer) -> String {
        let mut agreed = json!(self);
        if let Some(fields) = agreed.as_object_mut() {
            fields.shift_remove("price_revision");
        }
        for line in agreed["lines"].as_array_mut().into_iter().flatten() {
            for viewers in ["suspect_price_warning", "blocked_by", "quantity_rule"] {
                if let Some(fields) = line.as_object_mut() {
                    fields.shift_remove(viewers);
                }
            }
        }
        let price_list = customer
            .price_list_id
            .map_or_else(|| "None".to_owned(), |id| id.to_string());
        let text = format!("{}/{price_list}/{agreed}", customer.id);
        hex(&Sha256::digest(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{customers::CustomerType, time::Timestamp};

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    #[test]
    fn test_line_amounts_round_each_line_once() {
        for (unit, quantity, discount, expected) in [
            // Rounded once per line. Rounding the discounted unit first gave R90.00.
            ("33.33", 3, Some("10"), ["89.99", "13.50", "103.49"]),
            // One unit: both rules agree.
            ("33.33", 1, Some("10"), ["30.00", "4.50", "34.50"]),
            ("250.00", 2, Some("100"), ["0.00", "0.00", "0.00"]),
            ("999.99", 2, Some("0"), ["1999.98", "300.00", "2299.98"]),
            // A line stored before discounts were kept: its unit is already net.
            ("30.00", 3, None, ["90.00", "13.50", "103.50"]),
        ] {
            let line = line_amounts(d(unit), quantity, discount.map(d), d("0.15"));
            let amounts = [line.ex_vat, line.vat, line.inc_vat].map(|amount| amount.to_string());
            assert_eq!(amounts, expected, "{unit} x {quantity} less {discount:?}");
        }
    }

    #[test]
    fn test_quantity_rule_message() {
        let multiples = "Oslo dining chair is sold in multiples of 2.";
        let both = "Oslo dining chair is sold in multiples of 2, minimum 4.";
        for (multiple, minimum, quantity, message) in [
            // Default 1/1: every quantity is fine.
            (1, 1, 1, None),
            (1, 1, 7, None),
            // Multiples.
            (2, 2, 4, None),
            (2, 2, 3, Some(multiples)),
            (2, 2, 1, Some(multiples)),
            // Minimum only.
            (1, 4, 4, None),
            (
                1,
                4,
                3,
                Some("Oslo dining chair has a minimum quantity of 4."),
            ),
            // Both: a multiple below the minimum and a non-multiple above it break it.
            (2, 4, 6, None),
            (2, 4, 2, Some(both)),
            (2, 4, 5, Some(both)),
        ] {
            let refusal = quantity_rule_message("Oslo dining chair", multiple, minimum, quantity);
            assert_eq!(
                refusal.as_deref(),
                message,
                "{multiple} {minimum} {quantity}"
            );
        }
    }

    /// The hashes `app/services/sale_line_pricing.py` gave the same lines.
    #[test]
    fn the_price_revision_is_the_one_python_made() {
        let at = Timestamp::from(chrono::DateTime::UNIX_EPOCH);
        let customer = |price_list_id| Customer {
            id: Uuid::from_u128(1),
            name: "X".into(),
            email: None,
            phone: None,
            phone_national: None,
            vat_number: None,
            billing_address: None,
            customer_type: CustomerType::Retail,
            price_tier: "standard".into(),
            price_classification: PriceClassification::Retail,
            credit_limit: None,
            is_archived: false,
            on_hold: false,
            on_hold_reason: None,
            payment_terms_days: None,
            price_list_id,
            created_at: at,
            updated_at: at,
        };
        // A SKU's line as it comes out of `price_line`, without a whole SKU here.
        let sku_line = |quantity: i32, discount: &str, unit: &str, rate: &str, source| {
            let request = SaleLineRequest {
                discount_percent: d(discount),
                ..SaleLineRequest::free_text(quantity, d(unit))
            };
            let mut line = price_line(&request, None, &PricingAuthority::system(), d(rate));
            line.sku_id = Some(Uuid::from_u128(2));
            line.resolved_unit_ex_vat = Some(line.unit_ex_vat);
            line.source = source;
            line
        };

        let free = SaleLineRequest::free_text(1, d("33.333"));
        let mut chair = sku_line(3, "12.5", "1000.0000", "0.1500", "retail");
        // Left out of the hash: it depends on who asks.
        chair.blocked_by = Some(QUANTITY_RULE);
        let lines = vec![
            chair,
            price_line(&free, None, &PricingAuthority::system(), d("0.1500")),
        ];
        let walk_in = SalePricePreview::new(&customer(None), None, d("0.1500"), lines);
        assert_eq!(
            walk_in.price_revision,
            "835d63c00977938b9ee4717596392b7544823922feddf2a36905b288036541db"
        );

        let mut listed = sku_line(2, "0", "70.00", "0.15", "retail_fallback");
        listed.price_warning = Some("No price in Trade – é for A-1. x".into());
        let preview = SalePricePreview::new(
            &customer(Some(Uuid::from_u128(3))),
            Some("Trade – é".into()),
            d("0.15"),
            vec![listed],
        );
        assert_eq!(
            preview.price_revision,
            "10cb9ab161bff97c7f4643c9fd3c47f93f332810d1deb48177092189f0941794"
        );
    }
}
