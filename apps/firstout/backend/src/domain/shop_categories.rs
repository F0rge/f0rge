//! The storefront's sections.

/// Lower-case category names and the shop section each starts with. The values are the only
/// valid section slugs. The feed reads the section stored on the category, not this list.
pub const SHOP_CATEGORIES: [(&str, &str); 6] = [
    ("sofas", "sofas-armchairs"),
    ("armchairs", "sofas-armchairs"),
    ("dining room", "dining-room"),
    ("bedroom", "bedroom"),
    ("coffee and lamp tables", "coffee-console-tables"),
    ("consoles and tv units", "coffee-console-tables"),
];

/// The section a new category with this name starts in.
pub fn default_section(category_name: &str) -> Option<&'static str> {
    let name = category_name.to_lowercase();
    SHOP_CATEGORIES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, section)| *section)
}

pub fn is_section(slug: &str) -> bool {
    SHOP_CATEGORIES.iter().any(|(_, section)| *section == slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Migration 120 filled the sections from its own copy of the list. Changing the live list
    /// must be deliberate.
    #[test]
    fn test_frozen_shop_sections_match_the_live_shop_categories() {
        let frozen = [
            ("sofas", "sofas-armchairs"),
            ("armchairs", "sofas-armchairs"),
            ("dining room", "dining-room"),
            ("bedroom", "bedroom"),
            ("coffee and lamp tables", "coffee-console-tables"),
            ("consoles and tv units", "coffee-console-tables"),
        ];
        assert_eq!(SHOP_CATEGORIES, frozen);
    }

    #[test]
    fn names_match_whatever_their_capitals() {
        assert_eq!(default_section("Dining Room"), Some("dining-room"));
        assert_eq!(default_section("Lighting"), None);
        assert!(is_section("bedroom") && !is_section("sofas"));
    }
}
