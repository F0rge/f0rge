# Rust conventions for the Firstout backend

The Rust API was ported from Python. The [recovery runbook](../db/README.md#going-back-to-python)
identifies the approved Python-era release. Use **locations** as the small worked example and
**roles** for locking and delegation rules.

## Layers

| Layer | Holds | May use |
|---|---|---|
| `src/api/<domain>.rs` | Routes, request and response models | `application`, `domain` |
| `src/application/<domain>.rs` | Use cases: plain functions taking `&mut Tx<'_>` | `domain`, `infrastructure::db`, ports |
| `src/domain/<domain>.rs` | Types and rules. Pure, with unit tests | nothing else |
| `src/infrastructure/db/<domain>.rs` | Row structs and queries taking `&mut PgConnection` | `domain` |
| `src/infrastructure/*.rs` | Adapters for `application/ports.rs` | `domain`, ports |

`tests/it/architecture.rs` fails on a forbidden import. Domain code gets the time, new IDs
and settings as arguments.

One request, from `src/api/locations.rs`:

```rust
#[utoipa::path(tag = "locations", responses((status = 201, body = LocationResponse)))]
#[post("/api/v1/locations")]
async fn create_location(staff: Staff, body: Json<LocationCreate>) -> Reply {
    let location = staff
        .run(Require::LOCATION_MUTATE, body, |tx, new| locations::create(tx, &new.name, new.r#type))
        .await?;
    created(LocationResponse::from(location))
}
```

`run` does everything in one transaction on a blocking thread, in FastAPI's order: session,
business, browser tab, permission, **then** input validation, then the closure. It commits
on `Ok` and rolls back on `Err`.

## Adding a domain

1. `tests/it/<domain>.rs`: the tests. Add `mod <domain>;` to `tests/it/main.rs`. Watch them fail.
2. `src/domain/<domain>.rs`: types and rules. Add it to `domain/mod.rs`.
3. `src/infrastructure/db/<domain>.rs`: queries. Add it to `db/mod.rs`. New text enums go into the `text_columns!` list in `db/types.rs`.
4. `src/application/<domain>.rs`: use cases. Add it to `application/mod.rs`.
5. `src/api/<domain>.rs` with `pub fn configure`. Add `pub mod` **and** `.configure(...)` to `api/mod.rs`.
6. A startup step goes into the one list in `application/startup.rs`.
7. `npx nx run firstout-backend:openapi`, then `npm run codegen:api` in `apps/firstout/frontend`.

`tests/it/LEDGER.csv` says where each test of the Python API went; it needs no new rows.
Lists hold one sorted entry per line so branches merge cleanly. A path with a fixed segment
(`/accounts/options`) must be registered before one with a parameter (`/accounts/{id}`).

## Requests

Name the handler function and path parameters as Python does: the operation ID and the
422 locations come from them.

```rust
input! {
    #[derive(Debug)]
    pub struct UserUpdate {
        pub display_name: Patch<String>;                                    // model_fields_set
        pub role: Option<String> = None, [min_length(1), max_length(32)];   // Field(default=None, ...)
        pub is_disabled: Option<bool> = None;
    }
    strict                    // extra="forbid"
    // check my_function      // @model_validator(mode="after"): fn(&Self) -> Result<(), Fault>
}
```

The macro (`src/api/input.rs`) generates the struct, the validation and the OpenAPI schema.
Messages, types and locations match Pydantic; `tests/it/fixtures/pydantic_golden.json` proves it.

- Without `= value` a field is required, also an `Option`, as in Pydantic.
- `[rule, ...]` are functions from `api::input` (`ge gt le lt min_length max_length digits strip`) or your own `fn(T) -> Result<T, Fault>`. A Python `raise ValueError("x")` is `Err(Fault::value_error("x"))`. Put `digits` before bounds and `strip()` first. `Quantity` checks `numeric(14, 4)` itself.
- The common length, bound, and `matches_pattern` rules also describe the request schema. Decimal and quantity inputs accept numbers and decimal strings. The generator uses `digits` and the built-in `Quantity` limits to describe decimal strings and numeric increments. The decoder applies precision and bounds to either representation and also reads scientific notation. Use `strict` for Python's `extra="forbid"` in runtime validation and in the schema.
- `check` runs only when every field was accepted and, with `strict`, nothing undeclared was sent.
- A Python `int` with an upper bound may be `i32`. Without one use `i64`, and narrow it where the value is stored (`i32::try_from(qty).map_err(Error::internal)?`), so that a 404 or a 409 still comes first. A number that the Rust type cannot hold is judged by the field's bounds first and then refused with `int_parsing_size`, or `decimal_parsing` for a `Decimal`.
- `src/api/input/scalars.rs` reads numbers, IDs and dates. It follows the sources of pydantic-core 2.46.5, speedate 0.17.0 and uuid 1.23.0. Add a case to the golden file before changing it.
- Types: `String bool i32 i64 StrictInt f64 Decimal Quantity Uuid NaiveDate DateInput Email`, `Vec<T>`, `Option<T>`, other `input!` structs, `text_enum!` enums, `Map<String, Value>`, `Value`.
- A field that is `Literal["a", "b"]` in Python, not an `Enum` class, is `text_enum! { pub enum Name: Literal { .. } }`: the 422 says `literal_error` and the document has no schema with that name. A contract test finds a forgotten one.
- A Python name that is a Rust keyword: `r#type`.
- The macro is optional. `Json<Plain<T>>` takes an ordinary `serde::Deserialize` struct with a `validate` function (trait `Validate`), but reports only serde's first error, at the body.

Extractors are `Json<T>`, `Path<Uuid>` or `Path<(Uuid, Uuid)>`, `Query<T>`, `Form<T>`,
`Option<Json<T>>`, `()`. Pass several as a tuple in the order path, query, body. `Form<T>`
gives `(T, Uploads)`. Declare file arguments as required scalars, optional scalars, or required lists in `impl FormFields for T`. `Uploads::take` selects the last part for a scalar. `Uploads::take_all` keeps list order.
For `Depends(get_page_params)` use `Query<PageQuery>`, beside your own `Query<...>`.

The pinned FastAPI decodes JSON only for `application/json` or `application/*+json`.
Send one of those media types with a JSON request body.

The OpenAPI export adds the shared 422 response to validated routes, including routes whose only
inputs come from hidden authentication dependencies. Use
`extensions(("x-firstout-no-validation" = json!(true)))` in the `utoipa::path` annotation only
when the route has no validated parameters, body or dependencies. Keep 422 on authenticated
raw-body routes with validated dependencies. The export removes the internal marker. Malformed
transport or form bodies can still produce parser 400s.

Who is calling:

| Python dependency | Rust extractor |
|---|---|
| `require_x`, `get_current_user_id` | `Staff`, `.run(Require::X, ...)`, `Require::STAFF` |
| `request_read_snapshot` | `staff.snapshot().run(...)` |
| `get_portal_principal` | `Portal`, then `tx.portal()` |
| `get_portal_session`, `get_signup_identity` | `Account`, `account.on_main_host()` for signup |
| none, webhooks, machine tokens | `Public`; check the token inside `work` with `constant_time_eq` |
| `mcp_actor(...)` | `app::InProcess::call_as(actor, request)` |

## Responses

- Response structs derive `Serialize, ToSchema` and have the Pydantic class name. Build them with `From<DomainType>`. A read model that is already the response (a report, a list row) is declared once in `domain` with both derives and returned as it is.
- `ok(body)`, `created(body)`, `no_content()` from `api::reply`. For files build an `HttpResponse`.
- A paged list is `domain::page::Page<T>`; its schema is named `Page_T_` like Pydantic's.
- Do not annotate `required`: the document marks every response field required, as FastAPI does.

| Value | JSON | Rust type |
|---|---|---|
| Money (`Decimal`) | string, keeps the column's scale: `"100.00"` | `Decimal` |
| `Quantity`, `QuantityTotal` | number | `Quantity` |
| `timestamp` column, `utcnow()` | `2026-01-01T10:00:00`, six fraction digits or none, no offset | `Timestamp` |
| `timestamptz` column | the same with `Z` | `UtcTimestamp` |
| date | `2026-01-01` | `NaiveDate` |
| `None` | `null`, key present. Only omit a key where Python does (`exclude_none`, opt-in keys) | `Option<T>` |

Never put a raw chrono datetime in a response: its fraction has 3, 6 or 9 digits.

## Transactions

`Tx` is the transaction plus who is acting. Pass `tx` where a repository wants
`&mut PgConnection`; for a raw Diesel call write `&mut **tx`.

| Call | Python |
|---|---|
| `tx.now()`, `tx.today()` | `datetime.utcnow()`, `shop_today()` |
| `tx.may(KEY)` | `PermissionService.has_permission` for the caller, no query |
| `tx.staff()?`, `tx.user_id()?`, `tx.team_id()?` | `staff_identity_ctx`, `current_tenant_id()` |
| `tx.config()`, `tx.ports()` | `settings`, adapters |
| `tx.savepoint(\|tx\| ...)` | `begin_nested()` |
| `tx.unit_of_work(\|tx\| ...).on_integrity(\|\| Error::conflict("..."))` | `try: async with unit_of_work ... except IntegrityError` |
| `tx.recover_integrity(work, \|tx, violation\| ...)` | the same, then a query that finds the reason |

**The default is one transaction per request.** Where Python commits more than once and that
is visible, use `staff.run_steps(require, input, |steps, input| ...)`: each `steps.tx(...)`
commits on its own, and external calls can go between them. Several `unit_of_work` blocks in
a row with nothing in between are one transaction here.

127 tenant foreign keys are deferred: they fail at the commit, after your code returned.
`unit_of_work` and `recover_integrity` check them early, so put `on_integrity` on those, not
on a single insert, wherever Python catches `IntegrityError`.

Ports are synchronous. Calling Clerk while holding a row lock is allowed where Python does it.

## Errors

`domain::error::Error`; `?` works on Diesel results.

| Python | Rust | Status |
|---|---|---|
| `ValidationError("x")` | `Error::validation("x")` | 400 |
| `UnauthorizedError`, `ForbiddenError` | `Error::unauthorized`, `Error::forbidden` | 401, 403 |
| `NotFoundError`, `found(row, "x")` | `Error::not_found("x")`, `row.found("x")?` | 404 |
| `ConflictError("x")` | `Error::conflict("x")` | 409 |
| an error with `payload` | `Error::coded_conflict(code, message)` or `Error::conflict(json!({...}))` | 409 |
| `field_errors([("rows.0.sku_id", "x")])` | `Error::fields([("rows.0.sku_id", "x".into())])` | 422 |
| `ExternalServiceError`, `RateLimitedError`, unconfigured | `Error::external`, `Error::rate_limited`, `Error::unavailable` | 502, 429, 503 |
| any other exception | `Error::Internal` | 500, generic text, failure class logged |

Use the typed internal cause for recovery. Driver messages, details, hints and SQL can contain
request data. The HTTP boundary and connection pool emit only an allowlisted failure class.

Permission names: `domain::permissions`. After
`directory::lock_team`, check authority again with `application::permissions`, never with `tx.may`.

## Queries

- Diesel query builder, or `sql_query` with bound parameters. Never format values into SQL.
- Row-level security limits every tenant table. **`users`, `memberships` and `teams` have no policy**: always filter by business. `portal_access` and `portal_invitations` use `organisation_id`.
- `team_id` is filled in by the database from the active business, except on `users`, `memberships`, `team_settings`, `document_sequences` and `tenant_invitations`: insert it there.
- Make IDs with `Uuid::new_v4()` and set `created_at` and `updated_at` from `tx.now()`. Column defaults often do not exist.
- **Update only the columns the use case changed**: next section.
- Locks: `with_for_update()` is `.for_update()`, `read=True` is `.for_share()`, `key_share=True` is `.for_no_key_update()`.
- Load children with one `eq_any(ids)` query, as `db/roles.rs::with_permissions` does. Guards count queries.
- `customers.phone_national` is generated: never insert or update it.

### Updating a row

**An UPDATE sets only the columns this use case changed, plus `updated_at`.** Never write back
a whole row read earlier. Between your read and your write another request can commit, and you
would undo it: a saved profile gave a demoted colleague the owner role back. SQLAlchemy sends
only the changed columns, so Python does not have this fault.

When the use case knows the column, write just that one:

```rust
diesel::update(accounts::table.find(id))
    .set((accounts::is_bank.eq(true), accounts::updated_at.eq(now)))
```

When an edit may change several, keep the row as read and compare. From
`application/locations.rs::update` and `db/locations.rs::save`:

```rust
let before = locations::by_id(tx, team_id, id)?.found("Location not found")?;
let mut location = before.clone();
// ... change `location` ...
if location == before {
    return Ok(location);          // SQLAlchemy sends no UPDATE either
}
locations::save(tx, &before, &location, now)?;

// db/locations.rs
diesel::update(locations::table.find(location.id))
    .set((
        (before.name != location.name).then(|| locations::name.eq(&location.name)),
        (before.archived_at != location.archived_at)
            .then(|| locations::archived_at.eq(location.archived_at)),   // can set NULL
        locations::updated_at.eq(now),                                   // always, bulk updates too
    ))
    .returning(LocationRow::as_returning())
```

Diesel leaves a column out when its entry in `.set((...))` is `None`. A struct with
`#[derive(AsChangeset)]` and `Option` fields does the same, but a nullable column then needs
`Option<Option<T>>`: the outer `None` leaves it alone, `Some(None)` writes NULL.

**This does not protect a value computed from the old one**: a balance, a quantity on hand, a
status that decides what is allowed. There, lock the row before you read it (`for_update`,
`lock_team`, an advisory lock), and compute from the row read under the lock.

Answer with the row as it is after the save (`returning`, or read it again), as Python's
`commit_refresh` does. Test an overtaken edit with `app.overtake(sql, request)`, as
`tests/it/security_foundation.rs` does.

## Tests

One binary, `tests/it`. Each test has its own database, cloned from a migrated and seeded
template in about 0.1 s, and connects as a role that owns nothing, so isolation is real.

```bash
cd apps/firstout/backend        # .cargo/config.toml finds libpq only from here
cargo test --test it locations::           # one file
cargo test --test it test_rename_location  # one test
cargo test --lib                           # unit tests
FIRSTOUT_CONTRACT_REPORT=1 cargo test --test it contract -- --nocapture   # what is missing
```

The harness starts a `postgres:18` container named `firstout-rs-test-pg` and keeps it, unless
`FIRSTOUT_TEST_DATABASE_URL` names another disposable server. `FIRSTOUT_TEST_LANE` prefixes the
database names when several checkouts share one. The tests must not run as root: one relies on a
folder it may not write to.

| Python (`tests/conftest.py`) | Rust |
|---|---|
| `async_client` | `let app = TestApp::new().await; app.anonymous()` |
| `owner_client` | `app.owner().await` |
| `authenticate_as(client, email)` | `app.sign_in(email).await`; unchecked: `app.client_for(email)` |
| `create_test_staff(...)` | `app.create_staff(email, role)` returns the ID |
| `sign_in_staff(client, email, role)` | `app.staff(email, role).await` returns a client |
| `_login(client, "warehouse@example.com", ...)` | `app.sign_in("warehouse@example.com").await`. Also `till@`, `books@`, `buyer@` |
| `signed_clerk_token(sub, org_id=, org_slug=, **claims)` | `Token::new(sub).organisation(id, slug).claim(name, value).sign()`; for a colleague `app.token_for(email)` |
| `legacy_staff_token` | `Token::new(..).sign_with_secret()` |
| `async_db` reads and set-up | `app.rows(sql, &[..])`, `app.value(..)`, `app.sql(..)`: superuser, every business. `$1` is text, so cast: `$1::uuid` |
| calling a service directly | `app.tx(\|tx\| use_case(tx, ..))`, committed, as the home business |
| `monkeypatch.setattr(settings, "x", v)` | `TestApp::with_config(\|c\| c.x = v).await`; half-way: `app.reconfigured(..)` |
| `clerk_test_verification` | always on |
| `patch_storage_dir`, storage mocks | `app.fakes().storage`: real files in a folder of its own, with `calls()` |
| `dependency_overrides[get_clerk_api]` | `app.fakes().clerk`: `records()`, `calls()`, `fail_next(..)` |
| document model mocks | `app.fakes().documents.answer(json_text)` |
| patched `shop_today`, `utcnow` | `app.fakes().clock.freeze("2026-01-31T10:00:00Z")`, `.advance(..)` |
| `mcp_actor(user, org, team)` | `app.anonymous().acting_as(app.mcp_actor(email))` |
| two sessions in a fixed order | `app.overtake("UPDATE ...", client.patch(..)).await` |
| `independent_request_sessions` | not needed: every request has its own transaction |
| `second_postgres_url`, migrated database | `TestApp::unseeded(\|_\| {}).await` |
| `tenant_database` (two businesses) | `app.add_team("slug")`, `app.state().tx(Some(team), ..)` |
| query counting events | `app.take_statements()` before and after |
| `_location_id_by_name` | `app.location_id(&client, "Kramerville").await` |
| `_create_supplier`, `_create_sku`, `_receive_qty_at_location`, `complete_location_transfer` | `support/factories/`: `purchasing`, `skus`, `transfers` |

Python's `owner_client` and `async_client` are one object whose identity changes. In Rust
each client is a value: keep one per person and drop the re-login steps.

Responses: `client.post(path, json!({..})).await.expect(201)` checks the status and returns
the JSON. Forms, headers and raw bodies: `client.request(Method::POST, path).multipart(..).send().await`.

**Factories** live in `tests/it/support/factories/<domain>.rs`. A function starts a builder
with defaults and `create(&client)` posts it (`locations.rs`). Use SQL only when the route
belongs to a later lane: `stock::put_on_hand` gives stock without a purchase order.

Tests may be `unit` in the ledger when they call an internal function: put the path as
`src/domain/time.rs::test_name`.

### Where the harness differs from Python's

- **The schema is production's**, not `create_all`. Production is right when they differ:
  - `team_settings` and `unit_cost_audit` `created_at`/`updated_at` are `timestamptz`, so they print a `Z`. Python tests expect none.
  - Triggers, deferred tenant foreign keys and some unique indexes exist only here. Set-up rows that Python accepted can be refused.
  - Constraint names differ from the models (`accounts_pkey`, not `pk_accounts`).
- The migrations insert the home business, 2 locations with FLOOR bins, 43 accounts, 7 category maps and 5 roles; Python's fixtures seed the same. They also insert 7 SKU categories and 18 materials, which Python's tests do not have: the template **deletes** them. `TestApp::unseeded` keeps them.
- `app.sql` sees every business. Its inserts default to the home business.
- Python runs a test in one transaction, so `now()` never moved. Here it does: order by something else when rows tie.
- The test clock does not change token lifetimes.

## Known traps

- `rust_decimal` stores a 96-bit coefficient and a scale from 0 to 28. Its division keeps 28 or 29 digits. Use `domain::money::divide` for Python's 28. Below 0.1 neither holds Python's digits: where such quotients are added, ranked or compared (shares of a total), work in integers or a wider decimal.
- `Decimal::round_dp` rounds half to even, like `quantize` without a mode. `ROUND_HALF_UP` is `RoundingStrategy::MidpointAwayFromZero`.
- Use `domain::text::strip` for Python `str.strip()` and `domain::text::words` for `str.split()` with no separator. Pydantic `StringConstraints(strip_whitespace=True)` uses `api::input::strip()`.
- `BTreeSet<String>` and Python's `sorted()` agree on order; PostgreSQL's `ORDER BY` on text uses the locale.
- `Error` in `unit_of_work` undoes only that step. The request still commits if you swallow it. A failed statement swallowed **outside** a savepoint or `unit_of_work` makes the whole request a 500 and saves nothing.
- Never call `reqwest` outside a port: the blocking client panics on an async thread. Use `infrastructure::http::HTTP`; it follows no redirect, as httpx does not.
- Never use `connection_info()` or a forwarded header to learn the host: the caller chooses them.
- `staff.run` closures are `'static`: move what you need into them.

## Known Python wire differences

- Signed webhook JSON with `NaN`, overflowing exponents, a BOM, excessive nesting or lone surrogates can be accepted or fail differently in Python. Rust rejects these payloads.
- Rust accepts an unpadded authentic webhook signature and the `webhook-*` header aliases alone. Python refuses the unpadded digest and requires `svix-id` after verification. Rust continues to the next candidate when a digest cannot be decoded, including padding errors that may stop the Python verifier.
- Check the field's own bounds before narrowing. An integer outside the target `i64` or `i32` range can produce a 422 `int_parsing_size` error. Very large JSON numbers may fail during decoding.
- For fields that use `rust_decimal`, the shared reader removes trailing zeros only when needed to preserve the value exactly. A value that cannot be represented exactly, such as `1e-40`, fails with `decimal_parsing` if no earlier field rule has rejected it. The purchase-order landing form uses a wider decimal type.
- A decimal written in digits of another script (`\u0665`, full-width) is a 422 `decimal_parsing`; Python's `Decimal` reads them. Integers and dates refuse them in both.
- Decimal spelling depends on the response. A purchase-order landing can return `3.00E+6` immediately and `3000000.0000` on a fresh read. See [ADR 0011](../../docs/adr/0011-rust-backend.md#purchase-order-amounts) for the calculation and wire format. Quantities serialize signed zero as `0.0`.
- Required JSON handles UTF-8, including a UTF-8 BOM. Python's decoder also accepts UTF-16, UTF-32 and some values outside Serde's number, string and nesting limits.
- Rust's 64 MiB request-body cap includes form framing and epilogue bytes. Multipart uploads stay in memory within the cap. Starlette spools large files to disk.
