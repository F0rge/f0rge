//! `LEDGER.csv` says where every Python test went. This keeps it honest.

use std::{collections::HashMap, fs, path::Path};

/// The fields of one CSV line: the notes may be quoted and hold commas.
fn fields(line: &str) -> Vec<String> {
    let (mut fields, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            _ => field.push(ch),
        }
    }
    fields.push(field);
    fields
}

/// A row names a file and `fn <test>` must be in it, or `fn <test>__<case>` for a split
/// parametrised test. A `unit` row may name the function after the path: `src/x.rs::name`.
#[test]
fn every_ported_row_has_a_rust_test() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ledger = fs::read_to_string(root.join("tests/it/LEDGER.csv")).unwrap();
    let mut files: HashMap<String, String> = HashMap::new();
    let mut wrong = Vec::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for line in ledger.lines().skip(1).filter(|line| !line.is_empty()) {
        let row = fields(line);
        let [python_file, python_test, rust_path, status, note] = row.as_slice() else {
            wrong.push(format!("not five fields: {line}"));
            continue;
        };
        let status_name = if status.is_empty() {
            "open"
        } else {
            status.as_str()
        };
        *counts.entry(status_name.to_owned()).or_default() += 1;
        match status.as_str() {
            "ported" | "unit" => {
                let (file, name) = rust_path
                    .split_once("::")
                    .unwrap_or((rust_path, python_test));
                let text = files
                    .entry(file.to_owned())
                    .or_insert_with(|| fs::read_to_string(root.join(file)).unwrap_or_default());
                if !text.contains(&format!("fn {name}(")) && !text.contains(&format!("fn {name}__"))
                {
                    wrong.push(format!(
                        "{python_file}::{python_test}: no `fn {name}` in {file}"
                    ));
                }
            }
            "dropped" if note.is_empty() => {
                wrong.push(format!("{python_test}: dropped without a reason"))
            }
            // `unit_pending`: a unit test the implementation lane still owes (the note says who).
            "" | "dropped" | "unit_pending" => {}
            other => wrong.push(format!("{python_test}: unknown status {other}")),
        }
    }
    println!("ledger: {counts:?}");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
