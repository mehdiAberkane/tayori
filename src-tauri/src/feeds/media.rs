//! Description donnée par un flux dans ses balises média (`media:description`),
//! pour les articles sans autre texte : c'est là que YouTube met celle de ses
//! vidéos (TAY-77).

use feed_rs::model::Entry;

/// Ponctuation qui suit une adresse sans en faire partie.
const AFTER_URL: [char; 12] = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'', '»'];

/// Contenu HTML d'un article sans texte. `thumbnail` : vignette à montrer
/// au-dessus, pour une vidéo ; comme toute image, le lecteur ne la charge que si
/// l'utilisateur l'a demandé.
pub fn description(entry: &Entry, thumbnail: Option<&str>) -> Option<String> {
    let text = entry
        .media
        .iter()
        .filter_map(|m| m.description.as_ref())
        .find(|t| !t.content.trim().is_empty())
        .map(|t| {
            if t.content_type.to_string().starts_with("text/html") {
                t.content.clone()
            } else {
                plain_to_html(&t.content)
            }
        });
    let image =
        thumbnail.map(|url| format!("<p><img src=\"{}\" alt=\"Miniature\"></p>", escape(url)));
    match (image, text) {
        (None, None) => None,
        (image, text) => Some(image.unwrap_or_default() + &text.unwrap_or_default()),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Texte brut en HTML : tout est échappé, les retours à la ligne sont gardés et
/// les adresses http(s) deviennent des liens. Le lecteur le nettoie ensuite
/// comme n'importe quel contenu de flux.
fn plain_to_html(text: &str) -> String {
    let lines: Vec<String> = text
        .trim()
        .lines()
        .map(|line| line.split(' ').map(word).collect::<Vec<_>>().join(" "))
        .collect();
    format!("<p>{}</p>", lines.join("<br>"))
}

fn word(word: &str) -> String {
    if !word.starts_with("https://") && !word.starts_with("http://") {
        return escape(word);
    }
    let url = word.trim_end_matches(AFTER_URL);
    let after = escape(&word[url.len()..]);
    let url = escape(url);
    format!("<a href=\"{url}\">{url}</a>{after}")
}
