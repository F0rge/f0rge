//! Non-owner isolation proof: what the database itself refuses, whatever the code does.

use diesel::{
    PgConnection, QueryResult, QueryableByName, RunQueryDsl,
    connection::SimpleConnection,
    sql_query,
    sql_types::{BigInt, Nullable, Text, Uuid as SqlUuid},
};
use firstout_backend::{
    app::InProcess,
    application::{
        operator_commands::{activate_isolation, deactivate_isolation, set_isolation},
        ports::Storage,
        startup,
    },
    config::{Config, TenantIsolation},
    domain::{
        accounts::{AccountType, NewAccount},
        error::{Error, Result},
        identity::hex,
        locations::LocationType,
        permissions::ROLE_PRESETS,
        users::NewStaff,
    },
    infrastructure::{
        db::{Tx, accounts, directory, isolation, locations},
        passwords::hash_password,
        storage::LocalStorage,
    },
};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

use crate::support::{APP_ROLE, Client, TestApp, clerk::Token, state_on};

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    count: i64,
}

#[derive(QueryableByName)]
struct Setting {
    #[diesel(sql_type = Nullable<Text>)]
    setting: Option<String>,
}

#[derive(QueryableByName)]
struct Backend {
    #[diesel(sql_type = Text)]
    pid: String,
}

fn count(conn: &mut PgConnection, query: &str) -> i64 {
    sql_query(query).get_result::<Count>(conn).unwrap().count
}

fn tenant_setting(conn: &mut PgConnection) -> QueryResult<Option<String>> {
    let row: Setting =
        sql_query("SELECT NULLIF(current_setting('app.tenant_id', true), '') AS setting")
            .get_result(conn)?;
    Ok(row.setting)
}

fn touch(conn: &mut PgConnection, statement: &str, id: Uuid) -> QueryResult<usize> {
    sql_query(statement).bind::<SqlUuid, _>(id).execute(conn)
}

#[actix_web::test]
async fn test_nonowner_rls_pool_abort_commit_refresh_and_foreign_keys() {
    let app = TestApp::unseeded(|_| {}).await;
    let (a, b) = (app.add_team("proof-a"), app.add_team("proof-b"));
    let mut role = app.app_connection();
    assert_eq!(
        count(
            &mut role,
            "SELECT count(*) FROM pg_roles WHERE rolname = current_user AND (rolsuper OR rolbypassrls)"
        ),
        0
    );
    assert_eq!(
        count(
            &mut role,
            "SELECT count(*) FROM pg_tables WHERE schemaname = 'public' AND tableowner = current_user"
        ),
        0
    );
    assert_eq!(count(&mut role, "SELECT count(*) FROM accounts"), 0);

    // One connection, so every transaction below reuses the one before it.
    let state = app.state_with_pool(1);
    let mut ids = Vec::new();
    let mut backends = Vec::new();
    for team in [a, b] {
        let (id, backend) = state
            .tx(Some(team), |tx| {
                let now = tx.now();
                let account =
                    NewAccount::system("PROOF-SAME", "Synthetic", AccountType::Asset, false);
                let id = accounts::insert(tx, &account, now)?;
                let backend: Backend =
                    sql_query("SELECT pg_backend_pid()::text AS pid").get_result(&mut **tx)?;
                Ok((id, backend.pid))
            })
            .unwrap();
        let owner = app.value(
            "SELECT to_jsonb(team_id) AS value FROM accounts WHERE id = $1::uuid",
            &[&id.to_string()],
        );
        assert_eq!(owner, team.to_string());
        ids.push(id);
        backends.push(backend);
    }
    assert_eq!(backends[0], backends[1]);

    state
        .tx(Some(a), |tx| {
            let visible = accounts::by_code(tx, "PROOF-SAME")?.map(|account| account.id);
            assert_eq!(visible, Some(ids[0]));
            for statement in ["UPDATE accounts SET name = 'Forbidden' WHERE id = $1", "DELETE FROM accounts WHERE id = $1"] {
                assert_eq!(touch(tx, statement, ids[1])?, 0);
            }
            let foreign = tx.savepoint(|tx| {
                let insert = "INSERT INTO accounts (id, code, name, type, is_system, is_archived, is_bank, created_at, updated_at, team_id)
                              VALUES (gen_random_uuid(), 'FORBIDDEN', 'Synthetic', 'asset', false, false, false, now(), now(), $1)";
                Ok(touch(tx, insert, b)?)
            });
            assert!(foreign.unwrap_err().to_string().contains("row-level security"));
            // The transaction survives the refusal and still belongs to the same business.
            assert_eq!(tenant_setting(tx)?, Some(a.to_string()));
            Ok(())
        })
        .unwrap();

    // A failed statement leaves neither the business nor a broken connection behind.
    let aborted = state.tx(
        Some(a),
        |tx| Ok(sql_query("SELECT 1/0").execute(&mut **tx)?),
    );
    assert!(aborted.is_err());
    state
        .tx(None, |tx| {
            assert_eq!(tenant_setting(tx)?, None);
            assert_eq!(accounts::count(tx)?, 0);
            Ok(())
        })
        .unwrap();
    let switched = state.tx(Some(b), |tx| {
        assert_eq!(
            accounts::by_code(tx, "PROOF-SAME")?.map(|account| account.id),
            Some(ids[1])
        );
        tx.enter_tenant(a)
    });
    assert!(
        switched
            .unwrap_err()
            .to_string()
            .contains("Cannot switch tenant")
    );

    // Foreign keys see past row-level security, so they carry the business too. They are
    // checked at the commit, and the refusal must reach the caller.
    let foreign_location = state
        .tx(Some(b), |tx| {
            let now = tx.now();
            Ok(locations::insert(tx, "Proof", LocationType::Warehouse, now)?.id)
        })
        .unwrap();
    let add_bin = |tx: &mut Tx<'_>| -> Result<()> {
        let now = tx.now();
        locations::insert_bin(
            tx,
            &firstout_backend::domain::locations::floor_bin(foreign_location),
            now,
        )?;
        Ok(())
    };
    let late = state.tx(Some(a), add_bin).unwrap_err();
    assert!(
        late.to_string().contains("violates foreign key constraint"),
        "{late}"
    );
    // `recover_integrity` finds it before the commit, with a transaction that still works.
    let explained = state.tx(Some(a), |tx| {
        tx.recover_integrity(add_bin, |tx, violation| {
            assert!(violation.constraint.is_some());
            assert_eq!(locations::count(tx)?, 0);
            Err(Error::conflict("That location belongs to another business"))
        })
    });
    assert_eq!(
        explained.unwrap_err().to_string(),
        "That location belongs to another business"
    );
}

