//! The layer rules of `docs/rust-conventions.md`, checked on the source text.

use std::{fs, path::Path};

/// Every Rust file below `src/<layer>` without its comments, as (path, code).
fn sources(layer: &str) -> Vec<(String, String)> {
    fn walk(folder: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                // Unit tests may use anything.
                let text = text.split("#[cfg(test)]").next().unwrap_or_default();
                let code: Vec<&str> = text
                    .lines()
                    .map(|line| line.split("//").next().unwrap_or_default())
                    .collect();
                found.push((path.display().to_string(), code.join("\n")));
            }
        }
    }
    let mut found = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join(layer),
        &mut found,
    );
    assert!(!found.is_empty(), "no sources in {layer}");
    found
}

/// The paths a file imports or names, with grouped imports written out:
/// `use crate::{a::B, c}` gives `crate::a::B` and `crate::c`.
fn paths(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for import in code
        .split("use ")
        .skip(1)
        .filter_map(|rest| rest.split(';').next())
    {
        expand(
            "",
            &import.split_whitespace().collect::<String>(),
            &mut found,
        );
    }
    let bare: String = code.chars().filter(|ch| !ch.is_whitespace()).collect();
    let is_path = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == ':';
    found.extend(
        bare.split(|ch| !is_path(ch))
            .filter(|word| word.contains("::"))
            .map(str::to_owned),
    );
    found
}

fn expand(prefix: &str, import: &str, found: &mut Vec<String>) {
    let Some((head, group)) = import.split_once('{') else {
        found.push(format!("{prefix}{import}"));
        return;
    };
    let group = group.strip_suffix('}').unwrap_or(group);
    let (mut depth, mut start) = (0, 0);
    for (index, ch) in group.char_indices().chain([(group.len(), ',')]) {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                if start < index {
                    expand(&format!("{prefix}{head}"), &group[start..index], found);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
}

#[track_caller]
fn forbid(layer: &str, forbidden: &[&str]) {
    let mut broken = Vec::new();
    for (file, code) in sources(layer) {
        for path in paths(&code) {
            if let Some(rule) = forbidden
                .iter()
                .find(|rule| path == **rule || path.starts_with(&format!("{rule}::")))
            {
                broken.push(format!("{file}: {path} (no {rule} in {layer})"));
            }
        }
    }
    broken.dedup();
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn domain_is_pure() {
    forbid(
        "domain",
        &[
            "actix_http",
            "actix_multipart",
            "actix_web",
            "crate::api",
            "crate::app",
            "crate::application",
            "crate::config",
            "crate::infrastructure",
            "crate::state",
            "diesel",
            "reqwest",
            "std::env",
            "std::fs",
            "std::time::SystemTime",
            "Utc::now",
            "chrono::Utc::now",
            "Local::now",
            "Uuid::new_v4",
        ],
    );
}

#[test]
fn api_never_touches_the_database_layer() {
    // `session.rs` opens the request transaction, so it alone names `Tx` and `Isolation`.
    let elsewhere =
        |path: &str| path.starts_with("crate::infrastructure::db") || path.starts_with("diesel");
    let broken: Vec<String> = sources("api")
        .into_iter()
        .filter(|(file, _)| !file.ends_with("api/session.rs"))
        .flat_map(|(file, code)| {
            paths(&code)
                .into_iter()
                .filter(|path| elsewhere(path))
                .map(move |path| format!("{file}: {path}"))
        })
        .collect();
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn application_never_knows_http() {
    forbid(
        "application",
        &["actix_http", "actix_web", "crate::api", "crate::app"],
    );
}

#[test]
fn infrastructure_stays_below_the_use_cases() {
    let broken: Vec<String> = sources("infrastructure")
        .into_iter()
        .flat_map(|(file, code)| {
            let outside = |path: &String| {
                path.starts_with("crate::api")
                    || path.starts_with("actix_web")
                    || (path.starts_with("crate::application")
                        && !path.starts_with("crate::application::ports"))
            };
            paths(&code)
                .into_iter()
                .filter(outside)
                .map(move |path| format!("{file}: {path}"))
        })
        .collect();
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn the_import_reader_sees_grouped_and_inline_paths() {
    let found = paths(
        "use crate::{\n    api::{reply, input::X},\n    domain::error::Error,\n};\nfn f() { diesel::select(1) }",
    );
    for path in [
        "crate::api::reply",
        "crate::api::input::X",
        "crate::domain::error::Error",
        "diesel::select",
    ] {
        assert!(
            found.iter().any(|seen| seen == path),
            "{path} not in {found:?}"
        );
    }
}
