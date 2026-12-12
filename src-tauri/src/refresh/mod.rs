//! Actualisation : aller chercher les nouveaux articles des sources.
//!
//! - Requêtes conditionnelles (ETag, If-Modified-Since) : un flux inchangé ne
//!   donne lieu à aucune écriture d'article.
//! - `Retry-After` respecté : la source n'est pas revisitée avant la date demandée.
//! - Plusieurs sources en parallèle, avec une limite ; une source en erreur ne
//!   bloque pas les autres, et son erreur est gardée pour l'affichage.
//! - La base n'est verrouillée que le temps des lectures et écritures, jamais
//!   pendant une requête réseau ni pendant l'analyse de ce qui a été reçu.
//! - L'analyse se fait sur un fil à part : un flux lourd ne retarde pas les autres.

pub mod schedule;
pub mod scheduler;

use std::sync::Mutex;

use futures_util::stream::{self, StreamExt};
use serde::Serialize;
use url::Url;

use crate::db::{Database, index_texts};
use crate::kinds::SourceKind;
use crate::net::{Conditional, FeedFetch, Fetched, NetError, Validators};

/// Nombre de sources actualisées en même temps.
pub const MAX_PARALLEL_SOURCES: usize = 4;
/// Nouveaux articles enregistrés par source et par passage, sauf au premier.
pub const MAX_NEW_PER_PASS: usize = 100;

/// Résultat de l'actualisation d'une source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum SourceOutcome {
    /// Le flux a été lu ; `new_articles` nouveaux articles enregistrés.
    Updated { new_articles: usize },
    /// Le serveur a répondu « inchangé » (304).
    NotModified,
    /// Le site a demandé d'attendre : pas de requête cette fois.
    Postponed { until: i64 },
    /// Échec, avec le message gardé sur la source.
    Failed { error: String },
    /// La source n'existe plus (supprimée pendant l'actualisation).
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceReport {
    pub source_id: i64,
    #[serde(flatten)]
    pub outcome: SourceOutcome,
}

/// Bilan d'une actualisation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshReport {
    pub sources: Vec<SourceReport>,
    pub new_articles: usize,
    pub failed: usize,
}

impl RefreshReport {
    fn from_sources(mut sources: Vec<SourceReport>) -> Self {
        sources.sort_by_key(|s| s.source_id);
        let new_articles = sources
            .iter()
            .map(|s| match s.outcome {
                SourceOutcome::Updated { new_articles } => new_articles,
                _ => 0,
            })
            .sum();
        let failed = sources
            .iter()
            .filter(|s| matches!(s.outcome, SourceOutcome::Failed { .. }))
            .count();
        Self {
            sources,
            new_articles,
            failed,
        }
    }
}

pub(crate) fn lock(db: &Mutex<Database>) -> std::sync::MutexGuard<'_, Database> {
    // Un verrou empoisonné (panique ailleurs) ne doit pas bloquer l'actualisation :
    // la base reste cohérente grâce aux transactions.
    db.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Actualise une source.
pub async fn refresh_source<F: FeedFetch>(
    fetcher: &F,
    db: &Mutex<Database>,
    source_id: i64,
    now: i64,
) -> SourceReport {
    let outcome = refresh_inner(fetcher, db, source_id, now).await;
    SourceReport { source_id, outcome }
}