#[actix_web::test]
async fn test_references_between_business_rows_cannot_cross_businesses() {
    let app = TestApp::unseeded(|_| {}).await;
    let loose = app.rows(
        "WITH owned AS (
             SELECT attrelid FROM pg_attribute WHERE attname = 'team_id' AND NOT attisdropped
         ), keys AS (
             SELECT conrelid, confrelid, ARRAY(
                 SELECT attname::text FROM pg_attribute
                 WHERE attrelid = conrelid AND attnum = ANY(conkey) ORDER BY attname
             ) AS columns
             FROM pg_constraint
             WHERE contype = 'f' AND connamespace = 'public'::regnamespace
               AND conrelid IN (SELECT * FROM owned) AND confrelid IN (SELECT * FROM owned)
         )
         SELECT a.conrelid::regclass || '.' || a.columns[1] AS name FROM keys a
         WHERE a.confrelid <> 'users'::regclass AND NOT 'team_id' = ANY(a.columns)
           AND NOT EXISTS (
             SELECT 1 FROM keys b WHERE b.conrelid = a.conrelid AND b.confrelid = a.confrelid
               AND 'team_id' = ANY(b.columns) AND b.columns @> a.columns
           )",
        &[],
    );
    // A known exception, so that a second one is noticed.
    assert_eq!(json!(loose), json!([{"name": "stock_reservations.sku_id"}]));
    let guards = app.rows(
        "SELECT tgrelid::regclass::text AS on_table, tgname::text AS name FROM pg_trigger
         WHERE NOT tgisinternal ORDER BY tgname, tgrelid::regclass::text COLLATE \"C\"",
        &[],
    );
    let guards: Vec<(&str, &str)> = guards
        .iter()
        .map(|row| {
            (
                row["on_table"].as_str().unwrap(),
                row["name"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        guards,
        [
            ("location_stock", "firstout_catalogue_changed"),
            (
                "ops_commerce_acknowledgements",
                "firstout_catalogue_changed"
            ),
            ("product_group_variants", "firstout_catalogue_changed"),
            ("product_groups", "firstout_catalogue_changed"),
            ("sku_categories", "firstout_catalogue_changed"),
            ("skus", "firstout_catalogue_changed"),
            ("stock_reservation_changes", "firstout_catalogue_changed"),
            ("team_settings", "firstout_catalogue_changed"),
            ("teams", "firstout_catalogue_changed"),
            ("tenant_invitations", "firstout_invitation_approval_guard"),
            ("deliveries", "firstout_kit_rollback_guard"),
            ("laybys", "firstout_kit_rollback_guard"),
            ("picks", "firstout_kit_rollback_guard"),
            ("sales_order_lines", "firstout_kit_rollback_guard"),
            ("sales_orders", "firstout_kit_rollback_guard"),
            ("stock_return_lines", "firstout_kit_rollback_guard"),
            ("stock_returns", "firstout_kit_rollback_guard"),
            ("transfers", "firstout_kit_rollback_guard"),
            ("stock_reservations", "stock_reservations_mark_change"),
        ]
    );
}

#[actix_web::test]
async fn test_migrated_roles_hold_their_preset_permissions() {
    let app = TestApp::unseeded(|_| {}).await;
    let rows = app.rows(
        "SELECT r.slug, p.key FROM roles r JOIN role_permissions p ON p.role_id = r.id
         JOIN teams t ON t.id = r.team_id WHERE t.slug = 'firstout'",
        &[],
    );
    let mut held: Vec<(String, String)> = rows
        .iter()
        .map(|row| {
            (
                row["slug"].as_str().unwrap().into(),
                row["key"].as_str().unwrap().into(),
            )
        })
        .collect();
    let mut presets: Vec<(String, String)> = ROLE_PRESETS
        .iter()
        .flat_map(|preset| {
            preset
                .keys
                .iter()
                .map(|key| (preset.slug.into(), (*key).into()))
        })
        .collect();
    held.sort();
    presets.sort();
    assert_eq!(held, presets);
}

/// A trigger from migration 125 guards this; no model declared it.
#[actix_web::test]
async fn test_only_an_approved_invitation_can_be_accepted() {
    let app = TestApp::unseeded(|_| {}).await;
    let team = app.add_team("invitations");
    let owner = app
        .state()
        .tx(Some(team), |tx| {
            let now = tx.now();
            let inviter = NewStaff {
                team_id: team,
                email: "inviter@example.com".into(),
                password_hash: "!synthetic".into(),
                display_name: None,
                role: "owner".into(),
                is_disabled: false,
                default_location_id: None,
            };
            Ok(directory::insert_home_staff(tx, &inviter, now)?)
        })
        .unwrap();
    let invite = |tx: &mut Tx<'_>, keys: &str| -> Result<Uuid> {
        let id = Uuid::new_v4();
        sql_query(format!(
            "INSERT INTO tenant_invitations
             (id, team_id, email, role, status, invited_by_user_id, approved_keys, created_at, updated_at)
             VALUES ($1, $2, $1::text || '@example.com', 'buyer', 'pending', $3, {keys}, now(), now())"
        ))
        .bind::<SqlUuid, _>(id)
        .bind::<SqlUuid, _>(team)
        .bind::<SqlUuid, _>(owner)
        .execute(&mut **tx)?;
        Ok(id)
    };
    let accept = |tx: &mut Tx<'_>, id: Uuid| {
        tx.savepoint(|tx| {
            Ok(touch(
                tx,
                "UPDATE tenant_invitations SET status = 'accepted' WHERE id = $1",
                id,
            )?)
        })
    };
    #[track_caller]
    fn refused(result: Result<usize>) {
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("requires a current Firstout approval")
        );
    }
    app.state()
        .tx(Some(team), |tx| {
            let (legacy, approved) = (invite(tx, "NULL")?, invite(tx, "ARRAY[]::varchar[]")?);
            let with_status = |tx: &mut Tx<'_>, id: Uuid, status: &str| -> QueryResult<i64> {
                let row: Count = sql_query(
                    "SELECT count(*) FROM tenant_invitations WHERE id = $1 AND status = $2",
                )
                .bind::<SqlUuid, _>(id)
                .bind::<Text, _>(status)
                .get_result(&mut **tx)?;
                Ok(row.count)
            };
            assert_eq!(with_status(tx, legacy, "revoked")?, 1);
            assert_eq!(with_status(tx, approved, "pending")?, 1);
            refused(accept(tx, legacy));
            refused(accept(tx, approved));
            tx.batch_execute("SET LOCAL firstout.invitation_approval_writer = '1'")?;
            refused(accept(tx, legacy));
            assert_eq!(accept(tx, approved)?, 1);
            Ok(())
        })
        .unwrap();
}

