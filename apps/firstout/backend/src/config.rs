//! Settings. The names and defaults are those of Python's `app/config.py`.

use std::{collections::HashMap, env, fs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantIsolation {
    /// Compatibility: the one original business, row-level security off.
    SingleHome,
    Enforced,
}

/// Read once at startup. Use cases reach it through `tx.config()`; tests build it directly.
#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub direct_database_url: String,
    pub cors_origins: Vec<String>,
    /// Retired for sign-in. Still the fallback of `signing_key`.
    pub jwt_secret: String,
    pub record_workspace_signing_key: String,
    pub mcp_writes_enabled: bool,
    pub mcp_token_signing_key: String,
    pub mcp_public_url: String,
    pub clerk_enabled: bool,
    pub clerk_issuer: String,
    pub clerk_authorized_parties: Vec<String>,
    pub clerk_webhook_secret: String,
    pub clerk_secret_key: String,
    pub clerk_webhook_reconcile_enabled: bool,
    pub clerk_import_enabled: bool,
    pub tenant_isolation_mode: TenantIsolation,
    pub frontend_proxy_secret: String,
    pub billing_disabled: bool,
    pub billing_test_mode: bool,
    pub tenant_signup_enabled: bool,
    pub cookie_secure: bool,
    /// Origin for links in messages. Empty means `https://app.firstout.co.za`.
    pub public_app_url: String,
    pub seed_owner_email: String,
    pub seed_owner_password: String,
    pub seed_till_password: String,
    pub seed_books_password: String,
    pub seed_warehouse_password: String,
    pub seed_buyer_password: String,
    /// Role logins, the storefront system user and the Walk-in customer.
    /// Off so a wiped database stays wiped. The owner bootstrap is separate.
    pub seed_boot_fixtures: bool,
    pub seed_playground: bool,
    pub openrouter_api_key: String,
    pub openrouter_base_url: String,
    /// Used when `openrouter_document_model` is empty.
    pub openrouter_model: String,
    pub openrouter_document_model: String,
    pub storage_dir: String,
    pub bucket_name: String,
    pub aws_access_key_id: String,
    pub aws_secret_access_key: String,
    pub aws_endpoint_url_s3: String,
    pub aws_region: String,
    /// `auto`, `path` or `virtual`.
    pub aws_s3_url_style: Option<String>,
    pub default_storage_user_id: String,
    pub ops_commerce_token: String,
    pub ops_commerce_company_id: String,
    pub ops_commerce_allowed_host: String,
    pub storefront_catalogue_webhook_origin: String,
    pub firstout_catalogue_webhook_secret: String,
    pub ops_commerce_photo_tokens_enabled: bool,
    pub ops_commerce_auto_publish_enabled: bool,
    /// The commit this image was built from, for the readiness answer.
    pub source_commit: String,
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        let text = str::to_owned;
        Self {
            database_url: text("postgresql://firstout:firstout@localhost:5433/firstout"),
            direct_database_url: String::new(),
            cors_origins: vec![text("http://localhost:3003")],
            jwt_secret: String::new(),
            record_workspace_signing_key: String::new(),
            mcp_writes_enabled: true,
            mcp_token_signing_key: String::new(),
            mcp_public_url: text("https://api.firstout.co.za/mcp"),
            clerk_enabled: false,
            clerk_issuer: String::new(),
            clerk_authorized_parties: Vec::new(),
            clerk_webhook_secret: String::new(),
            clerk_secret_key: String::new(),
            clerk_webhook_reconcile_enabled: false,
            clerk_import_enabled: false,
            tenant_isolation_mode: TenantIsolation::SingleHome,
            frontend_proxy_secret: String::new(),
            billing_disabled: true,
            billing_test_mode: true,
            tenant_signup_enabled: false,
            cookie_secure: false,
            public_app_url: String::new(),
            seed_owner_email: text("owner@example.com"),
            seed_owner_password: text("change-me-owner"),
            seed_till_password: text("change-me-till"),
            seed_books_password: text("change-me-books"),
            seed_warehouse_password: text("change-me-warehouse"),
            seed_buyer_password: text("change-me-buyer"),
            seed_boot_fixtures: false,
            seed_playground: false,
            openrouter_api_key: String::new(),
            openrouter_base_url: text("https://openrouter.ai/api/v1"),
            openrouter_model: text("openai/gpt-4o-mini"),
            openrouter_document_model: text("openai/gpt-4o-mini"),
            storage_dir: text("storage"),
            bucket_name: String::new(),
            aws_access_key_id: String::new(),
            aws_secret_access_key: String::new(),
            aws_endpoint_url_s3: String::new(),
            aws_region: text("auto"),
            aws_s3_url_style: None,
            default_storage_user_id: text("firstout"),
            ops_commerce_token: String::new(),
            ops_commerce_company_id: String::new(),
            ops_commerce_allowed_host: String::new(),
            storefront_catalogue_webhook_origin: String::new(),
            firstout_catalogue_webhook_secret: String::new(),
            ops_commerce_photo_tokens_enabled: false,
            ops_commerce_auto_publish_enabled: false,
            source_commit: String::new(),
            port: 8000,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ConfigError(String);

impl Config {
    /// The process environment, then `.env` in the working directory for what it lacks.
    pub fn from_env() -> Result<Self, ConfigError> {
        let mut values = fs::read_to_string(".env")
            .map(|text| parse_env_file(&text))
            .unwrap_or_default();
        values.extend(env::vars().map(|(name, value)| (name.to_uppercase(), value)));
        Self::from_values(&values)
    }

    pub fn from_values(values: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let mut config = Self::default();
        let text = |name: &str, target: &mut String| {
            if let Some(value) = values.get(name) {
                target.clone_from(value);
            }
        };
        text("DATABASE_URL", &mut config.database_url);
        text("DIRECT_DATABASE_URL", &mut config.direct_database_url);
        text("JWT_SECRET", &mut config.jwt_secret);
        text(
            "RECORD_WORKSPACE_SIGNING_KEY",
            &mut config.record_workspace_signing_key,
        );
        text("MCP_TOKEN_SIGNING_KEY", &mut config.mcp_token_signing_key);
        text("MCP_PUBLIC_URL", &mut config.mcp_public_url);
        text("CLERK_ISSUER", &mut config.clerk_issuer);
        text("CLERK_WEBHOOK_SECRET", &mut config.clerk_webhook_secret);
        text("CLERK_SECRET_KEY", &mut config.clerk_secret_key);
        text("FRONTEND_PROXY_SECRET", &mut config.frontend_proxy_secret);
        text("PUBLIC_APP_URL", &mut config.public_app_url);
        text("SEED_OWNER_EMAIL", &mut config.seed_owner_email);
        text("SEED_OWNER_PASSWORD", &mut config.seed_owner_password);
        text("SEED_TILL_PASSWORD", &mut config.seed_till_password);
        text("SEED_BOOKS_PASSWORD", &mut config.seed_books_password);
        text(
            "SEED_WAREHOUSE_PASSWORD",
            &mut config.seed_warehouse_password,
        );
        text("SEED_BUYER_PASSWORD", &mut config.seed_buyer_password);
        text("OPENROUTER_API_KEY", &mut config.openrouter_api_key);
        text("OPENROUTER_BASE_URL", &mut config.openrouter_base_url);
        text("OPENROUTER_MODEL", &mut config.openrouter_model);
        text(
            "OPENROUTER_DOCUMENT_MODEL",
            &mut config.openrouter_document_model,
        );
        text("STORAGE_DIR", &mut config.storage_dir);
        text("BUCKET_NAME", &mut config.bucket_name);
        text("AWS_ACCESS_KEY_ID", &mut config.aws_access_key_id);
        text("AWS_SECRET_ACCESS_KEY", &mut config.aws_secret_access_key);
        text("AWS_ENDPOINT_URL_S3", &mut config.aws_endpoint_url_s3);
        text("AWS_REGION", &mut config.aws_region);
        text(
            "DEFAULT_STORAGE_USER_ID",
            &mut config.default_storage_user_id,
        );
        text("OPS_COMMERCE_TOKEN", &mut config.ops_commerce_token);
        text(
            "STOREFRONT_CATALOGUE_WEBHOOK_ORIGIN",
            &mut config.storefront_catalogue_webhook_origin,
        );
        text(
            "FIRSTOUT_CATALOGUE_WEBHOOK_SECRET",
            &mut config.firstout_catalogue_webhook_secret,
        );
        text(
            "OPS_COMMERCE_COMPANY_ID",
            &mut config.ops_commerce_company_id,
        );
        text(
            "OPS_COMMERCE_ALLOWED_HOST",
            &mut config.ops_commerce_allowed_host,
        );
        text("SOURCE_COMMIT", &mut config.source_commit);

        let flag = |name: &str, target: &mut bool| -> Result<(), ConfigError> {
            if let Some(value) = values.get(name) {
                *target = parse_bool(value)
                    .ok_or_else(|| ConfigError(format!("{name} must be true or false")))?;
            }
            Ok(())
        };
        flag("MCP_WRITES_ENABLED", &mut config.mcp_writes_enabled)?;
        flag("CLERK_ENABLED", &mut config.clerk_enabled)?;
        flag(
            "CLERK_WEBHOOK_RECONCILE_ENABLED",
            &mut config.clerk_webhook_reconcile_enabled,
        )?;
        flag("CLERK_IMPORT_ENABLED", &mut config.clerk_import_enabled)?;
        flag("BILLING_DISABLED", &mut config.billing_disabled)?;
        flag("BILLING_TEST_MODE", &mut config.billing_test_mode)?;
        flag("TENANT_SIGNUP_ENABLED", &mut config.tenant_signup_enabled)?;
        flag("COOKIE_SECURE", &mut config.cookie_secure)?;
        flag("SEED_BOOT_FIXTURES", &mut config.seed_boot_fixtures)?;
        flag("SEED_PLAYGROUND", &mut config.seed_playground)?;
        flag(
            "OPS_COMMERCE_PHOTO_TOKENS_ENABLED",
            &mut config.ops_commerce_photo_tokens_enabled,
        )?;
        flag(
            "OPS_COMMERCE_AUTO_PUBLISH_ENABLED",
            &mut config.ops_commerce_auto_publish_enabled,
        )?;

        let list = |name: &str, target: &mut Vec<String>| -> Result<(), ConfigError> {
            if let Some(value) = values.get(name) {
                *target = serde_json::from_str(value)
                    .map_err(|_| ConfigError(format!("{name} must be a JSON list of strings")))?;
            }
            Ok(())
        };
        list("CORS_ORIGINS", &mut config.cors_origins)?;
        list(
            "CLERK_AUTHORIZED_PARTIES",
            &mut config.clerk_authorized_parties,
        )?;

        if let Some(value) = values.get("TENANT_ISOLATION_MODE") {
            config.tenant_isolation_mode = match value.as_str() {
                "single_home" => TenantIsolation::SingleHome,
                "enforced" => TenantIsolation::Enforced,
                _ => {
                    return Err(ConfigError(
                        "TENANT_ISOLATION_MODE must be single_home or enforced".into(),
                    ));
                }
            };
        }
        if let Some(value) = values.get("AWS_S3_URL_STYLE") {
            if !["auto", "path", "virtual"].contains(&value.as_str()) {
                return Err(ConfigError(
                    "AWS_S3_URL_STYLE must be auto, path or virtual".into(),
                ));
            }
            config.aws_s3_url_style = Some(value.clone());
        }
        if let Some(value) = values.get("PORT") {
            config.port = value
                .parse()
                .map_err(|_| ConfigError("PORT must be a port number".into()))?;
        }
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        for (name, value) in [
            (
                "RECORD_WORKSPACE_SIGNING_KEY",
                &self.record_workspace_signing_key,
            ),
            ("MCP_TOKEN_SIGNING_KEY", &self.mcp_token_signing_key),
        ] {
            if !value.is_empty() && value.chars().count() < 32 {
                return Err(ConfigError(format!(
                    "{name} must contain at least 32 characters"
                )));
            }
        }
        if self.mcp_authority().is_none() {
            return Err(ConfigError(
                "MCP_PUBLIC_URL must be the public HTTPS /mcp URL or a loopback HTTP URL".into(),
            ));
        }
        Ok(())
    }

    /// Validate the literal /mcp URL and preserve the configured HTTP authority.
    pub(crate) fn mcp_authority(&self) -> Option<(&str, String)> {
        let url = &self.mcp_public_url;
        let parsed = reqwest::Url::parse(url).ok()?;
        let (_, remainder) = url.split_once("://")?;
        let authority = remainder.strip_suffix("/mcp")?;
        let _: http::uri::Authority = authority.parse().ok()?;
        let loopback = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        let valid = (parsed.scheme() == "https" || (parsed.scheme() == "http" && loopback))
            && parsed.host_str().is_some()
            && parsed.path() == "/mcp"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && !authority.contains('@');
        // URL canonicalization erases an explicit default port. Python's URL split
        // keeps it in the configured Host and Origin values.
        valid.then(|| (authority, format!("{}://{authority}", parsed.scheme())))
    }

    /// Signs workspace selections, and derives the MCP token key when that has none.
    pub fn signing_key(&self) -> Option<&str> {
        if !self.record_workspace_signing_key.is_empty() {
            return Some(&self.record_workspace_signing_key);
        }
        (self.jwt_secret.chars().count() >= 32).then_some(&self.jwt_secret)
    }

    pub fn is_enforced(&self) -> bool {
        self.tenant_isolation_mode == TenantIsolation::Enforced
    }

    /// The address libpq connects to: the direct URL when set, without SQLAlchemy's driver
    /// name, and past a recognised transaction pooler.
    pub fn libpq_url(&self) -> String {
        if self.direct_database_url.is_empty() {
            libpq_url(&prefer_direct_host(&self.database_url))
        } else {
            libpq_url(&self.direct_database_url)
        }
    }

    /// The staff and customer web application, without a trailing slash.
    pub fn app_url(&self) -> &str {
        let url = self.public_app_url.trim_end_matches('/');
        if url.is_empty() {
            "https://app.firstout.co.za"
        } else {
            url
        }
    }
}

fn libpq_url(url: &str) -> String {
    let plain = match url.split_once("://") {
        Some((scheme, rest)) if scheme.starts_with("postgres") => format!("postgresql://{rest}"),
        _ => url.to_owned(),
    };
    // asyncpg calls the setting `ssl`, libpq `sslmode`.
    plain
        .replacen("?ssl=", "?sslmode=", 1)
        .replacen("&ssl=", "&sslmode=", 1)
}

fn prefer_direct_host(url: &str) -> String {
    let Some(host) = reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
    else {
        return url.to_owned();
    };
    let direct = if host.contains("pgbouncer.") {
        host.replacen("pgbouncer.", "direct.", 1)
    } else {
        host.replacen(".pooler.", ".", 1)
    };
    url.replacen(&host, &direct, 1)
}

/// Pydantic's spellings.
fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "t" | "yes" | "y" | "on" => Some(true),
        "0" | "false" | "f" | "no" | "n" | "off" => Some(false),
        _ => None,
    }
}

