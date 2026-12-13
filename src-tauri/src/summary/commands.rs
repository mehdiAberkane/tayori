//! Commandes du résumé et de ses réglages.

use serde::Serialize;
use tauri::State;

use super::{Summarizer, SummaryError, key, prepare};
use crate::commands::AppDb;
use crate::db::{AiProvider, AiSettings};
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

#[tauri::command]
pub fn get_ai_settings(db: State<'_, AppDb>) -> Result<AiSettings, String> {
    lock(&db.0).ai_settings().map_err(|e| e.to_string())
}

#[tauri::command]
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

/// Résume un article avec le modèle choisi dans les réglages.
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
    let text = match settings.provider {
        AiProvider::Off => return Err("les résumés sont coupés dans les réglages".to_owned()),
        AiProvider::Ollama => summarizer.with_ollama(&settings.ollama_model, &input).await,
        AiProvider::Claude => match vault(key::read).await? {
            Some(key) => summarizer.with_claude(&key, &input).await,
            None => Err(SummaryError::MissingKey),
        },
    }
    .map_err(|e| e.to_string())?;
    Ok(Summary {
        text,
        truncated: input.truncated,
        provider: settings.provider,
    })
}

#[tauri::command]
pub fn cancel_summary(summarizer: State<'_, Summarizer>) {
    summarizer.cancel();
}
