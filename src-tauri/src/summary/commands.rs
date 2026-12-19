//! Commandes du résumé et de ses réglages.

use futures_util::future::Abortable;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

use super::digest::{self, DigestRun, Progress};
use super::{Summarizer, SummaryError, Writer, chosen_model, key, prepare};
use crate::commands::{AppDb, now};
use crate::db::{AiProvider, AiSettings, Digest};
use crate::refresh::lock;

/// Longueur maximale d'un nom de modèle.
const MAX_MODEL_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub text: String,
    /// Seul le début de l'article a été lu.
    pub truncated: bool,
    pub provider: AiProvider,
}

/// Le coffre du système peut attendre une réponse de l'utilisateur : jamais dans
/// le fil de la fenêtre.
async fn vault<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command(async)]
pub fn get_ai_settings(db: State<'_, AppDb>) -> Result<AiSettings, String> {
    lock(&db.0).ai_settings().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn update_ai_settings(
    db: State<'_, AppDb>,
    provider: AiProvider,
    ollama_model: String,
) -> Result<AiSettings, String> {
    let model = ollama_model.trim();
    if model.chars().count() > MAX_MODEL_CHARS {
        return Err("nom de modèle trop long".to_owned());
    }
    let db = lock(&db.0);
    db.save_ai_settings(provider, model)
        .and_then(|()| db.ai_settings())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_ollama_models(summarizer: State<'_, Summarizer>) -> Result<Vec<String>, String> {
    summarizer.ollama_models().await.map_err(|e| e.to_string())
}

/// Range la clé dans le coffre du système. Elle n'en ressort que vers l'API.
#[tauri::command]
pub async fn set_claude_key(db: State<'_, AppDb>, key: String) -> Result<AiSettings, String> {
    let key = key::validate(&key)?.to_owned();
    vault(move || key::store(&key)).await?;
    let db = lock(&db.0);
    db.set_has_claude_key(true)
        .and_then(|()| db.ai_settings())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_claude_key(db: State<'_, AppDb>) -> Result<AiSettings, String> {
    vault(key::delete).await?;
    let db = lock(&db.0);
    db.set_has_claude_key(false)
        .and_then(|()| db.ai_settings())
        .map_err(|e| e.to_string())
}

/// Le modèle choisi dans les réglages, avec la clé sortie du coffre s'il en faut une.
async fn writer(settings: &AiSettings) -> Result<Writer, String> {
    match settings.provider {
        AiProvider::Off => Err("les résumés sont coupés dans les réglages".to_owned()),
        AiProvider::Ollama => Ok(Writer::Ollama(settings.ollama_model.clone())),
        AiProvider::Claude => vault(key::read)
            .await?
            .map(Writer::Claude)
            .ok_or_else(|| SummaryError::MissingKey.to_string()),
    }
}

/// Résume un article avec le modèle choisi dans les réglages. Un résumé déjà
/// écrit par le même modèle d'après le même texte est rendu sans rien demander
/// (TAY-58), avant même de sortir la clé du coffre.
#[tauri::command]
pub async fn summarize_article(
    db: State<'_, AppDb>,
    summarizer: State<'_, Summarizer>,
    article_id: i64,
) -> Result<Summary, String> {
    let (settings, title, html) = {
        let db = lock(&db.0);
        let gone = || "cet article n'existe plus".to_owned();
        let article = db
            .get_article(article_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(gone)?;
        let (content, _) = db
            .article_content(article_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(gone)?;
        (
            db.ai_settings().map_err(|e| e.to_string())?,
            article.title,
            content.or(article.summary).unwrap_or_default(),
        )
    };
    let input = prepare(&title, &html).map_err(|e| e.to_string())?;
    if let Some((provider, model)) = chosen_model(&settings) {
        let fingerprint = input.fingerprint(provider, model);
        if let Some(kept) = lock(&db.0)
            .article_summary(article_id, &fingerprint)
            .map_err(|e| e.to_string())?
        {
            return Ok(Summary {
                text: kept.text,
                truncated: kept.truncated,
                provider: kept.provider,
            });
        }
    }
    let writer = writer(&settings).await?;
    let text = summarizer
        .summarize(&writer, &input)
        .await
        .map_err(|e| e.to_string())?;
    let fingerprint = input.fingerprint(writer.provider(), writer.model());
    lock(&db.0)
        .save_article_summary(
            article_id,
            writer.provider(),
            writer.model(),
            &fingerprint,
            (&text, input.truncated),
            now(),
        )
        .map_err(|e| e.to_string())?;
    Ok(Summary {
        text,
        truncated: input.truncated,
        provider: writer.provider(),
    })
}

#[tauri::command]
pub fn cancel_summary(summarizer: State<'_, Summarizer>) {
    summarizer.cancel();
}

/// Ce que montre la vue « Résumé du jour ».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestOverview {
    /// Modèle prêt à écrire ; absent si les résumés sont coupés ou mal réglés.
    pub provider: Option<AiProvider>,
    /// Catégories à résumer maintenant : autant de demandes au modèle.
    pub topics: usize,
    pub running: Option<Progress>,
    /// Pourquoi le dernier essai s'est arrêté.
    pub error: Option<String>,
    pub digests: Vec<Digest>,
}

#[tauri::command(async)]
pub fn get_digests(
    db: State<'_, AppDb>,
    run: State<'_, DigestRun>,
) -> Result<DigestOverview, String> {
    let (running, error) = run.status();
    let db = lock(&db.0);
    Ok(DigestOverview {
        provider: db.ai_settings()?.ready(),
        topics: db
            .digest_topics(now() - digest::PERIOD_SECS, digest::MAX_TOPICS)?
            .len(),
        running,
        error,
        digests: db.list_digests()?,
    })
}

/// Lance le résumé du jour et rend la main : la fenêtre suit par l'événement
/// « digest », et peut se fermer sans l'arrêter.
#[tauri::command]
pub async fn start_digest<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    run: State<'_, DigestRun>,
) -> Result<(), String> {
    let settings = lock(&db.0).ai_settings()?;
    let writer = writer(&settings).await?;
    let registration = run
        .begin()
        .ok_or_else(|| "un résumé du jour est déjà en cours".to_owned())?;
    tauri::async_runtime::spawn(async move {
        let (db, run) = (app.state::<AppDb>(), app.state::<DigestRun>());
        let changed = || {
            let _ = app.emit("digest", ());
        };
        let progress = |done, total| {
            run.advance(done, total);
            changed();
        };
        let summarizer = app.state::<Summarizer>();
        let work = digest::write(&db.0, &summarizer, &writer, now(), &progress);
        // Annulé : l'utilisateur le sait, il n'y a pas d'erreur à montrer.
        let result = Abortable::new(work, registration).await.unwrap_or(Ok(()));
        run.finish(result.err());
        changed();
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_digest(run: State<'_, DigestRun>) {
    run.cancel();
}
