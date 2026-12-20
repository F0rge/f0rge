//! HTTP contract for firstout's record workspace.

pub mod responses;

use std::collections::BTreeMap;

use actix_web::post;
use serde::Serialize;
use serde_json::Value;
use utoipa::openapi;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    accounts::AccountUpdate,
    customers::{CustomerCrmResponse, CustomerCrmUpdate},
    extract::{Json, Path},
    input::{Fault, FromInput, Reader, SchemaRef, ge, le, max_length, min_length},
    locations::LocationUpdate,
    price_lists::{PriceListResponse, PriceListUpdate},
    repeating_invoices::RepeatingInvoiceUpdate,
    reply::{Reply, ok},
    session::Staff,
    suppliers::{SupplierResponse, SupplierUpdate},
    users::UserResponse,
};
use crate::{
    application::record_workspace::{self as workspace, Edit, Execution, FailedRecord, Render},
    domain::{
        error::{Error, Result},
        locations::LocationChange,
        permissions::Require,
        record_workspace::*,
        suppliers::SupplierChange,
    },
    input,
};

use responses::WorkspaceQueryResponse;

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(query_records)
        .service(preflight_records)
        .service(execute_records);
}

input! {
    #[derive(Debug)]
    pub struct WorkspaceFilter {
        pub field: String, [min_length(1), max_length(64)];
        pub operator: Operator;
        pub value: FilterValue = FilterValue(Value::Null);
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct WorkspaceSort {
        pub field: String, [min_length(1), max_length(64)];
        pub direction: Direction = Direction::Asc;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct WorkspaceQuery {
        pub q: String = String::new(), [max_length(256)];
        pub lifecycle: Lifecycle = Lifecycle::Active;
        pub r#match: Match = Match::All;
        pub filters: Vec<WorkspaceFilter> = Vec::new() => factory, [max_length(20)];
        pub sort: Option<WorkspaceSort> = None;
        pub limit: i64 = 25, [ge(1), le(100)];
        pub offset: i64 = 0, [ge(0)];
        pub projection: Option<Projection> = None;
        pub include_items: bool = true;
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct WorkspacePreflight {
        pub action: WorkspaceAction;
        pub ids: Vec<Uuid> = Vec::new() => factory, [max_length(500)];
        pub selection_token: Option<String> = None, [max_length(131072)];
        pub excluded_ids: Vec<Uuid> = Vec::new() => factory, [max_length(500)];
        pub revisions: RevisionMap = RevisionMap::default();
        pub patch: JsonPatch = JsonPatch::default();
    }
    strict
    check selection_is_unambiguous
}

input! {
    #[derive(Debug)]
    pub struct WorkspaceExecute {
        pub preflight_token: String, [min_length(1), max_length(262144)];
        pub request_id: Uuid;
    }
    strict
}

fn selection_is_unambiguous(body: &WorkspacePreflight) -> std::result::Result<(), Fault> {
    let token = body
        .selection_token
        .as_ref()
        .is_some_and(|text| !text.is_empty());
    let reason = match (
        body.ids.is_empty(),
        token,
        body.action,
        body.patch.0.is_empty(),
    ) {
        (empty, token, _, _) if empty != token => {
            "Choose explicit record IDs or an all-matching selection"
        }
        (_, false, _, _) if !body.excluded_ids.is_empty() => {
            "Exclusions require an all-matching selection"
        }
        (_, _, WorkspaceAction::Edit, true) => "Choose at least one field to change",
        (_, _, action, false) if action != WorkspaceAction::Edit => {
            "Only editing accepts field changes"
        }
        _ => return Ok(()),
    };
    Err(Fault::value_error(reason))
}

#[derive(Debug)]
pub struct FilterValue(Value);

impl FromInput for FilterValue {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        let mut schema = openapi::schema::AnyOfBuilder::new();
        for kind in [
            openapi::Type::String,
            openapi::Type::Integer,
            openapi::Type::Number,
            openapi::Type::Boolean,
            openapi::Type::Null,
        ] {
            schema = schema.item(openapi::ObjectBuilder::new().schema_type(kind));
        }
        schema.into()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        if value.is_object() || value.is_array() {
            reader.within("str", |reader| String::read(value, reader, &Ok));
            reader.within("int", |reader| i64::read(value, reader, &Ok));
            reader.within("float", |reader| f64::read(value, reader, &Ok));
            reader.within("bool", |reader| bool::read(value, reader, &Ok));
            return None;
        }
        match rule(Self(value.clone())) {
            Ok(valid) => Some(valid),
            Err(fault) => {
                reader.refuse(value, fault);
                None
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct RevisionMap(Revisions);

impl FromInput for RevisionMap {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        map_schema(String::schema_ref())
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        let fields = Fields::read(value, reader, &Ok)?;
        let items: Vec<_> = fields
            .iter()
            .map(|(key, item)| {
                reader
                    .within(key.as_str(), |reader| String::read(item, reader, &Ok))
                    .map(|value| (key.clone(), value))
            })
            .collect();
        let parsed = items.into_iter().collect::<Option<BTreeMap<_, _>>>()?;
        match rule(Self(parsed)) {
            Ok(valid) => Some(valid),
            Err(fault) => {
                reader.refuse(value, fault);
                None
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct JsonPatch(Fields);

impl FromInput for JsonPatch {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        map_schema(openapi::Ref::from_schema_name("JsonValue").into())
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        schemas.push(("JsonValue".into(), Value::schema_ref()));
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        Fields::read(value, reader, &|fields| {
            rule(Self(fields)).map(|patch| patch.0)
        })
        .map(Self)
    }
}

fn map_schema(value: SchemaRef) -> SchemaRef {
    openapi::ObjectBuilder::new()
        .schema_type(openapi::Type::Object)
        .additional_properties(Some(openapi::schema::AdditionalProperties::RefOr(value)))
        .into()
}

#[utoipa::path(
    tag = "record-workspaces",
    params(("resource" = inline(WorkspaceResource), Path)),
    request_body = WorkspaceQuery,
    responses((status = 200, body = WorkspaceQueryResponse))
)]
#[post("/api/v1/record-workspaces/{resource}/query")]
async fn query_records(
    staff: Staff,
    resource: Path<WorkspaceResource>,
    body: Json<WorkspaceQuery>,
) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::STAFF, (resource, body), |tx, (resource, body)| {
            workspace::query(
                tx,
                resource,
                Query {
                    q: body.q,
                    lifecycle: body.lifecycle,
                    matching: body.r#match,
                    filters: body
                        .filters
                        .into_iter()
                        .map(|filter| Filter {
                            field: filter.field,
                            operator: filter.operator,
                            value: filter.value.0,
                        })
                        .collect(),
                    sort: body.sort.map(|sort| Sort {
                        field: sort.field,
                        direction: sort.direction,
                    }),
                    limit: body.limit as usize,
                    offset: usize::try_from(body.offset).unwrap_or(usize::MAX),
                    projection: body.projection,
                    include_items: body.include_items,
                },
                &RENDER,
            )
        })
        .await?)
}

#[utoipa::path(
    tag = "record-workspaces",
    params(("resource" = inline(WorkspaceResource), Path)),
    request_body = WorkspacePreflight,
    responses((status = 200, body = WorkspacePreflightResponse))
)]
#[post("/api/v1/record-workspaces/{resource}/preflight")]
async fn preflight_records(
    staff: Staff,
    resource: Path<WorkspaceResource>,
    body: Json<WorkspacePreflight>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (resource, body), |tx, (resource, body)| {
            workspace::preflight(
                tx,
                resource,
                Preflight {
                    action: body.action,
                    ids: body.ids,
                    selection_token: body.selection_token,
                    excluded_ids: body.excluded_ids,
                    revisions: body.revisions.0,
                    patch: body.patch.0,
                },
                &RENDER,
                decode_edit,
            )
        })
        .await?)
}

