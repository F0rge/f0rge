//! Staff Home requests, each using the tenant transaction and app clock.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Days, NaiveDateTime, TimeDelta};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Result},
        home::{
            self, HomeArrivingResponse, HomeBestSellersResponse, HomeBillsResponse,
            HomeCashResponse, HomeLayout, HomeLowStockResponse, HomeNeedsOrderingResponse,
            HomeOrdersInProgressResponse, HomeOwedResponse, HomePerformanceResponse,
            HomeRunningLowResponse, HomeRunningLowRule, HomeStockAgeResponse, HomeSummaryResponse,
            LOW_STOCK_PAGE_SIZE, PerformanceWindow, ProductSupply, ShopperDemand,
        },
        money::{HALF_EVEN, quantize},
        permissions::STOCK_COST_VIEW,
        quantity::Quantity,
        team_settings::DEFAULT_HOME_CURRENCY,
        time::{Timestamp, UtcTimestamp, shop_date},
    },
    infrastructure::db::{Tx, home as db, sku_stock_figures, stock_reservations},
};

pub fn summary(tx: &mut Tx<'_>) -> Result<HomeSummaryResponse> {
    let team = tx.team_id()?;
    let cutoff = Timestamp::new(*tx.now() - TimeDelta::days(180));
    let today = tx.today();
    let totals = db::summary_numbers(tx, team, cutoff, today)?;
    let on_order_value_zar = home::purchase_value(db::purchase_values(tx, team)?)?;
    let low = db::low_stock(tx, team, None, 3, 0)?;
    let needs_attention = home::build_attention(
        low.low_stock,
        db::active_stocktakes(tx, team)?,
        totals.open_returns,
        totals.overdue_laybys,
        totals.unmatched_bank_lines,
    );
    let recent_movements = db::recent_movements(tx, team)?;
    let money = |value| quantize(value, 2, HALF_EVEN);
    Ok(HomeSummaryResponse {
        on_order_qty: Quantity(totals.on_order_qty),
        on_order_value_zar,
        on_hand_qty: Quantity(totals.on_hand_qty),
        on_hand_value_zar: money(totals.on_hand_value),
        home_currency: DEFAULT_HOME_CURRENCY,
        aged_stock_value_zar: money(totals.aged_stock_value),
        open_laybys_count: totals.open_laybys_count,
        open_laybys_balance_zar: money(totals.open_laybys_balance),
        low_stock_count: low.low_stock_count,
        open_returns_count: totals.open_returns,
        needs_attention,
        recent_movements,
    })
}

pub fn performance(
    tx: &mut Tx<'_>,
    days: u64,
    location: Option<Uuid>,
) -> Result<HomePerformanceResponse> {
    let team = tx.team_id()?;
    let window = PerformanceWindow::new(tx.today(), days);
    let locations = active_locations(tx, team, location)?;
    let can_view_margin = tx.may(STOCK_COST_VIEW);
    let sales = db::daily_sales(tx, team, window, can_view_margin)?;
    let (current, previous, locations) =
        home::performance_periods(window, location, locations, sales)?;
    let categories = home::performance_categories(db::categories(tx, team, window, location)?);
    let low = db::low_stock(tx, team, location, LOW_STOCK_PAGE_SIZE, 0)?;
    Ok(HomePerformanceResponse {
        current,
        previous,
        locations,
        categories,
        low_stock_count: low.low_stock_count,
        low_stock: low.low_stock,
        can_view_margin,
    })
}

fn active_locations(
    tx: &mut Tx<'_>,
    team: Uuid,
    selected: Option<Uuid>,
) -> Result<Vec<(Uuid, String)>> {
    let locations = db::active_locations(tx, team)?;
    if selected.is_some_and(|id| !locations.iter().any(|(active, _)| *active == id)) {
        return Err(Error::not_found("Location not found"));
    }
    Ok(locations)
}

