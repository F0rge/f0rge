//! A notification carries no products, prices, customer data or Ops API credentials.
use std::time::Duration;

use reqwest::{StatusCode, Url};
use uuid::Uuid;

use super::http::HTTP;
use crate::{
    config::Config,
    domain::error::{Error, Result},
};

#[derive(Clone)]
pub struct CatalogueWebhook {
    url: Url,
    secret: String,
}

impl CatalogueWebhook {
    pub fn configured(config: &Config) -> Result<Option<Self>> {
        let origin = &config.storefront_catalogue_webhook_origin;
        let secret = &config.firstout_catalogue_webhook_secret;
        if origin.is_empty() && secret.is_empty() {
            return Ok(None);
        }
        let invalid = || Error::unavailable("Invalid catalogue webhook configuration");
        let mut url = Url::parse(origin).map_err(|_| invalid())?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || secret.len() < 32
            || !secret.bytes().all(|b| b.is_ascii_graphic())
            || secret == &config.ops_commerce_token
        {
            return Err(invalid());
        }
        url.set_path("/hooks/firstout/catalogue");
        Ok(Some(Self {
            url,
            secret: secret.clone(),
        }))
    }

    pub fn notify(&self, company: Uuid, event: Uuid) -> Result<()> {
        // The shared client does not follow redirects. An intermediary returning an HTML
        // success page or accepting a request asynchronously cannot acknowledge a sync.
        let response = HTTP
            .post(self.url.clone())
            .bearer_auth(&self.secret)
            .header("X-Ops-Company-ID", company.to_string())
            .header("X-Firstout-Event-ID", event.to_string())
            .timeout(Duration::from_secs(30))
            .send()
            .map_err(|_| Error::unavailable("Catalogue webhook unreachable"))?;
        if response.status() != StatusCode::NO_CONTENT {
            tracing::warn!(
                status = response.status().as_u16(),
                "Catalogue sync was not acknowledged"
            );
            return Err(Error::unavailable("Catalogue sync not acknowledged"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn only_a_dedicated_secret_and_an_https_origin_enable_delivery() {
        let mut config = Config::default();
        assert!(CatalogueWebhook::configured(&config).unwrap().is_none());
        config.firstout_catalogue_webhook_secret = "a".repeat(32);
        for invalid in [
            "",
            "http://example.test",
            "https://user@example.test",
            "https://example.test/other",
            "https://example.test/?query",
            "https://example.test/#fragment",
        ] {
            config.storefront_catalogue_webhook_origin = invalid.into();
            assert!(CatalogueWebhook::configured(&config).is_err());
        }
        config.storefront_catalogue_webhook_origin = "https://commerce.example.test".into();
        assert!(CatalogueWebhook::configured(&config).unwrap().is_some());
        config.ops_commerce_token = config.firstout_catalogue_webhook_secret.clone();
        assert!(CatalogueWebhook::configured(&config).is_err());
        config.firstout_catalogue_webhook_secret = "short".into();
        assert!(CatalogueWebhook::configured(&config).is_err());
    }

    #[test]
    fn the_receiver_must_acknowledge_the_exact_notification() {
        let company = Uuid::new_v4();
        let event = Uuid::new_v4();
        for status in [204, 200, 302, 401, 503] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!(
                "http://{}/hooks/firstout/catalogue",
                listener.local_addr().unwrap()
            );
            let webhook = CatalogueWebhook {
                url: url.parse().unwrap(),
                secret: "synthetic-token".into(),
            };
            let receiver = thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let lines: Vec<_> = BufReader::new(&socket)
                    .lines()
                    .map(|line| line.unwrap())
                    .take_while(|line| !line.is_empty())
                    .collect();
                writeln!(
                    socket,
                    "HTTP/1.1 {status} Test\r\nConnection: close\r\nContent-Length: 0\r\n\r"
                )
                .unwrap();
                lines
            });
            let outcome = webhook.notify(company, event);
            let request = receiver.join().unwrap();
            assert_eq!(request[0], "POST /hooks/firstout/catalogue HTTP/1.1");
            let headers = request[1..].join("\n").to_lowercase();
            assert!(headers.contains("authorization: bearer synthetic-token"));
            assert!(headers.contains(&format!("x-ops-company-id: {company}")));
            assert!(headers.contains(&format!("x-firstout-event-id: {event}")));
            assert_eq!(outcome.is_ok(), status == 204);
        }
    }
}
