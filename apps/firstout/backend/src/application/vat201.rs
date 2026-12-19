//! Build worksheets, file snapshots and manage VAT201 periods.

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    application::{books_periods, ledger::journal_scope},
    domain::{
        abc::check_range,
        books_periods::{BooksPeriodStatus, overlaps as books_overlap},
        books_reports::VatSources,
        error::{Error, Found, Result},
        journals::JournalScope,
        reports::round_money,
        team_settings::{DEFAULT_LEGAL_NAME, DEFAULT_VAT_NUMBER},
        vat201::*,
    },
    infrastructure::db::{OnIntegrity, Tx, books_periods as books_db, team_settings, vat201},
};

const NOT_FOUND: &str = "VAT201 period not found";

fn overlap() -> Error {
    Error::conflict("VAT201 period overlaps an existing period")
}

fn load_period(tx: &mut Tx<'_>, id: Uuid) -> Result<VatPeriod> {
    let team = tx.team_id()?;
    vat201::by_id(tx, team, id)?.found(NOT_FOUND)
}

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<Vat201PeriodResponse>> {
    let team = tx.team_id()?;
    let today = tx.today();
    Ok(vat201::periods(tx, team)?
        .into_iter()
        .map(|period| period.response.exposed(today))
        .collect())
}

pub fn create(
    tx: &mut Tx<'_>,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vat201PeriodDetailResponse> {
    validate_period(from, to)?;
    let team = tx.team_id()?;
    vat201::serialize_changes(tx, team)?;
    if vat201::overlaps(tx, team, from, to)? {
        return Err(overlap());
    }
    let now = tx.now();
    let id = tx
        .unit_of_work(|tx| Ok(vat201::insert(tx, from, to, now)?))
        .on_integrity(overlap)?;
    tx.checkpoint()?;
    get(tx, id)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<Vat201PeriodDetailResponse> {
    let period = load_period(tx, id)?;
    let draft = if period.response.status == Vat201PeriodStatus::Locked {
        from_snapshot(period.snapshot.clone())?
    } else {
        draft(tx, period.response.period_from, period.response.period_to)?
    };
    Ok(period.detail(tx.today(), visible_worksheet(tx, draft)?))
}

pub fn lock(tx: &mut Tx<'_>, id: Uuid, lock_books: bool) -> Result<Vat201PeriodDetailResponse> {
    let team = tx.team_id()?;
    let actor = tx.user_id()?;
    vat201::serialize_changes(tx, team)?;
    let period = load_period(tx, id)?;
    if period.response.status == Vat201PeriodStatus::Locked {
        return Err(Error::conflict("VAT201 period is already locked"));
    }
    let from = period.response.period_from;
    let to = period.response.period_to;
    if lock_books
        && books_db::overlapping(tx, team, from, to)?
            .is_some_and(|period| period.period_from != from || period.period_to != to)
    {
        return Err(books_overlap());
    }
    let draft = draft(tx, from, to)?;
    let snapshot = draft.snapshot()?;
    let locked_at = tx.now();
    let period = tx.unit_of_work(|tx| {
        if lock_books {
            if let Some(period) = books_db::lock_overlapping(tx, team, from, to)?.first() {
                if period.period_from != from || period.period_to != to {
                    return Err(books_overlap());
                }
                if period.status != BooksPeriodStatus::Locked {
                    books_periods::apply_lock(tx, period.id, actor)?;
                }
            } else {
                books_periods::create_locked(tx, from, to, actor).on_integrity(books_overlap)?;
            }
        }
        let now = tx.now();
        let period = vat201::lock(tx, id, actor, &snapshot, locked_at, now)?;
        vat201::add_event(
            tx,
            id,
            actor,
            Vat201PeriodEventAction::Lock,
            Some(&snapshot),
            None,
            now,
        )?;
        Ok(period)
    })?;
    tx.checkpoint()?;
    Ok(period.detail(tx.today(), visible_worksheet(tx, draft)?))
}

pub fn reopen(tx: &mut Tx<'_>, id: Uuid, reason: &str) -> Result<Vat201PeriodDetailResponse> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(Error::validation("reason is required"));
    }
    let team = tx.team_id()?;
    let actor = tx.user_id()?;
    vat201::serialize_changes(tx, team)?;
    let period = load_period(tx, id)?;
    if period.response.status != Vat201PeriodStatus::Locked {
        return Err(Error::conflict("VAT201 period is not locked"));
    }
    tx.unit_of_work(|tx| {
        let now = tx.now();
        vat201::reopen(tx, id, reason, now)?;
        vat201::add_event(
            tx,
            id,
            actor,
            Vat201PeriodEventAction::Reopen,
            period.snapshot.as_ref(),
            Some(reason),
            now,
        )?;
        Ok(())
    })?;
    tx.checkpoint()?;
    get(tx, id)
}

