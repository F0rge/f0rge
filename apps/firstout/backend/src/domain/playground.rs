//! The pinned playground catalogue and the BI pack's pricing and dates.

use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::{
    csv_reader,
    error::{Error, Result},
    money::{HALF_EVEN, quantize},
};

pub(crate) const SUPPLIER: &str = "Playground Imports";
pub(crate) const TABLE: &str = "PG-TABLE";
pub(crate) const CHAIR: &str = "PG-CHAIR";
pub(crate) const DEMO_MARKER: &str = "PG-SOFA";
pub(crate) const SOFA_MARKER: &str = "VEL-SOFA-LONDON";
pub(crate) const BI_MARKER: &str = "VEL-BI-V1";
pub(crate) const CATEGORIES: &[&str] = &["Seating", "Tables", "Storage", "Decor", "Outdoor"];
pub(crate) const EUR_FX: Decimal = Decimal::from_parts(1950, 0, 0, false, 2);

pub(crate) const BI_SUPPLIERS: [Supplier; 12] = [
    Supplier::eur("poliform", "Poliform Southern Africa"),
    Supplier::eur("bbitalia", "B&B Italia Johannesburg"),
    Supplier::eur("cassina", "Cassina Agency SA"),
    Supplier::eur("flexform", "Flexform Sandton"),
    Supplier::eur("natuzzi", "Natuzzi Italia Gauteng"),
    Supplier::zar("ethnicraft", "Ethnicraft Africa"),
    Supplier::eur("roche", "Roche Bobois Hyde Park"),
    Supplier::eur("linea", "Linea Pietra Imports"),
    Supplier::zar("kramlight", "Kramerville Lighting Co"),
    Supplier::zar("patio", "Patio Lifestyle Trade"),
    Supplier::zar("weylandts", "Weylandts Contract"),
    Supplier::zar("dstore", "Design Store Africa"),
];

pub(crate) struct Supplier {
    pub key: &'static str,
    pub name: &'static str,
    pub currency: &'static str,
}

impl Supplier {
    const fn eur(key: &'static str, name: &'static str) -> Self {
        Self {
            key,
            name,
            currency: "EUR",
        }
    }

    const fn zar(key: &'static str, name: &'static str) -> Self {
        Self {
            key,
            name,
            currency: "ZAR",
        }
    }

