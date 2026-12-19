//! Rank open documents and recognise statement references.

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::{
    bank_python_chars::{is_alphanumeric, lowercase, regex_case, uppercase},
    money::cents,
    payments::{PaidDocumentKind, PaymentOpenDocument},
    text::strip,
};

pub struct RankedMatch<'a> {
    pub document: &'a PaymentOpenDocument,
    pub confidence: i32,
    pub reason: String,
    pub exact_amount: bool,
    pub number_hit: bool,
}

impl RankedMatch<'_> {
    pub fn auto_match(&self) -> bool {
        self.exact_amount && self.number_hit
    }
}

fn word_or_hyphen(character: char) -> bool {
    is_alphanumeric(character) || matches!(character, '_' | '-')
}

pub fn payment_reference_tokens<'a>(
    description: &'a str,
    reference: Option<&'a str>,
) -> impl Iterator<Item = String> + 'a {
    [description, reference.unwrap_or_default()]
        .into_iter()
        .flat_map(|text| text.split(|c| !word_or_hyphen(c)))
        .filter(|word| word.chars().count() >= 4)
        .map(uppercase)
}

/// The comparison key for a stored payment number after the legacy SQL lookup.
pub fn normalized_payment_number(number: &str) -> String {
    uppercase(strip(number))
}

fn has_document_number(haystack: &str, number: &str) -> bool {
    if number.chars().count() < 4 {
        return false;
    }
    let at_boundary = |start| {
        !haystack[..start]
            .chars()
            .next_back()
            .is_some_and(word_or_hyphen)
    };
    if haystack.is_ascii() && number.is_ascii() {
        // A failed boundary check must not consume an overlapping occurrence.
        return haystack
            .as_bytes()
            .windows(number.len())
            .enumerate()
            .any(|(start, hit)| {
                hit.eq_ignore_ascii_case(number.as_bytes())
                    && at_boundary(start)
                    && !haystack[start + hit.len()..]
                        .chars()
                        .next()
                        .is_some_and(word_or_hyphen)
            });
    }
    let number: Vec<_> = number.chars().map(regex_case).collect();
    haystack.char_indices().any(|(start, _)| {
        let mut tail = haystack[start..].chars();
        at_boundary(start)
            && number
                .iter()
                .all(|wanted| tail.next().is_some_and(|got| regex_case(got) == *wanted))
            && !tail.next().is_some_and(word_or_hyphen)
    })
}

pub fn rank_documents<'a>(
    amount_zar: Decimal,
    transaction_date: NaiveDate,
    description: &str,
    reference: Option<&str>,
    documents: impl IntoIterator<Item = &'a PaymentOpenDocument>,
    limit: Option<usize>,
) -> Vec<RankedMatch<'a>> {
    let bank_abs = cents(amount_zar.abs());
    if bank_abs <= Decimal::ZERO {
        return Vec::new();
    }
    let kind = if amount_zar > Decimal::ZERO {
        PaidDocumentKind::Invoice
    } else {
        PaidDocumentKind::Bill
    };
    let haystack = lowercase(&format!("{description} {}", reference.unwrap_or_default()));
    let mut ranked = Vec::new();
    for document in documents {
        let outstanding = cents(document.outstanding_zar);
        if document.kind != kind || outstanding <= Decimal::ZERO {
            continue;
        }
        let exact_amount = bank_abs == outstanding;
        let (mut confidence, amount_reason) = if exact_amount {
            (60, "exact outstanding balance")
        } else if !document.currency.eq_ignore_ascii_case("ZAR") {
            (35, "foreign bill paid at the statement's rate")
        } else if bank_abs < outstanding {
            (35, "part of the outstanding balance")
        } else {
            (25, "less than the bank line")
        };
        let mut reasons = vec![amount_reason.to_owned()];
        let number = strip(&document.number);
        let number_hit = has_document_number(&haystack, number);
        if number_hit {
            confidence += 30;
            reasons.push(format!("{number} is in the description"));
        }
        let name = strip(&document.contact_name);
        if name.chars().count() >= 4 && haystack.contains(&lowercase(name)) {
            confidence += 20;
            reasons.push(format!("{name} is in the description"));
        }
        let days = (transaction_date - document.issue_date).num_days().abs();
        if days <= 7 {
            confidence += 10;
            reasons.push("within 7 days of the document date".into());
        } else if days <= 30 {
            confidence += 5;
            reasons.push("within 30 days of the document date".into());
        }
        ranked.push(RankedMatch {
            document,
            confidence: confidence.min(100),
            reason: reasons.join("; "),
            exact_amount,
            number_hit,
        });
    }
    ranked.sort_by(|a, b| {
        let key = |entry: &RankedMatch<'a>| {
            (
                !entry.auto_match(),
                -entry.confidence,
                (transaction_date - entry.document.issue_date)
                    .num_days()
                    .abs(),
                entry.document.number.as_str(),
            )
        };
        key(a).cmp(&key(b))
    });
    if let Some(limit) = limit {
        ranked.truncate(limit);
    }
    ranked
}

