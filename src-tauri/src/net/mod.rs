//! Accès réseau de Tayori : toujours côté Rust, jamais depuis la fenêtre.
//!
//! Règles appliquées à chaque requête :
//! - adresses en http(s) seulement, sans identifiants ;
//! - adresses internes refusées (localhost, réseau local, lien local…), que ce
//!   soit l'adresse tapée, une redirection ou le résultat de la résolution DNS ;
//! - nombre de redirections limité, délai maximal, taille de réponse plafonnée ;
//! - HTTPS vérifié avec les certificats du système, pas de proxy (un proxy
//!   résoudrait les noms lui-même et contournerait la garde).

mod guard;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE};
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
    TooManyRedirects,
    HttpStatus(u16),
    TooLarge { max_bytes: usize },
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
            NetError::TooManyRedirects => {
                write!(f, "trop de redirections (plus de {MAX_REDIRECTS})")
            }
            NetError::HttpStatus(code) => write!(f, "le site a répondu avec l'erreur HTTP {code}"),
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

/// Client HTTP partagé de l'application.
#[derive(Clone)]
pub struct Fetcher {
    client: reqwest::Client,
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
            match check_url(attempt.url(), policy) {
                Ok(()) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        });
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "Tayori/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/mehdiAberkane/tayori)"
            ))
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(redirect)
            .no_proxy()
            .dns_resolver(Arc::new(guard::GuardedResolver::new(policy)))
            .build()
            .map_err(|e| NetError::Network(error_chain(&e)))?;
        Ok(Self { client, policy })
    }
}

impl Fetch for Fetcher {
    async fn fetch(&self, url: &Url, max_bytes: usize) -> Result<Fetched, NetError> {
        check_url(url, self.policy)?;
        let mut response = self
            .client
            .get(url.clone())
            .header(
                ACCEPT,
                "application/rss+xml, application/atom+xml, application/feed+json, \
                 application/xml;q=0.9, text/xml;q=0.9, application/json;q=0.8, \
                 text/html;q=0.7, */*;q=0.5",
            )
            .send()
            .await
            .map_err(|e| NetError::from_reqwest(&e))?;

        let status = response.status();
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
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);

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
        Ok(Fetched {
            url: final_url,
            content_type,
            body,
        })
    }
}

#[cfg(test)]
mod tests;