pub fn draft_for_viewer(tx: &mut Tx<'_>, from: NaiveDate, to: NaiveDate) -> Result<Vat201Draft> {
    let worksheet = draft(tx, from, to)?;
    visible_worksheet(tx, worksheet)
}

fn draft(tx: &mut Tx<'_>, from: NaiveDate, to: NaiveDate) -> Result<Vat201Draft> {
    check_range(from, to)?;
    let team = tx.team_id()?;
    let periods = vat201::periods(tx, team)?;
    let membership = FilingMembership::from_periods(&periods);
    let target = periods
        .iter()
        .find(|p| {
            p.response.period_from == from
                && p.response.period_to == to
                && p.response.status != Vat201PeriodStatus::Locked
        })
        .map(|p| p.response.id);
    let (mut documents, late_items, sales_timing) =
        worksheet_sales(tx, from, to, target, &membership)?;
    documents.extend(late_items.iter().map(VatDocument::from));
    let standard_rated_supplies_ex_vat = documents
        .iter()
        .filter(|d| d.supply_field.as_deref() != Some("2"))
        .fold(ZERO_VAT, |sum, d| sum + d.amount_ex);
    let output_tax = round_money(documents.iter().map(|d| d.vat).sum());
    let opening = vat201::opening(tx, team, from)?;
    let postings = vat201::postings(tx, team, from, to)?;
    let late = if let Some(target) = target {
        pending_purchases(tx, &membership, Some(target))?
    } else {
        Vec::new()
    };
    let (input_tax, mut control) = reconcile(
        opening,
        output_tax,
        postings,
        target.map(|_| &membership.purchase_ids),
        late,
    );
    control.timing += sales_timing;
    control.sales_difference -= sales_timing;
    let (vendor_name, vendor_vat_number) = team_settings::by_team(tx, team)?.map_or_else(
        || (DEFAULT_LEGAL_NAME.into(), DEFAULT_VAT_NUMBER.into()),
        |settings| (settings.legal_name, settings.vat_number),
    );
    let credit_note_count = documents.iter().filter(|doc| doc.credit).count() as i64;
    let invoice_count = documents.len() as i64 - credit_note_count;
    let document_ids = Some(documents.iter().map(|doc| doc.id).collect());
    let fields = sars_fields(documents, input_tax);
    Ok(Vat201Draft {
        period_from: from,
        period_to: to,
        vendor_name,
        vendor_vat_number,
        standard_rated_supplies_ex_vat,
        output_tax,
        input_tax,
        net_vat_payable: output_tax - input_tax,
        invoice_count,
        credit_note_count,
        disclaimer: VAT201_WORKSHEET_GUIDANCE.into(),
        document_ids,
        late_items,
        control: Some(control),
        fields,
        field_note: None,
    })
}

fn worksheet_sales(
    tx: &mut Tx<'_>,
    from: NaiveDate,
    to: NaiveDate,
    target: Option<Uuid>,
    membership: &FilingMembership,
) -> Result<(
    Vec<VatDocument>,
    Vec<LateVatDocument>,
    rust_decimal::Decimal,
)> {
    let team = tx.team_id()?;
    let mut current = Vec::new();
    let mut timing = ZERO_VAT;
    for row in vat201::sales(tx, team, from, to)? {
        if target.is_some() && membership.sales_ids.contains(&row.document.id) {
            timing += row.document.vat;
        } else {
            current.push(row.document);
        }
    }
    let late = if let Some(target) = target {
        pending_sales(tx, membership, Some(target))?
    } else {
        Vec::new()
    };
    timing -= late
        .iter()
        .map(|item| item.vat)
        .sum::<rust_decimal::Decimal>();
    Ok((current, late, round_money(timing)))
}

