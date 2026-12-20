//! The outgoing HTTP client.

use std::sync::LazyLock;

use reqwest::{blocking::Client, redirect::Policy};

/// One client, so every adapter shares its connections. First used on a blocking thread:
/// building a blocking client inside the async runtime panics.
///
/// It follows no redirect, as httpx does not: a key, a signed address or a customer's document
/// goes to the configured host only.
pub static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .redirect(Policy::none())
        .build()
        // `Client::new` does the same: it fails only when TLS cannot start.
        .expect("the HTTP client starts")
});

/// Follows redirects. For Clerk's public key set only, where urllib does.
pub static PUBLIC_HTTP: LazyLock<Client> = LazyLock::new(Client::new);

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