#[utoipa::path(
    tag = "record-workspaces",
    params(("resource" = inline(WorkspaceResource), Path)),
    request_body = WorkspaceExecute,
    responses((status = 200, body = WorkspaceExecuteResponse))
)]
#[post("/api/v1/record-workspaces/{resource}/execute")]
async fn execute_records(
    staff: Staff,
    resource: Path<WorkspaceResource>,
    body: Json<WorkspaceExecute>,
) -> Reply {
    ok(staff
        .run_steps(
            Require::STAFF,
            (resource, body),
            |steps, (resource, body)| {
                let execution = steps.tx(|tx| {
                    Execution::start(
                        tx,
                        resource,
                        &body.preflight_token,
                        body.request_id,
                        decode_edit,
                    )
                })?;
                for &id in &execution.ids {
                    let mut label = "Unavailable record".to_owned();
                    let step = steps.tx(|tx| execution.apply(tx, id, &RENDER, &mut label));
                    if let Err(error) = step {
                        steps.tx(|tx| execution.recover(tx, FailedRecord { id, label, error }))?;
                    }
                }
                steps.tx(|tx| execution.finish(tx))
            },
        )
        .await?)
}

const RENDER: Render = Render {
    customer: |record| workspace::serialize(CustomerCrmResponse::from(record)),
    supplier: |record| workspace::serialize(SupplierResponse::from(record)),
    price_list: |record| workspace::serialize(PriceListResponse::from(record)),
    user: |record| workspace::serialize(UserResponse::from(record)),
};