#[actix_web::test]
async fn test_runtime_role_rejects_the_database_owner() {
    let app = TestApp::unseeded(|_| {}).await;
    let refused = isolation::verify_runtime_role(&mut app.admin(), true).unwrap_err();
    assert!(refused.to_string().contains("non-owner"));
    isolation::verify_runtime_role(&mut app.app_connection(), true).unwrap();
}

#[actix_web::test]
async fn test_tenant_storage_branding_and_document_paths() {
    let folder = std::env::temp_dir().join(format!("firstout-paths-{}", Uuid::new_v4()));
    let storage = LocalStorage::new(&folder);
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let logo = storage
        .save(a, "branding/logo.png", b"synthetic-logo")
        .unwrap();
    let archive = storage
        .save(a, "documents/synthetic.pdf", b"synthetic-import")
        .unwrap();
    assert!(logo.contains(&format!("tenants/{a}/")) && archive.contains(&format!("tenants/{a}/")));
    assert_eq!(storage.read(a, &logo).unwrap().unwrap(), b"synthetic-logo");
    let other_tenant =
        |error: Error| assert!(error.to_string().contains("another tenant"), "{error}");
    other_tenant(storage.read(b, &logo).unwrap_err());
    other_tenant(storage.delete(b, &logo).unwrap_err());
    other_tenant(storage.presigned_url(b, &logo, 300).unwrap_err());
    other_tenant(storage.overwrite(b, &archive, b"forbidden").unwrap_err());
    assert!(storage.save(b, "../outside", b"forbidden").is_err());
    std::fs::remove_dir_all(folder).unwrap();
}

#[actix_web::test]
async fn test_default_location_cross_tenant_foreign_key() {
    let app = TestApp::unseeded(|_| {}).await;
    let (a, b) = (app.add_team("default-a"), app.add_team("default-b"));
    let foreign_location = app
        .state()
        .tx(Some(b), |tx| {
            let now = tx.now();
            Ok(locations::insert(tx, "Foreign warehouse", LocationType::Warehouse, now)?.id)
        })
        .unwrap();
    let person = |email: &str, default_location_id| NewStaff {
        team_id: a,
        email: email.into(),
        password_hash: "synthetic".into(),
        display_name: None,
        role: "owner".into(),
        is_disabled: false,
        default_location_id,
    };
    // Both the membership and the legacy profile default are ownership edges.
    let with_foreign_default = app.state().tx(Some(a), |tx| {
        let now = tx.now();
        Ok(directory::insert_home_staff(
            tx,
            &person("new@example.com", Some(foreign_location)),
            now,
        )?)
    });
    assert!(
        with_foreign_default
            .unwrap_err()
            .to_string()
            .contains("foreign key")
    );
    let user = app
        .state()
        .tx(Some(a), |tx| {
            let now = tx.now();
            Ok(directory::insert_home_staff(
                tx,
                &person("location@example.com", None),
                now,
            )?)
        })
        .unwrap();
    for table in [
        "users SET default_location_id = $2 WHERE id = $1",
        "memberships SET default_location_id = $2 WHERE user_id = $1",
    ] {
        let moved = app.state().tx(Some(a), |tx| {
            let update = sql_query(format!("UPDATE {table}"));
            Ok(update
                .bind::<SqlUuid, _>(user)
                .bind::<SqlUuid, _>(foreign_location)
                .execute(&mut **tx)?)
        });
        assert!(
            moved.unwrap_err().to_string().contains("foreign key"),
            "{table}"
        );
    }
}

