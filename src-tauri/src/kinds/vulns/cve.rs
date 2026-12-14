//! Identifiants CVE cités dans un texte.

use std::collections::BTreeSet;

/// CVE relevées dans un même article.
pub const MAX_CVES_PER_ARTICLE: usize = 50;

/// `raw` est exactement un identifiant CVE ; rendu en majuscules.
pub(super) fn cve_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_uppercase();
    (find_cve(&id) == Some((0, id.len()))).then_some(id)
}

/// Premier identifiant CVE de `text` : début et fin, en octets.
fn find_cve(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes[from.min(bytes.len())..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let mut from = 0;
    while let Some(dash) = bytes[from..].iter().position(|&b| b == b'-') {
        let dash = from + dash;
        from = dash + 1;
        let Some(start) = dash.checked_sub(3) else {
            continue;
        };
        let alone = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        if !alone || !bytes[start..dash].eq_ignore_ascii_case(b"cve") || digits(dash + 1) != 4 {
            continue;
        }
        let number = dash + 6;
        if bytes.get(dash + 5) == Some(&b'-') && (4..=7).contains(&digits(number)) {
            return Some((start, number + digits(number)));
        }
    }
    None
}

/// Identifiants CVE cités dans des textes, sans doublon, en nombre borné.
pub fn cited_cves(texts: &[&str]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for text in texts {
        let mut rest = *text;
        while let Some((start, end)) = find_cve(rest) {
            if found.len() >= MAX_CVES_PER_ARTICLE {
                return found;
            }
            found.insert(rest[start..end].to_ascii_uppercase());
            rest = &rest[end..];
        }
    }
    found
}
