//! Hold, edit, resume or delete a showroom cart, keeping its reservations with it.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::TimeDelta;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    stock_availability, till_basket,
};
use crate::{
    domain::{
        canonical_json::payload_hash,
        customers::{Customer, WALK_IN_CUSTOMER_NAME},
        error::{Error, Found, Kind, Result},
        held_sales::{
            HeldSale, HeldSaleExpired, HeldSaleLine, HeldSaleResumeResult, HoldSale, Operation,
            Receipt, ResumeSale, resume_changed,
        },
        locations::Location,
        party_archive::assert_customer_active,
        picks::{COMMITMENT_STATUSES, PickRecord, PickSourceType},
        sale_line_pricing::{SaleLineRequest, quantity_rule_message},
        skus::Sku,
        stock_reservations::{Holder, HolderKind},
        tax_invoices::tidy_note,
        till_basket::{Cart, shop_clock},
        time::UtcTimestamp,
    },
    infrastructure::db::{Tx, directory, held_sales as db},
};

fn showroom(tx: &mut Tx<'_>, location: Uuid, lock: bool) -> Result<Location> {
    let team = tx.team_id()?;
    db::showroom(tx, team, location, lock)?.found("Showroom not found")
}

fn require_active(showroom: &Location) -> Result<()> {
    if showroom.is_archived {
        return Err(Error::conflict("Held sales require an active showroom"));
    }
    Ok(())
}

pub fn active_showroom(tx: &mut Tx<'_>, location: Uuid, lock: bool) -> Result<Location> {
    let location = showroom(tx, location, lock)?;
    require_active(&location)?;
    Ok(location)
}

pub fn list(tx: &mut Tx<'_>, location: Uuid) -> Result<Vec<HeldSale>> {
    active_showroom(tx, location, false)?;
    let (team, now) = (tx.team_id()?, till_basket::now(tx));
    db::list(tx, team, location, now)
}

pub fn prune_expired(tx: &mut Tx<'_>, now: UtcTimestamp) -> Result<()> {
    let team = tx.team_id()?;
    let ids = db::delete_expired(tx, team, now)?;
    stock_availability::release(tx, HolderKind::HeldSale, &ids)
}

pub fn create(tx: &mut Tx<'_>, data: HoldSale) -> Result<HeldSale> {
    let (team, actor, now) = (tx.team_id()?, tx.user_id()?, till_basket::now(tx));
    let result = tx.unit_of_work(|tx| {
        let showroom = showroom(tx, data.location_id, true)?;
        db::prune_receipts(tx, team, showroom.id, now)?;
        prune_expired(tx, now)?;
        let mut basket = match data.basket_id {
            Some(id) if db::get(tx, team, showroom.id, data.id)?.is_none() => {
                let basket = till_basket::lock_live(tx, id, showroom.id, now)?;
                basket.assert_matches(data.cart.lines.iter().map(|line| line.line), None)?;
                Some(basket)
            }
            _ => None,
        };
        if data.basket_id.is_some() {
            till_basket::prune(tx, now)?;
        }
        let kept = basket
            .as_ref()
            .map(|basket| basket.contents.kept_quantities())
            .unwrap_or_default();
        let held = save(tx, &data, actor, &showroom, now, &kept)?;
        if let Some(basket) = basket.as_mut() {
            stock_availability::hand_over(
                tx,
                Holder::basket(basket.id),
                Holder::held_sale(held.id),
                Some(held.expires_at),
            )?;
            till_basket::set_contents(tx, basket, Cart::default(), None)?;
        }
        Ok(held)
    });
    till_basket::after_rollback(tx, result)
}

pub fn edit_note(
    tx: &mut Tx<'_>,
    id: Uuid,
    location: Uuid,
    version: i32,
    note: Option<&str>,
) -> Result<HeldSale> {
    active_showroom(tx, location, true)?;
    let (team, now) = (tx.team_id()?, till_basket::now(tx));
    prune_expired(tx, now)?;
    let mut row = db::get(tx, team, location, id)?
        .filter(|row| row.expires_at > now)
        .found("Held sale not found in this showroom")?;
    let note = tidy_note(note);
    if note != row.note {
        if row.version != version {
            return Err(Error::conflict(
                "The held sale changed. Refresh the list before editing.",
            ));
        }
        row.note = note;
        row.version += 1;
        db::update_note(tx, team, &row)?;
    }
    Ok(row)
}

