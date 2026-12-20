/// A document's lines in one cell: `REF — name +2`. Each line is its SKU's reference and the
/// name to show.
pub fn items_label<'a>(lines: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut lines = lines.into_iter();
    let Some((our_ref, name)) = lines.next() else {
        return "—".into();
    };
    match lines.count() {
        0 => format!("{our_ref} — {name}"),
        more => format!("{our_ref} — {name} +{more}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_first_line_and_counts_the_rest() {
        assert_eq!(items_label([]), "—");
        assert_eq!(items_label([("A", "Sofa")]), "A — Sofa");
        assert_eq!(
            items_label([("A", "Sofa"), ("B", "x"), ("C", "y")]),
            "A — Sofa +2"
        );
    }
}
