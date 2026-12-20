//! Workspace eligibility and dispatch through the owning application use cases.

use serde_json::Value;
use uuid::Uuid;

use super::{WorkspaceResource, decimal_value};
use crate::{
    application::{
        accounts, bills, customers, locations, price_lists, proformas, quotes, repeating_invoices,
        roles, sku_archive, tax_invoices, users,
    },
    domain::{
        accounts::{AccountChange, archive_block_reason},
        customers::CustomerChange,
        error::{Error, Found, Result},
        locations::LocationChange,
        record_workspace::{Fields, WorkspaceAction, archived},
        repeating_invoices::RepeatingInvoiceChange,
        suppliers::SupplierChange,
    },
    infrastructure::db::{Tx, directory, record_workspace as db, roles as role_rows},
};
use WorkspaceAction::*;
use WorkspaceResource::*;

pub enum Edit {
    Customer(CustomerChange),
    Supplier(SupplierChange),
    PriceList(String),
    Location(LocationChange),
    Account(AccountChange),
    RepeatingInvoice(Box<RepeatingInvoiceChange>),
}

pub type PatchDecoder = fn(WorkspaceResource, Fields) -> Result<(Fields, Edit)>;

const CREDIT: &[&str] = &["credit_limit", "on_hold", "on_hold_reason"];
pub fn touches_credit(patch: &Fields) -> bool {
    patch.keys().any(|key| CREDIT.contains(&key.as_str()))
}

pub fn touches_profile(patch: &Fields) -> bool {
    patch.keys().any(|key| {
        Customers.definition().editable.contains(&key.as_str()) && !CREDIT.contains(&key.as_str())
    }) || patch.contains_key("customer_type")
}

pub fn validate_patch(
    resource: WorkspaceResource,
    patch: Fields,
    decode: PatchDecoder,
) -> Result<(Fields, Edit)> {
    let definition = resource.definition();
    if patch
        .keys()
        .any(|key| !definition.editable.contains(&key.as_str()))
    {
        return Err(Error::validation(
            "One or more fields cannot be bulk edited on this screen",
        ));
    }
    let nullable: &[&str] = match resource {
        Customers => &[
            "email",
            "phone",
            "vat_number",
            "billing_address",
            "credit_limit",
            "on_hold_reason",
            "payment_terms_days",
            "price_list_id",
        ],
        Suppliers => &["vat_number", "address"],
        RepeatingInvoices => &["name"],
        _ => &[],
    };
    if patch
        .iter()
        .any(|(key, value)| value.is_null() && !nullable.contains(&key.as_str()))
    {
        return Err(Error::validation("A required field cannot be cleared"));
    }
    decode(resource, patch)
        .map_err(|_| Error::validation("One or more changes contain an invalid value"))
}

pub fn lifecycle_refusal(
    resource: WorkspaceResource,
    action: WorkspaceAction,
    row: &Fields,
) -> Option<&'static str> {
    let past = archived(resource, row);
    match action {
        Archive | Disable | Pause if past => Some("This record is already inactive"),
        Restore | Enable | Resume if !past => Some("This record is already active"),
        _ => None,
    }
}