/// Single-home preparation never authenticates; enforced Clerk preserves staff.
#[actix_web::test]
async fn test_prod_shaped_boot_staff_proxy_and_cutover_rollback() {
    let app = TestApp::unseeded(|_| {}).await;
    let single_home = Config {
        tenant_isolation_mode: TenantIsolation::SingleHome,
        frontend_proxy_secret: String::new(),
        clerk_enabled: false,
        cookie_secure: true,
        jwt_secret: "test-jwt-secret-for-tests-only-32b".into(),
        ..app.state().config().clone()
    };
    let enforced = Config {
        tenant_isolation_mode: TenantIsolation::Enforced,
        frontend_proxy_secret: "synthetic-proxy-secret".into(),
        ..single_home.clone()
    };
    deactivate_isolation(&mut app.admin(), &single_home).unwrap();
    let active = "SELECT to_jsonb(count(*)) AS value FROM pg_class
        WHERE relnamespace = 'public'::regnamespace AND (relrowsecurity OR relforcerowsecurity)";
    assert_eq!(app.value(active, &[]), 0);

    let digest = hash_password("synthetic-compat-password").unwrap();
    let email = "compat@example.com";
    let user = app.create_staff(email, "owner");
    app.sql(
        "UPDATE users SET password_hash = $1 WHERE id = $2::uuid",
        &[&digest, &user.to_string()],
    );
    let session = app
        .token_for(email)
        .claim("azp", "https://app.firstout.co.za");
    let legacy = Token::new(&user.to_string())
        .claim("ver", 0)
        .sign_with_secret();

    let state = state_on(single_home.clone(), &app.admin_url());
    startup::run(&state).unwrap();
    let client = Client::new(InProcess::new(state).await).with_header("host", "api.firstout.co.za");
    let login = client
        .post(
            "/api/v1/auth/login",
            json!({"email": email, "password": "synthetic-compat-password"}),
        )
        .await;
    assert_eq!(login.status(), 400);
    assert_eq!(login.header("set-cookie"), None);
    let with_cookie = client.with_cookie("firstout_session", &legacy);
    with_cookie.get("/api/v1/auth/me").await.expect(401);

    // The owner's connection is no proof that the server's role is safe.
    let unsafe_runtime =
        activate_isolation(&mut app.admin(), &mut app.admin(), &enforced).unwrap_err();
    assert!(unsafe_runtime.to_string().contains("non-owner"));
    let mode = activate_isolation(&mut app.admin(), &mut app.app_connection(), &single_home);
    assert!(mode.unwrap_err().to_string().contains("enforced mode"));
    assert_eq!(app.value(active, &[]), 0);
    // The whole command, as the program runs it.
    let for_command = Config {
        database_url: app.app_url(),
        ..enforced.clone()
    };
    set_isolation(true, &app.admin_url(), &for_command).unwrap();
    isolation::verify_runtime_role(&mut app.app_connection(), true).unwrap();

    let with_clerk = Config {
        clerk_enabled: true,
        ..enforced
    };
    let state = state_on(with_clerk, &app.app_url());
    startup::run(&state).unwrap();
    let client = Client::new(InProcess::new(state).await).with_header("host", "api.firstout.co.za");
    let host = "firstout.co.za";
    let proxied = client.with_header("x-firstout-frontend-host", host);
    let signed_in = proxied.clone().with_bearer(&session.sign());
    signed_in.get("/api/v1/auth/me").await.expect(400);
    let signed = |client: &Client, signature: &str| {
        client
            .clone()
            .with_header("x-firstout-proxy-signature", signature)
    };
    let forged = signed(&signed_in, "forged");
    forged.get("/api/v1/auth/me").await.expect(400);
    let mut mac = Hmac::<Sha256>::new_from_slice(b"synthetic-proxy-secret").unwrap();
    mac.update(host.as_bytes());
    let signature = hex(&mac.finalize().into_bytes());
    let genuine = signed(&signed_in, &signature);
    let me = genuine.get("/api/v1/auth/me").await.expect(200);
    let permissions = me["permissions"].as_array().unwrap();
    assert!(permissions.contains(&json!("users.manage")));
    let cookie_only = signed(&proxied, &signature).with_cookie("firstout_session", &legacy);
    cookie_only.get("/api/v1/auth/me").await.expect(401);

    let refused = isolation::verify_stage(&mut app.admin(), &single_home).unwrap_err();
    assert!(refused.to_string().contains("RLS is already active"));
    set_isolation(false, &app.admin_url(), &single_home).unwrap();
    isolation::verify_stage(&mut app.admin(), &single_home).unwrap();
    assert_eq!(app.value(active, &[]), 0);
    let preserved = app.rows(
        "SELECT password_hash, token_version, role, is_disabled FROM users WHERE id = $1::uuid",
        &[&user.to_string()],
    );
    assert_eq!(
        json!(preserved),
        json!([{"password_hash": digest, "token_version": 0, "role": "owner", "is_disabled": false}])
    );
}

#[actix_web::test]
async fn test_rollback_refuses_additional_tenants_without_disabling_rls() {
    let app = TestApp::unseeded(|_| {}).await;
    app.add_team("proof-a");
    let protected = "SELECT to_jsonb(count(*)) AS value FROM pg_class
        WHERE relnamespace = 'public'::regnamespace AND relrowsecurity AND relforcerowsecurity";
    let before = app.value(protected, &[]);
    let of_later_migrations = format!(
        "{protected} AND relname IN ('tenant_invitations', 'mcp_tokens', 'mcp_token_activity', 'mcp_operations', 'mcp_action_activity')"
    );
    assert_eq!(app.value(&of_later_migrations, &[]), 5);
    let single_home = Config::default();
    let refused = set_isolation(false, &app.admin_url(), &single_home).unwrap_err();
    assert!(refused.to_string().contains("additional tenants"));
    assert_eq!(app.value(protected, &[]), before);
    let mode = set_isolation(false, &app.admin_url(), app.state().config()).unwrap_err();
    assert!(mode.to_string().contains("single_home mode"));
}

