//! Dépôts GitLab, Forgejo (Codeberg) et Gitea, y compris auto-hébergés.
//!
//! La page d'un dépôt ne déclare que le flux de toute son activité ; les flux
//! des versions, des étiquettes et des commits ont des adresses connues. On ne
//! fait ici que les proposer : chacun est essayé avant d'être montré.

use url::Url;

/// Adresse du même site, sans paramètres ni ancre.
fn at(page: &Url, path: &str, query: Option<&str>) -> Url {
    let mut url = page.clone();
    url.set_path(path);
    url.set_query(query);
    url.set_fragment(None);
    url
}

/// Chemin du dépôt d'après le flux d'activité qu'il déclare
/// (`/groupe/projet.atom`), si la page visitée est dans ce dépôt.
fn repo_of(page: &Url, declared: &Url) -> Option<String> {
    if declared.origin() != page.origin() {
        return None;
    }
    let path = declared.path();
    let repo = path
        .strip_suffix(".atom")
        .or_else(|| path.strip_suffix(".rss"))?;
    let here = page.path().strip_prefix(repo)?;
    // « /nom » est un compte ; « /groupe/projet/-/releases » n'est qu'une page
    // de GitLab, qui déclare déjà le bon flux.
    let is_repo = repo.matches('/').count() >= 2 && !repo.contains("/-/");
    (is_repo && (here.is_empty() || here.starts_with('/'))).then(|| repo.to_owned())
}

/// Forgejo : flux de la page `rest` d'un dépôt (`/releases`, `/tags`, branche).
fn forgejo_page(page: &Url, repo: &str, rest: &str) -> Option<Url> {
    let branch = rest
        .strip_prefix("/commits/branch/")
        .or_else(|| rest.strip_prefix("/src/branch/"))
        .filter(|b| !b.is_empty());
    let path = if let Some(branch) = branch {
        format!("{repo}/rss/branch/{branch}")
    } else if rest == "/tags" {
        format!("{repo}/tags.rss")
    } else if rest == "/releases" || rest.starts_with("/releases/") {
        format!("{repo}/releases.rss")
    } else {
        return None;
    };
    Some(at(page, &path, None))
}

/// Autres flux d'un dépôt Forgejo qui a répondu à l'adresse de sa page par ses
/// derniers commits : il préfère un flux dès que le lecteur en accepte un.
/// `site` est le lien de ce flux (`/compte/dépôt/branch/main`). Vide si ce n'est
/// pas le cas.
pub fn beside_commits(page: &Url, site: Option<&str>) -> Vec<Url> {
    let repo = page.path().trim_end_matches('/');
    let is_repo = repo.matches('/').count() >= 2
        && site.and_then(|s| Url::parse(s).ok()).is_some_and(|s| {
            s.origin() == page.origin()
                && s.path()
                    .strip_prefix(repo)
                    .is_some_and(|rest| rest.starts_with("/branch/"))
        });
    if !is_repo {
        return Vec::new();
    }
    ["/releases.rss", "/tags.rss", ".rss"]
        .iter()
        .map(|end| at(page, &format!("{repo}{end}"), None))
        .collect()
}

/// Flux à essayer pour une page de dépôt, du plus utile au moins utile ; les
/// flux déclarés suivent. Vide si la page n'a pas l'air d'un dépôt.
pub fn feed_urls(page: &Url, declared: &[Url]) -> Vec<Url> {
    let trimmed = page.path().trim_end_matches('/').to_owned();
    let here = at(page, &trimmed, None);
    let Some(repo) = declared.iter().find_map(|d| repo_of(&here, d)) else {
        // Certains sites servent une vérification anti-robots à la place de la
        // page, mais pas à la place du flux : l'adresse seule suffit alors.
        let path = here.path();
        let Some((end, _)) = path
            .match_indices('/')
            .nth(2)
            .filter(|_| declared.is_empty())
        else {
            return Vec::new();
        };
        return forgejo_page(page, &path[..end], &path[end..])
            .into_iter()
            .collect();
    };
    let rest = &here.path()[repo.len()..];
    // Forgejo et Gitea déclarent aussi leur activité en RSS ; GitLab, non.
    let rss = at(page, &format!("{repo}.rss"), None);
    let found: Vec<Url> = if declared.contains(&rss) {
        let own = if rest.is_empty() {
            vec![
                forgejo_page(page, &repo, "/releases"),
                forgejo_page(page, &repo, "/tags"),
            ]
        } else {
            vec![forgejo_page(page, &repo, rest)]
        };
        own.into_iter().flatten().collect()
    } else if rest.is_empty() {
        vec![
            at(page, &format!("{repo}/-/releases.atom"), None),
            at(page, &format!("{repo}/-/tags"), Some("format=atom")),
            at(page, &format!("{repo}/-/commits/HEAD"), Some("format=atom")),
        ]
    } else {
        Vec::new()
    };
    // La même activité en Atom et en RSS : une seule suffit.
    let atom = at(page, &format!("{repo}.atom"), None);
    let twin = declared.contains(&rss);
    let others = declared.iter().filter(|d| !(twin && **d == atom)).cloned();
    found.into_iter().chain(others).collect()
}
