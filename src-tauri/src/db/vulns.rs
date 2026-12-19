//! Failles exploitées (catalogue KEV) et CVE citées par les articles. Le
//! statut « exploitée » n'est pas écrit sur l'article : il se lit en croisant les
//! deux tables, donc une faille ajoutée plus tard au catalogue se voit aussi sur
//! les articles déjà reçus.

use rusqlite::params;

use super::articles::MAX_INDEXED_CHARS;
use super::{Database, DbResult};
use crate::feeds::clean_text_max;
use crate::kinds::vulns::{cited_cves, is_watched};

/// Les CVE des articles reçus avant la version 10 de la base sont relevées.
const KEY_INDEXED: &str = "cves_indexed";
const KEY_CHECKED: &str = "kev_checked_at";
const KEY_ETAG: &str = "kev_etag";
const KEY_MODIFIED: &str = "kev_last_modified";

/// Dernier passage sur le catalogue KEV.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExploitedState {
    pub checked_at: Option<i64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl Database {
    /// Relève, une seule fois, les CVE citées par les articles reçus avant que
    /// Tayori ne les note à l'arrivée.
    pub(super) fn index_old_cves(&mut self) -> DbResult<()> {
        if self.setting(KEY_INDEXED)?.is_some() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut cite =
                tx.prepare("INSERT OR IGNORE INTO article_cves (article_id, cve) VALUES (?1, ?2)")?;
            let mut stmt = tx.prepare(
                "SELECT a.id, a.title, coalesce(a.summary, ''), coalesce(c.content, '')
                 FROM articles a LEFT JOIN article_contents c ON c.article_id = a.id
                 WHERE a.title LIKE '%cve-%' OR a.summary LIKE '%cve-%' OR c.content LIKE '%cve-%'",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                let (title, summary): (String, String) = (row.get(1)?, row.get(2)?);
                let body = clean_text_max(&row.get::<_, String>(3)?, MAX_INDEXED_CHARS);
                for cve in cited_cves(&[&title, &summary, &body]) {
                    cite.execute(params![id, cve])?;
                }
            }
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, '1')",
            [KEY_INDEXED],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Une source suivie parle-t-elle de vulnérabilités ?
    pub fn follows_vulnerabilities(&self) -> DbResult<bool> {
        let mut stmt = self.conn.prepare_cached("SELECT feed_url FROM sources")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            if is_watched(row.get_ref(0)?.as_str().unwrap_or_default()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn exploited_state(&self) -> DbResult<ExploitedState> {
        Ok(ExploitedState {
            checked_at: self.setting(KEY_CHECKED)?.and_then(|v| v.parse().ok()),
            etag: self.setting(KEY_ETAG)?.filter(|v| !v.is_empty()),
            last_modified: self.setting(KEY_MODIFIED)?.filter(|v| !v.is_empty()),
        })
    }

    /// Note un passage sans rien changer à la liste.
    pub fn set_exploited_checked(&self, at: i64) -> DbResult<()> {
        self.set_setting(KEY_CHECKED, &at.to_string())
    }

    /// Remplace la liste des failles exploitées, d'un seul coup.
    pub fn replace_exploited(
        &mut self,
        cves: &[String],
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> DbResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM exploited_cves", [])?;
        {
            let mut stmt =
                tx.prepare_cached("INSERT OR IGNORE INTO exploited_cves (cve) VALUES (?1)")?;
            for cve in cves {
                stmt.execute(params![cve])?;
            }
        }
        tx.commit()?;
        self.set_setting(KEY_ETAG, etag.unwrap_or_default())?;
        self.set_setting(KEY_MODIFIED, last_modified.unwrap_or_default())
    }
}