pub fn low_stock(
    tx: &mut Tx<'_>,
    location: Option<Uuid>,
    offset: i64,
) -> Result<HomeLowStockResponse> {
    let team = tx.team_id()?;
    if location.is_some() {
        active_locations(tx, team, location)?;
    }
    Ok(db::low_stock(
        tx,
        team,
        location,
        LOW_STOCK_PAGE_SIZE,
        offset,
    )?)
}

pub fn layout(tx: &mut Tx<'_>, (): ()) -> Result<HomeLayout> {
    let team = tx.team_id()?;
    let user = tx.user_id()?;
    let Some((widgets, rule)) = db::layout(tx, team, user)? else {
        return Ok(HomeLayout::default());
    };
    Ok(HomeLayout {
        widgets: widgets.and_then(home::saved_widgets),
        running_low: home::saved_rule(rule),
    })
}

pub fn save_layout(tx: &mut Tx<'_>, layout: HomeLayout) -> Result<HomeLayout> {
    let team = tx.team_id()?;
    let user = tx.user_id()?;
    let now = tx.now();
    let widgets = layout
        .widgets
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(Error::internal)?;
    let rule = serde_json::to_value(layout.running_low).map_err(Error::internal)?;
    db::save_layout(tx, team, user, widgets, rule, now)?;
    Ok(layout)
}

fn available_shelf(tx: &mut Tx<'_>, team: Uuid, ids: &[Uuid]) -> Result<HashMap<Uuid, Decimal>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let now = UtcTimestamp(tx.now().and_utc());
    let mut shelf = db::positive_shelf(tx, team, ids)?;
    let reservations = stock_reservations::reserved_by_others(tx, team, now, None, Some(ids))?;
    for (sku, reserved) in reservations {
        if let Some(qty) = shelf.get_mut(&sku) {
            *qty = (*qty - Decimal::from(reserved)).max(Decimal::ZERO);
        }
    }
    Ok(shelf)
}

fn shop_requests(report: Value) -> Result<Vec<ShopperDemand>> {
    let items = report
        .as_array()
        .ok_or_else(|| Error::internal("Home: invalid stored shop report"))?;
    let mut wanted = HashMap::new();
    for item in items {
        // Old reports can have a missing or invalid SKU key. Python skips those entries.
        if let Some(sku_id) = item
            .get("sku_id")
            .and_then(Value::as_str)
            .and_then(|id| Uuid::parse_str(id).ok())
        {
            wanted.insert(sku_id, item);
        }
    }
    let mut shoppers = Vec::new();
    for (sku_id, item) in wanted {
        let waiting = match item.get("waiting") {
            None | Some(Value::Null) => 0,
            Some(Value::Bool(value)) => i64::from(*value),
            Some(Value::Number(value)) => value
                .as_i64()
                .unwrap_or_else(|| value.as_f64().unwrap_or_default() as i64),
            Some(Value::String(value)) if value.is_empty() => 0,
            Some(Value::String(value)) => value.trim().parse::<i64>().map_err(Error::internal)?,
            _ => return Err(Error::internal("Home: invalid stored shop count")),
        };
        if waiting < 1 {
            continue;
        }
        let oldest = item
            .get("oldest_at")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::internal("Home: missing stored shop date"))?;
        let oldest = DateTime::parse_from_rfc3339(oldest)
            .map(|date| date.to_utc())
            .or_else(|_| oldest.parse::<NaiveDateTime>().map(|date| date.and_utc()))
            .map_err(Error::internal)?;
        shoppers.push(ShopperDemand {
            sku_id,
            waiting,
            oldest: shop_date(oldest),
        });
    }
    Ok(shoppers)
}

