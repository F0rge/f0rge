//! Classification, names, schemas and permission-filtered discovery for Firstout actions.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use jsonschema::{Validator, error::ValidationErrorKind};
use serde_json::{Map, Value, json, value::RawValue};

use super::mcp_route::Route;
use crate::domain::{
    error::{Error, Result},
    permissions::Require,
};

const PREFIX: &str = "/api/v1/";
type Handler = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);
const HANDLERS: &[Handler] = include!(concat!(env!("OUT_DIR"), "/mcp_handlers.rs"));

pub struct BodyInput {
    pub schema: Value,
    pub receipt: Value,
}

pub type BodyParser = fn(&Value, Option<&RawValue>) -> Result<BodyInput, Vec<String>>;
pub type BodyModel = (&'static str, &'static str, &'static str, BodyParser);
pub type ParameterParser = fn(&Value, &Value) -> Option<Result<Value, String>>;

pub struct Action {
    pub name: String,
    pub tab: String,
    pub description: String,
    pub permissions: Vec<String>,
    pub writes: bool,
    pub route: Option<Route>,
    related_tabs: Vec<String>,
    schema: Value,
    validator: Validator,
    body_parser: Option<BodyParser>,
    parameter_parser: Option<ParameterParser>,
}

impl Action {
    fn from_definition(definition: Definition) -> Result<Self> {
        if definition.writes && definition.route.is_none() && definition.permissions.is_empty() {
            return Err(Error::internal(format!(
                "MCP write {} must name a permission",
                definition.name
            )));
        }
        if definition.schema["additionalProperties"] != false {
            return Err(Error::internal(format!(
                "MCP arguments must be closed for {}",
                definition.name
            )));
        }
        let validator = jsonschema::draft202012::options()
            .should_validate_formats(true)
            .build(&definition.schema)
            .map_err(|error| {
                Error::internal(format!("MCP schema for {}: {error}", definition.name))
            })?;
        Ok(Self {
            name: definition.name,
            tab: definition.tab,
            description: definition.description,
            permissions: definition.permissions,
            writes: definition.writes,
            route: definition.route,
            related_tabs: definition.related_tabs,
            schema: definition.schema,
            validator,
            body_parser: None,
            parameter_parser: None,
        })
    }

    pub fn permitted(&self, permissions: &BTreeSet<String>) -> bool {
        self.permissions.is_empty() || self.permissions.iter().any(|key| permissions.contains(key))
    }

    pub fn validate(&self, arguments: &Value) -> Result<Value, String> {
        self.validate_with_body(arguments, None)
    }

    pub fn validate_with_body(
        &self,
        arguments: &Value,
        raw_body: Option<&RawValue>,
    ) -> Result<Value, String> {
        let mut arguments = arguments.clone();
        let mut receipt_body = None;
        if self.route.is_some()
            && let Some(fields) = arguments.as_object_mut()
        {
            let mut parameter_faults = BTreeMap::new();
            if let Some(parse) = self.parameter_parser {
                for (name, value) in fields.iter_mut().filter(|(name, _)| *name != "body") {
                    if let Some(kind) = coerce_parameter(
                        &self.schema,
                        &self.schema["properties"][name],
                        value,
                        parse,
                    ) {
                        parameter_faults.insert(name.clone(), kind);
                    }
                }
            }
            if let Some(parse) = self.body_parser
                && let Some(body) = fields.get_mut("body").filter(|body| !body.is_null())
            {
                let parsed = match parse(body, raw_body) {
                    Ok(parsed) => parsed,
                    Err(issues) => {
                        return Err(self.invalid_arguments(
                            std::mem::take(fields),
                            &parameter_faults,
                            Some(issues),
                        ));
                    }
                };
                *body = parsed.schema;
                receipt_body = Some(parsed.receipt);
            }
            if !parameter_faults.is_empty() {
                return Err(self.invalid_arguments(
                    std::mem::take(fields),
                    &parameter_faults,
                    None,
                ));
            }
        }
        if self.route.is_none()
            && self.schema["properties"].get("query").is_some()
            && let Some(query) = arguments["query"].as_str()
        {
            arguments["query"] = json!(super::text::strip(query));
        }
        normalize(
            &self.schema,
            &self.schema,
            &mut arguments,
            self.route.is_none(),
        );
        let faults: Vec<_> = self
            .validator
            .iter_errors(&arguments)
            .flat_map(format_issue)
            .take(5)
            .collect();
        if faults.is_empty() {
            if let Some(body) = receipt_body {
                arguments["body"] = body;
            }
            if let Some(route) = &self.route
                && let Some(fields) = arguments.as_object_mut()
            {
                for (name, alias) in &route.query_fields {
                    if name != alias
                        && let Some(value) = fields.shift_remove(alias)
                    {
                        fields.insert(name.clone(), value);
                    }
                }
            }
            if self.route.is_none() {
                normalize_handwritten(&self.name, &mut arguments)?;
            }
            Ok(arguments)
        } else {
            Err(format!("Invalid arguments: {}", faults.join(", ")))
        }
    }

    /// Keep the original decoder errors before normalization can change the input.
    /// Report parameters in declaration order, then body errors and extra keys.
    fn invalid_arguments(
        &self,
        mut fields: Map<String, Value>,
        parameter_faults: &BTreeMap<String, String>,
        body_faults: Option<Vec<String>>,
    ) -> String {
        if body_faults.is_some() {
            fields.shift_remove("body");
        }
        let properties = &self.schema["properties"];
        let mut extras = Vec::new();
        fields.retain(|name, _| {
            let known = properties.get(name).is_some();
            if !known && extras.len() < 5 {
                extras.push(format!("{name} (extra_forbidden)"));
            }
            known
        });
        let mut parameters = Value::Object(fields);
        normalize(&self.schema, &self.schema, &mut parameters, false);
        let mut faults = BTreeMap::<String, Vec<String>>::new();
        for error in self.validator.iter_errors(&parameters) {
            let key = match error.kind() {
                ValidationErrorKind::Required { property }
                    if error.instance_path().as_str().is_empty() =>
                {
                    property.as_str()
                }
                _ => error.instance_path().as_str().split('/').nth(1),
            };
            if let Some(name) = key {
                faults
                    .entry(name.to_owned())
                    .or_default()
                    .extend(format_issue(error));
            }
        }
        let mut ordered = Vec::new();
        if let Some(route) = &self.route {
            for name in route
                .path_fields
                .iter()
                .chain(route.query_fields.iter().map(|(_, alias)| alias))
            {
                if let Some(kind) = parameter_faults.get(name) {
                    ordered.push(format!("{name} ({kind})"));
                } else if let Some(issues) = faults.remove(name) {
                    ordered.extend(issues);
                }
            }
        }
        let body_faults = body_faults
            .or_else(|| faults.remove("body"))
            .unwrap_or_default();
        let faults = ordered
            .into_iter()
            .chain(body_faults)
            .chain(extras)
            .take(5)
            .collect::<Vec<_>>();
        format!("Invalid arguments: {}", faults.join(", "))
    }

    fn effect(&self) -> &'static str {
        if self.writes { "write" } else { "read" }
    }
}