async fn refresh_inner<F: FeedFetch>(
    fetcher: &F,
    db: &Mutex<Database>,
    source_id: i64,
    now: i64,
) -> SourceOutcome {
    let state = match lock(db).fetch_state(source_id) {
        Ok(Some(state)) => state,
        Ok(None) => return SourceOutcome::Missing,
        Err(e) => {
            return SourceOutcome::Failed {
                error: e.to_string(),
            };
        }
    };
    if let Some(until) = state.retry_after_until.filter(|&until| until > now) {
        return SourceOutcome::Postponed { until };
    }

    let fail = |error: String, retry_after_until: Option<i64>| {
        // Si l'écriture de l'erreur échoue, on rend quand même l'erreur d'origine.
        let _ = lock(db).record_fetch_failure(source_id, now, &error, retry_after_until);
        SourceOutcome::Failed { error }
    };

    let kind = match SourceKind::from_db(&state.kind, state.link_selector.as_deref()) {
        Ok(kind) => kind,
        Err(e) => return fail(e, None),
    };
    let Ok(url) = Url::parse(&state.feed_url) else {
        return fail("adresse du flux invalide".to_owned(), None);
    };
    let validators = Validators {
        etag: state.etag,
        last_modified: state.last_modified,
    };
    let response = fetcher
        .fetch_conditional(&url, kind.max_bytes(), &validators)
        .await;

    match response {
        Ok(Conditional::NotModified) => {
            // Aucun article écrit ; seule la date du passage est notée.
            match lock(db).record_fetch_success(source_id, now, None) {
                Ok(()) => SourceOutcome::NotModified,
                Err(e) => SourceOutcome::Failed {
                    error: e.to_string(),
                },
            }
        }
        Ok(Conditional::Modified(fetched)) => {
            let Fetched {
                url,
                body,
                validators: v,
                ..
            } = fetched;
            let parsed = tokio::task::spawn_blocking(move || {
                let articles = kind.articles(&body, &url)?;
                let texts = index_texts(&articles);
                Ok::<_, String>((articles, texts))
            })
            .await
            .unwrap_or_else(|_| Err("le contenu reçu n'a pas pu être analysé".to_owned()));
            let (articles, texts) = match parsed {
                Ok(parsed) => parsed,
                Err(e) => return fail(e, None),
            };
            let mut guard = lock(db);
            // Le premier passage prend tout le flux ; ensuite, un flux qui change
            // ses identifiants à chaque fois ne remplit pas la base d'un coup.
            let max_new = if state.is_new {
                usize::MAX
            } else {
                MAX_NEW_PER_PASS
            };
            let written = guard
                .insert_indexed(source_id, &articles, &texts, now, max_new)
                .and_then(|report| {
                    if report.inserted > 0 {
                        guard.trim_source(source_id, now)?;
                    }
                    Ok(report)
                });
            let report = match written {
                Ok(report) => report,
                Err(e) => {
                    drop(guard);
                    return fail(e.to_string(), None);
                }
            };
            // Des articles attendent : sans validateurs, le prochain passage
            // reçoit de nouveau le flux entier au lieu d'un « rien de neuf ».
            let validators = if report.postponed > 0 {
                (None, None)
            } else {
                (v.etag.as_deref(), v.last_modified.as_deref())
            };
            match guard.record_fetch_success(source_id, now, Some(validators)) {
                Ok(()) => SourceOutcome::Updated {
                    new_articles: report.inserted,
                },
                Err(e) => SourceOutcome::Failed {
                    error: e.to_string(),
                },
            }
        }
        Err(NetError::RetryLater { after_secs }) => {
            let until = now.saturating_add(i64::try_from(after_secs).unwrap_or(i64::MAX));
            fail(NetError::RetryLater { after_secs }.to_string(), Some(until))
        }
        Err(e) => fail(e.to_string(), None),
    }
}

/// Actualise les sources données, `MAX_PARALLEL_SOURCES` à la fois.
pub async fn refresh_sources<F: FeedFetch>(
    fetcher: &F,
    db: &Mutex<Database>,
    source_ids: Vec<i64>,
    now: i64,
) -> RefreshReport {
    let reports: Vec<SourceReport> = stream::iter(source_ids)
        .map(|id| refresh_source(fetcher, db, id, now))
        .buffer_unordered(MAX_PARALLEL_SOURCES)
        .collect()
        .await;
    RefreshReport::from_sources(reports)
}

/// Actualise toutes les sources.
pub async fn refresh_all<F: FeedFetch>(
    fetcher: &F,
    db: &Mutex<Database>,
    now: i64,
) -> Result<RefreshReport, String> {
    let ids = lock(db).source_ids().map_err(|e| e.to_string())?;
    Ok(refresh_sources(fetcher, db, ids, now).await)
}

#[cfg(test)]
mod tests;