pub fn resume(tx: &mut Tx<'_>, id: Uuid, data: ResumeSale) -> Result<HeldSaleResumeResult> {
    let started = till_basket::now(tx);
    let result = tx.unit_of_work(|tx| resume_inner(tx, id, &data, started));
    if let Err(Error::Internal(cause)) = &result
        && let Some(expired) = cause.downcast_ref::<HeldSaleExpired>()
    {
        showroom(tx, data.location_id, true)?;
        prune_expired(tx, started)?;
        tx.checkpoint()?;
        return Err(Error::coded_conflict(
            "held_sale_expired",
            format!("This held sale expired at {}.", shop_clock(expired.0)),
        ));
    }
    till_basket::after_rollback(tx, result)
}

fn resume_inner(
    tx: &mut Tx<'_>,
    id: Uuid,
    data: &ResumeSale,
    now: UtcTimestamp,
) -> Result<HeldSaleResumeResult> {
    let (team, actor) = (tx.team_id()?, tx.user_id()?);
    let showroom = showroom(tx, data.location_id, true)?;
    db::prune_receipts(tx, team, showroom.id, now)?;
    let key = Operation {
        location_id: showroom.id,
        actor_id: actor,
        action: "resume",
        id: data.operation_id,
    };
    let hash = payload_hash(&json!({"held_id": id, "request": {
        "location_id": data.location_id, "operation_id": data.operation_id, "version": data.version,
        "current": data.current.as_ref().map(hold_payload), "basket_id": data.basket_id,
    }}));
    if let Some(replay) = db::receipt(tx, team, key, now)? {
        replay.verify(&hash)?;
        return Ok(HeldSaleResumeResult {
            resumed_id: replay.held_sale_id,
            held_current_id: replay.held_current_id,
            basket: data
                .basket_id
                .map(|id| till_basket::at_showroom(tx, id, showroom.id).map(|row| row.response()))
                .transpose()?,
        });
    }
    require_active(&showroom)?;
    let row = db::get(tx, team, showroom.id, id)?
        .ok_or_else(|| resume_changed("This sale is no longer held in this showroom"))?;
    if row.expires_at <= now {
        return Err(Error::internal(HeldSaleExpired(row.expires_at)));
    }
    prune_expired(tx, now)?;
    if row.version != data.version {
        return Err(resume_changed(
            "The held sale changed. Refresh the list before resuming.",
        ));
    }
    let contents = row.cart();
    validate_cart(tx, &contents)?;
    if data
        .current
        .as_ref()
        .is_some_and(|current| current.id == row.id)
    {
        return Err(Error::validation(
            "The current basket needs a different held-sale ID",
        ));
    }
    let mut basket = data
        .basket_id
        .map(|id| till_basket::lock_live(tx, id, showroom.id, now))
        .transpose()?;
    db::delete(tx, team, showroom.id, &[id])?;
    let mut current_id = None;
    if let Some(current) = &data.current {
        let fresh = db::get(tx, team, showroom.id, current.id)?.is_none();
        let kept = basket
            .as_ref()
            .map(|basket| basket.contents.kept_quantities())
            .unwrap_or_default();
        let current = save(tx, current, actor, &showroom, now, &kept)?;
        current_id = Some(current.id);
        if fresh && let Some(basket) = &basket {
            stock_availability::hand_over(
                tx,
                Holder::basket(basket.id),
                Holder::held_sale(current.id),
                Some(current.expires_at),
            )?;
        }
    }
    let loaded = if let Some(basket) = basket.as_mut() {
        let expires = UtcTimestamp(now.0 + stock_availability::hold_time(tx)?);
        stock_availability::hand_over(
            tx,
            Holder::held_sale(id),
            Holder::basket(basket.id),
            Some(expires),
        )?;
        till_basket::set_contents(tx, basket, contents, Some(data.operation_id))?;
        till_basket::prune(tx, now)?;
        Some(basket.response())
    } else {
        stock_availability::release(tx, HolderKind::HeldSale, &[id])?;
        None
    };
    db::record(
        tx,
        team,
        key,
        &Receipt {
            request_hash: hash,
            held_sale_id: id,
            held_current_id: current_id,
        },
        UtcTimestamp(now.0 + TimeDelta::days(30)),
    )?;
    Ok(HeldSaleResumeResult {
        resumed_id: id,
        held_current_id: current_id,
        basket: loaded,
    })
}

