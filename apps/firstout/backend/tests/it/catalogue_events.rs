//! A shop is notified after commit. The callback stands in for the remote receiver.
use firstout_backend::{
    application::ops_commerce::deliver_catalogue_event, domain::error::Error, state::AppState,
};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{skus::sku, storefront::publish},
    state_on,
};

fn sender(app: &TestApp, company: Uuid) -> AppState {
    let mut config = app.state().config().clone();
    config.ops_commerce_token = "test-service-token".into();
    config.ops_commerce_company_id = company.to_string();
    config.ops_commerce_allowed_host = "test".into();
    state_on(config, &app.app_url())
}

#[actix_web::test]
async fn only_the_configured_active_company_can_be_delivered() {
    let app = TestApp::new().await;
    let other = app.add_team("other-shop");
    let other_id = other.to_string();
    let home = sender(&app, app.team_id());
    // Drain any catalogue changes made during bootstrap.
    deliver_catalogue_event(&home, |_, _| Ok(())).unwrap();
    app.sql(
        "UPDATE teams SET storefront_curated_catalogue = true WHERE id = $1::uuid",
        &[&other_id],
    );
    assert!(!deliver_catalogue_event(&home, |_, _| panic!("another shop")).unwrap());
    let other_sender = sender(&app, other);
    app.sql(
        "UPDATE teams SET status = 'suspended' WHERE id = $1::uuid",
        &[&other_id],
    );
    assert!(deliver_catalogue_event(&other_sender, |_, _| panic!("suspended shop")).is_err());
    app.sql(
        "UPDATE teams SET status = 'active' WHERE id = $1::uuid",
        &[&other_id],
    );
    assert!(
        deliver_catalogue_event(&other_sender, |company, _| {
            assert_eq!(company, other);
            Ok(())
        })
        .unwrap()
    );
    assert!(deliver_catalogue_event(app.state(), |_, _| panic!("missing Ops config")).is_err());
}

#[actix_web::test]
async fn committed_catalogue_changes_survive_retry_and_an_edit_during_delivery() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("EVENT-1").create(&owner).await;
    let id = item["id"].as_str().unwrap();
    publish(&app, id);
    let company = app.team_id();
    let mut first = None;
    let failed = deliver_catalogue_event(&sender(&app, company), |team, event| {
        assert_eq!(team, company);
        first = Some(event);
        Err(Error::unavailable("receiver unavailable"))
    });
    assert!(failed.is_err());
    let first = first.expect("the webhook saw a committed publication");

    // Simulate process restart. A price change commits while the receiver is syncing.
    let state = sender(&app, company);
    assert!(
        deliver_catalogue_event(&state, |_, event| {
            assert_eq!(event, first);
            assert_eq!(
                app.sql(
                    "UPDATE skus SET retail_ex_vat = 200 WHERE id = $1::uuid",
                    &[id]
                ),
                1
            );
            Ok(())
        })
        .unwrap()
    );
    assert!(
        deliver_catalogue_event(&state, |_, event| {
            assert_ne!(event, first);
            Ok(())
        })
        .unwrap()
    );
    assert!(!deliver_catalogue_event(&state, |_, _| panic!("already delivered")).unwrap());
}