#[actix_web::test]
async fn test_activation_requires_every_dml_grant() {
    let app = TestApp::unseeded(|_| {}).await;
    let activate = || {
        activate_isolation(
            &mut app.admin(),
            &mut app.app_connection(),
            app.state().config(),
        )
    };
    app.sql(&format!("REVOKE DELETE ON accounts FROM {APP_ROLE}"), &[]);
    assert!(activate().unwrap_err().to_string().contains("DML grants"));
    app.sql(&format!("GRANT DELETE ON accounts TO {APP_ROLE}"), &[]);
    activate().unwrap();
    // Two databases of one server differ, whatever the addresses say.
    let other = TestApp::unseeded(|_| {}).await;
    let elsewhere = activate_isolation(
        &mut app.admin(),
        &mut other.app_connection(),
        app.state().config(),
    );
    assert!(elsewhere.unwrap_err().to_string().contains("same database"));
}

#[actix_web::test]
async fn test_enforced_startup_rejects_policy_tampering() {
    for tampering in [
        "DROP POLICY organisation_isolation ON accounts",
        "CREATE POLICY unwanted_bypass ON accounts USING (true)",
    ] {
        let app = TestApp::unseeded(|_| {}).await;
        isolation::verify_runtime_role(&mut app.app_connection(), true).unwrap();
        app.sql(tampering, &[]);
        let refused = isolation::verify_runtime_role(&mut app.app_connection(), true).unwrap_err();
        assert!(refused.to_string().contains("sole canonical"), "{refused}");
    }
}

/// An old runtime grant set cannot silently access new identity directories.
#[actix_web::test]
async fn test_083_portal_directory_grants_require_review() {
    let app = TestApp::unseeded(|_| {}).await;
    let definitions = app.rows(
        "SELECT conname::text AS name, pg_get_constraintdef(oid) AS definition FROM pg_constraint
         WHERE conname IN ('fk_portal_access_customer_scope', 'fk_portal_access_user_scope', 'fk_portal_invitation_customer_scope')",
        &[],
    );
    let definition = |name: &str| -> &str {
        let found = definitions
            .iter()
            .find(|row: &&Value| row["name"] == name)
            .unwrap();
        found["definition"].as_str().unwrap()
    };
    for name in [
        "fk_portal_access_customer_scope",
        "fk_portal_invitation_customer_scope",
    ] {
        assert!(definition(name).contains(
            "FOREIGN KEY (organisation_id, customer_id) REFERENCES customers(team_id, id)"
        ));
    }
    assert!(
        definition("fk_portal_access_user_scope")
            .contains("FOREIGN KEY (organisation_id, portal_user_id) REFERENCES customer_portal_users(team_id, id)")
    );

    let verify = || isolation::verify_runtime_role(&mut app.app_connection(), true);
    verify().unwrap();
    for (revoke, grant) in [
        (
            "REVOKE ALL ON portal_access, portal_invitations FROM",
            "GRANT SELECT, INSERT, UPDATE, DELETE ON portal_access, portal_invitations TO",
        ),
        (
            "REVOKE INSERT ON portal_invitations FROM",
            "GRANT INSERT ON portal_invitations TO",
        ),
    ] {
        app.sql(&format!("{revoke} {APP_ROLE}"), &[]);
        assert!(
            verify()
                .unwrap_err()
                .to_string()
                .contains("customer identity directories")
        );
        app.sql(&format!("{grant} {APP_ROLE}"), &[]);
        verify().unwrap();
    }
}

/// Two businesses with the same codes: a key or an ID of one never opens the other's row.
#[actix_web::test]
async fn test_duplicate_sku_invoice_keys_and_authenticated_uuid_idor() {
    use crate::support::{
        clerk::Token,
        factories::rows::{business_with_owner, insert},
    };

    let app = TestApp::unseeded(|_| {}).await;
    // The owner's client and the IDs of the business, its SKU and its invoice.
    let business = |slug: &str| {
        let (team, owner) = business_with_owner(&app, slug);
        let customer = insert(
            &app,
            "customers",
            json!({"team_id": team, "name": "Same synthetic customer"}),
        );
        let sku = insert(
            &app,
            "skus",
            json!({"team_id": team, "our_ref": "SAME-REF", "our_barcode": "SAME-BARCODE",
                   "name": "Synthetic SKU", "design": "Same design", "fabric": "Same fabric",
                   "retail_ex_vat": 100}),
        );
        let invoice = insert(
            &app,
            "tax_invoices",
            json!({"team_id": team, "invoice_number": "SAME-INV-0001", "customer_id": customer,
                   "issue_date": "today", "subtotal_ex_vat": 100, "vat_amount": 15,
                   "total_inc_vat": 115, "vat_rate": 0.15, "amount_paid": 0}),
        );
        (owner, team, sku, invoice)
    };
    let (owner, team, sku, invoice) = business("proof-a");
    let (_, _, foreign_sku, foreign_invoice) = business("proof-b");

    let seen = |query: &str, parameter: &str| -> Vec<Option<String>> {
        let rows = app.state().tx(Some(team.parse().unwrap()), |tx| {
            let query = sql_query(query).bind::<Text, _>(parameter);
            Ok(query.load::<Setting>(&mut **tx)?)
        });
        rows.unwrap().into_iter().map(|row| row.setting).collect()
    };
    let by_ref = "SELECT id::text AS setting FROM skus WHERE our_ref = $1";
    assert_eq!(seen(by_ref, "SAME-REF"), [Some(sku.clone())]);
    let by_number = "SELECT id::text AS setting FROM tax_invoices WHERE invoice_number = $1";
    assert_eq!(seen(by_number, "SAME-INV-0001"), [Some(invoice)]);
    let by_id = "SELECT id::text AS setting FROM tax_invoices WHERE id = $1::uuid";
    assert_eq!(seen(by_id, &foreign_invoice), []);

    let (own, foreign) = (
        format!("/api/v1/skus/{sku}"),
        format!("/api/v1/skus/{foreign_sku}"),
    );
    let retired = Token::new(&app.person("proof-a-owner@example.com").to_string())
        .claim("ver", 0)
        .sign_with_secret();
    let cookie_only = app.anonymous().with_cookie("firstout_session", &retired);
    cookie_only.get(&own).await.expect(401);
    owner.get(&own).await.expect(200);
    let refused = owner.get(&foreign).await;
    refused.expect(404);
    assert!(!refused.text().contains(&foreign_sku));
    let scenario = json!({"classification": "Retail", "quantity": 1});
    let preview = async |sku: &str| {
        let path = format!("{sku}/price-preview");
        owner.post(&path, scenario.clone()).await
    };
    preview(&own).await.expect(200);
    let refused = preview(&foreign).await;
    refused.expect(404);
    assert!(!refused.text().contains(&foreign_sku));
}