struct Definition {
    name: String,
    tab: String,
    description: String,
    permissions: Vec<String>,
    writes: bool,
    route: Option<Route>,
    related_tabs: Vec<String>,
    schema: Value,
}

type Actions = BTreeMap<String, Arc<Action>>;

pub struct Catalogue {
    actions: Actions,
}

impl Catalogue {
    /// Build from the OpenAPI collected during actual Actix route registration.
    fn from_openapi(document: &Value) -> Result<Self> {
        Self::build(document, HANDLERS, handwritten()?)
    }

    pub fn from_openapi_with_inputs(
        document: &Value,
        models: &[BodyModel],
        parameter_parser: ParameterParser,
    ) -> Result<Self> {
        let mut catalogue = Self::from_openapi(document)?;
        for action in catalogue.actions.values_mut() {
            let action = Arc::get_mut(action)
                .ok_or_else(|| Error::internal("MCP action registered twice"))?;
            let Some(route) = &action.route else { continue };
            action.parameter_parser = Some(parameter_parser);
            if action.schema["properties"].get("body").is_none() {
                continue;
            }
            let method = route.method.to_ascii_lowercase();
            let handler = handler_name(
                &method,
                &route.path,
                &document["paths"][&route.path][&method],
            )?;
            let mut matching = models.iter().filter(|(verb, uri, name, _)| {
                *verb == method && *uri == route.path && *name == handler
            });
            let Some((_, _, _, parser)) = matching.next().filter(|_| matching.next().is_none())
            else {
                return Err(Error::internal(format!(
                    "MCP cannot find a typed body for {} {}",
                    route.method, route.path
                )));
            };
            action.body_parser = Some(*parser);
        }
        Ok(catalogue)
    }

