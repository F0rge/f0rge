//! F5 permission catalog and custom roles.

use firstout_backend::domain::permissions::{
    PERMISSION_CATALOG, SALES_ORDERS, SALES_QUOTES, SALES_REFUNDS, SLUG_BOOKS, SLUG_BUYER,
    SLUG_OWNER, SLUG_WAREHOUSE, TILL_SELL, USERS_MANAGE, role_preset,
};
use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{purchasing::receive, roles::create_role, transfers::complete_transfer},
    row,
};

const ROLES: &str = "/api/v1/roles";
const SHOWROOM_TILL_KEYS: [&str; 7] = [
    "till.sell",
    "sales.returns",
    "sales.laybys",
    "sales.quotes",
    "sales.orders",
    "sales.deliveries",
    "sales.customers",
];

fn path_of(record: &Value) -> String {
    format!("{ROLES}/{}", record["id"].as_str().unwrap())
}

#[actix_web::test]
async fn test_custom_showroom_till_no_discount_or_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = receive(&app, &owner, "PERM-SHOW", 2, "Kramerville").await;
    let sku_id = sku["id"].as_str().unwrap();
    owner
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"retail_ex_vat": "1000.00"}),
        )
        .await
        .expect(200);
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    complete_transfer(&owner, &kramerville, &bedford, sku_id, 2).await;

    let role = create_role(&owner, "Showroom till", &SHOWROOM_TILL_KEYS).await;
    assert_eq!(role["slug"], "showroom-till");
    let keys = role["permissions"].as_array().unwrap();
    assert!(!keys.contains(&json!("till.discount")) && !keys.contains(&json!("stock.cost.view")));

    let till = app
        .staff("showroom-till@example.com", "showroom-till")
        .await;
    let me = till.get("/api/v1/auth/me").await.expect(200);
    assert_eq!(me["role"], "showroom-till");
    assert!(
        !me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("till.discount"))
    );

    let sale = |line: Value| json!({"location_id": bedford, "lines": [line], "tender": "cash"});
    let plain = sale(json!({"sku_id": sku_id, "qty": 1}));
    assert_eq!(till.post("/api/v1/till/sales", plain).await.status(), 201);
    let discounted = sale(json!({"sku_id": sku_id, "qty": 1, "discount_percent": "10"}));
    assert_eq!(
        till.post("/api/v1/till/sales", discounted).await.status(),
        403
    );
    assert_eq!(
        till.get(&format!("/api/v1/skus/{sku_id}/cost-audit"))
            .await
            .status(),
        403
    );
}

#[actix_web::test]
async fn test_owner_has_every_key_and_cannot_strip_or_demote() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let me = owner.get("/api/v1/auth/me").await.expect(200);
    let mut catalogue = PERMISSION_CATALOG.to_vec();
    catalogue.sort_unstable();
    assert_eq!(me["permissions"], json!(catalogue));
    let holds = |slug: &str, key: &str| role_preset(slug).unwrap().keys.contains(&key);
    assert!(PERMISSION_CATALOG.iter().all(|key| holds(SLUG_OWNER, key)));
    assert!(holds(SLUG_BOOKS, SALES_REFUNDS));
    assert!(!holds(SLUG_BOOKS, SALES_ORDERS));
    assert!(holds(SLUG_WAREHOUSE, SALES_QUOTES));
    assert!(!holds(SLUG_BUYER, SALES_QUOTES));
    assert!(!holds(SLUG_BOOKS, SALES_QUOTES));

    let roles = owner.get(ROLES).await.expect(200);
    let owner_role = row(&roles, "slug", "owner");
    assert_eq!(owner_role["is_system"], true);
    assert_eq!(owner_role["is_owner_preset"], true);
    assert_eq!(
        owner
            .patch(&path_of(owner_role), json!({"permissions": [TILL_SELL]}))
            .await
            .status(),
        409
    );
    assert_eq!(owner.delete(&path_of(owner_role)).await.status(), 409);
    let own_path = format!("/api/v1/users/{}", me["id"].as_str().unwrap());
    assert_eq!(
        owner
            .patch(&own_path, json!({"role": "buyer"}))
            .await
            .status(),
        409
    );
}

#[actix_web::test]
async fn test_cannot_delete_system_buyer_role() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let roles = owner.get(ROLES).await.expect(200);
    assert_eq!(
        owner
            .delete(&path_of(row(&roles, "slug", "buyer")))
            .await
            .status(),
        409
    );
}