    pub fn lead_days(&self, category: &str) -> i32 {
        if self.currency == "EUR" {
            return match category {
                "Seating" | "Bedroom" => 90,
                "Dining" | "Tables" | "Storage" => 75,
                _ => 49,
            };
        }
        match category {
            "Decor" => 14,
            "Outdoor" => 28,
            _ => 21,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Fast,
    Dead,
    Overstock,
    Cheap,
    Steep,
    Normal,
}

impl Role {
    fn parse(value: &str) -> Result<Self> {
        Ok(match value {
            "fast" => Self::Fast,
            "dead" => Self::Dead,
            "overstock" => Self::Overstock,
            "cheap" => Self::Cheap,
            "steep" => Self::Steep,
            "normal" => Self::Normal,
            _ => return Err(Error::internal("Unknown playground SKU role")),
        })
    }

    /// Quantities received at Kramerville, transferred to Bedfordview and sold.
    pub fn quantities(self) -> (i64, i32, i32) {
        match self {
            Self::Fast => (12, 6, 1),
            Self::Dead => (8, 0, 0),
            Self::Overstock => (7, 1, 0),
            Self::Cheap => (8, 4, 1),
            Self::Steep => (4, 2, 0),
            Self::Normal => (6, 3, 0),
        }
    }

    pub fn purchase_waves(self) -> impl Iterator<Item = (i64, i64)> {
        let (qty, _, _) = self.quantities();
        let (first, later) = match self {
            Self::Fast => ((qty - 4, 250), Some((4, 85))),
            Self::Dead => ((qty, 260), None),
            Self::Overstock => ((qty, 210), None),
            Self::Cheap => ((qty, 140), None),
            Self::Steep | Self::Normal => ((qty, 170), None),
        };
        std::iter::once(first).chain(later)
    }

    pub fn pricing(self, retail: Decimal) -> (Decimal, Decimal) {
        let (wholesale, markup) = match self {
            Self::Fast => (70, 230),
            Self::Dead => (92, 220),
            Self::Overstock => (70, 245),
            Self::Cheap => (95, 120),
            Self::Steep => (55, 420),
            Self::Normal => (70, 235),
        };
        (
            demo_cents(retail * Decimal::new(wholesale, 2)),
            demo_cents(retail / Decimal::new(markup, 2)),
        )
    }

    pub fn reorder_min(self) -> Option<i32> {
        match self {
            Self::Fast => Some(6),
            Self::Normal => Some(3),
            _ => None,
        }
    }
}

pub(crate) fn demo_cents(amount: Decimal) -> Decimal {
    quantize(amount, 2, HALF_EVEN)
}

pub(crate) fn sku_barcode(index: usize) -> String {
    format!("600124{index:07}")
}

pub(crate) struct CatalogueItem {
    pub our_ref: String,
    pub name: String,
    pub design: String,
    pub fabric: String,
    pub category: String,
    pub retail: Decimal,
    pub photo: Option<String>,
}

pub(crate) struct BiSku {
    pub item: CatalogueItem,
    pub supplier: &'static Supplier,
    pub role: Role,
    pub supplier_ref: String,
}

pub(crate) struct OpeningSku {
    pub item: CatalogueItem,
    pub barcode: String,
    pub wholesale: Decimal,
    pub location: String,
    pub qty: Decimal,
    pub unit_cost: Decimal,
}

pub(crate) struct BiCustomer {
    pub name: String,
    pub trade: bool,
    pub price_tier: String,
    pub phone: String,
    pub email: String,
    pub vat_number: Option<String>,
    pub billing_address: String,
}

fn catalogue_rows<const N: usize>(data: &str, headers: [&str; N]) -> Result<Vec<[String; N]>> {
    let bad_row = || Error::internal("Invalid playground catalogue columns");
    let mut rows = csv_reader::rows(data)?.into_iter();
    if rows.next().as_deref().is_none_or(|first| first != headers) {
        return Err(bad_row());
    }
    rows.map(|row| row.try_into().map_err(|_| bad_row()))
        .collect()
}

fn nonempty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn amount(value: &str) -> Result<Decimal> {
    Decimal::from_str_exact(value)
        .map_err(|_| Error::internal("Invalid playground catalogue amount"))
}

pub(crate) fn opening_skus(sofas: bool) -> Result<Vec<OpeningSku>> {
    let data = if sofas {
        include_str!("../../data/playground_data/sofa_skus.csv")
    } else {
        include_str!("../../data/playground_data/demo_skus.csv")
    };
    catalogue_rows(
        data,
        [
            "our_ref",
            "our_barcode",
            "name",
            "design",
            "fabric",
            "category",
            "retail_ex",
            "wholesale_ex",
            "location",
            "qty",
            "unit_cost",
            "photo",
        ],
    )?
    .into_iter()
    .map(
        |[
            our_ref,
            barcode,
            name,
            design,
            fabric,
            category,
            retail,
            wholesale,
            location,
            qty,
            unit_cost,
            photo,
        ]| {
            Ok(OpeningSku {
                item: CatalogueItem {
                    our_ref,
                    name,
                    design,
                    fabric,
                    category,
                    retail: amount(&retail)?,
                    photo: nonempty(photo),
                },
                barcode,
                wholesale: amount(&wholesale)?,
                location,
                qty: amount(&qty)?,
                unit_cost: amount(&unit_cost)?,
            })
        },
    )
    .collect()
}

pub(crate) fn bi_skus() -> Result<Vec<BiSku>> {
    catalogue_rows(
        include_str!("../../data/playground_data/bi_skus.csv"),
        [
            "our_ref",
            "name",
            "design",
            "fabric",
            "category",
            "retail_ex",
            "photo",
            "supplier_key",
            "role",
            "supplier_ref",
        ],
    )?
    .into_iter()
    .map(
        |[
            our_ref,
            name,
            design,
            fabric,
            category,
            retail,
            photo,
            supplier_key,
            role,
            supplier_ref,
        ]| {
            let supplier = BI_SUPPLIERS
                .iter()
                .find(|row| row.key == supplier_key)
                .ok_or_else(|| Error::internal("Unknown playground supplier"))?;
            Ok(BiSku {
                item: CatalogueItem {
                    our_ref,
                    name,
                    design,
                    fabric,
                    category,
                    retail: amount(&retail)?,
                    photo: nonempty(photo),
                },
                supplier,
                role: Role::parse(&role)?,
                supplier_ref,
            })
        },
    )
    .collect()
}

pub(crate) fn bi_customers() -> Result<Vec<BiCustomer>> {
    catalogue_rows(
        include_str!("../../data/playground_data/bi_customers.csv"),
        [
            "name",
            "customer_type",
            "price_tier",
            "phone",
            "email",
            "vat_number",
            "billing_address",
        ],
    )?
    .into_iter()
    .map(
        |[
            name,
            customer_type,
            price_tier,
            phone,
            email,
            vat_number,
            billing_address,
        ]| {
            let trade = match customer_type.as_str() {
                "retail" => false,
                "trade" => true,
                _ => return Err(Error::internal("Unknown playground customer type")),
            };
            Ok(BiCustomer {
                name,
                trade,
                price_tier,
                phone,
                email,
                vat_number: nonempty(vat_number),
                billing_address,
            })
        },
    )
    .collect()
}

pub(crate) struct OrderDates {
    pub ordered: DateTime<Utc>,
    pub on_water: DateTime<Utc>,
    pub landed: DateTime<Utc>,
    pub received: DateTime<Utc>,
}

pub(crate) fn order_dates(now: DateTime<Utc>, receive_ago: i64, lead: i64) -> OrderDates {
    use chrono::TimeDelta;
    let received = now - TimeDelta::days(receive_ago);
    let ordered = received - TimeDelta::days(lead);
    let mut on_water = ordered + TimeDelta::days(5.max(lead / 4));
    let mut landed = received - TimeDelta::days((lead / 10).clamp(3, 10));
    if landed <= on_water {
        landed = on_water + Days::new(3);
    }
    if landed >= received {
        landed = received - Days::new(2);
        on_water = on_water.min(landed - Days::new(2));
    }
    OrderDates {
        ordered,
        on_water,
        landed,
        received,
    }
}

pub(crate) fn ticket_date(today: NaiveDate, floor_ago: i64, index: i64) -> NaiveDate {
    use chrono::TimeDelta;
    let mut sale_ago = 4.max(floor_ago - 8 - index * 7);
    if sale_ago >= floor_ago {
        sale_ago = 2.max(floor_ago - 3);
    }
    today - TimeDelta::days(sale_ago)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn test_bi_catalog_scale_and_uniqueness() {
        let skus = bi_skus().unwrap();
        let customers = bi_customers().unwrap();
        assert_eq!(BI_MARKER, "VEL-BI-V1");
        assert!((80..=120).contains(&skus.len()));
        assert!((8..=15).contains(&BI_SUPPLIERS.len()));
        assert!((25..=40).contains(&customers.len()));

        let refs: BTreeSet<_> = skus.iter().map(|sku| sku.item.our_ref.as_str()).collect();
        let barcodes: BTreeSet<_> = (1..=skus.len()).map(sku_barcode).collect();
        let pairs: BTreeSet<_> = skus
            .iter()
            .map(|sku| {
                (
                    sku.item.design.to_lowercase(),
                    sku.item.fabric.to_lowercase(),
                )
            })
            .collect();
        assert!(refs.contains(BI_MARKER));
        assert_eq!(refs.len(), skus.len());
        assert_eq!(barcodes.len(), skus.len());
        assert_eq!(pairs.len(), skus.len());
        let keys: BTreeSet<_> = BI_SUPPLIERS.iter().map(|row| row.key).collect();
        assert_eq!(keys.len(), BI_SUPPLIERS.len());
        assert_eq!(
            customers
                .iter()
                .map(|row| &row.name)
                .collect::<BTreeSet<_>>()
                .len(),
            customers.len()
        );

        let categories: BTreeSet<_> = skus.iter().map(|sku| sku.item.category.as_str()).collect();
        for required in ["Seating", "Dining", "Bedroom", "Outdoor", "Tables", "Decor"] {
            assert!(categories.contains(required));
        }
        let eu = [
            "poliform", "bbitalia", "cassina", "flexform", "natuzzi", "roche", "linea",
        ];
        let local = ["ethnicraft", "kramlight", "patio", "weylandts", "dstore"];
        for sku in &skus {
            assert!(keys.contains(sku.supplier.key));
            let (po, transfer, sell) = sku.role.quantities();
            assert!(po >= i64::from(transfer) && transfer >= sell);
            assert!(po >= 1);
            assert!(i64::from(transfer) <= sku.role.purchase_waves().next().unwrap().0);
            let lead = sku.supplier.lead_days(&sku.item.category);
            if eu.contains(&sku.supplier.key) {
                assert!((42..=98).contains(&lead));
            } else {
                assert!(local.contains(&sku.supplier.key));
                assert!((10..=35).contains(&lead));
            }
        }
        assert_eq!(sku_barcode(1), "6001240000001");
    }

    #[test]
    fn test_bi_pricing_markup_and_outliers() {
        let retail = Decimal::new(1000000, 2);
        let (wholesale, cost) = Role::Fast.pricing(retail);
        assert!(cost > Decimal::ZERO);
        assert!((Decimal::new(20, 1)..=Decimal::new(26, 1)).contains(&(retail / cost)));
        assert!(wholesale < retail);
        let (_, cheap) = Role::Cheap.pricing(retail);
        assert!(retail / cheap < Decimal::new(15, 1));
        let (_, steep) = Role::Steep.pricing(retail);
        assert!(retail / steep > Decimal::new(35, 1));
        let (dead, _) = Role::Dead.pricing(retail);
        assert!(dead > wholesale);
    }

    #[test]
    fn test_bi_po_waves_respect_lead_and_qty() {
        for role in [
            Role::Fast,
            Role::Dead,
            Role::Overstock,
            Role::Cheap,
            Role::Steep,
            Role::Normal,
        ] {
            let (po, transfer, _) = role.quantities();
            let waves = role.purchase_waves().collect::<Vec<_>>();
            assert_eq!(waves.iter().map(|&(qty, _)| qty).sum::<i64>(), po);
            assert!(waves[0].0 >= i64::from(transfer));
            assert!(waves.iter().all(|&(_, receive_ago)| receive_ago >= 14));
        }
    }
}
