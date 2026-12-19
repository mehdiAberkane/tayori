//! Doublons : la même annonce reprise par plusieurs sources forme un groupe.
//!
//! Deux articles de sources différentes sont réunis s'ils mènent à la même
//! adresse (nettoyée de ses paramètres de suivi), ou portent le même titre à
//! peu de jours d'écart. Un groupe a au plus un article par source : sa taille
//! est donc le nombre de sources qui en parlent. Les avis des sources de
//! vulnérabilités restent seuls : un article de presse de même titre cacherait la
//! sévérité et les produits touchés. Rien n'est cherché sur le
//! réseau : une adresse raccourcie n'est pas suivie.

use rusqlite::{Connection, OptionalExtension, params};
use url::Url;

use super::articles::{ARTICLE_COLUMNS, article_from_row};
use super::{Article, Database, DbResult};
use crate::alerts::keywords::fold;

const DAY: i64 = 86_400;
/// Écart entre deux articles qui mènent à la même adresse.
const URL_WINDOW: i64 = 30 * DAY;
/// Écart entre deux articles de même titre : plus court, car un titre peut
/// revenir (« Mises à jour de sécurité de décembre »).
const TITLE_WINDOW: i64 = 3 * DAY;
/// Au-delà, un article n'a pas de clé : elles restent courtes en base.
const MAX_KEY_BYTES: usize = 512;
/// Un titre plus court est trop vague pour réunir deux articles.
const MIN_TITLE_WORDS: usize = 4;
const MIN_TITLE_CHARS: usize = 20;
/// Articles de même clé examinés : un flux qui répète la même adresse partout
/// ne ralentit pas l'enregistrement.
const MAX_CANDIDATES: u32 = 50;

/// Les articles reçus avant la version 15 de la base sont regroupés.
const KEY_GROUPED: &str = "articles_grouped";

/// Paramètres qui ne disent que d'où vient le lecteur.
const TRACKING: [&str; 14] = [
    "fbclid", "gclid", "dclid", "msclkid", "yclid", "igshid", "mc_cid", "mc_eid", "ref", "ref_src",
    "referrer", "cmpid", "xtor", "_hsenc",
];
const TRACKING_PREFIXES: [&str; 3] = ["utm_", "at_", "pk_"];

/// Adresse débarrassée de ce qui ne change pas la page : http ou https, `www.`,
/// ancre, paramètres de suivi et leur ordre, barre finale. `None` pour une
/// page d'accueil, vers laquelle des articles sans rapport peuvent pointer.
pub(super) fn url_key(url: &str) -> Option<String> {
    let url = Url::parse(url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    let mut query: Vec<_> = url
        .query_pairs()
        .filter(|(name, _)| {
            let name = name.to_ascii_lowercase();
            !TRACKING.contains(&name.as_str())
                && !TRACKING_PREFIXES.iter().any(|p| name.starts_with(p))
        })
        .collect();
    query.sort();
    let path = url.path().trim_end_matches('/');
    // « #/article/3 » ou « #!/article/3 » : l'ancre désigne alors la page.
    let route = url
        .fragment()
        .filter(|f| f.starts_with('/') || f.starts_with('!'));
    if path.is_empty() && query.is_empty() && route.is_none() {
        return None;
    }
    let mut key = host.strip_prefix("www.").unwrap_or(host).to_owned();
    if let Some(port) = url.port() {
        key.push_str(&format!(":{port}"));
    }
    key.push_str(path);
    if !query.is_empty() {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(query)
            .finish();
        key.push('?');
        key.push_str(&query);
    }
    if let Some(route) = route {
        key.push('#');
        key.push_str(route);
    }
    (key.len() <= MAX_KEY_BYTES).then_some(key)
}

fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Mots du titre, sans casse, accents ni ponctuation, ni le nom de la source
/// que certains flux ajoutent à la fin. `None` si le titre est trop vague.
pub(super) fn title_key(title: &str, source: &str) -> Option<String> {
    let mut title = words(title);
    let source = words(source);
    if !source.is_empty() && title.ends_with(&source) {
        title.truncate(title.len() - source.len());
    }
    let key = title.join(" ");
    let clear = title.len() >= MIN_TITLE_WORDS && key.chars().count() >= MIN_TITLE_CHARS;
    (clear && key.len() <= MAX_KEY_BYTES).then_some(key)
}

/// Article à placer dans un groupe.
pub(super) struct Newcomer<'a> {
    pub id: i64,
    pub source_id: i64,
    pub source_title: &'a str,
    pub url: Option<&'a str>,
    pub title: &'a str,
    pub sort_at: i64,
}

