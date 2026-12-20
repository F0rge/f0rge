use super::*;
use crate::domain::{locations::LocationType, time::Timestamp};

fn location(id: u128, name: &str, kind: LocationType) -> Location {
    let time = Timestamp::new("2026-01-01T10:00:00".parse().unwrap());
    Location {
        id: Uuid::from_u128(id),
        name: name.into(),
        kind,
        is_archived: false,
        archived_at: None,
        created_at: time,
        updated_at: time,
    }
}

#[test]
fn test_allocator_warehouse_first_and_flip_prefer() {
    let warehouse = location(1, "Kramerville", LocationType::Warehouse);
    let showroom = location(2, "Bedfordview", LocationType::Showroom);
    let sku = Uuid::from_u128(3);
    let priority = [showroom.id, warehouse.id];
    let stock = OnHand::from([
        ((sku, warehouse.id), 6.into()),
        ((sku, showroom.id), 6.into()),
    ]);
    let locations = [warehouse.clone(), showroom.clone()];
    let preferred = allocate(&[(sku, 4)], &locations, &stock, true, &priority);
    assert_eq!(preferred[0].allocations[0].0, warehouse.id);
    assert!(!allocations_need_confirm(&preferred, &locations, &stock));
    let regular = allocate(&[(sku, 4)], &locations, &stock, false, &priority);
    assert_eq!(regular[0].allocations[0].0, showroom.id);
    assert!(allocations_need_confirm(&regular, &locations, &stock));
}

#[test]
fn test_allocator_leave_behind() {
    let warehouse = location(1, "Kramerville", LocationType::Warehouse);
    let sku = Uuid::from_u128(3);
    let stock = OnHand::from([((sku, warehouse.id), 6.into())]);
    let locations = [warehouse];
    let result = allocate(&[(sku, 4)], &locations, &stock, true, &[]);
    assert_eq!(result[0].allocated(), 4);
    assert_eq!(result[0].qty_needed - result[0].allocated(), 0);
    assert_eq!(result[0].allocations[0].1, 4);
    assert!(!allocations_need_confirm(&result, &locations, &stock));
}

#[test]
fn test_whole_pick_allocator_does_not_combine_fractional_locations() {
    let places = [
        location(1, "Fraction warehouse", LocationType::Warehouse),
        location(2, "Fraction warehouse", LocationType::Warehouse),
    ];
    let sku = Uuid::from_u128(3);
    let amount = "0.5".parse::<Decimal>().unwrap();
    let fractions = OnHand::from([((sku, places[0].id), amount), ((sku, places[1].id), amount)]);
    let result = allocate(&[(sku, 1)], &places, &fractions, true, &[]);
    assert_eq!(result[0].allocated(), 0);
    assert_eq!(result[0].qty_needed - result[0].allocated(), 1);
    assert_eq!(
        fractions.values().copied().collect::<Vec<_>>(),
        [amount, amount]
    );
    let whole = OnHand::from([((sku, places[0].id), "1.25".parse().unwrap())]);
    let result = allocate(&[(sku, 1)], &places[..1], &whole, true, &[]);
    assert_eq!(result[0].allocated(), 1);
    assert_eq!(result[0].qty_needed - result[0].allocated(), 0);
}
