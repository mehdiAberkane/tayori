//! Règles de tri : enregistrement, et application aux articles d'un passage.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};

use super::{Database, DbResult};
use crate::alerts::rules::{MAX_KEPT_PER_SOURCE, Rule, RuleSet};
use crate::kinds::vulns::Severity;

/// État d'une source avant un passage, pour reconnaître ce qu'il apporte.
#[derive(Debug)]
pub struct RulePass {
    rules: RuleSet,
    last_id: i64,
    /// Sévérités connues, si une règle les regarde : la NVD publie souvent une
    /// faille avant son score.
    severities: HashMap<i64, Option<Severity>>,
}

fn severity_of(value: Option<String>) -> Option<Severity> {
    value.as_deref().and_then(Severity::parse)
}

impl Database {
    /// Toutes les règles, dans l'ordre de leur création.
    pub fn list_rules(&self) -> DbResult<Vec<Rule>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, source_id, category_id, word, whole_word, min_severity,
                    mark_read, keep, notify
             FROM rules ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Rule {
                id: row.get(0)?,
                source_id: row.get(1)?,
                category_id: row.get(2)?,
                word: row.get(3)?,
                whole_word: row.get(4)?,
                min_severity: severity_of(row.get(5)?),
                mark_read: row.get(6)?,
                keep: row.get(7)?,
                notify: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ajoute une règle déjà validée. Une source ou une catégorie inconnue est
    /// refusée par la clé étrangère.
    pub fn insert_rule(&self, rule: &Rule) -> DbResult<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO rules (source_id, category_id, word, whole_word, min_severity,
                                    mark_read, keep, notify)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                rule.source_id,
                rule.category_id,
                rule.word,
                rule.whole_word,
                rule.min_severity.map(Severity::as_str),
                rule.mark_read,
                rule.keep,
                rule.notify,
            ])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_rule(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM rules WHERE id = ?1")?
            .execute([id])?;
        Ok(n > 0)
    }

    /// À appeler avant d'écrire les articles d'une source ; `None` si aucune
    /// règle ne la concerne.
    pub fn prepare_rules(&self, source_id: i64) -> DbResult<Option<RulePass>> {
        let rules = self.list_rules()?;
        if rules.is_empty() {
            return Ok(None);
        }
        let category: Option<i64> = self
            .conn
            .prepare_cached("SELECT category_id FROM sources WHERE id = ?1")?
            .query_row([source_id], |row| row.get(0))
            .optional()?
            .flatten();
        let rules = RuleSet::new(rules, source_id, category);
        if rules.is_empty() {
            return Ok(None);
        }
        let severities = if rules.looks_at_severity() {
            self.conn
                .prepare_cached("SELECT id, severity FROM articles WHERE source_id = ?1")?
                .query_map([source_id], |row| {
                    Ok((row.get(0)?, severity_of(row.get(1)?)))
                })?
                .collect::<Result<_, _>>()?
        } else {
            HashMap::new()
        };
        Ok(Some(RulePass {
            rules,
            last_id: self.last_article_id()?,
            severities,
        }))
    }

    /// Applique les règles aux articles que le passage a apportés, et à ceux dont
    /// il a changé la sévérité.
    pub fn apply_rules(&self, source_id: i64, pass: &RulePass) -> DbResult<()> {
        let mut kept: u32 = self
            .conn
            .prepare_cached("SELECT count(*) FROM articles WHERE source_id = ?1 AND is_kept = 1")?
            .query_row([source_id], |row| row.get(0))?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, summary, severity FROM articles
             WHERE source_id = ?1 AND (id > ?2 OR (?3 AND severity IS NOT NULL))
             ORDER BY sort_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map(
                params![source_id, pass.last_id, !pass.severities.is_empty()],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        severity_of(row.get(3)?),
                    ))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let mut update = self.conn.prepare_cached(
            "UPDATE articles SET is_read = max(is_read, ?2), is_kept = max(is_kept, ?3),
                                 notify_pending = ?4
             WHERE id = ?1",
        )?;
        for (id, title, summary, severity) in rows {
            let before = pass.severities.get(&id).copied();
            if before == Some(severity) {
                continue;
            }
            let todo = pass
                .rules
                .outcome(&title, summary.as_deref(), severity, before);
            let keep = todo.keep && kept < MAX_KEPT_PER_SOURCE;
            if todo.mark_read || keep || todo.notify {
                update.execute(params![id, todo.mark_read, keep, todo.notify])?;
                kept += u32::from(keep);
            }
        }
        Ok(())
    }

    /// Oublie les notifications demandées par des règles : elles ont été
    /// montrées, ou leurs articles sont arrivés sous les yeux de l'utilisateur.
    pub fn clear_rule_notices(&self) -> DbResult<()> {
        self.conn
            .prepare_cached("UPDATE articles SET notify_pending = 0 WHERE notify_pending = 1")?
            .execute([])?;
        Ok(())
    }
}
