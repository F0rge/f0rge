//! Home routes and the Pydantic-compatible request contracts.

use std::marker::PhantomData;

use actix_web::{get, put};
use serde_json::{Value, json};
use utoipa::{
    IntoParams, PartialSchema, ToSchema,
    openapi::{
        self,
        path::{Parameter, ParameterIn},
    },
};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Query},
    input::{Fault, FromInput, REQUEST_MODEL, Reader, SchemaRef, ge, le},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::home,
    domain::{
        home::{
            HomeArrivingResponse, HomeBestSellersResponse, HomeBillsResponse, HomeCashResponse,
            HomeLayout, HomeLayoutWidget, HomeLowStockResponse, HomeNeedsOrderingResponse,
            HomeOrdersInProgressResponse, HomeOwedResponse, HomePerformanceResponse,
            HomeRunningLowResponse, HomeRunningLowRule, HomeStockAgeResponse, HomeSummaryResponse,
            RunningLowDays, distinct_widgets,
        },
        permissions::Require,
    },
    input, text_enum,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(home_summary)
        .service(home_arriving)
        .service(home_best_sellers)
        .service(home_bills_to_pay)
        .service(home_cash)
        .service(home_layout)
        .service(save_home_layout)
        .service(home_low_stock)
        .service(home_needs_ordering)
        .service(home_orders_in_progress)
        .service(home_owed)
        .service(home_performance)
        .service(home_running_low)
        .service(home_stock_age);
}

text_enum! {
    enum PerformanceDays: Literal { Week = "7", Month = "30" }
}

impl PerformanceDays {
    fn days(self) -> u64 {
        match self {
            Self::Week => 7,
            Self::Month => 30,
        }
    }
}

text_enum! {
    enum RunningLowQueryDays: Literal { Thirty = "30", Sixty = "60", Ninety = "90", Long = "180" }
}

impl From<RunningLowQueryDays> for RunningLowDays {
    fn from(value: RunningLowQueryDays) -> Self {
        match value {
            RunningLowQueryDays::Thirty => Self::THIRTY,
            RunningLowQueryDays::Sixty => Self::DEFAULT,
            RunningLowQueryDays::Ninety => Self::NINETY,
            RunningLowQueryDays::Long => Self::LONG,
        }
    }
}

input! {
    #[derive(Debug)]
    struct PerformanceQuery {
        days: PerformanceDays = PerformanceDays::Week;
        location_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    struct BestSellersQuery {
        days: PerformanceDays = PerformanceDays::Month;
        location_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    struct LowStockQuery {
        location_id: Option<Uuid> = None;
        offset: i64 = 0, [ge(0), le(2_147_483_647)];
    }
}

input! {
    #[derive(Debug)]
    struct RunningLowQuery {
        max_on_hand: i64 = 2, [ge(0), le(99)];
        days: RunningLowQueryDays = RunningLowQueryDays::Sixty;
        include_do_not_reorder: bool = false;
    }
}

/// The shared input macro describes parameter types. Home also publishes the
/// defaults and bounds that FastAPI includes in these four operations.
struct HomeQueryParams<Q>(PhantomData<Q>);

trait HomeQuery: IntoParams {
    const DEFAULT_DAYS: Option<&'static str> = None;
}

impl HomeQuery for PerformanceQuery {
    const DEFAULT_DAYS: Option<&'static str> = Some("7");
}

impl HomeQuery for BestSellersQuery {
    const DEFAULT_DAYS: Option<&'static str> = Some("30");
}

impl HomeQuery for RunningLowQuery {
    const DEFAULT_DAYS: Option<&'static str> = Some("60");
}

impl HomeQuery for LowStockQuery {}

impl<Q: HomeQuery> IntoParams for HomeQueryParams<Q> {
    fn into_params(place: impl Fn() -> Option<ParameterIn>) -> Vec<Parameter> {
        let mut parameters = Q::into_params(place);
        for parameter in &mut parameters {
            let Some(openapi::RefOr::T(openapi::Schema::Object(schema))) = &mut parameter.schema
            else {
                continue;
            };
            match parameter.name.as_str() {
                "days" => schema.default = Q::DEFAULT_DAYS.map(|days| json!(days)),
                "offset" => {
                    schema.default = Some(json!(0));
                    schema.minimum = Some(0.into());
                    schema.maximum = Some(2_147_483_647.into());
                }
                "max_on_hand" => {
                    schema.default = Some(json!(2));
                    schema.minimum = Some(0.into());
                    schema.maximum = Some(99.into());
                }
                "include_do_not_reorder" => schema.default = Some(json!(false)),
                _ => {}
            }
        }
        parameters
    }
}

impl FromInput for RunningLowDays {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        Self::schema()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let parsed = Self::from_json(value)
            .ok_or_else(|| {
                let expected = "30, 60, 90 or 180";
                Fault::new("literal_error", format!("Input should be {expected}"))
                    .with(json!({"expected": expected}))
            })
            .and_then(rule);
        parsed.map_err(|fault| reader.refuse(value, fault)).ok()
    }
}

impl FromInput for HomeLayoutWidget {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        openapi::Ref::from_schema_name(Self::name()).into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        schemas.push((Self::name().into_owned(), Self::schema()));
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let fields = reader.object(value)?;
        let key = reader.field(value, "key", None, &Ok);
        let size = reader.field(value, "size", None, &Ok);
        reader.forbid_extra(fields, &["key", "size"]);
        rule(Self {
            key: key?,
            size: size?,
        })
        .map_err(|fault| reader.refuse(value, fault))
        .ok()
    }
}