fn parse_env_file(text: &str) -> HashMap<String, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix("export ").unwrap_or(line).split_once('='))
        .map(|(name, value)| {
            let value = value.trim();
            let quoted = ['"', '\'']
                .iter()
                .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote));
            let value = quoted.unwrap_or_else(|| value.split(" #").next().unwrap_or(value).trim());
            (name.trim().to_uppercase(), value.to_owned())
        })
        .collect()
}

/// Secrets stay out of logs.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("tenant_isolation_mode", &self.tenant_isolation_mode)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(values: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let values = values
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect();
        Config::from_values(&values)
    }

    #[test]
    fn invalid_stage_cannot_fall_back() {
        assert!(read(&[("TENANT_ISOLATION_MODE", "enforce")]).is_err());
        assert!(
            read(&[("TENANT_ISOLATION_MODE", "enforced")])
                .unwrap()
                .is_enforced()
        );
    }

    #[test]
    fn boot_fixtures_default_off() {
        assert!(!read(&[]).unwrap().seed_boot_fixtures);
    }

    #[test]
    fn the_port_is_the_images_unless_the_host_names_one() {
        assert_eq!(read(&[]).unwrap().port, 8000);
        assert_eq!(read(&[("PORT", "8003")]).unwrap().port, 8003);
        assert!(read(&[("PORT", "http")]).is_err());
    }

    #[test]
    fn short_keys_and_unsafe_mcp_urls_stop_startup() {
        assert!(read(&[("MCP_TOKEN_SIGNING_KEY", "short")]).is_err());
        for url in [
            "http://api.firstout.co.za/mcp",
            "https://api.firstout.co.za/",
            "https://u@x.co/mcp",
            "https://x.co/mcp?a=1",
            "https://api.firstout.co.za/unused/../mcp",
            "https://[::1/mcp",
            "https://api.firstout.co.za:outside/mcp",
        ] {
            assert!(read(&[("MCP_PUBLIC_URL", url)]).is_err(), "{url}");
        }
        assert!(read(&[("MCP_PUBLIC_URL", "http://localhost:8003/mcp")]).is_ok());
        for url in [
            "https://api.firstout.co.za/mcp",
            "https://api.firstout.co.za:443/mcp",
            "https://api.firstout.co.za:9443/mcp",
            "http://[::1]:80/mcp",
        ] {
            assert!(read(&[("MCP_PUBLIC_URL", url)]).is_ok(), "{url}");
        }
    }

    #[test]
    fn database_urls_become_libpq_urls() {
        let url = |value: &str| read(&[("DATABASE_URL", value)]).unwrap().libpq_url();
        assert_eq!(
            url("postgresql+asyncpg://u:p@h:5/d?ssl=require"),
            "postgresql://u:p@h:5/d?sslmode=require"
        );
        assert_eq!(
            url("postgres://u:p@pgbouncer.x.io/d"),
            "postgresql://u:p@direct.x.io/d"
        );
    }

    #[test]
    fn env_files_hold_quoted_values_lists_and_comments() {
        let values = parse_env_file(
            "# note\nexport A=1 # why\nB=\"x # y\"\nCORS_ORIGINS=[\"https://a\"]\n\n",
        );
        assert_eq!((values["A"].as_str(), values["B"].as_str()), ("1", "x # y"));
        assert_eq!(
            Config::from_values(&values).unwrap().cors_origins,
            ["https://a"]
        );
    }
}
