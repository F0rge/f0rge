//! `team_settings`: at most one row per business.

use diesel::prelude::*;
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::{rows::row, schema::team_settings};
use crate::domain::{
    team_settings::{DEFAULT_HOME_CURRENCY, DEFAULT_VAT_RATE, TeamSettings},
    time::{Timestamp, UtcTimestamp},
};

row! {
    struct SettingsRow in team_settings for TeamSettings {
        id: Uuid,
        team_id: Uuid,
        label_width_mm: i32,
        label_height_mm: i32,
        label_show_name: bool,
        label_show_reference: bool,
        label_show_barcode: bool,
        label_show_logo: bool,
        financial_year_start_month: i32,
        vat_rate: Decimal,
        home_currency: String,
        always_prefer_warehouse: bool,
        pick_priority: Value,
        legal_name: String,
        trading_name: Option<String>,
        address: String,
        vat_number: String,
        cipc_number: Option<String>,
        bank_name: Option<String>,
        bank_account: Option<String>,
        bank_branch_code: Option<String>,
        payment_terms_days: i32,
        default_receive_location_id: Option<Uuid>,
        default_till_location_id: Option<Uuid>,
        logo_storage_key: Option<String>,
        document_template: Option<Value>,
        max_till_discount_percent: Option<Decimal>,
        po_approval_threshold_zar: Option<Decimal>,
        session_ttl_hours: i32,
        till_hold_hours: i32,
        created_at: UtcTimestamp,
        updated_at: UtcTimestamp,
    }
}

pub fn by_team(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Option<TeamSettings>> {
    let found = team_settings::table
        .filter(team_settings::team_id.eq(team_id))
        .select(SettingsRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(TeamSettings::from))
}

/// The other columns have their defaults in the database. The rate comes back as Python has it
/// at this point, `0.15`, not with the column's four decimals.
pub fn insert_default(
    conn: &mut PgConnection,
    team_id: Uuid,
    now: Timestamp,
) -> QueryResult<TeamSettings> {
    let now = UtcTimestamp(now.and_utc());
    diesel::insert_into(team_settings::table)
        .values((
            team_settings::id.eq(Uuid::new_v4()),
            team_settings::team_id.eq(team_id),
            team_settings::vat_rate.eq(DEFAULT_VAT_RATE),
            team_settings::home_currency.eq(DEFAULT_HOME_CURRENCY),
            team_settings::created_at.eq(now),
            team_settings::updated_at.eq(now),
        ))
        .returning(SettingsRow::as_returning())
        .get_result(conn)
        .map(|row| TeamSettings {
            vat_rate: DEFAULT_VAT_RATE,
            ..row.into()
        })
}

/// The columns whose values differ between two `TeamSettings`.
macro_rules! changed {
    ($before:ident, $after:ident: $($column:ident),+ $(,)?) => {
        ($(($before.$column != $after.$column)
            .then(|| team_settings::$column.eq(&$after.$column)),)+)
    };
}

/// Writes the fields that differ from `before`, and no other. Nothing when none does.
pub fn save(
    conn: &mut PgConnection,
    before: &TeamSettings,
    after: &TeamSettings,
    now: Timestamp,
) -> QueryResult<()> {
    if before == after {
        return Ok(());
    }
    let changed = changed!(before, after:
        label_width_mm,
        label_height_mm,
        label_show_name,
        label_show_reference,
        label_show_barcode,
        label_show_logo,
        financial_year_start_month,
        vat_rate,
        home_currency,
        always_prefer_warehouse,
        pick_priority,
        legal_name,
        trading_name,
        address,
        vat_number,
        cipc_number,
        bank_name,
        bank_account,
        bank_branch_code,
        payment_terms_days,
        default_receive_location_id,
        default_till_location_id,
        logo_storage_key,
        document_template,
        max_till_discount_percent,
        po_approval_threshold_zar,
        till_hold_hours,
    );
    diesel::update(team_settings::table.find(after.id))
        .set((
            changed,
            team_settings::updated_at.eq(UtcTimestamp(now.and_utc())),
        ))
        .execute(conn)?;
    Ok(())
}