impl FromInput for HomeRunningLowRule {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        openapi::Ref::from_schema_name("HomeRunningLowRule-Input").into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        schemas.push((
            "HomeRunningLowRule-Input".into(),
            optional_request_fields(Self::schema()),
        ));
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let fields = reader.object(value)?;
        let default = Self::default();
        let max_on_hand = reader.field::<i64>(
            value,
            "max_on_hand",
            Some(default.max_on_hand.into()),
            &|max| {
                let max = ge(0)(max)?;
                le(99)(max)
            },
        );
        let days = reader.field(value, "days", Some(default.days), &Ok);
        let include_do_not_reorder = reader.field(
            value,
            "include_do_not_reorder",
            Some(default.include_do_not_reorder),
            &Ok,
        );
        reader.forbid_extra(fields, &["max_on_hand", "days", "include_do_not_reorder"]);
        rule(Self {
            max_on_hand: max_on_hand? as i32,
            days: days?,
            include_do_not_reorder: include_do_not_reorder?,
        })
        .map_err(|fault| reader.refuse(value, fault))
        .ok()
    }
}

struct HomeLayoutInput(HomeLayout);

impl PartialSchema for HomeLayoutInput {
    fn schema() -> SchemaRef {
        let mut schema = optional_request_fields(HomeLayout::schema());
        if let openapi::RefOr::T(openapi::Schema::Object(model)) = &mut schema {
            model
                .properties
                .insert("running_low".into(), HomeRunningLowRule::schema_ref());
        }
        schema
    }
}

impl ToSchema for HomeLayoutInput {
    fn name() -> std::borrow::Cow<'static, str> {
        "HomeLayout-Input".into()
    }

    fn schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        HomeRunningLowRule::collect_schemas(schemas);
        HomeLayoutWidget::collect_schemas(schemas);
    }
}

impl FromInput for HomeLayoutInput {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        openapi::Ref::from_schema_name(Self::name()).into()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let fields = reader.object(value)?;
        type Widgets = Option<Vec<HomeLayoutWidget>>;
        let widgets = if reader.has_too_many::<Widgets>(value, "widgets", Some(12)) {
            None
        } else {
            reader.field::<Widgets>(value, "widgets", Some(None), &each_widget_once)
        };
        let running_low = reader.field(
            value,
            "running_low",
            Some(HomeRunningLowRule::default()),
            &Ok,
        );
        reader.forbid_extra(fields, &["widgets", "running_low"]);
        rule(Self(HomeLayout {
            widgets: widgets?,
            running_low: running_low?,
        }))
        .map_err(|fault| reader.refuse(value, fault))
        .ok()
    }
}

/// The layout response always supplies defaults. Its request schema lets the caller omit them.
fn optional_request_fields(mut schema: SchemaRef) -> SchemaRef {
    if let openapi::RefOr::T(openapi::Schema::Object(model)) = &mut schema {
        model.required.clear();
        model.extensions = Some(
            openapi::extensions::ExtensionsBuilder::new()
                .add(REQUEST_MODEL, true)
                .build(),
        );
    }
    schema
}

