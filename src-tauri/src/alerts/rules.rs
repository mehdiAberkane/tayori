//! Règles de tri : « si source, mot et sévérité, alors marquer lu, garder ou
//! notifier ». Une règle s'applique à l'arrivée d'un article, une seule fois :
//! ce que l'utilisateur change ensuite n'est pas défait.
//!
//! Les mots se cherchent comme les mots-clés (sans casse ni accents) : pas
//! d'expression régulière, donc rien qu'un flux puisse faire durer.

use serde::{Deserialize, Serialize};

use super::keywords::{contains, fold, validate_word};
use crate::kinds::vulns::Severity;

/// Nombre maximal de règles.
pub const MAX_RULES: usize = 100;
/// Une règle ne garde plus rien dans une source qui a déjà autant d'articles
/// gardés : ils échappent au plafond de la base, un flux ne doit pas en profiter.
pub const MAX_KEPT_PER_SOURCE: u32 = 500;

/// Toutes les conditions présentes doivent être vraies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    #[serde(default)]
    pub id: i64,
    pub source_id: Option<i64>,
    pub category_id: Option<i64>,
    pub word: Option<String>,
    pub whole_word: bool,
    /// Cette sévérité ou une plus haute ; un article sans sévérité ne convient pas.
    pub min_severity: Option<Severity>,
    pub mark_read: bool,
    pub keep: bool,
    pub notify: bool,
}

impl Rule {
    /// Vérifie une règle saisie ou restaurée.
    pub fn validated(mut self) -> Result<Self, String> {
        self.id = 0;
        self.word = match self.word.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(word) => Some(validate_word(word)?),
        };
        self.whole_word &= self.word.is_some();
        if self.source_id.is_some() && self.category_id.is_some() {
            return Err("choisissez une source ou une catégorie, pas les deux".to_owned());
        }
        let no_condition = self.source_id.is_none()
            && self.category_id.is_none()
            && self.word.is_none()
            && self.min_severity.is_none();
        if no_condition {
            return Err("choisissez au moins une condition".to_owned());
        }
        if !(self.mark_read || self.keep || self.notify) {
            return Err("choisissez au moins une action".to_owned());
        }
        if self.mark_read && self.notify {
            return Err(
                "un article marqué lu n'est pas notifié : choisissez l'un des deux".to_owned(),
            );
        }
        Ok(self)
    }

    fn severe_enough(&self, severity: Option<Severity>) -> bool {
        self.min_severity
            .is_none_or(|min| severity.is_some_and(|s| s >= min))
    }
}

/// Ce que les règles demandent pour un article.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub mark_read: bool,
    pub keep: bool,
    pub notify: bool,
}

/// Règles qui concernent une source, mots repliés une fois pour toutes.
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    rules: Vec<(Rule, Option<String>)>,
}

impl RuleSet {
    pub fn new(rules: Vec<Rule>, source_id: i64, category_id: Option<i64>) -> Self {
        Self {
            rules: rules
                .into_iter()
                .filter(|r| r.source_id.is_none_or(|id| id == source_id))
                .filter(|r| r.category_id.is_none_or(|id| Some(id) == category_id))
                .map(|r| {
                    let word = r.word.as_deref().map(fold);
                    (r, word)
                })
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn looks_at_severity(&self) -> bool {
        self.rules.iter().any(|(r, _)| r.min_severity.is_some())
    }

    /// `before` : sévérité qu'avait un article déjà connu ; seules comptent alors
    /// les règles que la nouvelle sévérité vient de rendre vraies.
    pub fn outcome(
        &self,
        title: &str,
        summary: Option<&str>,
        severity: Option<Severity>,
        before: Option<Option<Severity>>,
    ) -> Outcome {
        let text = fold(&format!("{title}\n{}", summary.unwrap_or_default()));
        let mut outcome = Outcome::default();
        for (rule, word) in &self.rules {
            if !rule.severe_enough(severity)
                || before.is_some_and(|old| rule.severe_enough(old))
                || word
                    .as_deref()
                    .is_some_and(|w| !contains(&text, w, rule.whole_word))
            {
                continue;
            }
            outcome.mark_read |= rule.mark_read;
            outcome.keep |= rule.keep;
            outcome.notify |= rule.notify;
        }
        outcome
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