/// Signed Clerk requests meet forced row-level security under a role that owns nothing.
#[actix_web::test]
async fn test_http_directory_media_trade_inverse_and_public_isolation() {
    use crate::support::{
        Client,
        clerk::Token,
        factories::{
            catalogue::shop_section,
            rows::{business_with_owner, insert},
        },
    };
    use hmac::{Hmac, Mac};

    const SECRET: &str = "synthetic-proxy-secret";
    const FEED: &str = "/api/v1/ops-commerce/v1/products";

    struct Business {
        slug: &'static str,
        team: String,
        owner: Client,
        user: String,
        sku: String,
        /// In a product group, so the automatic publishing of groups is isolated too.
        grouped: String,
        portal_user: String,
        access: String,
    }

    impl Business {
        fn image(&self) -> Vec<u8> {
            format!("synthetic-image-{}", self.team).into_bytes()
        }

        /// The name of a shelf only this business has.
        fn shelf(&self) -> String {
            format!("Corner {}", self.slug)
        }

        fn organisation(&self, token: Token) -> Token {
            token.organisation(&format!("org_{}", self.slug), self.slug)
        }
    }

    #[track_caller]
    fn sorted(list: &Value, field: &str) -> Vec<String> {
        let rows = list.as_array().unwrap().iter();
        let mut found: Vec<String> = rows
            .map(|row| row[field].as_str().unwrap().to_owned())
            .collect();
        found.sort();
        found
    }

    let app = TestApp::unseeded(|config| config.frontend_proxy_secret = SECRET.into()).await;
    let business = |slug: &'static str| {
        let (team, owner) = business_with_owner(&app, slug);
        let mut business = Business {
            slug,
            owner,
            user: app.person(&format!("{slug}-owner@example.com")).to_string(),
            sku: String::new(),
            grouped: String::new(),
            portal_user: String::new(),
            access: String::new(),
            team: team.clone(),
        };
        let add = |table: &str, mut row: Value| {
            row["team_id"] = json!(team);
            insert(&app, table, row)
        };
        let customer_name = format!("Trade {slug}");
        let customer = add(
            "customers",
            json!({"name": customer_name, "customer_type": "trade"}),
        );
        // Each business's own category rows carry the shop section the feed reads.
        let section = |name: &str| json!({"name": name, "shop_category": shop_section(name)});
        let sofas = add("sku_categories", section("Sofas"));
        let bedroom = add("sku_categories", section("Bedroom"));
        let corner = add(
            "sku_categories",
            json!({"name": business.shelf(), "parent_id": sofas}),
        );
        let photo = app
            .fakes()
            .storage
            .save(team.parse().unwrap(), "http/photo.jpg", &business.image())
            .unwrap();
        business.sku = add(
            "skus",
            json!({"our_ref": format!("HTTP-{slug}"), "our_barcode": format!("HTTP-{slug}"),
                   "name": "HTTP synthetic", "design": "plain", "fabric": "plain",
                   "retail_ex_vat": 100, "storefront_published": true, "category": "Sofas",
                   "category_id": sofas, "subcategory_id": corner, "photo_storage_key": photo}),
        );
        business.grouped = add(
            "skus",
            json!({"our_ref": format!("HTTP-G-{slug}"), "our_barcode": format!("HTTP-G-{slug}"),
                   "name": "HTTP grouped", "design": "grouped", "fabric": "plain",
                   "retail_ex_vat": 100, "category": "Bedroom", "category_id": bedroom,
                   "photo_storage_key": photo}),
        );
        let group = add(
            "product_groups",
            json!({"title": format!("Group {slug}"), "options": {"Finish": ["Oak"]}}),
        );
        add(
            "product_group_variants",
            json!({"product_group_id": group, "source_sku_id": business.grouped,
                   "options": {"Finish": "Oak"}, "option_signature": "{\"Finish\":\"Oak\"}"}),
        );
        let email = format!("trade-{slug}@example.com");
        business.portal_user = add(
            "customer_portal_users",
            json!({"customer_id": customer, "email": email, "password_hash": "!clerk-only",
                   "is_disabled": false}),
        );
        business.access = insert(
            &app,
            "portal_access",
            json!({"clerk_user_id": format!("user-trade-{slug}"), "organisation_id": team,
                   "portal_user_id": business.portal_user, "customer_id": customer,
                   "customer_name": customer_name, "email": email}),
        );
        business
    };
    let (a, b) = (business("proof-a"), business("proof-b"));

    for (own, foreign) in [(&a, &b), (&b, &a)] {
        let host = format!("{}.app.firstout.co.za", own.slug);
        let proxied = own
            .owner
            .clone()
            .with_header("x-firstout-frontend-host", &host);
        proxied.get("/api/v1/users").await.expect(400);
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(host.as_bytes());
        let signature = firstout_backend::domain::identity::hex(&mac.finalize().into_bytes());
        let directory = proxied
            .with_header("x-firstout-proxy-signature", &signature)
            .get("/api/v1/users")
            .await;
        assert_eq!(sorted(&directory.expect(200), "id"), [&*own.user]);
        assert!(!directory.text().contains("password_hash"));
        // Someone Clerk knows and we do not, with the owner's address.
        let unknown = own
            .organisation(Token::new("unknown-clerk-subject"))
            .claim("email", format!("{}-owner@example.com", own.slug));
        let unknown = app.anonymous().with_bearer(&unknown.sign());
        unknown.get("/api/v1/auth/me").await.expect(401);
        own.owner.get("/api/v1/auth/me").await.expect(200);
        let colleague = format!("/api/v1/users/{}", foreign.user);
        let update = json!({"display_name": "Forbidden"});
        own.owner.patch(&colleague, update).await.expect(404);
        let photo = async |sku: &str| own.owner.get(&format!("/api/v1/skus/{sku}/photo")).await;
        let own_media = photo(&own.sku).await;
        assert_eq!(own_media.status(), 200, "{}", own_media.text());
        assert_eq!(own_media.bytes(), own.image());
        photo(&foreign.sku).await.expect(404);

        let customer = |status: &str| {
            let token = Token::new(&format!("user-trade-{}", own.slug)).claim("sts", status);
            app.anonymous().with_bearer(&token.sign())
        };
        let selecting =
            |client: Client, access: &str| client.with_header("X-Firstout-Portal-Access", access);
        let personal = customer("active");
        let selected = selecting(personal.clone(), &own.access);
        selected.get("/api/v1/portal/me").await.expect(200);
        let catalogue = selected.get("/api/v1/portal/catalogue").await.expect(200);
        let mut own_skus = [own.sku.clone(), own.grouped.clone()];
        own_skus.sort();
        assert_eq!(sorted(&catalogue, "id"), own_skus);
        let approved = personal.get("/api/v1/portal/organisations").await;
        assert_eq!(sorted(&approved.expect(200), "id"), [&*own.access]);
        let retired = Token::new(&own.portal_user)
            .claim("typ", "customer")
            .claim("team_id", own.team.as_str())
            .sign_with_secret();
        let cookie_only = app
            .anonymous()
            .with_cookie("firstout_customer_session", &retired);
        for (client, path) in [
            (personal.clone(), "/api/v1/portal/me"),
            (selecting(personal, &foreign.access), "/api/v1/portal/me"),
            (selected, "/api/v1/auth/me"),
            (
                selecting(customer("pending"), &own.access),
                "/api/v1/portal/me",
            ),
            (selecting(cookie_only, &own.access), "/api/v1/portal/me"),
        ] {
            client.get(path).await.expect(401);
        }
    }

    let shop = async |auto_publish: bool| {
        let client = app.reconfigured(|config| {
            config.ops_commerce_token = "synthetic-public-token".into();
            config.ops_commerce_company_id = a.team.clone();
            config.ops_commerce_allowed_host = "test".into();
            config.ops_commerce_auto_publish_enabled = auto_publish;
        });
        client.await
    };
    let as_shop = |client: &Client, team: &str| {
        client
            .clone()
            .with_bearer("synthetic-public-token")
            .with_header("x-ops-company-id", team)
    };
    let public = as_shop(&shop(false).await, &a.team);
    let photo = |sku: &str| format!("{FEED}/{sku}/photo");
    let products = public.get(FEED).await.expect(200);
    assert_eq!(sorted(&products["products"], "source_sku_id"), [&*a.sku]);
    let own_photo = public.get(&photo(&a.sku)).await;
    assert_eq!(own_photo.status(), 200, "{}", own_photo.text());
    assert_eq!(own_photo.bytes(), a.image());
    public.get(&photo(&b.sku)).await.expect(404);

    let automatic = shop(true).await;
    let public = as_shop(&automatic, &a.team);
    // The feed's products with this field, against the expected ones in any order.
    let check = async |query: &str, field: &str, mut wanted: [(&str, &str); 2]| {
        let feed = public.get(&format!("{FEED}{query}")).await.expect(200);
        let mut found: Vec<(&str, &str)> = feed["products"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["source_sku_id"].as_str().unwrap(),
                    row[field].as_str().unwrap(),
                )
            })
            .collect();
        found.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(found, wanted);
    };
    let sections = [(&*a.sku, "sofas-armchairs"), (&*a.grouped, "bedroom")];
    check("", "shop_category", sections).await;
    let shelf = a.shelf();
    let shelves = [(&*a.sku, &*shelf), (&*a.grouped, "Bedroom")];
    let with_shelves = "?include_shop_subcategory=true";
    check(with_shelves, "shop_subcategory", shelves).await;
    public.get(&photo(&b.grouped)).await.expect(404);
    assert_eq!(public.get(&photo(&a.sku)).await.status(), 200);
    public.get(&photo(&b.sku)).await.expect(404);
    let other = as_shop(&automatic, &b.team);
    other.get(FEED).await.expect(403);
    automatic.get(FEED).await.expect(401);
}