pub fn delete(tx: &mut Tx<'_>, location: Uuid, ids: &[Uuid], all: bool) -> Result<usize> {
    active_showroom(tx, location, true)?;
    let (team, now) = (tx.team_id()?, till_basket::now(tx));
    prune_expired(tx, now)?;
    let actual: HashSet<_> = db::live_ids(tx, team, location, now)?.into_iter().collect();
    if (all && ids.len() != actual.len()) || ids.iter().any(|id| !actual.contains(id)) {
        return Err(Error::conflict(
            "Held sales changed. Refresh the list before deleting.",
        ));
    }
    if !ids.is_empty() {
        db::delete(tx, team, location, ids)?;
        stock_availability::release(tx, HolderKind::HeldSale, ids)?;
    }
    Ok(ids.len())
}

fn hold_payload(hold: &HoldSale) -> Value {
    let cart = &hold.cart;
    let lines: Vec<_> = cart.lines.iter().map(|line| line.line).collect();
    json!({
        "id": hold.id, "location_id": hold.location_id, "customer_id": cart.customer_id,
        "lines": lines, "pick_id": cart.pick_id, "linked_pick_ids": cart.linked_pick_ids,
        "note": cart.note, "note_printed": cart.note_printed, "note_internal": cart.note_internal,
        "sales_staff_id": cart.sales_staff_id, "quote_id": cart.quote_id, "basket_id": hold.basket_id,
    })
}

fn save(
    tx: &mut Tx<'_>,
    data: &HoldSale,
    actor: Uuid,
    showroom: &Location,
    now: UtcTimestamp,
    kept: &HashMap<Uuid, i32>,
) -> Result<HeldSale> {
    let team = tx.team_id()?;
    let hash = payload_hash(&hold_payload(data));
    let key = Operation {
        location_id: showroom.id,
        actor_id: actor,
        action: "save",
        id: data.id,
    };
    let existing = db::get(tx, team, showroom.id, data.id)?;
    if let Some(replay) = db::receipt(tx, team, key, now)? {
        replay.verify(&hash)?;
        return existing
            .ok_or_else(|| Error::conflict("This sale is no longer held in this showroom"));
    }
    require_active(showroom)?;
    if existing.is_some() {
        return Err(Error::conflict("This held-sale ID is already in use"));
    }
    let (customer, skus) = validate_cart(tx, &data.cart)?;
    let user = directory::user_by_id(tx, actor)?.found("Staff member not found")?;
    let authority = authority_of(tx, Some(actor))?;
    let pricing = customer
        .as_ref()
        .map(|customer| {
            estimate(SaleLinePricing::for_customer(
                tx,
                customer,
                authority,
                PricingOptions {
                    enforce_required_list: true,
                    vat_rate: None,
                },
            ))
        })
        .transpose()?
        .flatten();
    let mut lines = Vec::new();
    for stored in &data.cart.lines {
        let line = stored.line;
        let sku = &skus[&line.sku_id];
        let keep = kept.get(&line.sku_id) == Some(&line.qty)
            || authority.can_override
            || quantity_rule_message(&sku.name, sku.sell_multiple, sku.min_sell_qty, line.qty)
                .is_none();
        let estimated_total_inc_vat = match &pricing {
            Some(pricing) => estimate(pricing.preview(
                tx,
                &[SaleLineRequest {
                    discount_percent: line.discount_percent,
                    ..SaleLineRequest::of(sku, line.qty)
                }],
            ))?
            .map(|price| price.total_inc_vat),
            None => None,
        };
        lines.push(HeldSaleLine {
            sku_id: line.sku_id,
            qty: line.qty,
            discount_percent: line.discount_percent,
            sku_code: sku.our_ref.clone(),
            sku_name: sku.name.clone(),
            estimated_total_inc_vat,
            kept_qty: keep.then_some(line.qty),
        });
    }
    let cart = &data.cart;
    let row = HeldSale {
        id: data.id,
        reference: HeldSale::reference(data.id),
        location_id: data.location_id,
        customer_id: cart.customer_id,
        customer_name: customer.map_or_else(
            || WALK_IN_CUSTOMER_NAME.to_owned(),
            |customer| customer.name,
        ),
        held_by_name: user
            .display_name
            .filter(|name| !name.is_empty())
            .unwrap_or(user.email),
        held_at: now,
        expires_at: UtcTimestamp(now.0 + stock_availability::hold_time(tx)?),
        version: 1,
        note: cart.note.clone(),
        note_printed: cart.note_printed.clone(),
        note_internal: cart.note_internal.clone(),
        sales_staff_id: cart.sales_staff_id,
        quote_id: cart.quote_id,
        estimated_total_inc_vat: lines.iter().map(|line| line.estimated_total_inc_vat).sum(),
        pick_id: cart.pick_id,
        linked_pick_ids: cart.linked_pick_ids.clone(),
        lines,
    };
    db::insert(tx, team, &row)?;
    db::record(
        tx,
        team,
        key,
        &Receipt {
            request_hash: hash,
            held_sale_id: row.id,
            held_current_id: None,
        },
        UtcTimestamp(now.0 + TimeDelta::days(30)),
    )?;
    Ok(row)
}