fn each_widget_once(widgets: Vec<HomeLayoutWidget>) -> Result<Vec<HomeLayoutWidget>, Fault> {
    if !distinct_widgets(&widgets) {
        return Err(Fault::value_error("Each widget can be on the page once"));
    }
    Ok(widgets)
}

#[utoipa::path(tag = "home", params(HomeQueryParams<PerformanceQuery>), responses((status = 200, body = HomePerformanceResponse)))]
#[get("/api/v1/home/performance")]
async fn home_performance(staff: Staff, query: Query<PerformanceQuery>) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::HOME_PERFORMANCE, query, |tx, query| {
            home::performance(tx, query.days.days(), query.location_id)
        })
        .await?)
}

#[utoipa::path(tag = "home", params(HomeQueryParams<LowStockQuery>), responses((status = 200, body = HomeLowStockResponse)))]
#[get("/api/v1/home/low-stock")]
async fn home_low_stock(staff: Staff, query: Query<LowStockQuery>) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::HOME_PERFORMANCE, query, |tx, query| {
            home::low_stock(tx, query.location_id, query.offset)
        })
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeLayout)))]
#[get("/api/v1/home/layout")]
async fn home_layout(staff: Staff) -> Reply {
    ok(staff.run(Require::STAFF, (), home::layout).await?)
}

#[utoipa::path(tag = "home", request_body = HomeLayoutInput, responses((status = 200, body = HomeLayout)))]
#[put("/api/v1/home/layout")]
async fn save_home_layout(staff: Staff, body: Json<HomeLayoutInput>) -> Reply {
    ok(staff
        .run(Require::STAFF, body, |tx, HomeLayoutInput(layout)| {
            home::save_layout(tx, layout)
        })
        .await?)
}

#[utoipa::path(tag = "home", params(HomeQueryParams<BestSellersQuery>), responses((status = 200, body = HomeBestSellersResponse)))]
#[get("/api/v1/home/best-sellers")]
async fn home_best_sellers(staff: Staff, query: Query<BestSellersQuery>) -> Reply {
    ok(staff
        .run(Require::HOME_PERFORMANCE, query, |tx, query| {
            home::best_sellers(tx, query.days.days(), query.location_id)
        })
        .await?)
}

#[utoipa::path(tag = "home", params(HomeQueryParams<RunningLowQuery>), responses((status = 200, body = HomeRunningLowResponse)))]
#[get("/api/v1/home/running-low")]
async fn home_running_low(staff: Staff, query: Query<RunningLowQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            home::running_low(
                tx,
                HomeRunningLowRule {
                    max_on_hand: query.max_on_hand as i32,
                    days: query.days.into(),
                    include_do_not_reorder: query.include_do_not_reorder,
                },
            )
        })
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeSummaryResponse)))]
#[get("/api/v1/home")]
async fn home_summary(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| home::summary(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeArrivingResponse)))]
#[get("/api/v1/home/arriving")]
async fn home_arriving(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| home::arriving(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeBillsResponse)))]
#[get("/api/v1/home/bills-to-pay")]
async fn home_bills_to_pay(staff: Staff) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (), |tx, ()| home::bills(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeCashResponse)))]
#[get("/api/v1/home/cash")]
async fn home_cash(staff: Staff) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (), |tx, ()| home::cash(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeNeedsOrderingResponse)))]
#[get("/api/v1/home/needs-ordering")]
async fn home_needs_ordering(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| home::needs_ordering(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeOrdersInProgressResponse)))]
#[get("/api/v1/home/orders-in-progress")]
async fn home_orders_in_progress(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| home::orders_in_progress(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeOwedResponse)))]
#[get("/api/v1/home/owed")]
async fn home_owed(staff: Staff) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (), |tx, ()| home::owed(tx))
        .await?)
}

#[utoipa::path(tag = "home", responses((status = 200, body = HomeStockAgeResponse)))]
#[get("/api/v1/home/stock-age")]
async fn home_stock_age(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| home::stock_age(tx))
        .await?)
}
