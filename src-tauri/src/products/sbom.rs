//! Lecture d'un SBOM CycloneDX (JSON). Le fichier est une donnée : seuls les noms
//! de paquets (`purl`) et leurs versions sont gardés, bornés.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::Path;

use percent_encoding::percent_decode_str;
use serde::Deserialize;

use super::{MAX_PACKAGES_PER_PROJECT, Package};
use crate::transfer::bounded;

/// Un vrai SBOM fait moins d'un mégaoctet (celui de Tayori : 850 Ko).
pub const MAX_SBOM_BYTES: usize = 10 * 1024 * 1024;
/// Composants lus au plus, imbriqués compris : comptés pendant la lecture, ils
/// ne prennent pas la place qu'un fichier fait de `{}` leur donnerait (TAY-48).
pub const MAX_SBOM_COMPONENTS: usize = 50_000;

thread_local! {
    /// Composants qu'il reste à lire dans le SBOM en cours de lecture.
    static COMPONENTS_LEFT: Cell<usize> = const { Cell::new(0) };
}

/// Liste de composants, décomptée du reste permis au SBOM en cours de lecture.
fn components<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Component>, D::Error> {
    bounded::seq_with(d, MAX_SBOM_COMPONENTS, || {
        COMPONENTS_LEFT.with(|left| {
            let n = left.get();
            left.set(n.saturating_sub(1));
            n > 0
        })
    })
}
const MAX_PROJECT_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sbom {
    /// Nom du projet, s'il est utilisable.
    pub name: Option<String>,
    pub packages: BTreeSet<Package>,
    /// Composants laissés de côté : pas un paquet d'un écosystème connu.
    pub ignored: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    bom_format: String,
    #[serde(default)]
    metadata: Metadata,
    #[serde(default, deserialize_with = "components")]
    components: Vec<Component>,
}

#[derive(Default, Deserialize)]
struct Metadata {
    component: Option<Component>,
}

#[derive(Deserialize)]
struct Component {
    #[serde(default)]
    name: String,
    purl: Option<String>,
    #[serde(default, deserialize_with = "components")]
    components: Vec<Component>,
}

/// Nom de projet propre ; `None` s'il n'en reste rien d'utile (« . »).
pub fn project_name(raw: &str) -> Option<String> {
    let name: String = raw
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let name: String = name.chars().take(MAX_PROJECT_CHARS).collect();
    name.contains(char::is_alphanumeric).then_some(name)
}

/// Nom tiré de celui du fichier : « tayori-sbom.cdx.json » donne « tayori ».
pub fn name_from_file(path: &Path) -> Option<String> {
    let file = path.file_name()?.to_str()?;
    let stem = file.split('.').next()?;
    let stem = ["-sbom", "_sbom", "-bom", "_bom"]
        .iter()
        .find_map(|end| stem.strip_suffix(end))
        .unwrap_or(stem);
    project_name(stem)
}

/// Paquet d'une adresse `pkg:type/espace/nom@version?…#…`.
pub fn package(purl: &str) -> Option<Package> {
    let purl = purl.strip_prefix("pkg:")?;
    let purl = purl.split(['?', '#']).next()?;
    let (kind, path) = purl.trim_start_matches('/').split_once('/')?;
    // Un « @ » avant le dernier « / » appartient au nom (@portée/paquet).
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    let (path, version) = match path[name_start..].rfind('@') {
        Some(at) if at > 0 => (&path[..name_start + at], &path[name_start + at + 1..]),
        _ => (path, ""),
    };
    let decode = |raw: &str| percent_decode_str(raw).decode_utf8().ok().map(String::from);
    let path = decode(path)?;
    let version = decode(version)?;
    let (ecosystem, name) = match kind.to_ascii_lowercase().as_str() {
        "cargo" => ("rust", path),
        "npm" => ("npm", path),
        "pypi" => ("pip", path),
        "golang" => ("go", path),
        "composer" => ("composer", path),
        "nuget" => ("nuget", path),
        "gem" => ("rubygems", path),
        // GitHub écrit « groupe:paquet ».
        "maven" => ("maven", path.replace('/', ":")),
        "github" | "githubactions" => ("actions", path),
        _ => return None,
    };
    Package::new(ecosystem, &name, &version)
}

pub fn parse(bytes: &[u8]) -> Result<Sbom, String> {
    let refused = || "ce fichier n'est pas un SBOM CycloneDX au format JSON".to_owned();
    COMPONENTS_LEFT.with(|left| left.set(MAX_SBOM_COMPONENTS));
    let document: Document = serde_json::from_slice(bytes).map_err(|e| {
        if bounded::message(&e).starts_with(bounded::TOO_MANY) {
            format!("trop de composants dans ce SBOM ({MAX_SBOM_COMPONENTS} au plus)")
        } else {
            refused()
        }
    })?;
    if document.bom_format != "CycloneDX" {
        return Err(refused());
    }
    let mut packages = BTreeSet::new();
    let mut ignored = 0;
    let mut queue = document.components;
    while let Some(component) = queue.pop() {
        match component.purl.as_deref().and_then(package) {
            Some(p) => {
                packages.insert(p);
            }
            None => ignored += 1,
        }
        queue.extend(component.components);
    }
    if packages.is_empty() {
        return Err("aucune dépendance reconnue dans ce SBOM".to_owned());
    }
    if packages.len() > MAX_PACKAGES_PER_PROJECT {
        return Err(format!(
            "trop de dépendances dans ce SBOM ({}, {MAX_PACKAGES_PER_PROJECT} au plus)",
            packages.len()
        ));
    }
    Ok(Sbom {
        name: document
            .metadata
            .component
            .and_then(|c| project_name(&c.name)),
        packages,
        ignored,
    })
}
