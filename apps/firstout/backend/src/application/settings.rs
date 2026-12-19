//! Company settings, the logo and the document template, and printing with them.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{credit_notes, numbering, payments, ports::Storage, tax_invoices, team_settings};
use crate::{
    domain::{
        document_template::{DocumentKind, DocumentTemplate},
        error::{Error, Found, Result},
        locations::LocationType,
        numbering::{DocumentSequence, DocumentType, normalize_prefix},
        printed_document::DocumentData,
        seller::SellerDetails,
        team_settings::{SequenceChange, SettingsChange, TeamSettings},
        text::strip,
        text_enum::TextEnum,
    },
    infrastructure::db::{
        Tx, directory, document_sequences, draft_documents, locations, team_settings as rows,
    },
};

/// The settings and the document counters.
pub type Company = (TeamSettings, Vec<DocumentSequence>);

pub fn get(tx: &mut Tx<'_>) -> Result<Company> {
    let settings = team_settings::get_or_create(tx)?;
    with_sequences(tx, settings)
}

fn with_sequences(tx: &mut Tx<'_>, settings: TeamSettings) -> Result<Company> {
    let sequences = document_sequences::list(tx, settings.team_id)?;
    Ok((settings, sequences))
}

/// Answers with the values as they were sent, such as a rate with the caller's number of
/// decimals.
pub fn update(tx: &mut Tx<'_>, change: &SettingsChange) -> Result<Company> {
    let before = team_settings::get_or_create(tx)?;
    let mut settings = before.clone();
    change.apply(&mut settings)?;
    if let Some(id) = change.default_receive_location_id {
        settings.default_receive_location_id =
            default_location(tx, id, LocationType::Warehouse, "receive")?;
    }
    if let Some(id) = change.default_till_location_id {
        settings.default_till_location_id =
            default_location(tx, id, LocationType::Showroom, "till")?;
    }
    let now = tx.now();
    rows::save(tx, &before, &settings, now)?;
    if let Some(Some(changes)) = &change.document_sequences {
        change_sequences(tx, settings.team_id, changes)?;
    }
    with_sequences(tx, settings)
}

fn default_location(
    tx: &mut Tx<'_>,
    id: Option<Uuid>,
    wanted: LocationType,
    label: &str,
) -> Result<Option<Uuid>> {
    let Some(id) = id else {
        return Ok(None);
    };
    let team_id = tx.team_id()?;
    let location = locations::by_id(tx, team_id, id)?
        .filter(|location| !location.is_archived)
        .ok_or_else(|| {
            Error::validation(format!("Unknown or archived location for {label} default"))
        })?;
    if location.kind != wanted {
        return Err(Error::validation(format!(
            "Default {label} location must be a {wanted} location"
        )));
    }
    Ok(Some(location.id))
}

fn change_sequences(tx: &mut Tx<'_>, team_id: Uuid, changes: &[SequenceChange]) -> Result<()> {
    numbering::ensure_sequences(tx)?;
    let mut sequences = document_sequences::list(tx, team_id)?;
    for change in changes {
        let kind = &change.doc_type;
        let known = DocumentType::parse(kind)
            .ok_or_else(|| Error::validation(format!("Unknown document sequence type: {kind}")))?;
        let sequence = sequences
            .iter_mut()
            .find(|sequence| sequence.doc_type == known)
            .ok_or_else(|| Error::validation(format!("Document sequence not found: {kind}")))?;
        let before = sequence.clone();
        if let Some(prefix) = &change.prefix {
            sequence.prefix = normalize_prefix(prefix)?;
        }
        if let Some(padding) = change.padding {
            sequence.padding = padding;
        }
        let now = tx.now();
        document_sequences::save_format(tx, team_id, &before, sequence, now)?;
    }
    Ok(())
}

// The logo.

const LOGO_TYPES: [&str; 2] = ["image/jpeg", "image/png"];

/// Python creates default settings before validating the file, with its own commit.
pub fn check_logo_upload(tx: &mut Tx<'_>, content_type: &str, data: &[u8]) -> Result<Decimal> {
    let before = team_settings::get_or_create_defaults(tx)?;
    let content_type = strip(content_type.split(';').next().unwrap_or_default());
    if !content_type.is_empty() && !LOGO_TYPES.contains(&content_type.to_lowercase().as_str()) {
        return Err(Error::validation("Logo must be JPEG or PNG"));
    }
    if data.is_empty() {
        return Err(Error::validation("Logo file is required"));
    }
    Ok(before.vat_rate)
}

/// Orders concurrent replacements and fresh authorization with changes to the team.
pub fn lock_logo_write(tx: &mut Tx<'_>) -> Result<()> {
    let team_id = tx.team_id()?;
    Ok(directory::lock_team(tx, team_id)?)
}