    fn build(document: &Value, handlers: &[Handler], handwritten: Vec<Definition>) -> Result<Self> {
        let mut actions = Actions::new();
        let mut cancel = None;
        for definition in handwritten {
            if definition.name == "transfers_cancel_draft" {
                cancel = Some(definition);
            } else {
                add(&mut actions, definition)?;
            }
        }
        let mut reserved: BTreeSet<_> = actions.keys().cloned().collect();
        if let Some(definition) = &cancel {
            reserved.insert(definition.name.clone());
        }

        let paths = document["paths"]
            .as_object()
            .ok_or_else(|| Error::internal("MCP API paths are missing"))?;
        let mut offered = Vec::new();
        let mut count_by_name = BTreeMap::new();
        for (path, operations) in paths {
            let Some(operations) = operations.as_object() else {
                continue;
            };
            for (method, operation) in operations {
                if !matches!(
                    method.as_str(),
                    "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "trace"
                ) {
                    continue;
                }
                let name = handler_name(method, path, operation)?;
                let tags = operation["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>();
                let matching: Vec<_> = handlers
                    .iter()
                    .filter(|(verb, uri, func, _)| *verb == method && *uri == path && *func == name)
                    .collect();
                match classify(path, name, &tags, operation, &matching)? {
                    Classification::Excluded(_) => continue,
                    Classification::Offered { tab, guard } => {
                        *count_by_name.entry(name).or_insert(0) += 1;
                        offered.push((method, path, operation, name, tab, tags[0], guard));
                    }
                }
            }
        }
        for (method, path, operation, function, tab, tag, guard) in offered {
            let name = if count_by_name[function] == 1 && !reserved.contains(function) {
                function.to_owned()
            } else {
                format!("{}_{function}", tag.replace('-', "_"))
            };
            let (schema, route) = route_schema(document, operation, &name, tag, method, path)?;
            if function == "cancel_transfer"
                && route.method == "POST"
                && route.path == "/api/v1/transfers/{transfer_id}/cancel"
                && let Some(definition) = cancel.take()
            {
                register_marked(&mut actions, definition, &route, &schema)?;
            }
            let method = &route.method;
            let summary = operation["summary"]
                .as_str()
                .filter(|text| !text.is_empty())
                .or_else(|| {
                    operation["description"]
                        .as_str()
                        .and_then(|text| text.trim().lines().next())
                });
            let title = sentence(&name);
            let description = format!(
                "{}. {method} {path}",
                summary.unwrap_or(&title).trim_end_matches('.')
            );
            add(
                &mut actions,
                Definition {
                    name,
                    tab: tab.to_owned(),
                    description,
                    permissions: guard.0.iter().map(|key| (*key).to_owned()).collect(),
                    writes: !route.reads(),
                    route: Some(route),
                    related_tabs: Vec::new(),
                    schema,
                },
            )?;
        }
        if cancel.is_some() {
            return Err(Error::internal(
                "MCP transfer cancellation route is missing",
            ));
        }
        Ok(Self { actions })
    }

    pub fn get(&self, name: &str) -> Option<Arc<Action>> {
        self.actions.get(name).cloned()
    }

    fn permitted<'a>(
        &'a self,
        keys: &'a BTreeSet<String>,
        writes: bool,
    ) -> impl Iterator<Item = &'a Action> {
        self.actions
            .values()
            .map(Arc::as_ref)
            .filter(move |action| (!action.writes || writes) && action.permitted(keys))
    }

    pub fn index(&self, keys: &BTreeSet<String>, writes: bool) -> String {
        let mut actions: Vec<_> = self.permitted(keys, writes).collect();
        actions.sort_by_key(|action| (&action.tab, &action.name));
        let mut lines = vec![
            "Firstout actions you can run now. Call find_actions for an action's inputs."
                .to_owned(),
        ];
        let mut previous = "";
        for action in actions {
            if action.tab != previous {
                previous = &action.tab;
                lines.push(format!("\n## {previous}"));
            }
            lines.push(format!(
                "{} ({}): {}",
                action.name,
                action.effect(),
                action.description
            ));
        }
        lines.join("\n")
    }

    pub fn search(
        &self,
        query: &str,
        tab: &str,
        offset: usize,
        keys: &BTreeSet<String>,
        writes: bool,
    ) -> Value {
        let actions = self.permitted(keys, writes);
        if query.trim().is_empty() && tab.trim().is_empty() {
            let domains: BTreeSet<_> = actions
                .map(|action| action.tab.split(" / ").next().unwrap_or(&action.tab))
                .collect();
            return json!({"domains": domains});
        }

        let mut terms = words(query);
        for stop in ["a", "an", "the", "to", "and", "in", "my", "of", "for", "i"] {
            terms.remove(stop);
        }
        for (term, synonym) in [
            ("product", "sku"),
            ("item", "sku"),
            ("close", "lock"),
            ("record", "create"),
            ("raise", "create"),
            ("add", "create"),
            ("new", "create"),
            ("vat", "vat201"),
        ] {
            if terms.contains(term) {
                terms.insert(synonym.into());
            }
        }
        let tab = words(tab);
        let mut ranked = Vec::new();
        for action in actions {
            let areas = std::iter::once(&action.tab)
                .chain(&action.related_tabs)
                .map(|area| words(area))
                .collect::<Vec<_>>();
            if !areas.iter().any(|area| tab.is_subset(area)) {
                continue;
            }
            let name = words(&action.name);
            let mut description = words(&action.description);
            if let Some(route) = &action.route {
                for word in name
                    .iter()
                    .cloned()
                    .chain(words(&format!("{} {}", route.method, route.path)))
                {
                    description.remove(&word);
                }
            }
            let score = 4 * terms.intersection(&name).count()
                + 2 * areas
                    .iter()
                    .map(|area| terms.intersection(area).count())
                    .max()
                    .unwrap_or(0)
                + terms.intersection(&description).count();
            if score > 0 || terms.is_empty() {
                ranked.push((
                    std::cmp::Reverse(score),
                    action.route.is_some(),
                    &action.name,
                    action,
                ));
            }
        }
        ranked.sort_by(|left, right| (&left.0, left.1, left.2).cmp(&(&right.0, right.1, right.2)));
        let page: Vec<_> = ranked
            .iter()
            .skip(offset)
            .take(3)
            .map(|(_, _, _, action)| {
                json!({
                    "name": action.name, "tab": action.tab, "description": action.description,
                    "effect": action.effect(), "inputSchema": action.schema,
                })
            })
            .collect();
        json!({"actions": page, "next_offset": (offset + 3 < ranked.len()).then_some(offset + 3)})
    }
}

fn add(actions: &mut Actions, definition: Definition) -> Result<()> {
    let name = definition.name.clone();
    if actions.contains_key(&name) {
        return Err(Error::internal(format!(
            "Duplicate MCP action name: {name}"
        )));
    }
    actions.insert(name, Arc::new(Action::from_definition(definition)?));
    Ok(())
}

/// A route mark may derive only required UUID arguments. The marked action still
/// calls its own transaction-bound handler, and the existing API route stays offered.
fn register_marked(
    actions: &mut Actions,
    definition: Definition,
    route: &Route,
    schema: &Value,
) -> Result<()> {
    let derived = schema["properties"]
        .as_object()
        .ok_or_else(|| Error::internal("MCP mark has no arguments"))?;
    let fields = definition.schema["properties"]
        .as_object()
        .ok_or_else(|| Error::internal("MCP mark has no declared arguments"))?;
    let all_uuid = derived
        .iter()
        .all(|(name, schema)| schema["format"] == "uuid" && route.path_fields.contains(name));
    let matching_fields =
        derived.len() == fields.len() && derived.keys().all(|name| fields.contains_key(name));
    if !all_uuid || !matching_fields || schema["required"] != definition.schema["required"] {
        return Err(Error::internal(
            "MCP route mark cannot derive these arguments",
        ));
    }
    add(actions, definition)
}