pub fn unique_auto_match<'a, 'doc>(
    ranked: &'a [RankedMatch<'doc>],
) -> Option<&'a RankedMatch<'doc>> {
    let mut hits = ranked.iter().filter(|item| item.auto_match());
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 9, day).unwrap()
    }

    fn document(number: &str, name: &str, amount: i32) -> PaymentOpenDocument {
        PaymentOpenDocument {
            kind: PaidDocumentKind::Invoice,
            document_id: Uuid::new_v4(),
            number: number.into(),
            contact_name: name.into(),
            party_id: None,
            issue_date: date(1),
            currency: "ZAR".into(),
            outstanding_zar: amount.into(),
            outstanding_foreign: amount.into(),
            fx_to_zar: Decimal::ONE,
        }
    }

    #[test]
    fn test_exact_reference_ranks_above_a_partial_name_match() {
        let documents = [
            document("INV-0002", "Partial Customer", 2000),
            document("INV-0001", "Exact Customer", 1150),
        ];
        let ranked = rank_documents(
            1150.into(),
            date(2),
            "EFT from Partial Customer INV-0001",
            Some("REF"),
            &documents,
            Some(5),
        );
        assert_eq!(
            ranked
                .iter()
                .map(|m| m.document.number.as_str())
                .collect::<Vec<_>>(),
            ["INV-0001", "INV-0002"]
        );
        assert!(ranked[0].exact_amount);
        assert!(ranked[0].confidence > ranked[1].confidence);
        assert!(ranked[0].auto_match());
        assert!(!ranked[1].auto_match());
        assert!(ranked[0].reason.contains("exact outstanding balance"));
        assert!(ranked[1].reason.contains("part of the outstanding balance"));
        assert_eq!(
            unique_auto_match(&ranked).unwrap().document.document_id,
            documents[1].document_id
        );
    }

    #[test]
    fn test_two_exact_references_are_not_an_automatic_match() {
        let documents = [
            document("INV-0001", "A", 100),
            document("INV-0001-OLD", "B", 100),
        ];
        let ranked = rank_documents(
            100.into(),
            date(2),
            "Pay INV-0001 and INV-0001-OLD",
            None,
            &documents,
            Some(5),
        );
        assert!(unique_auto_match(&ranked).is_none());
    }

    #[test]
    fn test_reference_must_contain_the_full_document_number() {
        let documents = [
            document("INV-0001", "Example Customer", 100),
            document("INV-0001-OLD", "Example Customer", 100),
        ];
        let ranked = rank_documents(
            100.into(),
            date(2),
            "Bank transfer",
            Some("(inv-0001-old)"),
            &documents,
            Some(5),
        );
        assert_eq!(
            ranked
                .iter()
                .filter(|m| m.auto_match())
                .map(|m| m.document.number.as_str())
                .collect::<Vec<_>>(),
            ["INV-0001-OLD"]
        );

        // CPython re.IGNORECASE also keeps these single-code-point equivalents.
        assert!(has_document_number("eft (ınv-0001)", "INV-0001"));
        assert!(has_document_number("eft (ſales-0001)", "SALES-0001"));
        assert!(has_document_number("eft (ς-0001)", "Σ-0001"));
        assert!(!has_document_number("eft (i\u{307}nv-0001)", "INV-0001"));
    }
}