#[actix_web::test]
async fn test_custom_role_editor_delegation_policy() {
    for operation in ["create", "update", "own name", "own permissions"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let manager = create_role(&owner, "Quote manager", &[USERS_MANAGE, SALES_QUOTES]).await;
        let target = create_role(&owner, "Quote assistant", &[]).await;
        let staff = app
            .staff(
                "quote-manager@example.com",
                manager["slug"].as_str().unwrap(),
            )
            .await;

        let order_assistant = json!({"name": "Order assistant", "permissions": [SALES_ORDERS]});
        let denied = match operation {
            "create" => staff.post(ROLES, order_assistant).await,
            "update" => staff.patch(&path_of(&target), order_assistant).await,
            "own name" => {
                staff
                    .patch(&path_of(&manager), json!({"name": "Updated manager"}))
                    .await
            }
            _ => {
                staff
                    .patch(&path_of(&manager), json!({"permissions": [USERS_MANAGE]}))
                    .await
            }
        };
        assert_eq!(denied.status(), 403, "{operation}");
        let roles = staff.get(ROLES).await.expect(200);
        for role in [&manager, &target] {
            assert_eq!(
                row(&roles, "id", role["id"].as_str().unwrap()),
                role,
                "{operation}"
            );
        }
        assert!(
            roles
                .as_array()
                .unwrap()
                .iter()
                .all(|role| role["name"] != "Order assistant")
        );

        let created = create_role(&staff, "Quote reviewer", &[SALES_QUOTES]).await;
        assert_eq!(created["permissions"], json!([SALES_QUOTES]));
        let allowed = staff
            .patch(&path_of(&target), json!({"permissions": [SALES_QUOTES]}))
            .await
            .expect(200);
        assert_eq!(allowed["permissions"], json!([SALES_QUOTES]));

        let edited = owner
            .patch(&path_of(&manager), json!({"permissions": [SALES_ORDERS]}))
            .await
            .expect(200);
        assert_eq!(edited["permissions"], json!([SALES_ORDERS]));
    }
}

#[actix_web::test]
async fn test_custom_role_changes_respect_the_existing_permission_ceiling() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    create_role(&owner, "Quote manager", &[USERS_MANAGE, SALES_QUOTES]).await;
    let orders = create_role(&owner, "Order assistant", &[SALES_ORDERS]).await;
    let quotes = create_role(&owner, "Quote assistant", &[SALES_QUOTES]).await;
    let staff = app
        .staff("quote-manager@example.com", "quote-manager")
        .await;

    assert_eq!(
        staff
            .patch(&path_of(&orders), json!({"name": "Order clerk"}))
            .await
            .status(),
        403
    );
    assert_eq!(
        staff
            .patch(&path_of(&orders), json!({"permissions": []}))
            .await
            .status(),
        403
    );
    assert_eq!(staff.delete(&path_of(&orders)).await.status(), 403);
    assert_eq!(
        staff
            .patch(&path_of(&quotes), json!({"name": "Quote clerk"}))
            .await
            .status(),
        200
    );
    assert_eq!(staff.delete(&path_of(&quotes)).await.status(), 204);
    let retained = staff.get(ROLES).await.expect(200);
    assert_eq!(row(&retained, "slug", "order-assistant"), &orders);
    assert!(
        retained
            .as_array()
            .unwrap()
            .iter()
            .all(|role| role["slug"] != "quote-assistant")
    );

    assert_eq!(owner.delete(&path_of(&orders)).await.status(), 204);
}

#[actix_web::test]
async fn test_cannot_delete_assigned_custom_role() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let role = create_role(&owner, "Temp assigned", &["till.sell"]).await;
    app.create_staff("temp-assigned@example.com", role["slug"].as_str().unwrap());
    assert_eq!(owner.delete(&path_of(&role)).await.status(), 409);
}

#[actix_web::test]
async fn test_warehouse_inventory_hides_unit_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = receive(&app, &owner, "PERM-HIDE", 1, "Kramerville").await;
    let sku_id = sku["id"].as_str().unwrap();
    let stock = owner.get("/api/v1/inventory").await.expect(200);
    assert!(!row(&stock, "sku_id", sku_id)["unit_cost_zar"].is_null());

    let warehouse = app.sign_in("warehouse@example.com").await;
    let hidden = warehouse.get("/api/v1/inventory").await.expect(200);
    let hidden = row(&hidden, "sku_id", sku_id);
    assert_eq!(hidden["unit_cost_zar"], Value::Null);
    assert!(
        hidden["locations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|place| place["unit_cost_zar"] == Value::Null)
    );
    let item = warehouse
        .get(&format!("/api/v1/skus/{sku_id}"))
        .await
        .expect(200);
    assert_eq!(item["last_landed_cost_zar"], Value::Null);
}