#[derive(PartialEq, Eq)]
enum Classification<'a> {
    Excluded(&'static str),
    Offered { tab: &'a str, guard: Require },
}

fn classify<'a>(
    path: &str,
    name: &str,
    tags: &[&str],
    operation: &Value,
    handlers: &[&Handler],
) -> Result<Classification<'a>> {
    use Classification::{Excluded, Offered};
    for tag in tags {
        match *tag {
            "auth" | "mcp-tokens" | "organisations" | "profile" | "record-workspaces" | "roles"
            | "tenant-signup" | "users" => return Ok(Excluded("identity")),
            "customer-portal" | "health" | "ops-commerce" | "storefront-orders" | "webhooks" => {
                return Ok(Excluded("non-staff"));
            }
            _ => {}
        }
    }
    for (prefix, reason) in [
        ("/api/v1/skus/curated-catalogue", "files"),
        ("/api/v1/skus/{sku_id}/price-preview", "ui-preview"),
        ("/api/v1/home/layout", "ui-preference"),
        ("/api/v1/customers/{customer_id}/portal-", "identity"),
    ] {
        if path.starts_with(prefix) {
            return Ok(Excluded(reason));
        }
    }
    let tab = path
        .strip_prefix(PREFIX)
        .and_then(|rest| match tags {
            [tag] => tab_for(tag, rest.split('/').next().unwrap_or(""), name),
            _ => None,
        })
        .ok_or_else(|| Error::internal(format!("Unclassified MCP route {path}")))?;
    let [metadata] = handlers else {
        return Err(Error::internal(format!(
            "Missing or ambiguous MCP route metadata for {name} {path}"
        )));
    };
    let Some(guard) = metadata.3 else {
        return Ok(Excluded("non-staff"));
    };
    if is_file(operation) {
        return Ok(Excluded("files"));
    }
    let guard = Require::ALL
        .iter()
        .find_map(|(name, requirement)| (*name == guard).then_some(*requirement))
        .filter(|requirement| guard == "STAFF" || !requirement.0.is_empty())
        .ok_or_else(|| {
            Error::internal(format!(
                "MCP cannot derive a permission check for {name} {path}"
            ))
        })?;
    Ok(Offered { tab, guard })
}

fn is_file(operation: &Value) -> bool {
    if operation["requestBody"]["content"]
        .as_object()
        .is_some_and(|content| content.keys().any(|kind| kind != "application/json"))
    {
        return true;
    }
    !operation["responses"].as_object().is_some_and(|responses| {
        responses.iter().any(|(status, reply)| {
            let schema = &reply["content"]["application/json"]["schema"];
            status == "204"
                || (status.starts_with('2')
                    && schema.as_object().is_some_and(|schema| !schema.is_empty()))
        })
    })
}

fn tab_for(tag: &str, segment: &str, name: &str) -> Option<&'static str> {
    if name == "books_ledger" {
        return Some("Books / Overview");
    }
    if matches!(
        name,
        "books_pre_lock" | "vat_period_sources" | "vat201_draft"
    ) {
        return Some("Books / VAT and periods");
    }
    Some(match tag {
        "accounts" | "books-events" | "category-maps" | "journal-imports" | "journals" => {
            "Books / Ledger"
        }
        "adjustments" => "Stock / Adjustments",
        "audit" => "Admin / Audit log",
        "bank-imports" | "bank-rules" => "Books / Bank reconciliation",
        "bills" => "Books / Bills",
        "books-periods" | "vat201" => "Books / VAT and periods",
        "categories" => "Admin / Categories",
        "cost-audit" | "skus" => "Catalogue / Catalogue",
        "credit-notes" => "Books / Credit notes",
        "customers" => "Sales / Customers",
        "deliveries" => "Sales / Deliveries",
        "document-intake" | "proformas" => "Catalogue / Proformas",
        "home" | "search" => "Home",
        "imports" => "Stock / Import",
        "inventory" => "Stock / Stock by bin",
        "invoices" => "Books / Invoices",
        "laybys" => "Sales / Laybys",
        "locations" => "Catalogue / Locations",
        "materials" => "Admin / Materials",
        "payments" => "Books / Payments",
        "picks" => "Warehouse / Picks",
        "price-lists" => "Catalogue / Price lists",
        "purchase-orders" => "Warehouse / Purchase orders",
        "quotes" => "Sales / Quotes",
        "receive" => "Warehouse / Receive",
        "records" => match segment {
            "customers" => "Sales / Customers",
            "history" => "Sales / History",
            "stock" => "Stock / Stock by bin",
            "supplier-prices" | "suppliers" => "Catalogue / Suppliers",
            _ => return None,
        },
        "reorder" => "Stock / Reorder",
        "repeating-invoices" => "Books / Repeating invoices",
        "reports" => "Books / Statements",
        "returns" => "Sales / Returns",
        "sales-orders" => "Sales / Orders",
        "sales-staff" => "Admin / Sales staff",
        "settings" => "Admin / Settings directory",
        "stocktakes" => "Stock / Stocktakes",
        "suppliers" => "Catalogue / Suppliers",
        "till" => "Till",
        "transfers" => "Warehouse / Transfers",
        _ => return None,
    })
}