fn pending_sales(
    tx: &mut Tx<'_>,
    membership: &FilingMembership,
    target: Option<Uuid>,
) -> Result<Vec<LateVatDocument>> {
    let Some((from, to)) = membership.source_range(target) else {
        return Ok(Vec::new());
    };
    let team = tx.team_id()?;
    Ok(membership.pending_sales(vat201::sales(tx, team, from, to)?, target))
}

fn pending_purchases(
    tx: &mut Tx<'_>,
    membership: &FilingMembership,
    target: Option<Uuid>,
) -> Result<Vec<LateVatPurchase>> {
    let Some((from, to)) = membership.source_range(target) else {
        return Ok(Vec::new());
    };
    let team = tx.team_id()?;
    Ok(membership.pending_purchases(vat201::postings(tx, team, from, to)?, target))
}

fn hidden_entries(tx: &mut Tx<'_>, ids: Vec<Uuid>) -> Result<std::collections::HashSet<Uuid>> {
    let scope = journal_scope(tx);
    if ids.is_empty() || matches!(scope, JournalScope::All) {
        return Ok(Default::default());
    }
    let team = tx.team_id()?;
    let visible = vat201::visible_journals(tx, team, &ids, scope)?;
    Ok(ids.into_iter().filter(|id| !visible.contains(id)).collect())
}

fn visible_worksheet(tx: &mut Tx<'_>, mut draft: Vat201Draft) -> Result<Vat201Draft> {
    if let Some(control) = draft.control.as_mut() {
        let ids = control
            .purchases
            .iter()
            .chain(&control.other)
            .map(|item| item.id)
            .chain(control.late_purchases.iter().map(|item| item.id))
            .collect();
        let hidden = hidden_entries(tx, ids)?;
        if !hidden.is_empty() {
            control.restricted = true;
            control
                .purchases
                .retain(|entry| !hidden.contains(&entry.id));
            control
                .late_purchases
                .retain(|entry| !hidden.contains(&entry.id));
            control.other.retain(|entry| !hidden.contains(&entry.id));
        }
    }
    Ok(draft)
}

pub fn late_items(tx: &mut Tx<'_>) -> Result<Vec<LateVatItem>> {
    let team = tx.team_id()?;
    let membership = FilingMembership::from_periods(&vat201::periods(tx, team)?);
    let sales = pending_sales(tx, &membership, None)?;
    let purchases = pending_purchases(tx, &membership, None)?;
    let hidden = hidden_entries(tx, purchases.iter().map(|entry| entry.id).collect())?;
    Ok(sales
        .into_iter()
        .map(LateVatItem::Sale)
        .chain(
            purchases
                .into_iter()
                .filter(|entry| !hidden.contains(&entry.id))
                .map(LateVatItem::Purchase),
        )
        .collect())
}

pub fn vat_sources(tx: &mut Tx<'_>, id: Uuid) -> Result<VatSources> {
    let team = tx.team_id()?;
    let period = load_period(tx, id)?;
    let p = &period.response;
    let events = vat201::history(tx, team, id)?;
    let membership = FilingMembership::from_periods(&vat201::periods(tx, team)?);
    let target = (p.status != Vat201PeriodStatus::Locked).then_some(id);
    let (mut documents, mut late, _) =
        worksheet_sales(tx, p.period_from, p.period_to, target, &membership)?;
    if p.status == Vat201PeriodStatus::Locked && period.snapshot.is_some() {
        let saved = from_snapshot(period.snapshot)?;
        if let Some(ids) = saved.document_ids {
            let ids: std::collections::HashSet<_> = ids.into_iter().collect();
            documents.retain(|doc| ids.contains(&doc.id));
            late = saved.late_items;
        }
    }
    documents.extend(late.iter().map(VatDocument::from));
    Ok(VatSources { documents, events })
}

/// Render the already scoped worksheet with the shared PDF adapter.
pub fn print_worksheet(draft: &Vat201Draft) -> Result<Vec<u8>> {
    crate::infrastructure::pdf::vat201::build_vat201_pdf(draft)
}
