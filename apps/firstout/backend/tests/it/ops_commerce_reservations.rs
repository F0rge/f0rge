//! Ops availability subtracts live till reservations (spec #979, ticket #988).

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        skus::{id, opening_sku},
        storefront::{feed, publish, shop},
        till::{SALES, basket, fill_basket, line},
        values::text,
    },
    row,
};

/// A sofa on the shop with this many at Bedfordview, and who sells it.
struct Shelf {
    app: TestApp,
    owner: Client,
    shop: Client,
    showroom: String,
    sofa: String,
}

impl Shelf {
    async fn with(our_ref: &str, quantity: i64) -> Self {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let price = Some("100.00");
        let sofa = opening_sku(&owner, our_ref, &showroom, quantity, "40.00", price).await;
        let sofa = id(&sofa).to_owned();
        publish(&app, &sofa);
        Self {
            shop: shop(&app, false).await,
            app,
            owner,
            showroom,
            sofa,
        }
    }

    async fn product(&self) -> Value {
        let products = feed(&self.shop, "").await["products"].take();
        row(&products, "source_sku_id", &self.sofa).clone()
    }

    /// The caller's open basket filled with this many sofas.
    async fn basket_of(&self, quantity: i64) -> Value {
        let open = basket(&self.owner, &self.showroom).await;
        let lines = [line(&self.sofa, quantity, "0")];
        fill_basket(&self.owner, &open, &lines, &[]).await
    }

    /// Python's `_lapse`: the basket and its reservations expired five minutes ago.
    fn lapse(&self, basket: &Value) {
        for (table, column) in [("till_baskets", "id"), ("stock_reservations", "holder_id")] {
            let changed = self.app.sql(
                &format!(
                    "UPDATE {table} SET expires_at = now() - interval '5 minutes' WHERE {column} = $1::uuid"
                ),
                &[id(basket)],
            );
            assert_eq!(changed, 1, "{table}");
        }
    }
}

#[track_caller]
fn assert_newer(later: &Value, earlier: &Value) {
    assert!(text(&later["revision"]) > text(&earlier["revision"]));
}

#[actix_web::test]
async fn test_basket_reservation_lowers_feed_and_release_restores_it() {
    let shelf = Shelf::with("OPS-RES-BASKET", 5).await;
    let before = shelf.product().await;
    assert_eq!(before["available_quantity"], 5);

    let basket = shelf.basket_of(2).await;
    let reserved = shelf.product().await;
    assert_eq!(reserved["available_quantity"], 3);
    assert_newer(&reserved, &before);

    fill_basket(&shelf.owner, &basket, &[], &[]).await;
    let released = shelf.product().await;
    assert_eq!(released["available_quantity"], 5);
    assert_newer(&released, &reserved);
}

#[actix_web::test]
async fn test_expired_reservation_is_not_subtracted() {
    let shelf = Shelf::with("OPS-RES-EXPIRED", 5).await;
    let basket = shelf.basket_of(4).await;
    let reserved = shelf.product().await;
    assert_eq!(reserved["available_quantity"], 1);

    shelf.lapse(&basket);
    let lapsed = shelf.product().await;
    assert_eq!(lapsed["available_quantity"], 5);
    assert_newer(&lapsed, &reserved);
}

#[actix_web::test]
async fn test_reservations_never_push_the_feed_below_zero() {
    let shelf = Shelf::with("OPS-RES-FLOOR", 2).await;
    shelf.basket_of(2).await;
    assert_eq!(shelf.product().await["available_quantity"], 0);
}

#[actix_web::test]
async fn test_completed_sale_is_counted_once() {
    let shelf = Shelf::with("OPS-RES-SALE", 5).await;
    let basket = shelf.basket_of(2).await;
    assert_eq!(shelf.product().await["available_quantity"], 3);

    let sale = json!({
        "location_id": shelf.showroom,
        "lines": [{"sku_id": shelf.sofa, "qty": 2}],
        "tender": "cash",
        "basket_id": basket["id"],
        "basket_version": basket["version"],
    });
    shelf.owner.post(SALES, sale).await.expect(201);
    // Stock is deducted and the reservation is gone: 5 - 2, not 5 - 2 - 2.
    assert_eq!(shelf.product().await["available_quantity"], 3);
}

#[actix_web::test]
async fn test_revision_is_stable_without_change_and_survives_prune() {
    let shelf = Shelf::with("OPS-RES-STABLE", 5).await;
    let first = shelf.product().await;
    assert_eq!(shelf.product().await["revision"], first["revision"]);

    let basket = shelf.basket_of(2).await;
    let reserved = shelf.product().await;
    assert_newer(&reserved, &first);
    assert_eq!(shelf.product().await["revision"], reserved["revision"]);

    // Lazy expiry (not yet pruned): the revision rises to the expiry time.
    shelf.lapse(&basket);
    let lapsed = shelf.product().await;
    assert_eq!(lapsed["available_quantity"], 5);
    assert_newer(&lapsed, &reserved);

    // Pruning deletes the row; the trigger marks the change, so the revision never regresses.
    shelf.app.sql(
        "DELETE FROM stock_reservations WHERE sku_id = $1::uuid",
        &[&shelf.sofa],
    );
    let pruned = shelf.product().await;
    assert_eq!(pruned["available_quantity"], 5);
    assert!(text(&pruned["revision"]) >= text(&lapsed["revision"]));
}
