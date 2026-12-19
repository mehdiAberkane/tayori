//! Produits surveillés et avis qui les touchent. Le lien n'est pas écrit : il se
//! lit en croisant `affected_products` (ce que disent les avis) et
//! `watched_products` (ce que suit l'utilisateur), comme pour les failles
//! exploitées. Un SBOM importé ou retiré change donc aussi les avis déjà reçus.

use std::collections::{BTreeSet, HashSet};

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, params};

use super::{Article, Database, DbResult};
use crate::kinds::vulns::{ECOSYSTEMS, VulnFeed};
use crate::products::{
    Affected, MAX_AFFECTED_PER_ARTICLE, Package, Product, Project, Watchlist, product_name,
    title_cites, version,
};

const KEY_NOTIFY: &str = "products_notify";
/// Produits nommés sur un même article.
const MAX_LABELS: usize = 5;

/// Articles qui touchent un produit surveillé (condition sur `articles`).
/// Évaluée pour chaque ligne parcourue seulement, par la clé de
/// `affected_products` : sans quoi toute la jointure des produits surveillés
/// était refaite à chaque page (TAY-60). Les noms sans préfixe (`id`,
/// `source_id`, `title`) désignent l'article : `affected_products` n'a pas ces
/// colonnes, et la condition sert aussi sur l'alias `older`.
pub(super) const MATCHES_PRODUCT: &str = "(EXISTS (
        SELECT 1 FROM affected_products p
        WHERE p.article_id = id
          AND EXISTS (SELECT 1 FROM watched_products w
                      WHERE w.ecosystem = p.ecosystem AND w.name = p.name
                        AND version_affected(p.range, w.version)))
     OR (source_id IN (SELECT id FROM sources WHERE is_vuln = 1)
         AND title_cites(title, (SELECT group_concat(name, char(10)) FROM watched_products
                                 WHERE ecosystem = ''))))";

/// Fonctions de comparaison utilisées dans les requêtes.
pub(super) fn register(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    conn.create_scalar_function("version_affected", 2, flags, |ctx| {
        Ok(version::is_affected(
            ctx.get_raw(0).as_str()?,
            ctx.get_raw(1).as_str()?,
        ))
    })?;
    conn.create_scalar_function("title_cites", 2, flags, |ctx| {
        let names = ctx.get_raw(1).as_str_or_null()?;
        Ok(names.is_some_and(|n| {
            ctx.get_raw(0)
                .as_str()
                .is_ok_and(|t| title_cites(t, n.lines()))
        }))
    })
}

/// Remplace les produits touchés d'un article.
pub(super) fn write_affected(
    conn: &Connection,
    article_id: i64,
    affected: &[Affected],
) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM affected_products WHERE article_id = ?1")?
        .execute([article_id])?;
    let mut stmt = conn.prepare_cached(
        "INSERT OR IGNORE INTO affected_products (article_id, ecosystem, name, range)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for a in affected.iter().take(MAX_AFFECTED_PER_ARTICLE) {
        stmt.execute(params![article_id, a.ecosystem, a.name, a.range])?;
    }
    Ok(())
}

/// Nomme les produits surveillés touchés par un article.
pub(super) struct ProductFinder<'a> {
    stmt: rusqlite::CachedStatement<'a>,
    /// Noms donnés à la main : comparable, puis tel que saisi.
    names: Vec<(String, String)>,
    vuln_sources: HashSet<i64>,
}

impl ProductFinder<'_> {
    pub fn find(&mut self, id: i64, source_id: i64, title: &str) -> DbResult<Vec<String>> {
        let mut labels = self
            .stmt
            .query_map([id], |row| {
                let (label, version, project): (String, String, Option<String>) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                let label = format!("{label} {version}").trim_end().to_owned();
                Ok(project.map_or(label.clone(), |p| format!("{label} ({p})")))
            })?
            .collect::<Result<BTreeSet<_>, _>>()?;
        if self.vuln_sources.contains(&source_id) {
            for (name, label) in &self.names {
                if title_cites(title, std::iter::once(name.as_str())) {
                    labels.insert(label.clone());
                }
            }
        }
        Ok(labels.into_iter().take(MAX_LABELS).collect())
    }
}