/// The pool holds one connection, so a photo that kept it would block every request.
#[actix_web::test]
async fn test_photos_wait_for_storage_without_a_database_connection() {
    use crate::support::{
        Client,
        factories::{
            photos::{dimensions, jpeg},
            rows::{business_with_owner, insert},
        },
        fakes::FakeStorage,
    };
    use actix_web::rt::{spawn, time};
    use firstout_backend::{app::InProcess, application::ports::Ports, state::AppState};
    use std::{
        sync::{Arc, Condvar, Mutex},
        time::Duration,
    };

    const PATIENCE: Duration = Duration::from_secs(20);

    #[derive(Default)]
    struct Traffic {
        reading: bool,
        released: bool,
        /// Small copies that are made and wait to be stored.
        copies: usize,
    }

    /// Storage whose reads answer only after `release`, and which stores no small copy
    /// before two have been made.
    struct SlowStorage {
        stored: Arc<FakeStorage>,
        traffic: Mutex<Traffic>,
        changed: Condvar,
    }

    impl SlowStorage {
        fn change(&self, change: impl FnOnce(&mut Traffic)) {
            change(&mut self.traffic.lock().unwrap());
            self.changed.notify_all();
        }

        fn wait_until(&self, ready: impl Fn(&Traffic) -> bool) -> Result<()> {
            let traffic = self.traffic.lock().unwrap();
            let waited = self
                .changed
                .wait_timeout_while(traffic, PATIENCE, |traffic| !ready(traffic));
            match waited.unwrap().1.timed_out() {
                true => Err(Error::internal("the test never let storage go on")),
                false => Ok(()),
            }
        }

        fn before_storing(&self, path: &str) -> Result<()> {
            if !path.contains("derived/") {
                return Ok(());
            }
            self.change(|traffic| traffic.copies += 1);
            self.wait_until(|traffic| traffic.copies >= 2)
        }
    }

    impl Storage for SlowStorage {
        fn save(&self, tenant: Uuid, relative_path: &str, data: &[u8]) -> Result<String> {
            self.before_storing(relative_path)?;
            self.stored.save(tenant, relative_path, data)
        }

        fn read(&self, tenant: Uuid, reference: &str) -> Result<Option<Vec<u8>>> {
            self.change(|traffic| traffic.reading = true);
            self.wait_until(|traffic| traffic.released)?;
            self.stored.read(tenant, reference)
        }

        fn read_bounded(
            &self,
            tenant: Uuid,
            reference: &str,
            limit: usize,
        ) -> Result<firstout_backend::application::ports::BoundedFile> {
            self.change(|traffic| traffic.reading = true);
            self.wait_until(|traffic| traffic.released)?;
            self.stored.read_bounded(tenant, reference, limit)
        }

        fn overwrite(&self, tenant: Uuid, reference: &str, data: &[u8]) -> Result<()> {
            self.before_storing(reference)?;
            self.stored.overwrite(tenant, reference, data)
        }

        fn delete(&self, tenant: Uuid, reference: &str) -> Result<()> {
            self.stored.delete(tenant, reference)
        }

        fn reference(&self, tenant: Uuid, relative_path: &str) -> Result<String> {
            self.stored.reference(tenant, relative_path)
        }

        fn presigned_url(
            &self,
            tenant: Uuid,
            reference: &str,
            seconds: u32,
        ) -> Result<Option<String>> {
            self.stored.presigned_url(tenant, reference, seconds)
        }
    }

    let app = TestApp::unseeded(|_| {}).await;
    let storage = Arc::new(SlowStorage {
        stored: app.fakes().storage.clone(),
        traffic: Mutex::default(),
        changed: Condvar::new(),
    });
    let one_connection = app.state_with_pool(1);
    let ports = Ports {
        storage: storage.clone(),
        ..one_connection.ports().clone()
    };
    let config = one_connection.config().clone();
    let state = AppState::new(config, ports, one_connection.db().clone());
    let server = Client::new(InProcess::new(state.clone()).await);

    let business = |slug: &str| {
        let (team, _) = business_with_owner(&app, slug);
        let image = jpeg(400, 200, 90);
        let photo = storage
            .stored
            .save(team.parse().unwrap(), "skus/photo.jpg", &image);
        insert(
            &app,
            "skus",
            json!({"team_id": team, "our_ref": "PHOTO", "our_barcode": "PHOTO", "name": "Photo",
                   "design": "plain", "fabric": "plain", "photo_storage_key": photo.unwrap()}),
        )
    };
    let (own, foreign) = (business("proof-a"), business("proof-b"));
    let session = crate::support::clerk::Token::new("user-proof-a")
        .organisation("org_proof-a", "proof-a")
        .sign();
    let client = server.with_bearer(&session);

    let get = |query: &str| {
        let (client, path) = (client.clone(), format!("/api/v1/skus/{own}/photo{query}"));
        spawn(async move { client.get(&path).await })
    };
    let mut waiting: Vec<_> = (0..2).map(|_| get("?size=thumb")).collect();
    waiting.extend((0..28).map(|_| get("")));
    let began = std::time::Instant::now();
    while !storage.traffic.lock().unwrap().reading {
        let answered = waiting.iter().any(|photo| photo.is_finished());
        assert!(!answered, "a photo was answered without reading storage");
        assert!(began.elapsed() < PATIENCE, "no photo was read");
        time::sleep(Duration::from_millis(10)).await;
    }
    let options = client.get("/api/v1/sales-staff/options");
    let options = time::timeout(Duration::from_secs(10), options).await;
    options
        .expect("photos keep the only connection")
        .expect(200);
    assert!(!waiting.iter().any(|photo| photo.is_finished()));
    // The released connection carries no business to its next user.
    let next = actix_web::web::block(move || state.tx(None, |tx| Ok(tenant_setting(tx)?)));
    assert_eq!(next.await.unwrap().unwrap(), None);

    storage.change(|traffic| traffic.released = true);
    let mut photos = Vec::new();
    for photo in waiting {
        let photo = photo.await.unwrap();
        assert_eq!(photo.status(), 200, "{}", photo.text());
        photos.push(photo);
    }
    assert_eq!(photos[0].bytes(), photos[1].bytes());
    assert_eq!(dimensions(photos[0].bytes()), (160, 80));
    for query in ["", "?size=thumb", "?size=card"] {
        let path = format!("/api/v1/skus/{foreign}/photo{query}");
        client.get(&path).await.expect(404);
    }
}
