//! Which API routes MCP offers, to whom and with which inputs.
//!
//! Python reads the registry. A caller sees the same in two places: the actions resource
//! lists each action with its tab, effect and route, and `find_actions` gives its schema.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        mcp::{self, Listed, Mcp, write},
        values::text,
    },
};

const ROUTE_ACTION_NAMES: &str = include_str!("../mcp_route_action_names.txt");
const ROUTE_ACCESS: &str = include_str!("../route_access.txt");
/// `METHOD path reason` for every operation MCP leaves out, as Python's `exclusion` says.
const EXCLUDED: &str = include_str!("fixtures/mcp_excluded_operations.txt");

async fn fixture() -> (TestApp, Client, Mcp) {
    let app = TestApp::with_config(mcp::settings).await;
    let owner = app.owner().await;
    let (mcp, _) = mcp::connect(&app, &owner).await;
    (app, owner, mcp)
}

/// The actions made from a route, by name.
async fn route_actions(mcp: &Mcp) -> BTreeMap<String, Listed> {
    let listed = mcp.listed().await.into_iter();
    listed
        .filter(|action| action.route().is_some())
        .map(|action| (action.name.clone(), action))
        .collect()
}

#[actix_web::test]
async fn test_every_api_operation_is_offered_or_excluded_with_a_reason() {
    let (app, _, mcp) = fixture().await;
    let document = app.anonymous().get("/openapi.json").await.expect(200);
    let mut operations = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        for method in item.as_object().unwrap().keys() {
            operations.insert(format!("{} {path}", method.to_uppercase()));
        }
    }
    let reasons: BTreeMap<&str, &str> = EXCLUDED
        .lines()
        .map(|line| line.rsplit_once(' ').unwrap())
        .collect();
    assert_eq!(
        reasons.values().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "files",
            "identity",
            "non-staff",
            "ui-preference",
            "ui-preview"
        ])
    );
    for (operation, reason) in [
        ("PUT /api/v1/home/layout", "ui-preference"),
        ("PUT /api/v1/ops-commerce/v1/stock-requests", "non-staff"),
        ("POST /api/v1/skus/{sku_id}/price-preview", "ui-preview"),
    ] {
        assert_eq!(reasons[operation], reason);
    }

    let actions = route_actions(&mcp).await;
    let offered: BTreeSet<String> = actions
        .values()
        .map(|action| action.route().unwrap().to_owned())
        .collect();
    assert_eq!(offered.len(), actions.len(), "a route is offered twice");
    // A new route must be offered or get a reason in the file before it ships.
    let expected: BTreeSet<String> = operations
        .iter()
        .filter(|operation| !reasons.contains_key(operation.as_str()))
        .cloned()
        .collect();
    assert_eq!(offered, expected);
    // A stale reason cannot hide a decision.
    let stale: Vec<_> = reasons
        .keys()
        .filter(|operation| !operations.contains(**operation))
        .collect();
    assert!(stale.is_empty(), "{stale:?}");
}

#[actix_web::test]
async fn test_expected_actions_exist_and_identity_file_and_non_staff_routes_do_not() {
    let (_app, _, mcp) = fixture().await;
    let listed = mcp.listed().await;
    let find = |name: &str| listed.iter().find(|action| action.name == name);
    for name in [
        "create_sku",
        "complete_stocktake",
        "create_payment",
        "create_till_sale",
        "post_journal",
        "lock_period",
        "cancel_transfer",
        "profit_loss",
        // The endpoint name `home_summary` belongs to a hand-written action.
        "home_home_summary",
    ] {
        assert!(find(name).is_some_and(|it| it.route().is_some()), "{name}");
    }
    assert_eq!(find("home_summary").unwrap().route(), None);
    for name in [
        "create_token",
        "rotate_token",
        "create_user",
        "update_role",
        "invite",
        "update_profile",
        "execute_records",
        "create_customer_portal_user",
        "revoke_customer_portal_access",
        "upload_sku_photo",
        "commit_catalogue_import",
        "get_invoice_pdf",
        "sales_by_sku_csv",
        "portal_place_order",
        "accept_paid_order",
        "request_storefront_refund",
        "clerk_webhook",
        "health",
    ] {
        assert!(find(name).is_none(), "{name}");
        // Not only unlisted: calling it is refused as an unknown action is.
        mcp.read_refused(name, json!({}), "unavailable").await;
    }
    for action in &listed {
        if let Some(route) = action.route() {
            assert_eq!(
                action.effect == "read",
                route.starts_with("GET "),
                "{}",
                action.name
            );
        }
    }
}

