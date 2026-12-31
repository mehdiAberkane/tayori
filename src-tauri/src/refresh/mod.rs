//! Actualisation : aller chercher les nouveaux articles des sources.
//!
//! - Requêtes conditionnelles (ETag, If-Modified-Since) : un flux inchangé ne
//!   donne lieu à aucune écriture d'article ; un contenu identique au dernier
//!   reçu non plus, même sans validateurs (TAY-57).
//! - `Retry-After` respecté : la source n'est pas revisitée avant la date demandée.
//! - Plusieurs sources en parallèle, avec une limite ; une source en erreur ne
//!   bloque pas les autres, et son erreur est gardée pour l'affichage.
//! - La base n'est verrouillée que le temps des lectures et écritures, jamais
//!   pendant une requête réseau ni pendant l'analyse de ce qui a été reçu.
//! - L'analyse se fait sur un fil à part : un flux lourd ne retarde pas les autres.

pub mod health;
pub mod schedule;
pub mod scheduler;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use serde::Serialize;
use url::Url;

use crate::db::{Database, index_text};
use crate::feeds::MAX_FEED_BYTES;
use crate::kinds::SourceKind;
use crate::kinds::vulns::{KEV_URL, VulnFeed, exploited_cves, is_watched};
use crate::net::{Conditional, FeedFetch, Fetched, NetError, Validators};

/// Nombre de sources actualisées en même temps.
pub const MAX_PARALLEL_SOURCES: usize = 4;
/// Nouveaux articles enregistrés par source et par passage, sauf au premier.
pub const MAX_NEW_PER_PASS: usize = 100;

/// Longueur maximale gardée pour la nouvelle adresse d'une source.
const MAX_MOVED_URL_BYTES: usize = 2048;
/// Attente au plus demandée par une source en HTTP : un `Retry-After` a pu y
/// être injecté par le réseau pour la faire taire (TAY-47).
pub const MAX_INSECURE_RETRY_AFTER_SECS: u64 = 3 * 3600;