fn handler_name<'a>(method: &str, path: &str, operation: &'a Value) -> Result<&'a str> {
    let encoded = path.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_', "_");
    let suffix = format!("{encoded}_{method}");
    operation["operationId"]
        .as_str()
        .and_then(|id| id.strip_suffix(&suffix))
        .ok_or_else(|| {
            Error::internal(format!(
                "MCP cannot read the handler name for {method} {path}"
            ))
        })
}

fn route_schema(
    document: &Value,
    operation: &Value,
    name: &str,
    tag: &str,
    method: &str,
    path: &str,
) -> Result<(Value, Route)> {
    let fail = || Error::internal(format!("MCP cannot derive an action for {method} {path}"));
    let mut fields = Map::new();
    let mut required = Vec::new();
    let mut defs = Map::new();
    let mut route = Route {
        method: method.to_ascii_uppercase(),
        path: path.to_owned(),
        path_fields: Vec::new(),
        query_fields: Vec::new(),
    };
    if name.len() > 80 {
        return Err(fail());
    }
    for field in operation["parameters"].as_array().into_iter().flatten() {
        let alias = field["name"].as_str().ok_or_else(fail)?;
        let place = field["in"].as_str().ok_or_else(fail)?;
        if place == "header" && alias.eq_ignore_ascii_case("authorization") {
            continue;
        }
        let mut schema = field["schema"].clone();
        let key = query_name(name, tag, alias);
        match place {
            "path" if schema["format"] == "uuid" || schema["type"] == "integer" => {
                route.path_fields.push(alias.into());
            }
            "query" if !has_properties(document, &schema) => {
                route.query_fields.push((key.to_owned(), alias.to_owned()));
            }
            _ => return Err(fail()),
        }
        if field["required"] == true {
            required.push(alias.to_owned());
        }
        resolve_schema(document, &mut defs, &mut schema)?;
        if fields.insert(alias.into(), schema).is_some() {
            return Err(fail());
        }
    }
    if let Some(body) = operation.get("requestBody") {
        let mut schema = body["content"]["application/json"]["schema"].clone();
        resolve_schema(document, &mut defs, &mut schema)?;
        if fields.insert("body".into(), schema).is_some() {
            return Err(fail());
        }
        if body["required"] == true {
            required.push("body".into());
        }
    }
    let title: String = name
        .split('_')
        .map(sentence)
        .map(|s| s.replace(' ', ""))
        .collect();
    let mut schema = json!({"type": "object", "title": format!("{title}RouteArguments"),
        "properties": fields, "additionalProperties": false});
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    if !defs.is_empty() {
        schema["$defs"] = Value::Object(defs);
    }
    Ok((schema, route))
}

fn has_properties(document: &Value, schema: &Value) -> bool {
    if let Some(target) = schema["$ref"]
        .as_str()
        .and_then(|target| target.strip_prefix('#'))
        && let Some(target) = document.pointer(target)
    {
        return target.get("properties").is_some();
    }
    schema.get("properties").is_some()
}

fn query_name<'a>(action: &str, tag: &str, alias: &'a str) -> &'a str {
    match (tag, action, alias) {
        ("stocktakes", _, "status") => "status_filter",
        ("records", _, "from") => "date_from",
        ("records", _, "to") => "date_to",
        ("accounts", _, "from") | ("reports", "books_ledger" | "books_pre_lock", "from") => "start",
        ("accounts", _, "to") | ("reports", "books_ledger" | "books_pre_lock", "to") => "end",
        ("reports", _, "from") => "from_date",
        ("reports", _, "to") => "to_date",
        _ => alias,
    }
}