impl Database {
    /// `None` si rien n'est surveillé.
    pub(super) fn product_finder(&self) -> DbResult<Option<ProductFinder<'_>>> {
        let watches: bool = self
            .conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM watched_products)")?
            .query_row([], |row| row.get(0))?;
        if !watches {
            return Ok(None);
        }
        let names = self
            .conn
            .prepare_cached("SELECT name, label FROM watched_products WHERE ecosystem = ''")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let vuln_sources = self
            .conn
            .prepare_cached("SELECT id FROM sources WHERE is_vuln = 1")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let stmt = self.conn.prepare_cached(
            "SELECT DISTINCT w.label, w.version, j.name
             FROM affected_products p
             JOIN watched_products w ON w.ecosystem = p.ecosystem AND w.name = p.name
             LEFT JOIN watched_projects j ON j.id = w.project_id
             WHERE p.article_id = ?1 AND version_affected(p.range, w.version)
             LIMIT 50",
        )?;
        Ok(Some(ProductFinder {
            stmt,
            names,
            vuln_sources,
        }))
    }

    pub(super) fn mark_products(&self, articles: &mut [Article]) -> DbResult<()> {
        if let Some(mut finder) = self.product_finder()? {
            for a in articles {
                a.products = finder.find(a.id, a.source_id, &a.title)?;
            }
        }
        Ok(())
    }

    pub fn products_notify(&self) -> DbResult<bool> {
        Ok(self.setting(KEY_NOTIFY)?.as_deref() != Some("0"))
    }

    pub fn set_products_notify(&self, notify: bool) -> DbResult<()> {
        self.set_setting(KEY_NOTIFY, if notify { "1" } else { "0" })
    }

    pub fn watchlist(&self) -> DbResult<Watchlist> {
        let products = self
            .conn
            .prepare_cached(
                "SELECT id, label FROM watched_products WHERE project_id IS NULL ORDER BY name",
            )?
            .query_map([], |row| {
                Ok(Product {
                    id: row.get(0)?,
                    label: row.get(1)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let projects = self
            .conn
            .prepare_cached(
                "SELECT j.id, j.name, j.imported_at,
                        (SELECT count(*) FROM watched_products w WHERE w.project_id = j.id)
                 FROM watched_projects j ORDER BY j.name COLLATE NOCASE",
            )?
            .query_map([], |row| {
                Ok(Project {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    imported_at: row.get(2)?,
                    packages: row.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let used: HashSet<String> = self
            .conn
            .prepare_cached("SELECT DISTINCT ecosystem FROM watched_products")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut missing_ecosystems = Vec::new();
        for (ecosystem, _) in ECOSYSTEMS {
            let Some(url) = VulnFeed::Github { ecosystem }.url() else {
                continue;
            };
            if used.contains(*ecosystem) && self.source_id_by_feed_url(url.as_str())?.is_none() {
                missing_ecosystems.push((*ecosystem).to_owned());
            }
        }
        Ok(Watchlist {
            products,
            projects,
            notify: self.products_notify()?,
            missing_ecosystems,
        })
    }

    /// Ajoute un nom de produit (déjà validé) ; `false` s'il est déjà là.
    pub fn add_product(&self, label: &str) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached(
                "INSERT OR IGNORE INTO watched_products (project_id, ecosystem, name, version, label)
                 VALUES (NULL, '', ?1, '', ?2)",
            )?
            .execute(params![product_name(label), label])?;
        Ok(n > 0)
    }

    pub fn delete_product(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM watched_products WHERE id = ?1 AND project_id IS NULL")?
            .execute([id])?;
        Ok(n > 0)
    }

    pub fn delete_project(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM watched_projects WHERE id = ?1")?
            .execute([id])?;
        Ok(n > 0)
    }

    pub fn project_name(&self, id: i64) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT name FROM watched_projects WHERE id = ?1")?
            .query_row([id], |row| row.get(0))
            .optional()?)
    }

    pub fn project_packages(&self, id: i64) -> DbResult<Vec<Package>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT ecosystem, name, version FROM watched_products WHERE project_id = ?1
             ORDER BY ecosystem, name, version",
        )?;
        let rows = stmt.query_map([id], |row| {
            Ok(Package {
                ecosystem: row.get(0)?,
                name: row.get(1)?,
                version: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Enregistre les dépendances d'un projet, d'un seul coup ; celles d'un
    /// projet du même nom sont remplacées.
    pub fn save_project(
        &mut self,
        name: &str,
        packages: &BTreeSet<Package>,
        now: i64,
    ) -> DbResult<i64> {
        let tx = self.conn.savepoint()?;
        let id: i64 = tx.query_row(
            "INSERT INTO watched_projects (name, imported_at) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET imported_at = excluded.imported_at
             RETURNING id",
            params![name, now],
            |row| row.get(0),
        )?;
        tx.execute("DELETE FROM watched_products WHERE project_id = ?1", [id])?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO watched_products (project_id, ecosystem, name, version, label)
                 VALUES (?1, ?2, ?3, ?4, ?3)",
            )?;
            for p in packages {
                stmt.execute(params![id, p.ecosystem, p.name, p.version])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }
}
