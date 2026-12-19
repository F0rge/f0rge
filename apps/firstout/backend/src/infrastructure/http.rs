//! The outgoing HTTP client.

use std::sync::LazyLock;

use reqwest::blocking::Client;

/// One client, so every adapter shares its connections. First used on a blocking thread:
/// building a blocking client inside the async runtime panics.
pub static HTTP: LazyLock<Client> = LazyLock::new(Client::new);

/// Encodes everything but RFC 3986's unreserved characters and those in `keep`.
pub fn percent_encode(text: &str, keep: &str) -> String {
    text.bytes()
        .map(|byte| {
            let plain = byte.is_ascii_alphanumeric()
                || b"-._~".contains(&byte)
                || keep.as_bytes().contains(&byte);
            if plain {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}