/// Vrai si rien sur le réseau n'a pu injecter cette redirection : la source est
/// en HTTPS, ou elle passe en HTTPS sur le même site.
fn trusted_move(from: &Url, to: &Url) -> bool {
    from.scheme() == "https" || (to.scheme() == "https" && to.host() == from.host())
}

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

    let kind =
        match SourceKind::from_db(&state.kind, state.link_selector.as_deref(), &state.feed_url) {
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
    // Les bases de vulnérabilités sont reconnues à leur adresse : elle ne change pas.
    let fixed = matches!(kind, SourceKind::Vuln(_)) || is_watched(&state.feed_url);
    let note_move = |db: &Database, to: Option<Url>| {
        let to = to
            .filter(|_| !fixed)
            .map(String::from)
            .filter(|to| *to != state.feed_url && to.len() <= MAX_MOVED_URL_BYTES);
        let trusted = to
            .as_deref()
            .and_then(|to| Url::parse(to).ok())
            .is_some_and(|to| trusted_move(&url, &to));
        // Un confort : son échec ne fait pas échouer le passage.
        let _ = db.note_move(source_id, to.as_deref(), trusted, now);
    };
    let url = kind.request_url(&url, now);
    if let SourceKind::Vuln(VulnFeed::Nvd { .. }) = kind {
        wait_for_nvd().await;
    }
    let response = fetcher
        .fetch_conditional(&url, kind.max_bytes(), &validators)
        .await;

    match response {
        Ok(Conditional::NotModified { moved_to }) => {
            // Aucun article écrit ; seule la date du passage est notée.
            let db = lock(db);
            note_move(&db, moved_to);
            match db.record_fetch_success(source_id, now, None) {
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
                moved_to,
                ..
            } = fetched;
            // Le même contenu que la dernière fois, pour la même source telle
            // qu'elle est réglée : rien à analyser ni à écrire (TAY-57).
            let known_hash = state.body_hash.clone().filter(|_| !state.is_new);
            let identity = [
                state.feed_url.clone(),
                state.kind.clone(),
                state.link_selector.clone().unwrap_or_default(),
            ];
            let parsed = tokio::task::spawn_blocking(move || {
                let hash = crate::fingerprint::fnv1a(
                    identity
                        .iter()
                        .map(|part| part.as_bytes())
                        .chain([url.as_str().as_bytes(), &body]),
                );
                if known_hash.as_deref() == Some(hash.as_str()) {
                    return Ok(None);
                }
                Ok::<_, String>(Some((kind.articles(&body, &url, now)?, hash)))
            })
            .await
            .unwrap_or_else(|_| Err("le contenu reçu n'a pas pu être analysé".to_owned()));
            let (articles, hash) = match parsed {
                Ok(Some(parsed)) => parsed,
                Ok(None) => {
                    let db = lock(db);
                    note_move(&db, moved_to);
                    let validators = (v.etag.as_deref(), v.last_modified.as_deref());
                    return match db.record_fetch_success(source_id, now, Some(validators)) {
                        Ok(()) => SourceOutcome::NotModified,
                        Err(e) => SourceOutcome::Failed {
                            error: e.to_string(),
                        },
                    };
                }
                Err(e) => return fail(e, None),
            };
            // Le texte de recherche n'est préparé que pour les articles à écrire.
            let known = match lock(db).known_articles(source_id, &articles) {
                Ok(known) => known,
                Err(e) => return fail(e.to_string(), None),
            };
            let indexed = tokio::task::spawn_blocking(move || {
                let texts: Vec<String> = articles
                    .iter()
                    .zip(&known)
                    .map(|(article, &known)| {
                        if known {
                            String::new()
                        } else {
                            index_text(article)
                        }
                    })
                    .collect();
                (articles, texts)
            })
            .await;
            let Ok((articles, texts)) = indexed else {
                return fail("le contenu reçu n'a pas pu être analysé".to_owned(), None);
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
                .prepare_rules(source_id)
                .and_then(|rules| {
                    let last_id = guard.last_article_id()?;
                    let report =
                        guard.insert_indexed(source_id, &articles, &texts, now, max_new)?;
                    // Avant le plafond : un article gardé par une règle y échappe.
                    if let Some(rules) = rules {
                        guard.apply_rules(source_id, &rules)?;
                    }
                    // Après les règles : le choix fait sur un autre ordinateur prime.
                    if report.inserted > 0 {
                        guard.apply_sync_marks(source_id, last_id)?;
                    }
                    Ok(report)
                })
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
            // Seulement une fois le contenu reconnu : une page de connexion ou de
            // parking ne fait pas une nouvelle adresse.
            note_move(&guard, moved_to);
            // Des articles attendent : sans validateurs, le prochain passage
            // reçoit de nouveau le flux entier au lieu d'un « rien de neuf ».
            // Pour la même raison, l'empreinte n'est gardée que si tout est écrit.
            let (validators, hash) = if report.postponed > 0 {
                ((None, None), None)
            } else {
                ((v.etag.as_deref(), v.last_modified.as_deref()), Some(hash))
            };
            let recorded = guard
                .record_fetch_success(source_id, now, Some(validators))
                .and_then(|()| guard.record_body_hash(source_id, hash.as_deref()));
            match recorded {
                Ok(()) => SourceOutcome::Updated {
                    new_articles: report.inserted,
                },
                Err(e) => SourceOutcome::Failed {
                    error: e.to_string(),
                },
            }
        }
        Err(NetError::RetryLater { after_secs }) => {
            let after_secs = if url.scheme() == "https" {
                after_secs
            } else {
                after_secs.min(MAX_INSECURE_RETRY_AFTER_SECS)
            };
            let until = now.saturating_add(i64::try_from(after_secs).unwrap_or(i64::MAX));
            fail(NetError::RetryLater { after_secs }.to_string(), Some(until))
        }
        Err(e) => fail(e.to_string(), None),
    }
}

/// La NVD accepte 5 requêtes par 30 secondes et conseille d'en espacer deux de 6
/// secondes : celles de plusieurs mots-clés attendent leur tour.
const NVD_SPACING: Duration = Duration::from_secs(6);
static LAST_NVD: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);

async fn wait_for_nvd() {
    let mut last = LAST_NVD.lock().await;
    if let Some(at) = *last {
        tokio::time::sleep(NVD_SPACING.saturating_sub(at.elapsed())).await;
    }
    *last = Some(Instant::now());
}

