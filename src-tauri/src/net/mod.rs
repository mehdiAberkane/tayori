//! Accès réseau de Tayori : toujours côté Rust, jamais depuis la fenêtre.
//!
//! Règles appliquées à chaque requête :
//! - adresses en http(s) seulement, sans identifiants ; HTTP reste accepté
//!   (des flux n'existent qu'en HTTP) mais une adresse en HTTP est d'abord
//!   essayée en HTTPS à l'ajout, et une redirection HTTPS → HTTP est refusée ;
//! - adresses internes refusées (localhost, réseau local, lien local…), que ce
//!   soit l'adresse tapée, une redirection ou le résultat de la résolution DNS ;
//! - nombre de redirections limité, délai maximal, taille de réponse plafonnée ;
//! - pas d'en-tête `Referer` ;
//! - HTTPS vérifié avec les certificats du système, pas de proxy (un proxy
//!   résoudrait les noms lui-même et contournerait la garde).

mod guard;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{
    ACCEPT, CONTENT_TYPE, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, RETRY_AFTER,
    USER_AGENT,
};
use url::Url;

pub use guard::{AddressPolicy, check_url, is_blocked_ip, parse_user_url};

/// Nombre maximal de redirections suivies.
pub const MAX_REDIRECTS: usize = 5;
/// Délai maximal d'une requête, réponse comprise.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    InvalidUrl,
    UnsupportedScheme(String),
    CredentialsInUrl,
    BlockedAddress(String),
    /// Redirection d'une adresse en HTTPS vers une adresse en HTTP.
    InsecureRedirect(String),
    TooManyRedirects,
    HttpStatus(u16),
    /// Le site demande d'attendre avant de revenir (429 ou 503 avec Retry-After).
    RetryLater {
        after_secs: u64,
    },
    TooLarge {
        max_bytes: usize,
    },
    Timeout,
    Network(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::InvalidUrl => write!(f, "adresse invalide"),
            NetError::UnsupportedScheme(s) => {
                write!(
                    f,
                    "adresse en « {s} » refusée : seules http et https sont acceptées"
                )
            }
            NetError::CredentialsInUrl => {
                write!(
                    f,
                    "adresse refusée : elle contient un identifiant ou un mot de passe"
                )
            }
            NetError::BlockedAddress(host) => write!(
                f,
                "adresse interne refusée ({host}) : localhost et le réseau local ne sont pas autorisés"
            ),
            NetError::InsecureRedirect(to) => write!(
                f,
                "redirection refusée : le site renvoie de HTTPS vers une adresse non chiffrée ({to})"
            ),
            NetError::TooManyRedirects => {
                write!(f, "trop de redirections (plus de {MAX_REDIRECTS})")
            }
            NetError::HttpStatus(code) => write!(f, "le site a répondu avec l'erreur HTTP {code}"),
            NetError::RetryLater { after_secs } => write!(
                f,
                "le site demande de revenir plus tard (dans {} min)",
                after_secs.div_ceil(60)
            ),
            NetError::TooLarge { max_bytes } => write!(
                f,
                "réponse trop volumineuse (plus de {} Mo)",
                max_bytes / (1024 * 1024)
            ),
            NetError::Timeout => write!(f, "le site met trop de temps à répondre"),
            NetError::Network(detail) => write!(f, "erreur réseau : {detail}"),
        }
    }
}

impl std::error::Error for NetError {}

impl NetError {
    /// Retrouve la cause d'une erreur reqwest. Les refus de la garde (redirection,
    /// résolution DNS) sont des `NetError` glissées dans la chaîne des causes.
    fn from_reqwest(err: &reqwest::Error) -> Self {
        let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(err);
        while let Some(e) = cause {
            if let Some(net) = e.downcast_ref::<NetError>() {
                return net.clone();
            }
            cause = e.source();
        }
        if err.is_timeout() {
            NetError::Timeout
        } else if err.is_redirect() {
            NetError::TooManyRedirects
        } else {
            NetError::Network(error_chain(err))
        }
    }
}