pub fn needs_ordering(tx: &mut Tx<'_>) -> Result<HomeNeedsOrderingResponse> {
    let team = tx.team_id()?;
    let today = tx.today();
    let lines = db::open_document_lines(tx, team)?;
    let (shoppers_as_of, shoppers) = match db::stock_request_report(tx, team)? {
        Some((received, report)) => (Some(received), shop_requests(report)?),
        None => (None, Vec::new()),
    };
    let parents: HashSet<_> = lines
        .iter()
        .map(|line| line.sku_id)
        .chain(shoppers.iter().map(|shopper| shopper.sku_id))
        .collect();
    let bom = db::bom(tx, team, &parents.into_iter().collect::<Vec<_>>())?;
    let demand = home::demand(lines, shoppers, &bom, today);
    let ids: Vec<_> = demand.keys().copied().collect();
    if ids.is_empty() {
        return Ok(HomeNeedsOrderingResponse {
            items: Vec::new(),
            shoppers_as_of,
        });
    }
    let supply = ProductSupply {
        on_hand: available_shelf(tx, team, &ids)?,
        on_order: sku_stock_figures::on_order(tx, team, Some(&ids))?,
    };
    let products = db::products(tx, team, &ids)?;
    Ok(HomeNeedsOrderingResponse {
        items: home::needs_ordering(demand, products, &supply),
        shoppers_as_of,
    })
}

pub fn running_low(tx: &mut Tx<'_>, rule: HomeRunningLowRule) -> Result<HomeRunningLowResponse> {
    let team = tx.team_id()?;
    let today = tx.today();
    let invoiced =
        db::invoiced_quantities(tx, team, today - Days::new(rule.days.get() as u64), today)?;
    let bom = db::bom(tx, team, &invoiced.keys().copied().collect::<Vec<_>>())?;
    let sold = home::sold_components(invoiced, &bom);
    let ids: Vec<_> = sold.keys().copied().collect();
    let on_hand = available_shelf(tx, team, &ids)?;
    let low: Vec<_> = ids
        .into_iter()
        .filter(|id| {
            on_hand.get(id).copied().unwrap_or_default() <= Decimal::from(rule.max_on_hand)
        })
        .collect();
    if low.is_empty() {
        return Ok(HomeRunningLowResponse { items: Vec::new() });
    }
    let supply = ProductSupply {
        on_hand,
        on_order: sku_stock_figures::on_order(tx, team, Some(&low))?,
    };
    home::running_low(db::products(tx, team, &low)?, &supply, &sold, rule)
}

pub fn best_sellers(
    tx: &mut Tx<'_>,
    days: u64,
    location: Option<Uuid>,
) -> Result<HomeBestSellersResponse> {
    let team = tx.team_id()?;
    if location.is_some() {
        active_locations(tx, team, location)?;
    }
    let window = PerformanceWindow::new(tx.today(), days);
    Ok(HomeBestSellersResponse {
        items: db::best_sellers(tx, team, window, location)?,
    })
}

pub fn orders_in_progress(tx: &mut Tx<'_>) -> Result<HomeOrdersInProgressResponse> {
    let (team, today) = (tx.team_id()?, tx.today());
    Ok(home::orders_in_progress(db::open_orders(tx, team)?, today))
}

pub fn arriving(tx: &mut Tx<'_>) -> Result<HomeArrivingResponse> {
    let (team, today) = (tx.team_id()?, tx.today());
    Ok(home::arriving(db::arriving_lines(tx, team)?, today))
}

pub fn stock_age(tx: &mut Tx<'_>) -> Result<HomeStockAgeResponse> {
    let (team, today) = (tx.team_id()?, tx.today());
    let can_view_cost = tx.may(STOCK_COST_VIEW);
    Ok(home::stock_age(
        db::stock_age(tx, team, can_view_cost)?,
        today,
        can_view_cost,
    ))
}

pub fn owed(tx: &mut Tx<'_>) -> Result<HomeOwedResponse> {
    let (team, today) = (tx.team_id()?, tx.today());
    Ok(home::owed(db::invoice_balances(tx, team)?, today))
}

pub fn bills(tx: &mut Tx<'_>) -> Result<HomeBillsResponse> {
    let (team, today) = (tx.team_id()?, tx.today());
    Ok(home::bills(db::owing_bills(tx, team)?, today))
}

pub fn cash(tx: &mut Tx<'_>) -> Result<HomeCashResponse> {
    let (team, today) = (tx.team_id()?, tx.today());
    let first = home::first_cash_week(today);
    Ok(home::cash(db::cash(tx, team, first, today)?, first))
}
