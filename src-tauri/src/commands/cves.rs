//! Fiche d'une CVE (TAY-67).

use serde::Serialize;
use tauri::State;

use super::{AppDb, read};
use crate::db::{Article, Database};
use crate::kinds::vulns::{Severity, cve_id};

/// Un produit touché, pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductView {
    pub ecosystem: String,
    pub name: String,
    pub range: String,
}

/// La fiche d'une CVE, pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CveSheetView {
    pub cve: String,
    pub exploited: bool,
    pub articles: Vec<Article>,
    pub severity: Option<Severity>,
    pub cvss: Option<f64>,
    pub epss: Option<f64>,
    pub products: Vec<ProductView>,
}

pub(crate) fn sheet(db: &Database, cve: &str) -> Result<CveSheetView, String> {
    let cve = cve_id(cve).ok_or_else(|| "identifiant CVE invalide".to_owned())?;
    let s = db.cve_sheet(&cve).map_err(|e| e.to_string())?;
    Ok(CveSheetView {
        cve: s.cve,
        exploited: s.exploited,
        articles: s.articles,
        severity: s.severity,
        cvss: s.cvss,
        epss: s.epss,
        products: s
            .products
            .into_iter()
            .map(|p| ProductView {
                ecosystem: p.ecosystem,
                name: p.name,
                range: p.range,
            })
            .collect(),
    })
}

#[tauri::command(async)]
pub fn cve_sheet(db: State<'_, AppDb>, cve: String) -> Result<CveSheetView, String> {
    sheet(&*read(&db)?, &cve)
}