fn estimate<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), Some(Kind::Conflict | Kind::Validation)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Lock the catalogue rows before the referenced pick rows, as in the Python cart.
pub fn validate_cart(
    tx: &mut Tx<'_>,
    cart: &Cart,
) -> Result<(Option<Customer>, HashMap<Uuid, Sku>)> {
    let team = tx.team_id()?;
    let sku_ids: Vec<_> = cart.lines.iter().map(|line| line.line.sku_id).collect();
    let skus: HashMap<_, _> = db::shared_skus(tx, team, &sku_ids)?
        .into_iter()
        .map(|sku| (sku.id, sku))
        .collect();
    let customer = db::customer(tx, team, cart.customer_id)?;
    match &customer {
        Some(customer) => assert_customer_active(customer.is_archived)?,
        None if cart.customer_id.is_some() => return Err(Error::not_found("Customer not found")),
        None => (),
    }
    let ids: Vec<_> = cart
        .linked_pick_ids
        .values()
        .copied()
        .chain(cart.pick_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let picks: HashMap<_, _> = db::shared_picks(tx, team, &ids)?
        .into_iter()
        .map(|pick| (pick.pick.id, pick))
        .collect();
    if picks.len() != ids.len() {
        return Err(Error::not_found("Till pick not found"));
    }
    if picks.values().any(|pick| {
        pick.source_type != PickSourceType::Till
            || !pick
                .pick
                .kit_sku_id
                .is_some_and(|id| skus.contains_key(&id))
    }) {
        return Err(Error::validation(
            "Referenced picks must be till picks for kits in this basket",
        ));
    }
    if cart
        .linked_pick_ids
        .iter()
        .any(|(sku, pick)| picks[pick].pick.kit_sku_id != Some(*sku))
    {
        return Err(Error::validation(
            "A linked till pick does not belong to its basket line",
        ));
    }
    for stored in &cart.lines {
        let line = stored.line;
        let sku = skus.get(&line.sku_id).found("SKU not found")?;
        let pick = cart
            .linked_pick_ids
            .get(&sku.id)
            .copied()
            .or(cart.pick_id)
            .and_then(|id| picks.get(&id));
        if sku.is_archived
            && sku.is_sellable
            && pick.is_some_and(|pick| archived_commitment(sku, pick, line.qty, customer.as_ref()))
        {
            continue;
        }
        sku.assert_sellable()?;
    }
    Ok((customer, skus))
}

fn archived_commitment(
    sku: &Sku,
    pick: &PickRecord,
    qty: i32,
    customer: Option<&Customer>,
) -> bool {
    pick.pick.kit_sku_id == Some(sku.id)
        && pick.pick.kit_qty == Some(qty)
        && pick.pick.invoice_id.is_none()
        && COMMITMENT_STATUSES.contains(&pick.status)
        && sku
            .archived_at
            .is_some_and(|archived| pick.created_at <= archived)
        && pick
            .customer_id
            .is_none_or(|id| customer.is_some_and(|customer| customer.id == id))
}
