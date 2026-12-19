//! Produits surveillés : noms donnés à la main et dépendances de projets lues
//! dans un SBOM. Les avis reçus leur sont comparés sur ce PC ; la liste n'est
//! envoyée à personne.
//!
//! - Dépendance d'un SBOM : même écosystème, même nom de paquet, et version
//!   dans la plage touchée (ou inconnue).
//! - Nom donné à la main : éditeur, produit ou paquet nommé par la source (CPE
//!   compris), ou nom entier présent dans le titre d'un avis.

pub mod sbom;
pub mod version;

use serde::Serialize;

use crate::alerts::keywords::fold;
use crate::db::Database;
use crate::kinds::vulns::ECOSYSTEMS;

/// Noms donnés à la main, au plus.
pub const MAX_PRODUCTS: usize = 100;
pub const MAX_PROJECTS: usize = 50;
/// Dépendances d'un même projet, au plus.
pub const MAX_PACKAGES_PER_PROJECT: usize = 10_000;
/// Produits touchés notés pour un même article.
pub const MAX_AFFECTED_PER_ARTICLE: usize = 100;
const MAX_NAME_CHARS: usize = 60;
/// Au-delà, un produit ou un paquet touché est ignoré : couper son nom pourrait
/// le faire ressembler à un autre (TAY-50).
pub const MAX_PACKAGE_NAME_CHARS: usize = 300;
const MAX_ECOSYSTEM_CHARS: usize = 40;
const MAX_RANGE_CHARS: usize = 200;
const MAX_VERSION_CHARS: usize = 100;

/// Produit touché, tel que le nomme une source de vulnérabilités.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Affected {
    /// Écosystème de GitHub ; vide pour un éditeur ou un produit.
    pub ecosystem: String,
    pub name: String,
    /// Plage de versions touchées ; vide si elle est inconnue.
    pub range: String,
}

impl Affected {
    /// Éditeur ou produit, à comparer aux noms donnés à la main.
    pub fn product(name: &str) -> Option<Self> {
        let name = product_name(name);
        let usable = !name.is_empty() && name.chars().count() <= MAX_PACKAGE_NAME_CHARS;
        (usable && name != "n a").then(|| Self {
            ecosystem: String::new(),
            name,
            range: String::new(),
        })
    }

    /// Paquet d'un écosystème ; `None` si son nom ou son écosystème est trop
    /// long. Une plage trop longue est coupée : elle ne sert qu'à l'affichage
    /// et à la comparaison des versions, qui la refuse alors.
    pub fn package(ecosystem: &str, name: &str, range: &str) -> Option<Self> {
        let name = package_name(ecosystem, name);
        let fits = name.chars().count() <= MAX_PACKAGE_NAME_CHARS
            && ecosystem.chars().count() <= MAX_ECOSYSTEM_CHARS;
        fits.then(|| Self {
            ecosystem: ecosystem.to_ascii_lowercase(),
            name,
            range: range.chars().take(MAX_RANGE_CHARS).collect(),
        })
    }
}

/// Dépendance d'un projet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    pub ecosystem: String,
    pub name: String,
    /// Vide si elle est inconnue.
    pub version: String,
}

impl Package {
    /// `None` si l'écosystème est inconnu ou le nom inutilisable.
    pub fn new(ecosystem: &str, name: &str, version: &str) -> Option<Self> {
        let known = ECOSYSTEMS.iter().any(|(id, _)| *id == ecosystem);
        let name = package_name(ecosystem, name);
        let usable =
            |text: &str, max| text.chars().count() <= max && !text.chars().any(char::is_control);
        if !known || name.is_empty() || !usable(&name, MAX_PACKAGE_NAME_CHARS) {
            return None;
        }
        // Une empreinte de commit ne se compare pas à une plage : version inconnue.
        let is_commit = version.len() == 40 && version.bytes().all(|b| b.is_ascii_hexdigit());
        let version = if is_commit || !usable(version, MAX_VERSION_CHARS) {
            ""
        } else {
            version.trim()
        };
        Some(Self {
            ecosystem: ecosystem.to_owned(),
            name,
            version: version.to_owned(),
        })
    }
}

/// Nom comparable d'un produit : sans casse, accent ni ponctuation
/// (« home-assistant » vaut « Home Assistant »). `+` et `#` restent : C++, C#.
pub fn product_name(raw: &str) -> String {
    fold(raw)
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '#')))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Nom comparable d'un paquet dans son écosystème.
pub fn package_name(ecosystem: &str, raw: &str) -> String {
    let name = raw.trim().to_lowercase();
    if !ecosystem.eq_ignore_ascii_case("pip") {
        return name;
    }
    // PyPI : « _ », « . » et « - » se valent.
    name.split(['-', '_', '.'])
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Le titre contient-il, en entier, l'un de ces noms (déjà comparables) ?
pub fn title_cites<'a>(title: &str, mut names: impl Iterator<Item = &'a str>) -> bool {
    let title = format!(" {} ", product_name(title));
    names.any(|n| !n.is_empty() && title.contains(&format!(" {n} ")))
}

/// Vérifie un nom de produit saisi.
pub fn validate_product(raw: &str) -> Result<String, String> {
    let label = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.chars().count() > MAX_NAME_CHARS || label.chars().any(char::is_control) {
        return Err("nom de produit trop long ou invalide".to_owned());
    }
    if product_name(&label).chars().count() < 2 {
        return Err("donnez un nom de produit d'au moins deux caractères".to_owned());
    }
    Ok(label)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub id: i64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub imported_at: i64,
    pub packages: u32,
}

/// Tout ce que montre le panneau « Mes produits ».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Watchlist {
    pub products: Vec<Product>,
    pub projects: Vec<Project>,
    pub notify: bool,
    /// Écosystèmes des projets dont les avis GitHub ne sont pas suivis : leurs
    /// dépendances ne peuvent rien déclencher.
    pub missing_ecosystems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub name: String,
    pub packages: usize,
    /// Composants qui ne sont pas des paquets d'un écosystème connu.
    pub ignored: usize,
}

/// Enregistre un SBOM : nouveau projet, ou dépendances de `project_id` remplacées.
pub fn save_sbom(
    db: &mut Database,
    sbom: &sbom::Sbom,
    file_name: Option<String>,
    project_id: Option<i64>,
    now: i64,
) -> Result<ImportReport, String> {
    let e = |e: crate::db::DbError| e.to_string();
    let name = match project_id {
        Some(id) => db
            .project_name(id)
            .map_err(e)?
            .ok_or_else(|| "ce projet n'existe plus".to_owned())?,
        None => {
            let projects = db.watchlist().map_err(e)?.projects;
            if projects.len() >= MAX_PROJECTS {
                return Err(format!("{MAX_PROJECTS} projets au plus"));
            }
            let base = sbom
                .name
                .clone()
                .or(file_name)
                .unwrap_or_else(|| "Projet".to_owned());
            // Deux projets peuvent avoir un SBOM du même nom : aucun n'est écrasé.
            let taken = |name: &String| projects.iter().any(|p| p.name == *name);
            std::iter::once(base.clone())
                .chain((2..).map(|n| format!("{base} ({n})")))
                .find(|name| !taken(name))
                .unwrap_or(base)
        }
    };
    db.save_project(&name, &sbom.packages, now).map_err(e)?;
    Ok(ImportReport {
        name,
        packages: sbom.packages.len(),
        ignored: sbom.ignored,
    })
}

#[cfg(test)]
mod tests;
