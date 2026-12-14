//! API Claude, en HTTP direct (il n'y a pas de SDK officiel en Rust) :
//! <https://platform.claude.com/docs/en/api/messages>.

use reqwest::header::HeaderValue;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use super::{Input, SummaryError, post_json, read_json, service_error};

pub const URL: &str = "https://api.anthropic.com/v1/messages";
pub const MODEL: &str = "claude-opus-5-5";
const API_VERSION: &str = "2026-10-21";
/// Si le modèle décline, l'API retente avec celui qu'Anthropic recommande.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Réflexion comprise ; borne aussi le prix d'un résumé.
const MAX_TOKENS: u32 = 8_000;

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    content: Vec<Block>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
}

pub(super) async fn ask(
    client: &Client,
    url: &Url,
    key: &str,
    input: &Input,
) -> Result<String, SummaryError> {
    let mut key = HeaderValue::from_str(key).map_err(|_| SummaryError::RefusedKey)?;
    // Jamais écrite dans un journal ni un message d'erreur.
    key.set_sensitive(true);
    let body = json!({
        "model": MODEL,
        "max_tokens": MAX_TOKENS,
        // Un résumé ne demande pas de longue réflexion.
        "output_config": { "effort": "low" },
        "fallbacks": "default",
        "system": input.instructions,
        "messages": [{ "role": "user", "content": input.message }],
    });
    let request = client
        .post(url.clone())
        .timeout(input.timeout)
        .header("x-api-key", key)
        .header("anthropic-version", API_VERSION)
        .header("anthropic-beta", FALLBACK_BETA);
    let response = post_json(request, &body).await?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => SummaryError::RefusedKey,
            StatusCode::TOO_MANY_REQUESTS => SummaryError::RateLimited,
            _ => {
                let detail: Value = read_json(response).await.unwrap_or_default();
                service_error(
                    status,
                    detail["error"]["message"].as_str().unwrap_or_default(),
                )
            }
        });
    }
    let answer: Answer = read_json(response).await?;
    // À lire avant le contenu : un refus peut laisser un début de texte.
    if answer.stop_reason.as_deref() == Some("refusal") {
        return Err(SummaryError::Refused);
    }
    let mut text: String = answer
        .content
        .iter()
        .filter(|b| b.kind == "text")
        .map(|b| b.text.as_str())
        .collect();
    if answer.stop_reason.as_deref() == Some("max_tokens") && !text.is_empty() {
        text.push('…');
    }
    Ok(text)
}