#[actix_web::test]
async fn test_route_action_permissions_are_the_route_dependency_keys() {
    let (app, _, mcp) = fixture().await;
    // The keys each route enforces, which `route_access` proves against the app.
    let enforced: BTreeMap<&str, &str> = ROUTE_ACCESS
        .lines()
        .filter(|line| !line.starts_with("role "))
        .map(|line| {
            let path = line.find(' ').unwrap() + 1;
            line.split_at(path + line[path..].find(' ').unwrap())
        })
        .collect();
    let permissions = mcp::action_permissions(&app).await;
    let mut guarded = 0;
    for (name, action) in route_actions(&mcp).await {
        let expected: BTreeSet<&str> = match enforced[action.route().unwrap()].trim() {
            "staff" => BTreeSet::new(),
            keys => keys.split(' ').collect(),
        };
        assert_eq!(permissions[&name], expected, "{name}");
        guarded += usize::from(!expected.is_empty());
    }
    assert!(guarded > 80);
    let keys = |name: &str| permissions[name].iter().copied().collect::<Vec<_>>();
    assert_eq!(keys("create_sku"), ["catalogue.mutate"]);
    assert_eq!(keys("receive_transfer"), ["stock.transfer", "till.sell"]);
    // The API lets any staff member preview, so the write guard must not block this route.
    assert!(keys("preview_auto_match").is_empty());
    // A hand-written write always names a permission.
    for action in mcp.listed().await {
        if action.route().is_none() && action.effect == "write" {
            assert!(!permissions[&action.name].is_empty(), "{}", action.name);
        }
    }
}

/// Every object schema with declared properties, at any depth.
fn objects(schema: &Value) -> Vec<&Value> {
    let mut found = Vec::new();
    match schema {
        Value::Object(fields) => {
            let is_object = match &fields.get("type") {
                Some(Value::Array(types)) => types.contains(&json!("object")),
                Some(one) => *one == "object",
                None => false,
            };
            if is_object && fields.contains_key("properties") {
                found.push(schema);
            }
            found.extend(fields.values().flat_map(objects));
        }
        Value::Array(items) => found.extend(items.iter().flat_map(objects)),
        _ => {}
    }
    found
}

#[actix_web::test]
async fn test_every_offered_input_schema_is_closed_at_every_depth() {
    let (_app, _, mcp) = fixture().await;
    let offered = mcp.offered().await;
    // The same actions as the index, so none escapes the check.
    let listed: BTreeSet<String> = mcp.listed().await.into_iter().map(|it| it.name).collect();
    assert_eq!(offered.keys().cloned().collect::<BTreeSet<_>>(), listed);
    let mut nested = 0;
    for (name, action) in &offered {
        let objects = objects(&action["inputSchema"]);
        assert!(!objects.is_empty(), "{name}");
        for object in &objects {
            assert_eq!(object["additionalProperties"], false, "{name}: {object}");
        }
        nested += usize::from(objects.len() > 1);
    }
    assert!(nested > 70, "{nested}");
}

#[actix_web::test]
async fn test_unknown_body_keys_are_refused_at_any_depth_not_dropped() {
    let (_app, owner, mcp) = fixture().await;
    let line = json!({"sku_id": Uuid::new_v4(), "qty": 1});
    let body = json!({
        "from_location_id": Uuid::new_v4(),
        "to_location_id": Uuid::new_v4(),
        "lines": [line],
    });
    // The arguments are accepted: the route itself looks for the locations.
    let found_nothing = "Source location not found";
    let accepted = write("create_transfer", json!({"body": body}));
    mcp.write_refused(&accepted, found_nothing).await;

    let (mut top, mut nested) = (body.clone(), body.clone());
    top["invoice_id"] = json!("x");
    nested["lines"][0]["bin"] = json!("A");
    for (bad, location) in [(top, "body.invoice_id"), (nested, "body.lines.0.bin")] {
        let change = write("create_transfer", json!({"body": bad}));
        let refused = mcp.write_refused(&change, "Invalid arguments").await;
        let only = format!(": Invalid arguments: {location} (extra_forbidden)");
        assert!(refused.ends_with(&only), "{refused}");
        // The HTTP route still ignores the unknown key.
        let posted = owner.post("/api/v1/transfers", bad).await;
        assert_eq!(
            (posted.status(), posted.detail().as_str()),
            (404, found_nothing)
        );
    }
}

/// The members of a list of different texts.
fn unique_texts(value: &Value) -> Option<BTreeSet<&str>> {
    let items = value.as_array()?;
    let texts: BTreeSet<&str> = items.iter().map(Value::as_str).collect::<Option<_>>()?;
    (texts.len() == items.len()).then_some(texts)
}