fn resolve_schema(
    document: &Value,
    defs: &mut Map<String, Value>,
    schema: &mut Value,
) -> Result<()> {
    match schema {
        Value::Object(fields) => {
            if let Some(reference) = fields.get_mut("$ref") {
                let name = reference
                    .as_str()
                    .and_then(|value| value.strip_prefix("#/components/schemas/"))
                    .ok_or_else(|| {
                        Error::internal("MCP schema reference must name an API component")
                    })?;
                if !defs.contains_key(name) {
                    let mut target = document["components"]["schemas"]
                        .get(name)
                        .cloned()
                        .ok_or_else(|| Error::internal(format!("Unknown MCP API schema {name}")))?;
                    defs.insert(name.to_owned(), Value::Null);
                    resolve_schema(document, defs, &mut target)?;
                    defs.insert(name.to_owned(), target);
                }
                *reference = json!(format!("#/$defs/{name}"));
            }
            for child in fields.values_mut() {
                resolve_schema(document, defs, child)?;
            }
            let object = fields.get("type").is_some_and(|kind| {
                kind == "object"
                    || kind
                        .as_array()
                        .is_some_and(|kinds| kinds.contains(&json!("object")))
            });
            if object && fields.contains_key("properties") {
                fields.insert("additionalProperties".into(), json!(false));
            }
        }
        Value::Array(children) => {
            for child in children {
                resolve_schema(document, defs, child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn sentence(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(chars.map(|ch| if ch == '_' { ' ' } else { ch }))
        .collect()
}

fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.strip_suffix('s').unwrap_or(part).to_owned())
        .collect()
}

fn format_issue(error: jsonschema::ValidationError<'_>) -> Vec<String> {
    let place = error
        .instance_path()
        .as_str()
        .split('/')
        .skip(1)
        .map(|part| part.replace("~1", "/").replace("~0", "~"))
        .collect::<Vec<_>>()
        .join(".");
    let at = |field: &str| {
        if place.is_empty() {
            field.to_owned()
        } else {
            format!("{place}.{field}")
        }
    };
    match error.kind() {
        ValidationErrorKind::AdditionalProperties { unexpected } => unexpected
            .iter()
            .map(|field| format!("{} (extra_forbidden)", at(field)))
            .collect(),
        ValidationErrorKind::Required { property } => vec![format!(
            "{} (missing)",
            at(property.as_str().unwrap_or_default())
        )],
        ValidationErrorKind::Format { format } if format == "uuid" => {
            vec![format!("{place} (uuid_parsing)")]
        }
        ValidationErrorKind::Format { format } if format == "date" => {
            vec![format!("{place} (date_from_datetime_parsing)")]
        }
        ValidationErrorKind::Type { .. } if place == "body" => {
            vec!["body (model_type)".into()]
        }
        other => {
            let code = match other {
                ValidationErrorKind::MinLength { .. } => "string_too_short",
                ValidationErrorKind::MaxLength { .. } => "string_too_long",
                ValidationErrorKind::MinItems { .. } => "too_short",
                ValidationErrorKind::MaxItems { .. } => "too_long",
                ValidationErrorKind::Minimum { .. } => "greater_than_equal",
                ValidationErrorKind::Maximum { .. } => "less_than_equal",
                ValidationErrorKind::ExclusiveMinimum { .. } => "greater_than",
                ValidationErrorKind::ExclusiveMaximum { .. } => "less_than",
                ValidationErrorKind::Enum { .. } => "literal_error",
                _ => "value_error",
            };
            vec![format!("{place} ({code})")]
        }
    }
}

fn coerce_parameter(
    root: &Value,
    schema: &Value,
    value: &mut Value,
    parse: ParameterParser,
) -> Option<String> {
    if let Some(target) = schema["$ref"]
        .as_str()
        .and_then(|target| target.strip_prefix('#'))
        .and_then(|target| root.pointer(target))
    {
        return coerce_parameter(root, target, value, parse);
    }
    if let Some(variants) = schema["anyOf"].as_array() {
        let mut non_null = variants.iter().filter(|item| item["type"] != "null");
        if !value.is_null()
            && let Some(variant) = non_null.next()
            && non_null.next().is_none()
        {
            return coerce_parameter(root, variant, value, parse);
        }
    } else if schema["type"] == "array"
        && let Some(items) = value.as_array_mut()
    {
        // Keep indexed validation errors for list elements in the schema validator.
        for item in items {
            let _ = coerce_parameter(root, &schema["items"], item, parse);
        }
    } else if let Some(result) = parse(schema, value) {
        match result {
            Ok(parsed) => *value = parsed,
            Err(kind) => return Some(kind),
        }
    }
    None
}

fn normalize(root: &Value, schema: &Value, value: &mut Value, defaults: bool) {
    if let Some(target) = schema["$ref"]
        .as_str()
        .and_then(|target| target.strip_prefix('#'))
        && let Some(target) = root.pointer(target)
    {
        normalize(root, target, value, defaults);
        return;
    }
    if let (Some(properties), Some(fields)) =
        (schema["properties"].as_object(), value.as_object_mut())
    {
        for (key, schema) in properties {
            if defaults
                && !fields.contains_key(key)
                && let Some(default) = schema.get("default")
            {
                fields.insert(key.clone(), default.clone());
            }
            if let Some(child) = fields.get_mut(key) {
                normalize(root, schema, child, defaults);
            }
        }
    } else if let Some(items) = value.as_array_mut() {
        for item in items {
            normalize(root, &schema["items"], item, defaults);
        }
    } else if schema["format"] == "uuid"
        && let Some(text) = value.as_str()
        && let Ok(uuid) = uuid::Uuid::parse_str(text)
    {
        *value = json!(uuid);
    } else if let Some(variants) = schema["anyOf"].as_array() {
        for variant in variants {
            if variant["type"] == "null" && value.is_null() {
                break;
            }
            normalize(root, variant, value, defaults);
        }
    }
}

/// JSON Schema cannot apply decimal bounds to a decimal encoded as text. Validate
/// those values before calling the transaction-bound write, and serialize the parsed
/// quantities and amounts the way the legacy operation rows do.
fn normalize_handwritten(name: &str, values: &mut Value) -> Result<(), String> {
    use super::quantity::{Quantity, exact_quantity};
    use rust_decimal::Decimal;

    let (fields, quantity, positive): (&[&str], bool, bool) = match name {
        "transfers_create_draft" => (&["qty"], true, true),
        "transfers_receive" => (&["qty_received"], true, false),
        "journals_create_draft" => (&["debit_zar", "credit_zar"], false, false),
        _ => return Ok(()),
    };
    let Some(lines) = values["lines"].as_array_mut() else {
        return Err("Invalid arguments: lines (list_type)".into());
    };
    for (index, line) in lines.iter_mut().enumerate() {
        for &field in fields {
            let error = |code| format!("Invalid arguments: lines.{index}.{field} ({code})");
            let input = &line[field];
            let encoded = input.to_string();
            let raw = input.as_str().unwrap_or(&encoded);
            let parsed = Decimal::from_str_exact(raw)
                .or_else(|_| Decimal::from_scientific(raw))
                .map_err(|_| error("decimal_parsing"))?;
            if parsed < Decimal::ZERO || (positive && parsed.is_zero()) {
                return Err(error(if positive {
                    "greater_than"
                } else {
                    "greater_than_equal"
                }));
            }
            if quantity {
                let checked = exact_quantity(parsed).map_err(|_| error("decimal_max_digits"))?;
                line[field] = json!(Quantity(checked));
            } else {
                if parsed.normalize().scale() > 2 {
                    return Err(error("decimal_max_places"));
                }
                if parsed >= Decimal::from(1_000_000_000_000_i64) {
                    return Err(error("decimal_whole_digits"));
                }
                line[field] = json!(parsed);
            }
        }
    }
    Ok(())
}

fn handwritten() -> Result<Vec<Definition>> {
    #[derive(serde::Deserialize)]
    struct Handwritten {
        name: String,
        tab: String,
        description: String,
        permissions: Vec<String>,
        effect: String,
        related_tabs: Vec<String>,
        schema: Value,
    }
    let actions: Vec<Handwritten> =
        serde_json::from_str(include_str!("mcp_handwritten.json")).map_err(Error::internal)?;
    Ok(actions
        .into_iter()
        .map(|action| Definition {
            name: action.name,
            tab: action.tab,
            description: action.description,
            permissions: action.permissions,
            writes: action.effect == "write",
            related_tabs: action.related_tabs,
            schema: action.schema,
            route: None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registered() -> Value {
        serde_json::to_value(crate::app::openapi()).unwrap()
    }

    #[test]
    fn test_every_api_operation_is_offered_or_excluded_with_a_reason() {
        let reasons = include_str!("../../tests/it/fixtures/mcp_excluded_operations.txt")
            .lines()
            .filter_map(|line| {
                let (method, rest) = line.split_once(' ')?;
                let (path, reason) = rest.split_once(' ')?;
                (!method.starts_with('#')).then_some(((method.to_ascii_lowercase(), path), reason))
            })
            .collect::<BTreeMap<_, _>>();
        let mut offered = 0;
        for (path, item) in registered()["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                let name = handler_name(method, path, operation).unwrap();
                let tags = operation["tags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|tag| tag.as_str().unwrap())
                    .collect::<Vec<_>>();
                let handlers = HANDLERS
                    .iter()
                    .filter(|(verb, uri, function, _)| {
                        *verb == method && *uri == path && *function == name
                    })
                    .collect::<Vec<_>>();
                let expected = reasons.get(&(method.clone(), path.as_str()));
                match classify(path, name, &tags, operation, &handlers).unwrap() {
                    Classification::Excluded(reason) => {
                        assert_eq!(Some(&reason), expected, "{method} {path}")
                    }
                    Classification::Offered { .. } => {
                        assert_eq!(None, expected, "{method} {path}");
                        offered += 1;
                    }
                }
            }
        }
        assert_eq!(offered, 284);
    }

    #[test]
    fn test_route_action_permissions_are_the_route_dependency_keys() {
        let pin: BTreeMap<_, _> = include_str!("../../tests/route_access.txt")
            .lines()
            .filter(|line| !line.starts_with("role "))
            .filter_map(|line| {
                let (method, rest) = line.split_once(' ')?;
                let (path, access) = rest.split_once(' ')?;
                Some(((method, path), access))
            })
            .collect();
        let catalogue = Catalogue::from_openapi(&registered()).unwrap();
        for action in catalogue.actions.values() {
            if let Some(route) = &action.route {
                let access = pin[&(route.method.as_str(), route.path.as_str())];
                let keys = if access == "staff" {
                    vec![]
                } else {
                    access.split(' ').map(str::to_owned).collect()
                };
                assert_eq!(
                    BTreeSet::from_iter(action.permissions.clone()),
                    BTreeSet::from_iter(keys),
                    "{}",
                    action.name
                );
            } else if action.writes {
                assert!(!action.permissions.is_empty());
            }
        }
        assert_eq!(
            catalogue.get("receive_transfer").unwrap().permissions,
            ["stock.transfer", "till.sell"]
        );
        assert!(
            catalogue
                .get("preview_auto_match")
                .unwrap()
                .permissions
                .is_empty()
        );
    }

    #[test]
    fn test_route_inputs_are_strict_self_contained_schemas_of_the_route_parameters() {
        let catalogue = Catalogue::from_openapi(&registered()).unwrap();
        for action in catalogue.actions.values() {
            jsonschema::draft202012::meta::validate(&action.schema)
                .unwrap_or_else(|error| panic!("{}: {error}", action.name));
            assert_eq!(action.schema["additionalProperties"], false);
            assert!(action.name.len() <= 80);
            assert!(!action.description.contains('\n'));
        }
        let report = catalogue.get("profit_loss").unwrap();
        assert_eq!(
            report
                .validate(&json!({"from":"2026-01-01","to":"2026-01-31"}))
                .unwrap(),
            json!({"from_date":"2026-01-01","to_date":"2026-01-31"})
        );
    }

    fn miniature(tag: &str, path: &str, operation: &str) -> Value {
        let mut document = json!({"paths":{}});
        document["paths"][path]["get"] = json!({
            "operationId":operation, "tags":[tag],
            "responses":{"200":{"content":{"application/json":{"schema":{"type":"integer"}}}}},
        });
        document
    }

    #[test]
    fn test_underivable_or_unclassified_routes_fail_closed() {
        let path = "/api/v1/things/{thing_id}";
        let name = "thing";
        let operation = "thing_api_v1_things__thing_id__get";
        let valid = [("get", path, name, Some("STAFF"))];
        let mut doc = miniature("skus", path, operation);
        doc["paths"][path]["get"]["parameters"] = json!([
            {"in":"path","name":"thing_id","required":true,"schema":{"type":"integer"}}
        ]);
        assert_eq!(
            Catalogue::build(&doc, &valid, Vec::new())
                .unwrap()
                .actions
                .len(),
            1
        );
        assert!(Catalogue::build(&doc, &[], Vec::new()).is_err());
        assert!(Catalogue::build(&doc, &[valid[0], valid[0]], Vec::new()).is_err());
        assert!(Catalogue::build(&doc, &[("get", path, name, Some(""))], Vec::new()).is_err());
        assert!(
            Catalogue::build(&doc, &[("get", path, "other", Some("STAFF"))], Vec::new()).is_err()
        );
        assert!(
            Catalogue::build(&doc, &[("post", path, name, Some("STAFF"))], Vec::new()).is_err()
        );
        assert!(
            Catalogue::build(&miniature("unknown", path, operation), &valid, Vec::new()).is_err()
        );
        let make = |params| {
            let mut doc = doc.clone();
            doc["paths"][path]["get"]["parameters"] = params;
            doc
        };
        let unusable_path = make(
            json!([{"in":"path","name":"thing_id","required":true,"schema":{"type":"string"}}]),
        );
        let custom_header =
            make(json!([{"in":"header","name":"x-who","schema":{"type":"string"}}]));
        let mut collision = make(json!([{"in":"query","name":"body","schema":{"type":"string"}}]));
        collision["paths"][path]["get"]["requestBody"] =
            json!({"content":{"application/json":{"schema":{"type":"object"}}}});
        for bad in [unusable_path, custom_header, collision] {
            assert!(Catalogue::build(&bad, &valid, Vec::new()).is_err());
        }
        let mut pdf = doc.clone();
        pdf["paths"][path]["get"]["responses"] =
            json!({"200":{"content":{"application/pdf":{"schema":{"type":"string"}}}}});
        assert!(
            Catalogue::build(&pdf, &valid, Vec::new())
                .unwrap()
                .actions
                .is_empty()
        );
        let mut upload = doc.clone();
        upload["paths"][path]["get"]["requestBody"] =
            json!({"content":{"multipart/form-data":{"schema":{"type":"object"}}}});
        assert!(
            Catalogue::build(&upload, &valid, Vec::new())
                .unwrap()
                .actions
                .is_empty()
        );
        assert!(
            Catalogue::build(&doc, &[("get", path, name, None)], Vec::new())
                .unwrap()
                .actions
                .is_empty()
        );
    }

    #[test]
    fn test_catalogue_fails_closed() {
        let valid = || {
            handwritten()
                .unwrap()
                .into_iter()
                .find(|action| action.name == "transfers_cancel_draft")
                .unwrap()
        };
        let mut actions = Actions::new();
        let route = Route {
            method: "POST".into(),
            path: "/api/v1/transfers/{transfer_id}/cancel".into(),
            path_fields: vec!["transfer_id".into()],
            query_fields: Vec::new(),
        };
        let schema = json!({"properties":{"transfer_id":{"type":"string","format":"uuid"}},"required":["transfer_id"]});
        let mut body = schema.clone();
        body["properties"]["body"] = json!({"type":"object"});
        assert!(register_marked(&mut actions, valid(), &route, &body).is_err());
        let mut unguarded = valid();
        unguarded.permissions.clear();
        assert!(register_marked(&mut actions, unguarded, &route, &schema).is_err());
        let mut permissive = valid();
        permissive.schema["additionalProperties"] = json!(true);
        assert!(register_marked(&mut actions, permissive, &route, &schema).is_err());
        assert!(actions.is_empty());
        register_marked(&mut actions, valid(), &route, &schema).unwrap();
        assert!(register_marked(&mut actions, valid(), &route, &schema).is_err());
        let action = &actions["transfers_cancel_draft"];
        let transfer_id = uuid::Uuid::new_v4();
        assert_eq!(action.schema["required"], json!(["transfer_id"]));
        assert_eq!(
            action
                .validate(&json!({"transfer_id":transfer_id}))
                .unwrap(),
            json!({"transfer_id":transfer_id})
        );
        assert!(action.route.is_none());
        for malformed in [
            json!({}),
            json!({"transfer_id":"bad"}),
            json!({"transfer_id":transfer_id,"force":true}),
        ] {
            assert!(action.validate(&malformed).is_err());
        }
    }

    #[test]
    fn handwritten_quantity_and_money_bounds_apply_to_decimal_strings() {
        let catalogue = Catalogue::from_openapi(&registered()).unwrap();
        let draft = catalogue.get("transfers_create_draft").unwrap();
        let arguments = |qty| {
            json!({"from_location_id":uuid::Uuid::new_v4(),
            "to_location_id":uuid::Uuid::new_v4(),
            "lines":[{"sku_id":uuid::Uuid::new_v4(),"qty":qty}]})
        };
        for refused in ["-1", "0", "0.00001", "10000000000"] {
            assert!(draft.validate(&arguments(refused)).is_err(), "{refused}");
        }
        let parsed = draft.validate(&arguments("1.2500")).unwrap();
        assert_eq!(parsed["lines"][0]["qty"], json!(1.25));

        let journal = catalogue.get("journals_create_draft").unwrap();
        let amounts = |debit| {
            json!({"entry_date":"2026-01-01","lines":[
                {"account_id":uuid::Uuid::new_v4(),"debit_zar":debit},
                {"account_id":uuid::Uuid::new_v4(),"credit_zar":"1.00"},
            ]})
        };
        for refused in ["-1", "0.001", "1000000000000"] {
            assert!(journal.validate(&amounts(refused)).is_err(), "{refused}");
        }
        let parsed = journal.validate(&amounts("1.00")).unwrap();
        assert_eq!(parsed["lines"][0]["debit_zar"], json!("1.00"));
    }
}