/// Temps entre deux passages sur le catalogue des failles exploitées.
pub const EXPLOITED_EVERY_SECS: i64 = 6 * 3600;
/// Après un échec, on réessaie plus tôt.
const EXPLOITED_RETRY_SECS: i64 = 30 * 60;

/// Tient à jour la liste des failles exploitées (catalogue KEV), si une source
/// suivie parle de vulnérabilités. Un échec laisse la liste connue en place.
pub async fn refresh_exploited<F: FeedFetch>(fetcher: &F, db: &Mutex<Database>, now: i64) {
    let state = {
        let db = lock(db);
        if !db.follows_vulnerabilities().unwrap_or(false) {
            return;
        }
        db.exploited_state().unwrap_or_default()
    };
    // Une horloge qui recule ne bloque rien.
    if state
        .checked_at
        .is_some_and(|at| at <= now && now - at < EXPLOITED_EVERY_SECS)
    {
        return;
    }
    let Ok(url) = Url::parse(KEV_URL) else { return };
    let validators = Validators {
        etag: state.etag,
        last_modified: state.last_modified,
    };
    let response = fetcher
        .fetch_conditional(&url, MAX_FEED_BYTES, &validators)
        .await;
    let updated = match response {
        Ok(Conditional::NotModified { .. }) => true,
        Ok(Conditional::Modified(fetched)) => exploited_cves(&fetched.body).is_ok_and(|cves| {
            let v = &fetched.validators;
            lock(db)
                .replace_exploited(&cves, v.etag.as_deref(), v.last_modified.as_deref())
                .is_ok()
        }),
        Err(_) => false,
    };
    let checked_at = if updated {
        now
    } else {
        now - EXPLOITED_EVERY_SECS + EXPLOITED_RETRY_SECS
    };
    let _ = lock(db).set_exploited_checked(checked_at);
}

/// Sources groupées par site, dans l'ordre donné : une seule requête à la fois
/// vers un même site, sinon 30 chaînes YouTube partent ensemble et le site
/// répond « trop de requêtes » (TAY-61).
fn by_host(db: &Mutex<Database>, source_ids: Vec<i64>) -> Vec<Vec<i64>> {
    let hosts: HashMap<i64, String> = lock(db)
        .list_sources()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| {
            let host = Url::parse(&s.feed_url).ok()?.host_str()?.to_owned();
            Some((s.id, host))
        })
        .collect();
    let mut groups: Vec<Vec<i64>> = Vec::new();
    let mut group_of: HashMap<&str, usize> = HashMap::new();
    for id in source_ids {
        match hosts.get(&id).map(String::as_str) {
            Some(host) if group_of.contains_key(host) => groups[group_of[host]].push(id),
            host => {
                if let Some(host) = host {
                    group_of.insert(host, groups.len());
                }
                groups.push(vec![id]);
            }
        }
    }
    groups
}

/// Actualise les sources données : `MAX_PARALLEL_SOURCES` sites à la fois, les
/// sources d'un même site l'une après l'autre.
pub async fn refresh_sources<F: FeedFetch>(
    fetcher: &F,
    db: &Mutex<Database>,
    source_ids: Vec<i64>,
    now: i64,
) -> RefreshReport {
    refresh_exploited(fetcher, db, now).await;
    let reports: Vec<Vec<SourceReport>> = stream::iter(by_host(db, source_ids))
        .map(|group| async move {
            let mut reports = Vec::with_capacity(group.len());
            for id in group {
                reports.push(refresh_source(fetcher, db, id, now).await);
            }
            reports
        })
        .buffer_unordered(MAX_PARALLEL_SOURCES)
        .collect()
        .await;
    RefreshReport::from_sources(reports.into_iter().flatten().collect())
}

/// Actualisation demandée à la main, de toutes les sources (`None`) ou d'une
/// seule : l'attente des sources en HTTP, qui a pu être injectée, est oubliée.
pub fn allow_manual_refresh(db: &Mutex<Database>, source_id: Option<i64>) {
    // Son échec laisse l'attente en place, sans plus.
    let _ = lock(db).forget_insecure_waits(source_id);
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
