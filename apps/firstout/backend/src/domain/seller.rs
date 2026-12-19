//! The business as printed on its documents.

use super::team_settings::{DEFAULT_ADDRESS, DEFAULT_LEGAL_NAME, DEFAULT_VAT_NUMBER, TeamSettings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellerDetails {
    pub name: String,
    pub address: String,
    pub vat_number: String,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
    pub bank_branch_code: Option<String>,
    /// The logo file, a JPEG or PNG.
    pub logo: Option<Vec<u8>>,
    pub trading_name: Option<String>,
}

impl SellerDetails {
    pub fn from_settings(settings: &TeamSettings, logo: Option<Vec<u8>>) -> Self {
        Self {
            name: settings.legal_name.clone(),
            address: settings.address.clone(),
            vat_number: settings.vat_number.clone(),
            bank_name: settings.bank_name.clone(),
            bank_account: settings.bank_account.clone(),
            bank_branch_code: settings.bank_branch_code.clone(),
            logo,
            trading_name: settings.trading_name.clone(),
        }
    }
}

/// What prints when no seller is known.
impl Default for SellerDetails {
    fn default() -> Self {
        Self {
            name: DEFAULT_LEGAL_NAME.into(),
            address: DEFAULT_ADDRESS.into(),
            vat_number: DEFAULT_VAT_NUMBER.into(),
            bank_name: None,
            bank_account: None,
            bank_branch_code: None,
            logo: None,
            trading_name: None,
        }
    }
}
