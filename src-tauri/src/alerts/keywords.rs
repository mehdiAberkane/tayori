//! Règle des mots-clés : un mot-clé « suivi » met un article en avant (et peut
//! déclencher une notification), un mot-clé « masqué » le replie.
//!
//! La comparaison ignore la casse et les accents (« energie » trouve
//! « Énergie »). En « mot entier », le mot-clé ne doit être ni précédé ni
//! suivi d'une lettre ou d'un chiffre (« CVE » trouve « CVE-2026-1 » mais pas
//! « CVEs ») ; sinon il peut être n'importe où (utile pour le japonais, qui
//! ne sépare pas les mots).

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Longueur maximale d'un mot-clé (en caractères).
pub const MAX_KEYWORD_CHARS: usize = 100;
/// Nombre maximal de mots-clés.
pub const MAX_KEYWORDS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeywordMode {
    /// Mis en avant dans le fil.
    Watch,
    /// Replié dans le fil.
    Mute,
}

impl KeywordMode {
    pub fn as_db(self) -> &'static str {
        match self {
            KeywordMode::Watch => "watch",
            KeywordMode::Mute => "mute",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "watch" => Some(KeywordMode::Watch),
            "mute" => Some(KeywordMode::Mute),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Keyword {
    pub id: i64,
    pub word: String,
    pub mode: KeywordMode,
    pub whole_word: bool,
    /// Un nouvel article qui contient ce mot-clé (suivi) déclenche une
    /// notification, même si sa source n'en envoie pas.
    pub notify: bool,
}

/// Texte comparable : minuscules, sans accents.
pub fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Vérifie un mot-clé saisi : espaces regroupés, ni vide ni trop long, sans
/// caractère de contrôle.
pub fn validate_word(raw: &str) -> Result<String, String> {
    let word = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if word.is_empty() {
        return Err("mot-clé vide".to_owned());
    }
    if word.chars().count() > MAX_KEYWORD_CHARS {
        return Err(format!(
            "mot-clé trop long ({MAX_KEYWORD_CHARS} caractères au plus)"
        ));
    }
    if word.chars().any(char::is_control) {
        return Err("mot-clé invalide".to_owned());
    }
    Ok(word)
}

/// `needle` (déjà replié) apparaît-il dans `haystack` (déjà replié) ?
pub(super) fn contains(haystack: &str, needle: &str, whole_word: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    if !whole_word {
        return haystack.contains(needle);
    }
    haystack.match_indices(needle).any(|(start, _)| {
        let before = haystack[..start].chars().next_back();
        let after = haystack[start + needle.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Ce que les mots-clés disent d'un article.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// Mots-clés suivis trouvés, dans l'ordre de la liste.
    pub watched: Vec<String>,
    /// Premier mot-clé masqué trouvé : l'article est replié.
    pub muted_by: Option<String>,
    /// Un mot-clé suivi trouvé demande une notification.
    pub notify: bool,
}

/// Mots-clés repliés une fois pour toutes, pour comparer beaucoup d'articles.
#[derive(Debug, Clone, Default)]
pub struct Matcher {
    keywords: Vec<(Keyword, String)>,
}

impl Matcher {
    pub fn new(keywords: &[Keyword]) -> Self {
        Self {
            keywords: keywords
                .iter()
                .map(|k| (k.clone(), fold(&k.word)))
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keywords.is_empty()
    }

    /// Cherche les mots-clés dans le titre et le résumé d'un article.
    pub fn marks(&self, title: &str, summary: Option<&str>) -> Marks {
        let mut marks = Marks::default();
        if self.keywords.is_empty() {
            return marks;
        }
        let text = fold(&format!("{title}\n{}", summary.unwrap_or_default()));
        for (keyword, folded) in &self.keywords {
            if !contains(&text, folded, keyword.whole_word) {
                continue;
            }
            match keyword.mode {
                KeywordMode::Watch => {
                    marks.watched.push(keyword.word.clone());
                    marks.notify |= keyword.notify;
                }
                KeywordMode::Mute => {
                    if marks.muted_by.is_none() {
                        marks.muted_by = Some(keyword.word.clone());
                    }
                }
            }
        }
        marks
    }
}