fn error_chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut cause = err.source();
    while let Some(e) = cause {
        text.push_str(" : ");
        text.push_str(&e.to_string());
        cause = e.source();
    }
    text
}

/// Réponse lue en entier (dans la limite de taille demandée).
#[derive(Debug, Clone)]
pub struct Fetched {
    /// Adresse finale, après redirections.
    pub url: Url,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    /// Validateurs renvoyés par le serveur, pour la prochaine requête conditionnelle.
    pub validators: Validators,
    /// Adresse définitive, si le site a renvoyé ailleurs pour de bon (301, 308).
    pub moved_to: Option<Url>,
}

/// Au-delà, un `ETag` ou un `Last-Modified` est ignoré : il irait en base (TAY-50).
pub const MAX_VALIDATOR_BYTES: usize = 512;

/// Ce que le serveur a donné pour reconnaître une réponse inchangée.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Résultat d'une requête conditionnelle.
#[derive(Debug, Clone)]
pub enum Conditional {
    /// Le contenu a changé (ou le serveur ne gère pas les requêtes conditionnelles).
    Modified(Fetched),
    /// 304 : rien n'a changé depuis la dernière fois.
    NotModified { moved_to: Option<Url> },
}

/// Suit les redirections définitives d'une requête.
#[derive(Default)]
struct Moves {
    to: Option<Url>,
    /// Une redirection provisoire a été suivie : la suite ne compte plus.
    ended: bool,
}

impl Moves {
    fn followed(&mut self, status: StatusCode, to: &Url) {
        let permanent = matches!(
            status,
            StatusCode::MOVED_PERMANENTLY | StatusCode::PERMANENT_REDIRECT
        );
        if permanent && !self.ended {
            self.to = Some(to.clone());
        } else {
            self.ended = true;
        }
    }
}

tokio::task_local! {
    /// Redirections de la requête en cours. Le client est partagé, mais sa règle
    /// de redirection s'exécute dans la tâche qui attend la réponse.
    static MOVES: std::cell::RefCell<Moves>;
}

/// Ce dont la détection des flux a besoin : récupérer une adresse.
/// Un trait pour pouvoir tester la détection sans réseau.
pub trait Fetch {
    fn fetch(
        &self,
        url: &Url,
        max_bytes: usize,
    ) -> impl std::future::Future<Output = Result<Fetched, NetError>> + Send;
}

/// Ce dont l'actualisation a besoin : une requête conditionnelle.
pub trait FeedFetch {
    fn fetch_conditional(
        &self,
        url: &Url,
        max_bytes: usize,
        validators: &Validators,
    ) -> impl std::future::Future<Output = Result<Conditional, NetError>> + Send;
}

/// Ce dont l'agenda a besoin : envoyer une demande en JSON et lire la réponse.
pub trait PostJson {
    fn post_json(
        &self,
        url: &Url,
        body: &serde_json::Value,
        max_bytes: usize,
    ) -> impl std::future::Future<Output = Result<Vec<u8>, NetError>> + Send;
}

/// La même adresse en HTTPS, pour une adresse en HTTP (port 80 retiré).
pub fn https_upgrade(url: &Url) -> Option<Url> {
    if url.scheme() != "http" {
        return None;
    }
    let mut upgraded = url.clone();
    if upgraded.port() == Some(80) {
        upgraded.set_port(None).ok()?;
    }
    upgraded.set_scheme("https").ok()?;
    Some(upgraded)
}

/// Vrai si une redirection passe de HTTPS à HTTP : une fois chiffrée, la
/// chaîne de requêtes doit le rester.
pub fn is_downgrade(previous: &[Url], next: &Url) -> bool {
    next.scheme() == "http" && previous.iter().any(|u| u.scheme() == "https")
}

