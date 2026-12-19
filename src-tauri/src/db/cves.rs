//! Fiche d'une CVE : les articles qui la citent, leurs scores, les produits
//! touchés et le statut « exploitée » (TAY-67).

use rusqlite::params;

use super::articles::{ARTICLE_COLUMNS, article_from_row};
use super::{Article, Database, DbResult};
use crate::kinds::vulns::Severity;

/// Articles montrés sur une fiche, les plus anciens d'abord.
pub const MAX_SHEET_ARTICLES: u32 = 200;
/// Produits touchés montrés sur une fiche.
pub const MAX_SHEET_PRODUCTS: u32 = 200;

/// Un produit touché, tel qu'un avis le décrit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffectedProduct {
    pub ecosystem: String,
    pub name: String,
    pub range: String,
}

/// Tout ce que la base sait d'une CVE.
#[derive(Debug, Clone, PartialEq)]
pub struct CveSheet {
    pub cve: String,
    /// Au catalogue KEV de la CISA.
    pub exploited: bool,
    /// Les articles qui la citent, du plus ancien au plus récent.
    pub articles: Vec<Article>,
    /// Les plus hauts scores donnés par ces articles.
    pub severity: Option<Severity>,
    pub cvss: Option<f64>,
    pub epss: Option<f64>,
    pub products: Vec<AffectedProduct>,
}

fn max_f64(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    values
        .flatten()
        .fold(None, |acc, v| Some(acc.map_or(v, |a: f64| a.max(v))))
}

impl Database {
    /// CVE citées par un article, dans l'ordre.
    pub fn article_cve_list(&self, article_id: i64) -> DbResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT cve FROM article_cves WHERE article_id = ?1 ORDER BY cve")?;
        let rows = stmt.query_map([article_id], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// La fiche d'une CVE, déjà validée (`cve_id`).
    pub fn cve_sheet(&self, cve: &str) -> DbResult<CveSheet> {
        let exploited: bool = self
            .conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM exploited_cves WHERE cve = ?1)")?
            .query_row([cve], |row| row.get(0))?;
        let mut articles: Vec<Article> = self
            .conn
            .prepare_cached(&format!(
                "SELECT {ARTICLE_COLUMNS} FROM articles
                 WHERE id IN (SELECT article_id FROM article_cves WHERE cve = ?1)
                 ORDER BY sort_at, id LIMIT ?2"
            ))?
            .query_map(params![cve, MAX_SHEET_ARTICLES], article_from_row)?
            .collect::<Result<_, _>>()?;
        self.mark_products(&mut articles)?;
        let products = self
            .conn
            .prepare_cached(
                "SELECT DISTINCT p.ecosystem, p.name, p.range FROM affected_products p
                 JOIN article_cves c ON c.article_id = p.article_id
                 WHERE c.cve = ?1
                 ORDER BY p.ecosystem, p.name, p.range LIMIT ?2",
            )?
            .query_map(params![cve, MAX_SHEET_PRODUCTS], |row| {
                Ok(AffectedProduct {
                    ecosystem: row.get(0)?,
                    name: row.get(1)?,
                    range: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(CveSheet {
            cve: cve.to_owned(),
            exploited,
            severity: articles.iter().filter_map(|a| a.severity).max(),
            cvss: max_f64(articles.iter().map(|a| a.cvss)),
            epss: max_f64(articles.iter().map(|a| a.epss)),
            articles,
            products,
        })
    }
}