/// Checks the shape of the emitted model schema and that each `$ref` resolves locally.
/// The ledger tracks full Draft 2020-12 validation with the schema generator.
fn check_schema(schema: &Value, root: &Value) -> Result<(), String> {
    let Some(keywords) = schema.as_object() else {
        return match schema {
            Value::Bool(_) => Ok(()),
            other => Err(format!("not a schema: {other}")),
        };
    };
    let all = |schemas: Vec<&Value>| {
        let mut schemas = schemas.into_iter();
        schemas.try_for_each(|schema| check_schema(schema, root))
    };
    let types = [
        "array", "boolean", "integer", "null", "number", "object", "string",
    ];
    for (keyword, value) in keywords {
        let valid = match keyword.as_str() {
            "$ref" => value
                .as_str()
                .and_then(|target| target.strip_prefix('#'))
                .is_some_and(|pointer| root.pointer(pointer).is_some()),
            "type" => match value {
                Value::String(one) => types.contains(&one.as_str()),
                many => unique_texts(many).is_some_and(|many| {
                    !many.is_empty() && many.iter().all(|it| types.contains(it))
                }),
            },
            "properties" | "patternProperties" | "$defs" | "dependentSchemas" => {
                let schemas = value.as_object().ok_or(format!("{keyword}: {value}"))?;
                all(schemas.values().collect())?;
                true
            }
            "additionalProperties" | "items" | "contains" | "not" | "propertyNames" => {
                check_schema(value, root)?;
                true
            }
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => {
                let schemas = value.as_array().ok_or(format!("{keyword}: {value}"))?;
                all(schemas.iter().collect())?;
                !schemas.is_empty()
            }
            "required" => unique_texts(value).is_some(),
            "enum" | "examples" => value.is_array(),
            "minLength" | "maxLength" | "minItems" | "maxItems" | "minProperties"
            | "maxProperties" => value.is_u64(),
            "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => value.is_number(),
            "multipleOf" => value.as_f64().is_some_and(|step| step > 0.0),
            "title" | "description" | "format" | "pattern" | "$id" | "$schema" | "$comment" => {
                value.is_string()
            }
            "uniqueItems" | "deprecated" | "readOnly" | "writeOnly" => value.is_boolean(),
            _ => true,
        };
        if !valid {
            return Err(format!("{keyword}: {value}"));
        }
    }
    Ok(())
}

#[actix_web::test]
async fn test_route_inputs_are_strict_self_contained_schemas_of_the_route_parameters() {
    let (_app, _, mcp) = fixture().await;
    let offered = mcp.offered().await;
    for name in route_actions(&mcp).await.keys() {
        let action = &offered[name];
        let schema = &action["inputSchema"];
        check_schema(schema, schema).unwrap_or_else(|cause| panic!("{name}: {cause}"));
        assert_eq!(schema["additionalProperties"], false, "{name}");
        assert!(name.len() <= 80, "{name}");
        assert!(!text(&action["description"]).contains('\n'), "{name}");
    }

    let invalid = "Invalid arguments";
    assert_eq!(
        offered["create_supplier"]["inputSchema"]["required"],
        json!(["body"])
    );
    for bad in [
        json!({}),
        json!({"body": {}}),
        json!({"body": {"name": "A"}, "path": "/api/v1/users"}),
    ] {
        mcp.write_refused(&write("create_supplier", bad), invalid)
            .await;
    }
    let escape = write("update_sku", json!({"sku_id": "../users", "body": {}}));
    mcp.write_refused(&escape, invalid).await;
    // Query parameters keep the API's own names, types and limits.
    let report = mcp
        .read(
            "profit_loss",
            json!({"from": "2026-01-01", "to": "2026-01-31"}),
        )
        .await;
    assert_eq!(report["from_date"], "2026-01-01");
    assert_eq!(report["to_date"], "2026-01-31");
    mcp.read_refused("list_journals", json!({"limit": 101}), invalid)
        .await;
}

#[actix_web::test]
async fn test_route_action_names_are_pinned() {
    let (_app, _, mcp) = fixture().await;
    let names: Vec<String> = route_actions(&mcp).await.into_keys().collect();
    let pinned: Vec<&str> = ROUTE_ACTION_NAMES.split_whitespace().collect();
    assert_eq!(
        names, pinned,
        "Route action names come from endpoint function names and are saved in MCP write \
         receipts. Renaming, adding or removing an offered endpoint renames a persisted MCP \
         action: update mcp_route_action_names.txt deliberately."
    );
}