/// Récupère une adresse en essayant HTTPS d'abord si elle est en HTTP ; en cas
/// d'échec en HTTPS, l'adresse en HTTP telle quelle.
pub async fn fetch_preferring_https<F: Fetch>(
    fetcher: &F,
    url: &Url,
    max_bytes: usize,
) -> Result<Fetched, NetError> {
    if let Some(secure) = https_upgrade(url)
        && let Ok(fetched) = fetcher.fetch(&secure, max_bytes).await
    {
        return Ok(fetched);
    }
    fetcher.fetch(url, max_bytes).await
}

/// Durée demandée par `Retry-After` : des secondes, ou une date HTTP.
pub fn parse_retry_after(value: &str, now: std::time::SystemTime) -> Option<u64> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(secs);
    }
    let date = httpdate::parse_http_date(value).ok()?;
    Some(date.duration_since(now).map_or(0, |d| d.as_secs()))
}

/// Délai d'attente maximal accepté d'un `Retry-After` (une semaine).
pub const MAX_RETRY_AFTER_SECS: u64 = 7 * 24 * 3600;

/// Se présente honnêtement : un site peut savoir qui le lit et nous joindre.
const USER_AGENT_TAYORI: &str = concat!(
    "Tayori/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/mehdiAberkane/tayori)"
);
/// En option : ne désigne ni Tayori ni un navigateur précis.
const USER_AGENT_GENERIC: &str = "Mozilla/5.0";

/// Client HTTP partagé de l'application. Les clones partagent leurs réglages.
#[derive(Clone)]
pub struct Fetcher {
    client: reqwest::Client,
    generic_user_agent: Arc<AtomicBool>,
    policy: AddressPolicy,
}

impl Fetcher {
    pub fn new() -> Result<Self, NetError> {
        Self::with_policy(AddressPolicy::default())
    }

    pub fn with_policy(policy: AddressPolicy) -> Result<Self, NetError> {
        let redirect = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                return attempt.error(NetError::TooManyRedirects);
            }
            if is_downgrade(attempt.previous(), attempt.url()) {
                let to = attempt.url().host_str().unwrap_or_default().to_owned();
                return attempt.error(NetError::InsecureRedirect(to));
            }
            match check_url(attempt.url(), policy) {
                Ok(()) => {
                    let _ = MOVES.try_with(|m| {
                        m.borrow_mut().followed(attempt.status(), attempt.url());
                    });
                    attempt.follow()
                }
                Err(e) => attempt.error(e),
            }
        });
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(redirect)
            // Sinon chaque redirection donne l'adresse d'origine au site suivant.
            .referer(false)
            .no_proxy()
            .dns_resolver(Arc::new(guard::GuardedResolver::new(policy)))
            .build()
            .map_err(|e| NetError::Network(error_chain(&e)))?;
        Ok(Self {
            client,
            generic_user_agent: Arc::default(),
            policy,
        })
    }

    /// Choisit comment l'application se présente aux sites, dès la requête suivante.
    pub fn set_generic_user_agent(&self, generic: bool) {
        self.generic_user_agent.store(generic, Ordering::Relaxed);
    }

    fn user_agent(&self) -> &'static str {
        if self.generic_user_agent.load(Ordering::Relaxed) {
            USER_AGENT_GENERIC
        } else {
            USER_AGENT_TAYORI
        }
    }

    async fn get(
        &self,
        url: &Url,
        max_bytes: usize,
        validators: Option<&Validators>,
    ) -> Result<Conditional, NetError> {
        check_url(url, self.policy)?;
        let mut request = self
            .client
            .get(url.clone())
            .header(USER_AGENT, self.user_agent())
            .header(
                ACCEPT,
                "application/rss+xml, application/atom+xml, application/feed+json, \
             application/xml;q=0.9, text/xml;q=0.9, application/json;q=0.8, \
             text/html;q=0.7, */*;q=0.5",
            );
        if let Some(v) = validators {
            if let Some(etag) = &v.etag {
                request = request.header(IF_NONE_MATCH, etag);
            }
            if let Some(date) = &v.last_modified {
                request = request.header(IF_MODIFIED_SINCE, date);
            }
        }
        send(request, max_bytes, validators.is_some()).await
    }
}