pub fn eligibility(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    action: WorkspaceAction,
    id: Uuid,
    row: &Fields,
    count: usize,
    patch: &Fields,
) -> Result<Option<String>> {
    if let Some(reason) = lifecycle_refusal(resource, action, row) {
        return Ok(Some(reason.into()));
    }
    if action == Edit {
        if row.get("is_archived").and_then(Value::as_bool) == Some(true) {
            return Ok(Some("Restore this record before editing it".into()));
        }
        if count > 1
            && patch.contains_key("name")
            && matches!(resource, Customers | Suppliers | PriceLists | Locations)
        {
            return Ok(Some(
                "Names must be changed individually to preserve unique record identities".into(),
            ));
        }
    }
    let team = tx.team_id()?;
    let status = row.get("status").and_then(Value::as_str);
    let flag = |name| row.get(name).and_then(Value::as_bool).unwrap_or_default();
    let reason = match (resource, action) {
        (Skus, _) => return Ok(sku_archive::impact(tx, id, action == Archive)?.reason),
        (Roles, _) => {
            let role = role_rows::by_id(tx, team, id)?.found("Record not found")?;
            roles::deletion_block_reason(tx, &role)?
        }
        (Bills, _) if status == Some("void") => Some("A void bill stays archived"),
        (Bills, Archive) if matches!(status, Some("unpaid" | "partially_paid" | "overdue")) => {
            Some("This bill still owes money; void it or pay it first")
        }
        (Invoices, _) if row.get("source").and_then(Value::as_str) == Some("imported") => {
            Some("Imported invoices are read-only history")
        }
        (Quotes, _) if flag("is_converted") => {
            Some("Converted quotes are kept; duplicate one to quote again")
        }
        (Users, Disable) => {
            let role = row.get("role").and_then(Value::as_str).unwrap_or_default();
            (role == "owner"
                || role_rows::owner_slugs(tx, team)?
                    .iter()
                    .any(|known| known == role))
            .then_some("Owner access must be managed individually")
        }
        (Users, Enable) => directory::colleague_by_id(tx, team, id)?
            .is_some_and(|(user, _, _)| user.is_disabled)
            .then_some("Global identity access must be managed separately"),
        (Accounts, Archive) => archive_block_reason(
            flag("is_system"),
            row.get("balance_zar")
                .and_then(decimal_value)
                .unwrap_or_default(),
        ),
        (PriceLists, Delete) => db::assigned_price_list(tx, team, id)?
            .then_some("This price list is assigned to customers; archive it instead"),
        (Locations, Archive) => db::location_block_reason(tx, team, id)?,
        _ => None,
    };
    Ok(reason.map(str::to_owned))
}

pub fn apply(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    action: WorkspaceAction,
    id: Uuid,
    actor: Uuid,
    edit: Option<&Edit>,
) -> Result<()> {
    let archive = action == Archive;
    match (resource, action, edit) {
        (Customers, Edit, Some(self::Edit::Customer(change))) => {
            customers::update(tx, id, change).map(drop)
        }
        (Suppliers, Edit, Some(self::Edit::Supplier(change))) => {
            super::suppliers::update(tx, id, change.clone()).map(drop)
        }
        (PriceLists, Edit, Some(self::Edit::PriceList(name))) => {
            price_lists::update(tx, id, name, None).map(drop)
        }
        (Locations, Edit, Some(self::Edit::Location(change))) => {
            locations::update(tx, id, change).map(drop)
        }
        (Accounts, Edit, Some(self::Edit::Account(change))) => {
            accounts::update(tx, id, change.clone()).map(drop)
        }
        (RepeatingInvoices, Edit, Some(self::Edit::RepeatingInvoice(change))) => {
            repeating_invoices::stage_update(
                tx,
                id,
                RepeatingInvoiceChange {
                    name: change.name.clone(),
                    day_of_month: change.day_of_month,
                    next_date: change.next_date,
                    ..Default::default()
                },
            )
        }
        (_, Edit, _) => Err(Error::internal("Workspace edit has no parsed patch")),
        (Skus, _, _) => sku_archive::set_archived(tx, id, archive, actor),
        (Customers, _, _) => customers::set_archived(tx, id, archive).map(drop),
        (Suppliers, _, _) => super::suppliers::set_archived(tx, id, archive).map(drop),
        (PriceLists, Delete, _) => price_lists::delete(tx, id),
        (PriceLists, _, _) => price_lists::set_archived(tx, id, archive).map(drop),
        (Proformas, _, _) => proformas::set_archived(tx, id, archive).map(drop),
        (Quotes, Delete, _) => quotes::delete(tx, id),
        (Bills, _, _) => bills::stage_set_archived(tx, id, archive, actor),
        (Invoices, _, _) => tax_invoices::stage_set_archived(tx, id, archive, actor),
        (Locations, _, _) => locations::update(
            tx,
            id,
            &LocationChange {
                is_archived: Some(archive),
                ..Default::default()
            },
        )
        .map(drop),
        (Accounts, _, _) => accounts::update(
            tx,
            id,
            AccountChange {
                is_archived: Some(archive),
                ..Default::default()
            },
        )
        .map(drop),
        (RepeatingInvoices, _, _) => repeating_invoices::stage_update(
            tx,
            id,
            RepeatingInvoiceChange {
                is_active: Some(action == Resume),
                ..Default::default()
            },
        ),
        (Users, _, _) => users::update(
            tx,
            id,
            &users::StaffChange {
                is_disabled: Some(action == Disable),
                ..Default::default()
            },
        )
        .map(drop),
        (Roles, Delete, _) => roles::delete(tx, id),
        _ => Err(Error::internal("Unsupported workspace mutation")),
    }
}
