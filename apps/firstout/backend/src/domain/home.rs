//! Home read models and projections over scoped stock, sales and books data.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
};

use chrono::{Datelike, Days, NaiveDate};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        ObjectBuilder, Ref, RefOr, Schema, Type,
        schema::{AdditionalProperties, AnyOfBuilder},
    },
};
use uuid::Uuid;

use crate::text_enum;

use super::{
    bills::{Bill, BillStatus},
    error::{Error, Result},
    landed_cost::convert_bill_to_zar,
    money::{HALF_EVEN, cents, quantize},
    payment_terms::effective_due_date,
    quantity::Quantity,
    reports::round_money,
    sale_line_pricing::line_amounts,
    sku_overview::HeldKind,
    skus::PhotoKeys,
    time::{Timestamp, UtcTimestamp},
};

const ZERO: Decimal = Decimal::from_parts(0, 0, 0, false, 2);
pub const LOW_STOCK_MIN: i32 = 1;
pub const LOW_STOCK_MAX: i32 = 2;
pub const LOW_STOCK_PAGE_SIZE: i64 = 10;
const WEEKS: usize = 8;
const CASH_WEEKS: usize = 12;
const DEFAULT_LEAD_TIME_DAYS: i32 = 30;

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeAttentionItem {
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub status: String,
    pub href: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeRecentMovement {
    pub source: String,
    pub title: String,
    pub detail: String,
    #[schema(inline)]
    pub created_at: UtcTimestamp,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeSummaryResponse {
    #[schema(inline)]
    pub on_order_qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub on_order_value_zar: Decimal,
    #[schema(inline)]
    pub on_hand_qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub on_hand_value_zar: Decimal,
    pub home_currency: &'static str,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub aged_stock_value_zar: Decimal,
    pub open_laybys_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub open_laybys_balance_zar: Decimal,
    pub low_stock_count: i64,
    pub open_returns_count: i64,
    pub needs_attention: Vec<HomeAttentionItem>,
    pub recent_movements: Vec<HomeRecentMovement>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformanceMetrics {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_sales_zar: Decimal,
    pub orders: i64,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub average_order_zar: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub gross_margin_percent: Option<Decimal>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformanceDay {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_sales_zar: Decimal,
    pub orders: i64,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub average_order_zar: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub gross_margin_percent: Option<Decimal>,
    pub date: NaiveDate,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformancePeriod {
    pub totals: HomePerformanceMetrics,
    pub daily: Vec<HomePerformanceDay>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformanceLocation {
    pub location_id: Option<Uuid>,
    pub name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_sales_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub previous_net_sales_zar: Decimal,
    pub orders: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformanceCategoryLocation {
    pub location_id: Option<Uuid>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub sales_zar: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformanceCategory {
    pub name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub sales_zar: Decimal,
    pub locations: Vec<HomePerformanceCategoryLocation>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeLowStockItem {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    #[schema(inline)]
    pub on_hand: Quantity,
    pub location_name: Option<String>,
    pub photo_version: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeLowStockResponse {
    pub low_stock_count: i64,
    pub low_stock: Vec<HomeLowStockItem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomePerformanceResponse {
    pub current: HomePerformancePeriod,
    pub previous: HomePerformancePeriod,
    pub locations: Vec<HomePerformanceLocation>,
    pub categories: Vec<HomePerformanceCategory>,
    pub low_stock_count: i64,
    pub low_stock: Vec<HomeLowStockItem>,
    pub can_view_margin: bool,
}

text_enum! {
    #[derive(Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum HomeWidgetKey: Literal {
        ToOrder = "to-order",
        RunningLow = "running-low",
        Arriving = "arriving",
        Sales = "sales",
        Categories = "categories",
        Locations = "locations",
        BestSellers = "best-sellers",
        Orders = "orders",
        StockAge = "stock-age",
        Owed = "owed",
        Bills = "bills",
        Cash = "cash",
    }
}

text_enum! {
    #[derive(Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum HomeWidgetSize: Literal { S = "s", M = "m", L = "l" }
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HomeLayoutWidget {
    #[schema(inline)]
    pub key: HomeWidgetKey,
    #[schema(inline)]
    pub size: HomeWidgetSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct RunningLowDays(i32);

impl RunningLowDays {
    pub const ALLOWED: [i32; 4] = [30, 60, 90, 180];
    pub const THIRTY: Self = Self(30);
    pub const DEFAULT: Self = Self(60);
    pub const NINETY: Self = Self(90);
    pub const LONG: Self = Self(180);

    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        Self::ALLOWED
            .into_iter()
            .find(|&days| value.as_f64() == Some(f64::from(days)))
            .map(Self)
    }

    pub fn get(self) -> i32 {
        self.0
    }
}

impl PartialSchema for RunningLowDays {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(Type::Integer)
            .enum_values(Some(Self::ALLOWED))
            .default(Some(serde_json::json!(Self::DEFAULT.0)))
            .into()
    }
}

impl ToSchema for RunningLowDays {}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct HomeRunningLowRule {
    pub max_on_hand: i32,
    pub days: RunningLowDays,
    pub include_do_not_reorder: bool,
}

impl Default for HomeRunningLowRule {
    fn default() -> Self {
        Self {
            max_on_hand: 2,
            days: RunningLowDays::DEFAULT,
            include_do_not_reorder: false,
        }
    }
}

impl PartialSchema for HomeRunningLowRule {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .additional_properties(Some(AdditionalProperties::FreeForm(false)))
            .property(
                "max_on_hand",
                ObjectBuilder::new()
                    .schema_type(Type::Integer)
                    .minimum(Some(0u32))
                    .maximum(Some(99u32))
                    .default(Some(serde_json::json!(2))),
            )
            .required("max_on_hand")
            .property("days", RunningLowDays::schema())
            .required("days")
            .property(
                "include_do_not_reorder",
                ObjectBuilder::new()
                    .schema_type(Type::Boolean)
                    .default(Some(serde_json::json!(false))),
            )
            .required("include_do_not_reorder")
            .into()
    }
}

impl ToSchema for HomeRunningLowRule {
    fn name() -> std::borrow::Cow<'static, str> {
        "HomeRunningLowRule-Output".into()
    }
}

#[derive(Debug, Default, Serialize)]
pub struct HomeLayout {
    pub widgets: Option<Vec<HomeLayoutWidget>>,
    pub running_low: HomeRunningLowRule,
}

impl PartialSchema for HomeLayout {
    fn schema() -> RefOr<Schema> {
        let widgets = utoipa::openapi::ArrayBuilder::new()
            .items(Ref::from_schema_name("HomeLayoutWidget"))
            .max_items(Some(12));
        let nullable_widgets = AnyOfBuilder::new()
            .item(widgets)
            .item(ObjectBuilder::new().schema_type(Type::Null));
        ObjectBuilder::new()
            .additional_properties(Some(AdditionalProperties::FreeForm(false)))
            .property("widgets", nullable_widgets)
            .required("widgets")
            .property(
                "running_low",
                Ref::from_schema_name(HomeRunningLowRule::name()),
            )
            .required("running_low")
            .into()
    }
}

impl ToSchema for HomeLayout {
    fn name() -> std::borrow::Cow<'static, str> {
        "HomeLayout-Output".into()
    }

    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((
            HomeLayoutWidget::name().into_owned(),
            HomeLayoutWidget::schema(),
        ));
        schemas.push((
            HomeRunningLowRule::name().into_owned(),
            HomeRunningLowRule::schema(),
        ));
    }
}

pub fn distinct_widgets(widgets: &[HomeLayoutWidget]) -> bool {
    let mut keys = HashSet::new();
    widgets.iter().all(|widget| keys.insert(widget.key))
}

/// Preserve the first valid widget when reading a stale, retired or duplicated key.
pub fn saved_widgets(stored: serde_json::Value) -> Option<Vec<HomeLayoutWidget>> {
    let serde_json::Value::Array(items) = stored else {
        return None;
    };
    let mut seen = HashSet::new();
    Some(
        items
            .into_iter()
            .filter(serde_json::Value::is_object)
            .filter_map(|item| serde_json::from_value::<HomeLayoutWidget>(item).ok())
            .filter(|widget| seen.insert(widget.key))
            .collect(),
    )
}

/// A saved rule with bad data falls back as a whole; missing fields use their defaults.
pub fn saved_rule(value: serde_json::Value) -> HomeRunningLowRule {
    parse_saved_rule(&value).unwrap_or_default()
}

fn parse_saved_rule(value: &serde_json::Value) -> Option<HomeRunningLowRule> {
    use serde_json::Value;
    let fields = value.as_object()?;
    let mut rule = HomeRunningLowRule::default();
    for (field, value) in fields {
        match field.as_str() {
            "max_on_hand" => {
                let max = match value {
                    Value::Bool(flag) => i32::from(*flag),
                    Value::String(number) => {
                        i32::try_from(super::text::integer_text(number)??).ok()?
                    }
                    Value::Number(number) => {
                        let number = number.as_f64()?;
                        if number.fract() != 0.0 || !(0.0..=99.0).contains(&number) {
                            return None;
                        }
                        number as i32
                    }
                    _ => return None,
                };
                if !(0..=99).contains(&max) {
                    return None;
                }
                rule.max_on_hand = max;
            }
            "days" => {
                rule.days = RunningLowDays::from_json(value)?;
            }
            "include_do_not_reorder" => {
                rule.include_do_not_reorder = match value {
                    Value::Bool(flag) => *flag,
                    Value::Number(n) => match n.as_f64()? {
                        0.0 => false,
                        1.0 => true,
                        _ => return None,
                    },
                    Value::String(value) => match value.to_ascii_lowercase().as_str() {
                        "1" | "true" | "t" | "yes" | "y" | "on" => true,
                        "0" | "false" | "f" | "no" | "n" | "off" => false,
                        _ => return None,
                    },
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    Some(rule)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HomeNeedsOrderingDocument {
    pub id: Uuid,
    #[schema(inline)]
    pub kind: HeldKind,
    pub number: String,
    pub customer_name: String,
    #[schema(inline)]
    pub qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    pub days_waiting: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeNeedsOrderingItem {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub photo_version: Option<String>,
    pub supplier_name: Option<String>,
    #[schema(inline)]
    pub on_hand: Quantity,
    #[schema(inline)]
    pub on_order: Quantity,
    #[schema(inline)]
    pub sold_qty: Quantity,
    #[schema(inline)]
    pub covered_qty: Quantity,
    #[schema(inline)]
    pub to_order_qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub deposits_zar: Decimal,
    pub shoppers_waiting: i64,
    pub oldest_wait_days: i64,
    pub documents: Vec<HomeNeedsOrderingDocument>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeNeedsOrderingResponse {
    pub items: Vec<HomeNeedsOrderingItem>,
    #[schema(inline)]
    pub shoppers_as_of: Option<UtcTimestamp>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeRunningLowItem {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub photo_version: Option<String>,
    pub supplier_name: Option<String>,
    #[schema(inline)]
    pub on_hand: Quantity,
    #[schema(inline)]
    pub on_order: Quantity,
    #[schema(inline)]
    pub sold_qty: Quantity,
    pub days_left: i64,
    pub lead_time_days: i32,
    pub lead_time_is_default: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeRunningLowResponse {
    pub items: Vec<HomeRunningLowItem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeBestSeller {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub photo_version: Option<String>,
    #[schema(inline)]
    pub qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub previous_net_zar: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeBestSellersResponse {
    pub items: Vec<HomeBestSeller>,
}

text_enum! {
    pub enum HomeOrderStageKey: Literal {
        AwaitingStock = "awaiting_stock", Ready = "ready", Packed = "packed", OnTheWay = "on_the_way",
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeOrderStage {
    #[schema(inline)]
    pub stage: HomeOrderStageKey,
    pub count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
    pub oldest_days: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeOrderInProgress {
    pub id: Uuid,
    pub number: String,
    pub customer_name: String,
    #[schema(inline)]
    pub stage: HomeOrderStageKey,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
    pub days: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeOrdersInProgressResponse {
    pub stages: Vec<HomeOrderStage>,
    pub items: Vec<HomeOrderInProgress>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeArrivingWeek {
    pub week_start: NaiveDate,
    #[schema(inline)]
    pub units: Quantity,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeArrivingOrder {
    pub id: Uuid,
    pub po_number: String,
    pub supplier_name: String,
    pub status: String,
    #[schema(inline)]
    pub units: Quantity,
    pub expected_on: Option<NaiveDate>,
    pub late_days: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeArrivingResponse {
    #[schema(inline)]
    pub late_units: Quantity,
    pub weeks: Vec<HomeArrivingWeek>,
    #[schema(inline)]
    pub later_units: Quantity,
    #[schema(inline)]
    pub unknown_units: Quantity,
    pub items: Vec<HomeArrivingOrder>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeStockAgeCategory {
    pub category: String,
    #[schema(inline, min_items = 4, max_items = 4)]
    pub units: Vec<Quantity>,
    #[schema(min_items = 4, max_items = 4, value_type = Option<Vec<crate::domain::money::DecimalText>>, inline)]
    pub cost_zar: Option<Vec<Decimal>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeStockAgeResponse {
    pub items: Vec<HomeStockAgeCategory>,
}

text_enum! {
    pub enum HomeOwedBucketKey: Literal {
        NotDue = "not_due", OneToThirty = "1_30", ThirtyOneToSixty = "31_60", OverSixty = "61_plus",
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeOwedBucket {
    #[schema(inline)]
    pub key: HomeOwedBucketKey,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub zar: Decimal,
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeOwedCustomer {
    pub id: Uuid,
    pub customer_name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub owed_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub overdue_zar: Decimal,
    pub oldest_days: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeOwedResponse {
    pub buckets: Vec<HomeOwedBucket>,
    pub items: Vec<HomeOwedCustomer>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeBillsWeek {
    pub week_start: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub zar: Decimal,
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeBillToPay {
    pub id: Uuid,
    pub bill_number: String,
    pub supplier_name: String,
    pub due_date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
    pub overdue_days: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeBillsResponse {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub overdue_zar: Decimal,
    pub overdue_count: i64,
    pub weeks: Vec<HomeBillsWeek>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub later_zar: Decimal,
    pub items: Vec<HomeBillToPay>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeCashWeek {
    pub week_start: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub in_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub out_zar: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HomeCashResponse {
    pub weeks: Vec<HomeCashWeek>,
}

pub struct PurchaseValueLine {
    pub qty: Decimal,
    pub landed_unit_cost: Option<Decimal>,
    pub factory_unit_cost: Option<Decimal>,
    pub fx_to_zar: Option<Decimal>,
    pub currency: String,
}

pub fn purchase_value(lines: Vec<PurchaseValueLine>) -> Result<Decimal> {
    let mut total = Decimal::ZERO;
    for line in lines {
        let unit = match line.landed_unit_cost {
            Some(unit) => unit,
            None => {
                let unit = line
                    .factory_unit_cost
                    .ok_or_else(|| Error::internal("Home: purchase line has no factory amount"))?;
                let fx = line
                    .fx_to_zar
                    .filter(|fx| *fx > Decimal::ZERO)
                    .unwrap_or(Decimal::ONE);
                let currency = if line.currency.is_empty() {
                    "USD"
                } else {
                    &line.currency
                };
                convert_bill_to_zar(unit, currency, fx)
            }
        };
        total += line.qty * unit;
    }
    Ok(quantize(total, 2, HALF_EVEN))
}

pub fn build_attention(
    low_stock: Vec<HomeLowStockItem>,
    stocktakes: Vec<String>,
    returns: i64,
    laybys: i64,
    bank_lines: i64,
) -> Vec<HomeAttentionItem> {
    let mut items = Vec::new();
    for row in low_stock {
        items.push(HomeAttentionItem {
            kind: "low_stock",
            title: row.name,
            detail: row.our_ref,
            status: format!("{} on hand", row.on_hand.0),
            href: "/reorder",
        });
    }
    for location in stocktakes {
        items.push(HomeAttentionItem {
            kind: "stocktake",
            title: format!("Stocktake — {location}"),
            detail: String::new(),
            status: "In progress".into(),
            href: "/stocktakes",
        });
    }
    for (count, kind, title, suffix, href) in [
        (
            returns,
            "returns",
            "Returns pending inspection",
            "pending",
            "/returns",
        ),
        (laybys, "layby", "Overdue laybys", "overdue", "/laybys"),
        (
            bank_lines,
            "bank",
            "Unmatched bank lines",
            "lines",
            "/bank-reconciliation",
        ),
    ] {
        if count > 0 {
            items.push(HomeAttentionItem {
                kind,
                title: title.into(),
                detail: String::new(),
                status: format!("{count} {suffix}"),
                href,
            });
        }
    }
    items.truncate(8);
    items
}

#[derive(Clone, Copy)]
pub struct PerformanceWindow {
    pub start: NaiveDate,
    pub previous: NaiveDate,
    pub end: NaiveDate,
    pub days: u64,
}

impl PerformanceWindow {
    pub fn new(end: NaiveDate, days: u64) -> Self {
        let start = end - Days::new(days);
        Self {
            start,
            previous: start - Days::new(days),
            end,
            days,
        }
    }
}

pub struct DailySales {
    pub day: NaiveDate,
    pub location_id: Option<Uuid>,
    pub net: Decimal,
    pub orders: i64,
    pub cost: Option<Decimal>,
}

struct Sales {
    net: Decimal,
    orders: i64,
    cost: Option<Decimal>,
}

impl Default for Sales {
    fn default() -> Self {
        Self {
            net: Decimal::ZERO,
            orders: 0,
            cost: Some(Decimal::ZERO),
        }
    }
}

impl Sales {
    fn add(&mut self, net: Decimal, orders: i64, cost: Option<Decimal>) {
        self.net += net;
        self.orders += orders;
        self.cost = self.cost.zip(cost).map(|(old, more)| old + more);
    }

    fn metrics(&self) -> HomePerformanceMetrics {
        HomePerformanceMetrics {
            net_sales_zar: cents(self.net),
            orders: self.orders,
            average_order_zar: (self.orders != 0)
                .then(|| cents(self.net / Decimal::from(self.orders))),
            gross_margin_percent: self
                .cost
                .filter(|_| self.net > Decimal::ZERO)
                .map(|cost| cents(Decimal::ONE_HUNDRED * (self.net - cost) / self.net)),
        }
    }
}

fn period(start: NaiveDate, days: u64, sales: &HashMap<NaiveDate, Sales>) -> HomePerformancePeriod {
    let mut total = Sales::default();
    let empty = Sales::default();
    let daily = (0..days)
        .map(|offset| {
            let date = start + Days::new(offset);
            let row = sales.get(&date).unwrap_or(&empty);
            total.add(row.net, row.orders, row.cost);
            let HomePerformanceMetrics {
                net_sales_zar,
                orders,
                average_order_zar,
                gross_margin_percent,
            } = row.metrics();
            HomePerformanceDay {
                date,
                net_sales_zar,
                orders,
                average_order_zar,
                gross_margin_percent,
            }
        })
        .collect();
    HomePerformancePeriod {
        totals: total.metrics(),
        daily,
    }
}

pub fn performance_periods(
    window: PerformanceWindow,
    location_id: Option<Uuid>,
    locations: Vec<(Uuid, String)>,
    rows: Vec<DailySales>,
) -> Result<(
    HomePerformancePeriod,
    HomePerformancePeriod,
    Vec<HomePerformanceLocation>,
)> {
    let mut branches: Vec<_> = locations
        .into_iter()
        .map(|(id, name)| branch(Some(id), name))
        .collect();
    let index: HashMap<_, _> = branches
        .iter()
        .enumerate()
        .map(|(idx, row)| (row.location_id, idx))
        .collect();
    let mut unassigned = branch(None, "Unassigned".into());
    let mut has_unassigned = false;
    let mut sales = HashMap::<_, Sales>::new();
    for row in rows {
        let branch = match row.location_id {
            Some(id) => {
                let idx = index
                    .get(&Some(id))
                    .ok_or_else(|| Error::internal("Home: location missing from snapshot"))?;
                &mut branches[*idx]
            }
            None => {
                has_unassigned = true;
                &mut unassigned
            }
        };
        if row.day < window.start {
            branch.previous_net_sales_zar += row.net;
        } else {
            branch.net_sales_zar += row.net;
            branch.orders += row.orders;
        }
        if location_id.is_none() || location_id == row.location_id {
            sales
                .entry(row.day)
                .or_default()
                .add(row.net, row.orders, row.cost);
        }
    }
    if has_unassigned {
        branches.push(unassigned);
    }
    Ok((
        period(window.start, window.days, &sales),
        period(window.previous, window.days, &sales),
        branches,
    ))
}

fn branch(location_id: Option<Uuid>, name: String) -> HomePerformanceLocation {
    HomePerformanceLocation {
        location_id,
        name,
        net_sales_zar: Decimal::ZERO,
        previous_net_sales_zar: Decimal::ZERO,
        orders: 0,
    }
}

pub struct CategoryAmount {
    pub name: Option<String>,
    pub location_id: Option<Uuid>,
    pub sales: Decimal,
}

pub fn performance_categories(rows: Vec<CategoryAmount>) -> Vec<HomePerformanceCategory> {
    let mut groups = Vec::<HomePerformanceCategory>::new();
    let mut indices = HashMap::new();
    for row in rows {
        let next = groups.len();
        let idx = *indices.entry(row.name.clone()).or_insert_with(|| {
            groups.push(HomePerformanceCategory {
                name: row.name.unwrap_or_else(|| "Other categories".into()),
                sales_zar: Decimal::ZERO,
                locations: Vec::new(),
            });
            next
        });
        let group = &mut groups[idx];
        group.sales_zar += row.sales;
        group.locations.push(HomePerformanceCategoryLocation {
            location_id: row.location_id,
            sales_zar: row.sales,
        });
    }
    groups
}

/// Allocate a non-negative amount to the cent, breaking equal remainders in original line order.
fn split_cents(total: Decimal, weights: &[Decimal]) -> Vec<Decimal> {
    let whole: Decimal = weights.iter().sum();
    let units: Vec<u128> = weights
        .iter()
        .map(|weight| match whole > Decimal::ZERO {
            true => quantize(*weight, whole.scale(), HALF_EVEN)
                .mantissa()
                .unsigned_abs(),
            false => 1,
        })
        .collect();
    let by: u128 = units.iter().sum();
    let total = cents(total).mantissa().unsigned_abs();
    let mut parts: Vec<_> = units.iter().map(|unit| total * unit / by).collect();
    let remainders: Vec<_> = units
        .iter()
        .zip(&parts)
        .map(|(unit, part)| remainder_rank(*part, total * unit % by, by))
        .collect();
    let mut by_remainder: Vec<_> = (0..parts.len()).collect();
    by_remainder.sort_by_key(|&index| Reverse(remainders[index]));
    let left = total - parts.iter().sum::<u128>();
    for index in by_remainder.into_iter().take(left as usize) {
        parts[index] += 1;
    }
    parts
        .into_iter()
        .map(|part| Decimal::from_i128_with_scale(part as i128, 2))
        .collect()
}

/// The fraction `rest / by` of Python's quotient, in units of 10^-36. Python keeps 28 digits of
/// the whole quotient, so of two equal thirds the one beside the shorter `part` ranks higher.
/// `Decimal` keeps 28 or 29 and would give the odd cent to another line.
fn remainder_rank(part: u128, mut rest: u128, by: u128) -> u128 {
    let mut significant = part.checked_ilog10().map_or(0, |log| log + 1);
    let (mut digits, mut places) = (0, 0);
    while significant < 28 && places < 36 {
        digits = digits * 10 + rest * 10 / by;
        rest = rest * 10 % by;
        places += 1;
        if significant > 0 || digits > 0 {
            significant += 1;
        }
    }
    let up = rest * 2 > by || (rest * 2 == by && digits % 2 == 1);
    (digits + u128::from(up)) * 10u128.pow(36 - places)
}

pub struct Product {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub photos: PhotoKeys,
    pub supplier_name: Option<String>,
    pub lead_time_days: Option<i32>,
    pub do_not_reorder: bool,
}

pub struct OpenDocumentLine {
    pub kind: HeldKind,
    pub id: Uuid,
    pub number: String,
    pub customer_name: String,
    pub sku_id: Uuid,
    pub unheld: i32,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
    pub discount: Option<Decimal>,
    pub vat_rate: Decimal,
    pub amount_paid: Decimal,
    pub total_inc_vat: Decimal,
    pub created_at: Timestamp,
}

impl OpenDocumentLine {
    fn value(&self) -> Decimal {
        line_amounts(self.unit_ex_vat, self.qty, self.discount, self.vat_rate).inc_vat
    }

    fn document(&self, today: NaiveDate) -> HomeNeedsOrderingDocument {
        HomeNeedsOrderingDocument {
            id: self.id,
            kind: self.kind,
            number: self.number.clone(),
            customer_name: self.customer_name.clone(),
            qty: Quantity::default(),
            amount_paid: self.amount_paid,
            total_inc_vat: self.total_inc_vat,
            days_waiting: (today - self.created_at.shop_date()).num_days(),
        }
    }
}

#[derive(Debug)]
pub struct Demand {
    deposits: Decimal,
    shoppers: i64,
    shopper_qty: Decimal,
    shopper_days: i64,
    documents: Vec<HomeNeedsOrderingDocument>,
}

impl Default for Demand {
    fn default() -> Self {
        Self {
            deposits: ZERO,
            shoppers: 0,
            shopper_qty: ZERO,
            shopper_days: 0,
            documents: Vec::new(),
        }
    }
}

pub struct ShopperDemand {
    pub sku_id: Uuid,
    pub waiting: i64,
    pub oldest: NaiveDate,
}

pub type BillOfMaterials = HashMap<Uuid, Vec<(Uuid, Decimal)>>;

fn parts(bom: &BillOfMaterials, sku: Uuid) -> impl Iterator<Item = (Uuid, Decimal)> + '_ {
    let components = bom.get(&sku).filter(|parts| !parts.is_empty());
    components
        .into_iter()
        .flatten()
        .copied()
        .chain(components.is_none().then_some((sku, Decimal::ONE)))
}

pub fn demand(
    lines: Vec<OpenDocumentLine>,
    shoppers: Vec<ShopperDemand>,
    bom: &BillOfMaterials,
    today: NaiveDate,
) -> HashMap<Uuid, Demand> {
    let mut by_document = HashMap::<Uuid, Vec<OpenDocumentLine>>::new();
    for line in lines {
        by_document.entry(line.id).or_default().push(line);
    }
    let mut demand = HashMap::<Uuid, Demand>::new();
    for lines in by_document.values() {
        let Some(first) = lines.first() else { continue };
        let document = first.document(today);
        let weights: Vec<_> = lines.iter().map(OpenDocumentLine::value).collect();
        let shares = split_cents(document.amount_paid, &weights);
        let mut document_parts = HashMap::<Uuid, (Decimal, Decimal)>::new();
        for (line, share) in lines.iter().zip(shares).filter(|(line, _)| line.unheld > 0) {
            let components: Vec<_> = parts(bom, line.sku_id).collect();
            let weights: Vec<_> = components.iter().map(|(_, qty)| *qty).collect();
            for ((component, per_kit), amount) in
                components.into_iter().zip(split_cents(share, &weights))
            {
                let entry = document_parts.entry(component).or_default();
                entry.0 += Decimal::from(line.unheld) * per_kit;
                entry.1 += amount;
            }
        }
        for (component, (quantity, amount)) in document_parts {
            let entry = demand.entry(component).or_default();
            entry.deposits += amount;
            entry.documents.push(HomeNeedsOrderingDocument {
                qty: Quantity(quantity),
                ..document.clone()
            });
        }
    }
    for shopper in shoppers {
        for (component, per_kit) in parts(bom, shopper.sku_id) {
            let entry = demand.entry(component).or_default();
            entry.shoppers += shopper.waiting;
            entry.shopper_qty = entry.shopper_qty.max(per_kit);
            entry.shopper_days = entry.shopper_days.max((today - shopper.oldest).num_days());
        }
    }
    demand
}

pub struct ProductSupply {
    pub on_hand: HashMap<Uuid, Decimal>,
    pub on_order: HashMap<Uuid, Decimal>,
}

impl ProductSupply {
    fn for_sku(&self, sku_id: Uuid) -> (Decimal, Decimal) {
        (
            self.on_hand.get(&sku_id).copied().unwrap_or(ZERO),
            self.on_order.get(&sku_id).copied().unwrap_or(ZERO),
        )
    }
}

pub fn needs_ordering(
    mut demand: HashMap<Uuid, Demand>,
    products: Vec<Product>,
    supply: &ProductSupply,
) -> Vec<HomeNeedsOrderingItem> {
    let mut items = Vec::new();
    for sku in products {
        let Some(mut entry) = demand.remove(&sku.sku_id) else {
            continue;
        };
        let (on_hand, on_order) = supply.for_sku(sku.sku_id);
        let sold = entry
            .documents
            .iter()
            .fold(ZERO, |total, document| total + document.qty.0);
        let cover = on_hand + on_order;
        let free = (cover - sold).max(ZERO);
        let to_order = ZERO.max(sold - cover).max(entry.shopper_qty - free);
        if to_order <= Decimal::ZERO {
            continue;
        }
        entry.documents.sort_by(|a, b| {
            (Reverse(a.days_waiting), &a.number).cmp(&(Reverse(b.days_waiting), &b.number))
        });
        let oldest_wait_days = entry
            .documents
            .iter()
            .map(|d| d.days_waiting)
            .fold(entry.shopper_days, i64::max);
        items.push(HomeNeedsOrderingItem {
            sku_id: sku.sku_id,
            our_ref: sku.our_ref,
            name: sku.name,
            photo_version: sku.photos.version(),
            supplier_name: sku.supplier_name,
            on_hand: Quantity(on_hand),
            on_order: Quantity(on_order),
            sold_qty: Quantity(sold),
            covered_qty: Quantity(sold.min(cover)),
            to_order_qty: Quantity(to_order),
            deposits_zar: entry.deposits,
            shoppers_waiting: entry.shoppers,
            oldest_wait_days,
            documents: entry.documents,
        });
    }
    items.sort_by(|a, b| {
        (Reverse(a.to_order_qty), Reverse(a.deposits_zar), &a.name).cmp(&(
            Reverse(b.to_order_qty),
            Reverse(b.deposits_zar),
            &b.name,
        ))
    });
    items
}

pub fn sold_components(
    invoiced: HashMap<Uuid, Decimal>,
    bom: &BillOfMaterials,
) -> HashMap<Uuid, Decimal> {
    let mut sold = HashMap::new();
    for (sku, qty) in invoiced {
        for (component, per_kit) in parts(bom, sku) {
            *sold.entry(component).or_insert(ZERO) += qty * per_kit;
        }
    }
    sold
}

pub fn running_low(
    products: Vec<Product>,
    supply: &ProductSupply,
    sold: &HashMap<Uuid, Decimal>,
    rule: HomeRunningLowRule,
) -> Result<HomeRunningLowResponse> {
    let mut items = Vec::new();
    for sku in products {
        if sku.do_not_reorder && !rule.include_do_not_reorder {
            continue;
        }
        let (on_hand, on_order) = supply.for_sku(sku.sku_id);
        let qty = *sold
            .get(&sku.sku_id)
            .ok_or_else(|| Error::internal("Home: missing invoiced quantity"))?;
        let days = (on_hand * Decimal::from(rule.days.get()) / qty).floor();
        let days_left = days
            .to_i64()
            .ok_or_else(|| Error::internal("Home: days of stock out of range"))?;
        let lead_time = sku.lead_time_days.filter(|days| *days != 0);
        items.push(HomeRunningLowItem {
            sku_id: sku.sku_id,
            our_ref: sku.our_ref,
            name: sku.name,
            photo_version: sku.photos.version(),
            supplier_name: sku.supplier_name,
            on_hand: Quantity(on_hand),
            on_order: Quantity(on_order),
            sold_qty: Quantity(qty),
            days_left,
            lead_time_days: lead_time.unwrap_or(DEFAULT_LEAD_TIME_DAYS),
            lead_time_is_default: lead_time.is_none(),
        });
    }
    items.sort_by(|a, b| {
        (a.days_left, Reverse(a.sold_qty), &a.name).cmp(&(
            b.days_left,
            Reverse(b.sold_qty),
            &b.name,
        ))
    });
    Ok(HomeRunningLowResponse { items })
}

pub struct OpenSalesOrder {
    pub id: Uuid,
    pub number: String,
    pub customer_name: String,
    pub total_inc_vat: Decimal,
    pub created_at: Timestamp,
    pub status: String,
    pub awaiting_stock: bool,
    pub delivery: Option<String>,
}

pub fn orders_in_progress(
    rows: Vec<OpenSalesOrder>,
    today: NaiveDate,
) -> HomeOrdersInProgressResponse {
    use HomeOrderStageKey::{AwaitingStock, OnTheWay, Packed, Ready};
    let mut stages: Vec<_> = [AwaitingStock, Ready, Packed, OnTheWay]
        .into_iter()
        .map(|stage| HomeOrderStage {
            stage,
            count: 0,
            value_zar: ZERO,
            oldest_days: None,
        })
        .collect();
    let mut items = Vec::new();
    for order in rows {
        let index = match order.delivery.as_deref() {
            Some("delivered") => continue,
            Some("loaded") => 3,
            Some("packed") => 2,
            _ if order.awaiting_stock || order.status == "awaiting_stock" => 0,
            _ => 1,
        };
        let stage = &mut stages[index];
        let days = (today - order.created_at.shop_date()).num_days();
        stage.count += 1;
        stage.value_zar += order.total_inc_vat;
        stage.oldest_days = Some(stage.oldest_days.unwrap_or(0).max(days));
        items.push(HomeOrderInProgress {
            id: order.id,
            number: order.number,
            customer_name: order.customer_name,
            stage: stage.stage,
            value_zar: order.total_inc_vat,
            days,
        });
    }
    items.sort_by(|a, b| (Reverse(a.days), &a.number).cmp(&(Reverse(b.days), &b.number)));
    HomeOrdersInProgressResponse { stages, items }
}

pub struct ArrivingLine {
    pub id: Uuid,
    pub po_number: String,
    pub supplier_name: String,
    pub status: String,
    pub ordered_at: UtcTimestamp,
    pub lead_time_days: Option<i32>,
    pub qty: Decimal,
}

pub fn monday(day: NaiveDate) -> NaiveDate {
    day - Days::new(u64::from(day.weekday().num_days_from_monday()))
}

pub fn arriving(rows: Vec<ArrivingLine>, today: NaiveDate) -> HomeArrivingResponse {
    let this_week = monday(today);
    let mut weeks: Vec<_> = (0..WEEKS)
        .map(|index| HomeArrivingWeek {
            week_start: this_week + Days::new(7 * index as u64),
            units: Quantity(ZERO),
        })
        .collect();
    let (mut late, mut later, mut unknown) = (ZERO, ZERO, ZERO);
    let mut orders = HashMap::new();
    for line in rows {
        let ordered = super::time::shop_date(line.ordered_at.0);
        let expected = line
            .lead_time_days
            .map(|days| ordered + chrono::TimeDelta::days(days.into()));
        match expected {
            None => unknown += line.qty,
            Some(day) if day < today => late += line.qty,
            Some(day) => {
                let week = ((day - this_week).num_days() / 7) as usize;
                match weeks.get_mut(week) {
                    Some(bucket) => bucket.units.0 += line.qty,
                    None => later += line.qty,
                }
            }
        }
        let order = orders.entry(line.id).or_insert(HomeArrivingOrder {
            id: line.id,
            po_number: line.po_number,
            supplier_name: line.supplier_name,
            status: line.status,
            units: Quantity(ZERO),
            expected_on: None,
            late_days: 0,
        });
        order.units.0 += line.qty;
        order.expected_on = order.expected_on.max(expected);
        order.late_days = order
            .expected_on
            .map_or(0, |day| (today - day).num_days().max(0));
    }
    let mut items: Vec<_> = orders.into_values().collect();
    items.sort_by(|a, b| {
        (a.expected_on.is_none(), a.expected_on, &a.po_number).cmp(&(
            b.expected_on.is_none(),
            b.expected_on,
            &b.po_number,
        ))
    });
    HomeArrivingResponse {
        late_units: Quantity(late),
        weeks,
        later_units: Quantity(later),
        unknown_units: Quantity(unknown),
        items,
    }
}

pub struct StockAgeRow {
    pub category: String,
    pub since: UtcTimestamp,
    pub on_hand: Decimal,
    pub unit_cost_zar: Option<Decimal>,
}

pub fn stock_age(
    rows: Vec<StockAgeRow>,
    today: NaiveDate,
    can_view_cost: bool,
) -> HomeStockAgeResponse {
    let mut categories = BTreeMap::<String, ([Decimal; 4], [Decimal; 4])>::new();
    for row in rows {
        let age = (today - super::time::shop_date(row.since.0)).num_days();
        let band = [60, 120, 180].partition_point(|limit| age > *limit);
        let (units, costs) = categories
            .entry(row.category)
            .or_insert(([ZERO; 4], [ZERO; 4]));
        units[band] += row.on_hand;
        if let Some(cost) = row.unit_cost_zar {
            // The stock valuation report rounds each location balance before adding it.
            costs[band] += round_money(row.on_hand * cost);
        }
    }
    let mut rows: Vec<_> = categories.into_iter().collect();
    rows.sort_by(|(a, (units_a, costs_a)), (b, (units_b, costs_b))| {
        let weight = |units: &[Decimal; 4], costs: &[Decimal; 4]| -> Decimal {
            if can_view_cost { costs } else { units }.iter().sum()
        };
        (Reverse(weight(units_a, costs_a)), a).cmp(&(Reverse(weight(units_b, costs_b)), b))
    });
    HomeStockAgeResponse {
        items: rows
            .into_iter()
            .map(|(category, (units, costs))| HomeStockAgeCategory {
                category,
                units: units.into_iter().map(Quantity).collect(),
                cost_zar: can_view_cost.then(|| costs.into()),
            })
            .collect(),
    }
}

pub struct InvoiceBalance {
    pub customer_id: Uuid,
    pub customer_name: String,
    pub balance: Decimal,
    pub due_date: Option<NaiveDate>,
}

pub fn owed(rows: Vec<InvoiceBalance>, today: NaiveDate) -> HomeOwedResponse {
    use HomeOwedBucketKey::{NotDue, OneToThirty, OverSixty, ThirtyOneToSixty};
    let mut buckets: Vec<_> = [NotDue, OneToThirty, ThirtyOneToSixty, OverSixty]
        .into_iter()
        .map(|key| HomeOwedBucket {
            key,
            zar: ZERO,
            count: 0,
        })
        .collect();
    let mut indices = HashMap::new();
    let mut items = Vec::new();
    for row in rows {
        let late = row.due_date.map_or(0, |due| (today - due).num_days());
        let index = match late {
            ..=0 => 0,
            1..=30 => 1,
            31..=60 => 2,
            _ => 3,
        };
        buckets[index].zar += row.balance;
        buckets[index].count += 1;
        let index = *indices.entry(row.customer_id).or_insert_with(|| {
            let index = items.len();
            items.push(HomeOwedCustomer {
                id: row.customer_id,
                customer_name: row.customer_name,
                owed_zar: ZERO,
                overdue_zar: ZERO,
                oldest_days: 0,
            });
            index
        });
        let customer = &mut items[index];
        customer.owed_zar += row.balance;
        if late > 0 {
            customer.overdue_zar += row.balance;
            customer.oldest_days = customer.oldest_days.max(late);
        }
    }
    items.sort_by(|a, b| {
        (Reverse(a.owed_zar), &a.customer_name).cmp(&(Reverse(b.owed_zar), &b.customer_name))
    });
    HomeOwedResponse { buckets, items }
}

pub fn bills(rows: Vec<(Bill, String)>, today: NaiveDate) -> HomeBillsResponse {
    let this_week = monday(today);
    let mut weeks: Vec<_> = (0..WEEKS)
        .map(|index| HomeBillsWeek {
            week_start: this_week + Days::new(7 * index as u64),
            zar: ZERO,
            count: 0,
        })
        .collect();
    let mut items = Vec::new();
    let (mut overdue_zar, mut overdue_count, mut later_zar) = (ZERO, 0, ZERO);
    for (bill, supplier_name) in rows {
        let status = bill.status(today);
        if !matches!(
            status,
            BillStatus::Unpaid
                | BillStatus::PartiallyPaid
                | BillStatus::Overdue
                | BillStatus::AwaitingApproval
        ) {
            continue;
        }
        let due_date = effective_due_date(bill.issue_date, bill.due_date);
        let balance_zar = bill.balance_zar();
        let overdue_days = if status == BillStatus::Overdue {
            overdue_zar += balance_zar;
            overdue_count += 1;
            (today - due_date).num_days()
        } else {
            let week = ((due_date - this_week).num_days() / 7).max(0) as usize;
            match weeks.get_mut(week) {
                Some(week) => {
                    week.zar += balance_zar;
                    week.count += 1;
                }
                None => later_zar += balance_zar,
            }
            0
        };
        items.push(HomeBillToPay {
            id: bill.id,
            bill_number: bill.display_number().into(),
            supplier_name,
            due_date,
            balance_zar,
            overdue_days,
        });
    }
    items.sort_by(|a, b| (a.due_date, &a.bill_number).cmp(&(b.due_date, &b.bill_number)));
    HomeBillsResponse {
        overdue_zar,
        overdue_count,
        weeks,
        later_zar,
        items,
    }
}

pub fn first_cash_week(today: NaiveDate) -> NaiveDate {
    monday(today) - Days::new(7 * (CASH_WEEKS - 1) as u64)
}

pub fn cash(rows: Vec<(NaiveDate, bool, Decimal)>, first: NaiveDate) -> HomeCashResponse {
    let mut weeks: Vec<_> = (0..CASH_WEEKS)
        .map(|index| HomeCashWeek {
            week_start: first + Days::new(7 * index as u64),
            in_zar: ZERO,
            out_zar: ZERO,
        })
        .collect();
    for (date, incoming, amount) in rows {
        let week = ((date - first).num_days() / 7) as usize;
        if incoming {
            weeks[week].in_zar += amount;
        } else {
            weeks[week].out_zar += amount;
        }
    }
    HomeCashResponse { weeks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_cents_sums_exactly_and_favours_the_largest_remainders() {
        let dec = |text: &str| text.parse::<Decimal>().unwrap();
        let split = |amount, weights: &[&str]| {
            split_cents(
                dec(amount),
                &weights.iter().map(|text| dec(text)).collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            split("100.01", &["300", "100"]),
            [dec("75.01"), dec("25.00")]
        );
        assert_eq!(
            split("10.00", &["1", "1", "1"]),
            [dec("3.34"), dec("3.33"), dec("3.33")]
        );
        assert_eq!(
            split("999.99", &["7", "3", "0.5"])
                .into_iter()
                .sum::<Decimal>(),
            dec("999.99")
        );
        assert_eq!(split("1.00", &["0", "0"]), [dec("0.50"), dec("0.50")]);
        assert!(split("5.00", &[]).is_empty());
    }

    /// Answers of the Python `split_cents`: equal thirds and elevenths beside whole numbers of
    /// one, two and three digits, which only a quotient of exactly 28 digits ranks this way.
    #[test]
    fn equal_remainders_go_where_python_sends_the_odd_cent() {
        for (amount, weights, expected) in [
            ("0.51", &[100, 25, 28][..], &[33, 9, 9][..]),
            ("9.33", &[6, 2, 24, 1], &[170, 57, 678, 28]),
            ("0.09", &[15, 25, 3, 23], &[2, 3, 1, 3]),
        ] {
            let weights: Vec<_> = weights.iter().copied().map(Decimal::from).collect();
            let expected: Vec<_> = expected.iter().map(|&part| Decimal::new(part, 2)).collect();
            assert_eq!(split_cents(amount.parse().unwrap(), &weights), expected);
        }
    }
}
