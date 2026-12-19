//! `books_periods` and their history in `books_period_events`.

use chrono::NaiveDate;
use diesel::prelude::*;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{books_period_events, books_periods, memberships, users},
};
use crate::domain::{
    books_periods::{BooksPeriod, BooksPeriodEvent, BooksPeriodEventAction, BooksPeriodStatus},
    time::Timestamp,
};

row! {
    struct PeriodRow in books_periods for BooksPeriod {
        id: Uuid,
        period_from: NaiveDate,
        period_to: NaiveDate,
        status: BooksPeriodStatus,
        locked_at: Option<Timestamp>,
        locked_by_user_id: Option<Uuid>,
        reopen_reason: Option<String>,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

/// Newest first.
pub fn list(conn: &mut PgConnection) -> QueryResult<Vec<BooksPeriod>> {
    let rows = books_periods::table
        .order((books_periods::period_from.desc(), books_periods::id.desc()))
        .select(PeriodRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(BooksPeriod::from).collect())
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<BooksPeriod>> {
    let found = books_periods::table
        .filter(
            books_periods::team_id
                .eq(team_id)
                .and(books_periods::id.eq(id)),
        )
        .select(PeriodRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(BooksPeriod::from))
}

pub fn lock_by_id(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<BooksPeriod>> {
    let found = books_periods::table
        .filter(
            books_periods::team_id
                .eq(team_id)
                .and(books_periods::id.eq(id)),
        )
        .select(PeriodRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(BooksPeriod::from))
}

/// Some period that shares a day with the range.
pub fn overlapping(
    conn: &mut PgConnection,
    team_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> QueryResult<Option<BooksPeriod>> {
    let found = books_periods::table
        .filter(books_periods::team_id.eq(team_id))
        .filter(
            books_periods::period_from
                .le(to)
                .and(books_periods::period_to.ge(from)),
        )
        .select(PeriodRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(BooksPeriod::from))
}

/// Every period that shares a day with the range, oldest first, with row locks.
pub fn lock_overlapping(
    conn: &mut PgConnection,
    team_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> QueryResult<Vec<BooksPeriod>> {
    let rows = books_periods::table
        .filter(books_periods::team_id.eq(team_id))
        .filter(
            books_periods::period_from
                .le(to)
                .and(books_periods::period_to.ge(from)),
        )
        .order(books_periods::period_from)
        .select(PeriodRow::as_select())
        .for_update()
        .load(conn)?;
    Ok(rows.into_iter().map(BooksPeriod::from).collect())
}

/// The locked period a date falls in.
pub fn locked_covering(
    conn: &mut PgConnection,
    date: NaiveDate,
) -> QueryResult<Option<BooksPeriod>> {
    let found = books_periods::table
        .filter(books_periods::status.eq(BooksPeriodStatus::Locked))
        .filter(
            books_periods::period_from
                .le(date)
                .and(books_periods::period_to.ge(date)),
        )
        .select(PeriodRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(BooksPeriod::from))
}

/// A new open period.
pub fn insert(
    conn: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
    now: Timestamp,
) -> QueryResult<BooksPeriod> {
    diesel::insert_into(books_periods::table)
        .values((
            books_periods::id.eq(Uuid::new_v4()),
            books_periods::period_from.eq(from),
            books_periods::period_to.eq(to),
            books_periods::status.eq(BooksPeriodStatus::Open),
            books_periods::created_at.eq(now),
            books_periods::updated_at.eq(now),
        ))
        .returning(PeriodRow::as_returning())
        .get_result(conn)
        .map(BooksPeriod::from)
}

pub fn set_locked(
    conn: &mut PgConnection,
    id: Uuid,
    user_id: Uuid,
    now: Timestamp,
) -> QueryResult<BooksPeriod> {
    diesel::update(books_periods::table.find(id))
        .set((
            books_periods::status.eq(BooksPeriodStatus::Locked),
            books_periods::locked_at.eq(now),
            books_periods::locked_by_user_id.eq(user_id),
            books_periods::updated_at.eq(now),
        ))
        .returning(PeriodRow::as_returning())
        .get_result(conn)
        .map(BooksPeriod::from)
}

pub fn set_open(
    conn: &mut PgConnection,
    id: Uuid,
    reason: &str,
    now: Timestamp,
) -> QueryResult<BooksPeriod> {
    diesel::update(books_periods::table.find(id))
        .set((
            books_periods::status.eq(BooksPeriodStatus::Open),
            books_periods::reopen_reason.eq(reason),
            books_periods::locked_at.eq(None::<Timestamp>),
            books_periods::locked_by_user_id.eq(None::<Uuid>),
            books_periods::updated_at.eq(now),
        ))
        .returning(PeriodRow::as_returning())
        .get_result(conn)
        .map(BooksPeriod::from)
}

pub fn insert_event(
    conn: &mut PgConnection,
    period_id: Uuid,
    action: BooksPeriodEventAction,
    actor_user_id: Uuid,
    reason: Option<&str>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(books_period_events::table)
        .values((
            books_period_events::id.eq(Uuid::new_v4()),
            books_period_events::period_id.eq(period_id),
            books_period_events::action.eq(action),
            books_period_events::actor_user_id.eq(actor_user_id),
            books_period_events::reason.eq(reason),
            books_period_events::created_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// A period's locks and reopenings, newest first; old ones without a time come last. An
/// actor is named when the business is their home or they are a member of it.
pub fn events(
    conn: &mut PgConnection,
    team_id: Uuid,
    period_id: Uuid,
) -> QueryResult<Vec<BooksPeriodEvent>> {
    type Row = (
        Uuid,
        BooksPeriodEventAction,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<Timestamp>,
        Option<String>,
    );
    let member = memberships::user_id
        .nullable()
        .eq(books_period_events::actor_user_id)
        .and(memberships::team_id.eq(team_id));
    let actor = users::id
        .nullable()
        .eq(books_period_events::actor_user_id)
        .and(
            users::team_id
                .eq(team_id)
                .or(memberships::id.nullable().is_not_null()),
        );
    let rows: Vec<Row> = books_period_events::table
        .left_join(memberships::table.on(member))
        .left_join(users::table.on(actor))
        .filter(books_period_events::team_id.eq(team_id))
        .filter(books_period_events::period_id.eq(period_id))
        .order((
            books_period_events::created_at.desc().nulls_last(),
            books_period_events::id.desc(),
        ))
        .select((
            books_period_events::id,
            books_period_events::action,
            books_period_events::actor_user_id,
            users::display_name.nullable(),
            users::email.nullable(),
            books_period_events::created_at,
            books_period_events::reason,
        ))
        .load(conn)?;
    let event =
        |(id, action, actor_user_id, name, email, created_at, reason): Row| BooksPeriodEvent {
            id,
            action,
            actor_user_id,
            actor: name.or(email),
            created_at,
            reason,
        };
    Ok(rows.into_iter().map(event).collect())
}