fn parse<T: FromInput<Inner = T>>(patch: &Fields) -> Result<T> {
    let mut reader = Reader::default();
    let result = T::read(&Value::Object(patch.clone()), &mut reader, &Ok);
    reader.finish(result)
}

fn set(patch: &mut Fields, name: &str, value: impl Serialize) -> Result<()> {
    if let Some(field) = patch.get_mut(name) {
        *field = serde_json::to_value(value).map_err(Error::internal)?;
    }
    Ok(())
}

fn decode_edit(resource: WorkspaceResource, mut patch: Fields) -> Result<(Fields, Edit)> {
    let edit = match resource {
        WorkspaceResource::Customers => {
            let change: crate::domain::customers::CustomerChange =
                parse::<CustomerCrmUpdate>(&patch)?.into();
            set(
                &mut patch,
                "price_classification",
                change.price_classification,
            )?;
            set(&mut patch, "credit_limit", change.credit_limit)?;
            set(&mut patch, "on_hold", change.on_hold)?;
            set(&mut patch, "payment_terms_days", change.payment_terms_days)?;
            set(&mut patch, "price_list_id", change.price_list_id)?;
            Edit::Customer(change)
        }
        WorkspaceResource::Suppliers => {
            let body = parse::<SupplierUpdate>(&patch)?;
            Edit::Supplier(SupplierChange {
                name: body.name.into_option(),
                default_currency: body.default_currency.into_option(),
                vat_number: body.vat_number.into_option(),
                address: body.address.into_option(),
            })
        }
        WorkspaceResource::PriceLists => Edit::PriceList(parse::<PriceListUpdate>(&patch)?.name),
        WorkspaceResource::Locations => {
            let body = parse::<LocationUpdate>(&patch)?;
            Edit::Location(LocationChange {
                name: body.name,
                is_archived: body.is_archived,
            })
        }
        WorkspaceResource::Accounts => {
            let change: crate::domain::accounts::AccountChange =
                parse::<AccountUpdate>(&patch)?.into();
            set(&mut patch, "tax_treatment", change.tax_treatment)?;
            set(&mut patch, "is_bank", change.is_bank)?;
            Edit::Account(change)
        }
        WorkspaceResource::RepeatingInvoices => {
            let change: crate::domain::repeating_invoices::RepeatingInvoiceChange =
                parse::<RepeatingInvoiceUpdate>(&patch)?.into();
            set(&mut patch, "next_date", change.next_date)?;
            set(&mut patch, "day_of_month", change.day_of_month)?;
            Edit::RepeatingInvoice(Box::new(change))
        }
        _ => {
            return Err(Error::validation(
                "This action is not supported for these records",
            ));
        }
    };
    Ok((patch, edit))
}
