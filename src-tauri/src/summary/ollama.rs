//! Ollama, sur ce PC seulement : <https://docs.ollama.com/api>.

use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use super::{Input, SummaryError, post_json, read_json, service_error};

/// Adresse fixe : ni un flux ni la fenêtre ne peuvent en choisir une autre.
pub const URL: &str = "http://127.0.0.1:11434/";

/// Contexte demandé. Sans lui, Ollama coupe le début du message sans le dire.
const CONTEXT_TOKENS: u32 = 16_384;
const MAX_OUTPUT_TOKENS: u32 = 1_500;

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    name: String,
    /// Présents pour un modèle « cloud », exécuté chez Ollama.
    remote_host: Option<String>,
    remote_model: Option<String>,
    /// Absent d'anciennes versions d'Ollama.
    capabilities: Option<Vec<String>>,
}

impl Model {
    fn is_local(&self) -> bool {
        let tag = self.name.rsplit_once(':').map_or("", |(_, tag)| tag);
        self.remote_host.is_none()
            && self.remote_model.is_none()
            && tag != "cloud"
            && !tag.ends_with("-cloud")
    }

    fn can_write(&self) -> bool {
        self.capabilities
            .as_ref()
            .is_none_or(|c| c.iter().any(|c| c == "completion"))
    }
}

#[derive(Deserialize)]
struct Answer {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: String,
}

fn at(base: &Url, path: &str) -> Result<Url, SummaryError> {
    base.join(path)
        .map_err(|e| SummaryError::Network(e.to_string()))
}

fn unreachable(e: SummaryError) -> SummaryError {
    match e {
        SummaryError::Network(_) => SummaryError::OllamaUnreachable,
        other => other,
    }
}

/// Modèles de texte qui tournent sur ce PC : ceux qui enverraient l'article chez
/// Ollama sont écartés.
pub(super) async fn local_models(client: &Client, base: &Url) -> Result<Vec<String>, SummaryError> {
    let response = client
        .get(at(base, "api/tags")?)
        .send()
        .await
        .map_err(|e| unreachable(super::network_error(&e)))?;
    if !response.status().is_success() {
        return Err(service_error(response.status(), ""));
    }
    let tags: Tags = read_json(response).await?;
    Ok(tags
        .models
        .into_iter()
        .filter(|m| m.is_local() && m.can_write())
        .map(|m| m.name)
        .collect())
}

pub(super) async fn ask(
    client: &Client,
    base: &Url,
    model: &str,
    input: &Input,
) -> Result<String, SummaryError> {
    // Vérifié à chaque fois : un nom enregistré a pu changer de nature.
    if !local_models(client, base).await?.iter().any(|m| m == model) {
        return Err(SummaryError::ModelNotLocal);
    }
    let body = json!({
        "model": model,
        "stream": false,
        "messages": [
            { "role": "system", "content": input.instructions },
            { "role": "user", "content": input.message },
        ],
        "options": { "num_ctx": CONTEXT_TOKENS, "num_predict": MAX_OUTPUT_TOKENS },
    });
    let response = post_json(
        client.post(at(base, "api/chat")?).timeout(input.timeout),
        &body,
    )
    .await
    .map_err(unreachable)?;
    let status = response.status();
    if !status.is_success() {
        let detail: Value = read_json(response).await.unwrap_or_default();
        return Err(service_error(
            status,
            detail["error"].as_str().unwrap_or_default(),
        ));
    }
    let answer: Answer = read_json(response).await?;
    Ok(answer.message.content)
}