/// Stores the prepared JPEG under a new reference. Delete the old logo after commit.
pub fn replace_logo(
    tx: &mut Tx<'_>,
    image: &[u8],
    original_rate: Decimal,
) -> Result<(Company, Option<String>)> {
    let before = team_settings::find(tx)?.found("Settings not found")?;
    numbering::ensure_sequences(tx)?;
    let path = format!("company/logo-{}.jpg", Uuid::new_v4());
    let key = tx.ports().storage.save(before.team_id, &path, image)?;
    let settings = TeamSettings {
        // Preserve the fresh default's Python spelling without overwriting a concurrent change.
        vat_rate: if before.vat_rate == original_rate {
            original_rate
        } else {
            before.vat_rate
        },
        logo_storage_key: Some(key),
        ..before.clone()
    };
    let now = tx.now();
    rows::save(tx, &before, &settings, now)?;
    Ok((with_sequences(tx, settings)?, before.logo_storage_key))
}

/// Failing to delete it is only logged: nothing uses the file any more.
pub fn delete_logo(storage: &dyn Storage, tenant: Uuid, key: &str) {
    if !key.is_empty()
        && let Err(cause) = storage.delete(tenant, key)
    {
        tracing::warn!(error = %cause, "could not delete the previous logo");
    }
}

/// Where the logo is stored. Never creates the settings.
pub fn logo_key(tx: &mut Tx<'_>) -> Result<Option<String>> {
    Ok(team_settings::find(tx)?.and_then(|settings| settings.logo_storage_key))
}

// Documents.

/// The business as its documents print it. A logo that is gone prints nothing.
pub fn seller_details(tx: &mut Tx<'_>) -> Result<SellerDetails> {
    let settings = team_settings::get_or_create(tx)?;
    seller_from(tx, &settings)
}

fn seller_from(tx: &Tx<'_>, settings: &TeamSettings) -> Result<SellerDetails> {
    let key = settings.logo_storage_key.as_deref();
    let logo = match key.filter(|key| !key.is_empty()) {
        Some(key) => tx.ports().storage.read(settings.team_id, key)?,
        None => None,
    };
    Ok(SellerDetails::from_settings(settings, logo))
}

/// The PDF of a customer document, with the saved template or with a draft of one.
pub fn print_document(
    tx: &mut Tx<'_>,
    data: &DocumentData,
    draft: Option<&DocumentTemplate>,
) -> Result<Vec<u8>> {
    let settings = team_settings::get_or_create(tx)?;
    let seller = seller_from(tx, &settings)?;
    let printer = &tx.ports().printer;
    match draft {
        Some(template) => printer.print(data, template, &seller),
        None => printer.print(data, &saved_template(&settings).0, &seller),
    }
}

/// The template and whether it is the standard one because none was saved.
pub fn document_template(tx: &mut Tx<'_>) -> Result<(DocumentTemplate, bool)> {
    Ok(saved_template(&team_settings::get_or_create(tx)?))
}

pub fn save_document_template(tx: &mut Tx<'_>, template: &DocumentTemplate) -> Result<()> {
    let before = team_settings::get_or_create(tx)?;
    let mut settings = before.clone();
    settings.document_template = Some(serde_json::to_value(template).map_err(Error::internal)?);
    let now = tx.now();
    Ok(rows::save(tx, &before, &settings, now)?)
}

fn saved_template(settings: &TeamSettings) -> (DocumentTemplate, bool) {
    let stored = settings.document_template.as_ref();
    let Some(stored) = stored.filter(|stored| !stored.is_null()) else {
        return (DocumentTemplate::default(), true);
    };
    let template = DocumentTemplate::from_stored(stored).unwrap_or_else(|| {
        tracing::warn!(
            team_id = %settings.team_id,
            "the stored document template is invalid; using the defaults"
        );
        DocumentTemplate::default()
    });
    (template, false)
}

/// A draft template on one of the business's documents, or on sample data.
pub fn preview_document(
    tx: &mut Tx<'_>,
    template: &DocumentTemplate,
    kind: DocumentKind,
    sample_id: Option<Uuid>,
) -> Result<Vec<u8>> {
    let data = match sample_id {
        Some(id) => document_data(tx, kind, id)?,
        None => DocumentData::sample(kind),
    };
    print_document(tx, &data, Some(template))
}

/// What a stored document prints. i-orders replaces the last arm with its own
/// `document_data(tx, id)`: until then an unknown quote is refused as it should be, and a real
/// one fails.
fn document_data(tx: &mut Tx<'_>, kind: DocumentKind, id: Uuid) -> Result<DocumentData> {
    match kind {
        DocumentKind::Invoice => tax_invoices::document_data(tx, id),
        DocumentKind::CreditNote => credit_notes::document_data(tx, id),
        DocumentKind::Receipt => payments::document_data(tx, id),
        DocumentKind::Quote if !draft_documents::quote_exists(tx, id)? => {
            Err(Error::not_found("Quote not found"))
        }
        DocumentKind::Quote => Err(Error::internal("printing a stored quote is not ported yet")),
    }
}
