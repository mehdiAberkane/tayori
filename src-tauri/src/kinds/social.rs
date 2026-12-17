//! Comptes Mastodon (et compatibles) et Bluesky écrits sous forme de
//! pseudo. Leur page de profil déclare un flux : il suffit d'en trouver
//! l'adresse. Une adresse de profil collée telle quelle n'a besoin de rien.

use url::Url;

/// Nom que Bluesky donne par défaut à ses comptes.
const BLUESKY_SUFFIX: &str = ".bsky.social";

fn is_user_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Page de profil de `@nom@instance.tld` ou de `@nom.bsky.social`. Un autre
/// `@nom` reste un pseudo YouTube.
pub fn profile_url(input: &str) -> Option<Url> {
    let handle = input.trim().strip_prefix('@')?;
    if let Some((user, host)) = handle.split_once('@') {
        let is_host = is_user_name(host) && host.contains('.');
        if !is_user_name(user) || !is_host {
            return None;
        }
        return Url::parse(&format!("https://{host}/@{user}")).ok();
    }
    let handle = handle.to_ascii_lowercase();
    let name = handle.strip_suffix(BLUESKY_SUFFIX)?;
    is_user_name(name)
        .then(|| Url::parse(&format!("https://bsky.app/profile/{handle}")).ok())
        .flatten()
}
