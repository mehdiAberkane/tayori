//! Comparaison de versions, commune à tous les écosystèmes : suites de nombres et
//! de mots. Elle ne suit pas à la lettre les règles de chacun ; dans le doute
//! (plage ou version illisible), la version est dite touchée.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// alpha, beta, rc… : avant la version finale.
    Before(String),
    Number(u128),
    /// post, sp, p… : après la version finale.
    After(String),
}

impl Part {
    fn word(word: &str) -> Option<Self> {
        match word {
            "final" | "ga" | "release" | "v" => None,
            "post" | "sp" | "p" | "patch" | "pl" | "r" | "jre" | "android" => {
                Some(Self::After(word.to_owned()))
            }
            _ => Some(Self::Before(word.to_owned())),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Before(_) => 0,
            Self::Number(_) => 1,
            Self::After(_) => 2,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.cmp(b),
            (Self::Before(a), Self::Before(b)) | (Self::After(a), Self::After(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

/// `None` si la version ne commence pas par un nombre.
fn parse(version: &str) -> Option<Vec<Part>> {
    let version = version.trim().to_ascii_lowercase();
    let version = version.strip_prefix('v').unwrap_or(&version);
    // Après « + », la construction ne compte pas.
    let version = version.split('+').next().unwrap_or_default();
    if !version.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut parts = Vec::new();
    let mut rest = version;
    while let Some(first) = rest.chars().next() {
        let same = |c: char| {
            if first.is_ascii_digit() {
                c.is_ascii_digit()
            } else {
                c.is_alphabetic() == first.is_alphabetic() && !c.is_ascii_digit()
            }
        };
        let end = rest.find(|c| !same(c)).unwrap_or(rest.len());
        let (token, after) = rest.split_at(end);
        if first.is_ascii_digit() {
            parts.push(Part::Number(token.parse().ok()?));
        } else if first.is_alphabetic() {
            parts.extend(Part::word(token));
        }
        rest = after;
    }
    Some(parts)
}

fn compare(a: &[Part], b: &[Part]) -> Ordering {
    let end = Part::Number(0);
    (0..a.len().max(b.len()))
        .map(|i| a.get(i).unwrap_or(&end).compare(b.get(i).unwrap_or(&end)))
        .find(|o| *o != Ordering::Equal)
        .unwrap_or(Ordering::Equal)
}

/// `version` est-elle dans la plage `range` (« >= 1.2, < 1.4.1 ») ?
pub fn is_affected(range: &str, version: &str) -> bool {
    let Some(version) = parse(version) else {
        return true;
    };
    range
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .all(|constraint| {
            let at = constraint
                .find(|c| !matches!(c, '<' | '>' | '=' | '!'))
                .unwrap_or(constraint.len());
            let (operator, bound) = constraint.split_at(at);
            let Some(bound) = parse(bound) else {
                return true;
            };
            let order = compare(&version, &bound);
            match operator {
                "<" => order.is_lt(),
                "<=" => order.is_le(),
                ">" => order.is_gt(),
                ">=" => order.is_ge(),
                "=" | "==" => order.is_eq(),
                _ => true,
            }
        })
}
