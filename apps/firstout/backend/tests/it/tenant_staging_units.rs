use firstout_backend::{
    application::startup,
    config::{Config, TenantIsolation},
    infrastructure::db::isolation::verify_stage,
};

use crate::support::TestApp;

fn single_home() -> Config {
    Config {
        tenant_isolation_mode: TenantIsolation::SingleHome,
        ..Config::default()
    }
}

#[actix_web::test]
async fn test_single_home_refuses_inconsistent_database() {
    let app = TestApp::unseeded(|_| {}).await;
    let verify = || verify_stage(&mut app.app_connection(), &single_home());
    // Isolation is active: this database belongs to enforced mode.
    assert!(
        verify()
            .unwrap_err()
            .to_string()
            .contains("RLS is already active")
    );
    app.sql(
        "DO $$ DECLARE t text; BEGIN
             FOR t IN SELECT relname FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relrowsecurity LOOP
                 EXECUTE format('ALTER TABLE %I DISABLE ROW LEVEL SECURITY, NO FORCE ROW LEVEL SECURITY', t);
             END LOOP; END $$",
        &[],
    );
    verify().unwrap();
    app.add_team("second");
    assert!(
        verify()
            .unwrap_err()
            .to_string()
            .contains("only the original Firstout team")
    );
}

#[actix_web::test]
async fn test_enforced_stage_requires_secret_even_on_http() {
    let app = TestApp::with_config(|config| {
        config.frontend_proxy_secret.clear();
        config.cookie_secure = false;
    })
    .await;
    let refused = startup::run(app.state()).unwrap_err();
    assert!(
        refused.to_string().contains("FRONTEND_PROXY_SECRET"),
        "{refused}"
    );
}
