//! Names a SKU takes from the managed lists, and the messages when one is missing.

use super::text::strip;
/// `skus.fabric` is a derived label; documents hide this placeholder.
pub const FABRIC_PLACEHOLDER: &str = "-";
pub const DUPLICATE_FINISH_MESSAGE: &str =
    "Another SKU already has this design, colour and material.";

pub fn unknown_category_message(name: &str) -> String {
    format!("Unknown category '{name}'. Add it in Settings first.")
}

pub fn unknown_subcategory_message(name: &str) -> String {
    format!("Unknown sub-category '{name}'. Add it in Settings first.")
}

/// "{colour} {material}", or `None` when both are empty.
pub fn finish_label(colour_name: Option<&str>, material_name: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [colour_name, material_name]
        .into_iter()
        .flatten()
        .map(strip)
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_joins_what_there_is() {
        let label = finish_label(Some(" Natural "), Some("Oak"));
        assert_eq!(label.as_deref(), Some("Natural Oak"));
        assert_eq!(finish_label(None, Some("Oak")).as_deref(), Some("Oak"));
        assert_eq!(finish_label(Some("  "), None), None);
    }
}