/// Article de même clé, d'une autre source, dont le groupe n'a encore rien de
/// la source du nouveau.
fn find_sql(key: &'static str) -> String {
    format!(
        "SELECT c.id, c.group_id FROM (
             SELECT id, source_id, sort_at, group_id FROM articles
             WHERE {key} = ?1 AND id <> ?2 ORDER BY id DESC LIMIT ?5) c
         WHERE c.source_id <> ?3 AND abs(c.sort_at - ?4) <= ?6
           AND NOT EXISTS (
             SELECT 1 FROM articles m WHERE m.group_id = c.group_id AND m.source_id = ?3)
         LIMIT 1"
    )
}

/// Note les clés d'un article qui vient d'être écrit, et le réunit à ceux qui
/// disent la même chose.
pub(super) fn assign(conn: &Connection, new: &Newcomer) -> rusqlite::Result<()> {
    let url = new.url.and_then(url_key);
    let title = title_key(new.title, new.source_title);
    let find = |column: &'static str, key: &Option<String>, window: i64| {
        let Some(key) = key else { return Ok(None) };
        conn.prepare_cached(&find_sql(column))?
            .query_row(
                params![
                    key,
                    new.id,
                    new.source_id,
                    new.sort_at,
                    MAX_CANDIDATES,
                    window
                ],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .optional()
    };
    let twin = match find("url_key", &url, URL_WINDOW)? {
        None => find("title_key", &title, TITLE_WINDOW)?,
        found => found,
    };
    let group = match twin {
        None => None,
        Some((_, Some(group))) => Some(group),
        Some((id, None)) => {
            let group: i64 = conn
                .prepare_cached(
                    "SELECT coalesce(max(group_id), 0) + 1 FROM articles WHERE group_id IS NOT NULL",
                )?
                .query_row([], |row| row.get(0))?;
            conn.prepare_cached("UPDATE articles SET group_id = ?2 WHERE id = ?1")?
                .execute(params![id, group])?;
            Some(group)
        }
    };
    conn.prepare_cached(
        "UPDATE articles SET url_key = ?2, title_key = ?3, group_id = ?4 WHERE id = ?1",
    )?
    .execute(params![new.id, url, title, group])?;
    Ok(())
}

impl Database {
    /// Regroupe, une seule fois, les articles récents reçus avant que Tayori ne
    /// le fasse à l'arrivée.
    pub(super) fn group_old_articles(&mut self) -> DbResult<()> {
        if self.setting(KEY_GROUPED)?.is_some() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "SELECT a.id, a.source_id, s.title, a.url, a.title, a.sort_at
                 FROM articles a JOIN sources s ON s.id = a.source_id AND s.is_vuln = 0
                 WHERE a.sort_at >= (SELECT max(sort_at) FROM articles) - ?1
                 ORDER BY a.id",
            )?;
            let recent = stmt
                .query_map([URL_WINDOW], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, source_id, source_title, url, title, sort_at) in &recent {
                assign(
                    &tx,
                    &Newcomer {
                        id: *id,
                        source_id: *source_id,
                        source_title,
                        url: url.as_deref(),
                        title,
                        sort_at: *sort_at,
                    },
                )?;
            }
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, '1')",
            [KEY_GROUPED],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Marque un article lu, et avec lui ses doublons qui mènent à la même
    /// adresse ; ou non lu, lui seul. Un doublon de même titre seulement reste
    /// non lu : un flux qui recopie un titre ne fait pas disparaître l'article
    /// recopié (TAY-45).
    ///
    /// `read_at` garde la date de la première lecture : seule une lecture
    /// article par article la pose, ni « Tout marquer comme lu » ni une règle,
    /// pour repérer les sources jamais lues (TAY-65).
    pub fn set_read(&self, article_id: i64, read: bool, now: i64) -> DbResult<bool> {
        let n = if read {
            self.conn
                .prepare_cached(
                    "UPDATE articles SET is_read = 1, read_at = coalesce(read_at, ?2) WHERE id = ?1
                        OR (group_id, url_key) =
                           (SELECT group_id, url_key FROM articles WHERE id = ?1)",
                )?
                .execute(rusqlite::params![article_id, now])?
        } else {
            self.conn
                .prepare_cached("UPDATE articles SET is_read = 0, read_at = NULL WHERE id = ?1")?
                .execute([article_id])?
        };
        Ok(n > 0)
    }

    /// Les autres articles du groupe, du plus récent au plus ancien.
    pub fn article_twins(&self, article_id: i64) -> DbResult<Vec<Article>> {
        let mut twins = self
            .conn
            .prepare_cached(&format!(
                "SELECT {ARTICLE_COLUMNS} FROM articles
                 WHERE group_id = (SELECT group_id FROM articles WHERE id = ?1) AND id <> ?1
                 ORDER BY sort_at DESC, id DESC"
            ))?
            .query_map([article_id], article_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        self.mark_products(&mut twins)?;
        Ok(twins)
    }
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod tests;