/// Envoie une requête déjà vérifiée et lit sa réponse, dans la limite de taille.
async fn send(
    request: reqwest::RequestBuilder,
    max_bytes: usize,
    conditional: bool,
) -> Result<Conditional, NetError> {
    let (response, moved_to) = MOVES
        .scope(std::cell::RefCell::default(), async {
            let response = request.send().await;
            (response, MOVES.with(|m| m.borrow_mut().to.take()))
        })
        .await;
    let mut response = response.map_err(|e| NetError::from_reqwest(&e))?;

    let status = response.status();
    let header = |name| {
        response
            .headers()
            .get(name)
            .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
            .map(str::to_owned)
    };
    if status == StatusCode::NOT_MODIFIED && conditional {
        return Ok(Conditional::NotModified { moved_to });
    }
    if (status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE)
        && let Some(after) =
            header(RETRY_AFTER).and_then(|v| parse_retry_after(&v, std::time::SystemTime::now()))
    {
        return Err(NetError::RetryLater {
            after_secs: after.min(MAX_RETRY_AFTER_SECS),
        });
    }
    if !status.is_success() {
        return Err(NetError::HttpStatus(status.as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(NetError::TooLarge { max_bytes });
    }
    let final_url = response.url().clone();
    let content_type = header(CONTENT_TYPE);
    let validator = |name| header(name).filter(|v| v.len() <= MAX_VALIDATOR_BYTES);
    let validators = Validators {
        etag: validator(ETAG),
        last_modified: validator(LAST_MODIFIED),
    };

    // Lecture par morceaux : on s'arrête dès que la limite est dépassée,
    // même si le serveur n'a pas annoncé de taille ou a menti.
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| NetError::from_reqwest(&e))?
    {
        if body.len() + chunk.len() > max_bytes {
            return Err(NetError::TooLarge { max_bytes });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Conditional::Modified(Fetched {
        url: final_url,
        content_type,
        body,
        validators,
        moved_to,
    }))
}

impl PostJson for Fetcher {
    async fn post_json(
        &self,
        url: &Url,
        body: &serde_json::Value,
        max_bytes: usize,
    ) -> Result<Vec<u8>, NetError> {
        check_url(url, self.policy)?;
        let request = self
            .client
            .post(url.clone())
            .header(USER_AGENT, self.user_agent())
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
        match send(request, max_bytes, false).await? {
            Conditional::Modified(fetched) => Ok(fetched.body),
            Conditional::NotModified { .. } => Err(NetError::HttpStatus(304)),
        }
    }
}

impl Fetch for Fetcher {
    async fn fetch(&self, url: &Url, max_bytes: usize) -> Result<Fetched, NetError> {
        match self.get(url, max_bytes, None).await? {
            Conditional::Modified(fetched) => Ok(fetched),
            // Sans validateurs, un 304 n'est pas une réponse attendue.
            Conditional::NotModified { .. } => Err(NetError::HttpStatus(304)),
        }
    }
}

impl FeedFetch for Fetcher {
    async fn fetch_conditional(
        &self,
        url: &Url,
        max_bytes: usize,
        validators: &Validators,
    ) -> Result<Conditional, NetError> {
        let has_any = validators.etag.is_some() || validators.last_modified.is_some();
        self.get(url, max_bytes, has_any.then_some(validators))
            .await
    }
}

/// Le PC a-t-il une route vers Internet ? « Connecter » une prise UDP ne fait que
/// choisir la route : rien n'est envoyé, et ces adresses de documentation
/// n'existent pas.
pub fn has_route() -> bool {
    let routed = |from: &str, to: &str| {
        std::net::UdpSocket::bind(from).is_ok_and(|socket| socket.connect(to).is_ok())
    };
    routed("0.0.0.0:0", "192.0.2.1:9") || routed("[::]:0", "[2001:db8::1]:9")
}

#[cfg(test)]
mod tests;
