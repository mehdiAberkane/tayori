//! Garde des adresses : refuse tout ce qui mène au PC lui-même ou au réseau local.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

use super::NetError;

/// Réglage de la garde. Par défaut tout ce qui est interne est refusé.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AddressPolicy {
    /// Autorise 127.0.0.1 et ::1 : seulement pour les tests, qui ont besoin
    /// d'un serveur local. Le reste du réseau interne reste refusé.
    pub(crate) allow_loopback: bool,
}

impl AddressPolicy {
    fn allows(self, ip: IpAddr) -> bool {
        let ip = canonical(ip);
        if self.allow_loopback && ip.is_loopback() {
            return true;
        }
        !is_blocked_ip(ip)
    }
}

/// Une IPv6 qui contient une IPv4 (::ffff:a.b.c.d) est jugée comme l'IPv4.
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    }
}

/// Vrai pour toute adresse qui n'est pas une adresse publique d'Internet.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match canonical(ip) {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => is_blocked_v6(v6),
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_unspecified()          // 0.0.0.0
        || a == 0                // 0.0.0.0/8 « ce réseau »
        || ip.is_loopback()      // 127.0.0.0/8
        || ip.is_private()       // 10/8, 172.16/12, 192.168/16
        || ip.is_link_local()    // 169.254/16 (dont les métadonnées cloud)
        || (a == 100 && (64..=127).contains(&b)) // 100.64/10, NAT opérateur
        || (a == 192 && b == 0 && c == 0)        // 192.0.0.0/24
        || (a == 192 && b == 0 && c == 2)        // documentation
        || (a == 198 && (b == 18 || b == 19))    // 198.18/15, bancs d'essai
        || (a == 198 && b == 51 && c == 100)     // documentation
        || (a == 203 && b == 0 && c == 113)      // documentation
        || a >= 224 // multicast, réservé, diffusion
}

/// Liste blanche : seul `2000::/3` est attribué à l'Internet public. Tout le
/// reste est refusé (locales, multicast, NAT64, compatibles IPv4…), ainsi que
/// les plages de `2000::/3` qui ne mènent pas à un site ou cachent une IPv4.
fn is_blocked_v6(ip: Ipv6Addr) -> bool {
    let [first, second, ..] = ip.segments();
    (first & 0xe000) != 0x2000                  // hors de 2000::/3
        || first == 0x2002                      // 2002::/16, 6to4 (contient une IPv4)
        || first == 0x2001 && second < 0x0200   // 2001::/23, usages spéciaux dont Teredo (2001::/32)
        || first == 0x2001 && second == 0x0db8  // documentation
        || first == 0x3fff && second < 0x1000 // 3fff::/20, documentation
}

/// Noms qui désignent toujours le PC ou le réseau local, sans passer par le DNS.
fn is_blocked_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
        || !host.contains('.') // nom court : machine du réseau local
}

/// Vérifie une adresse avant toute connexion (adresse tapée ou redirection).
/// Les noms de domaine sont aussi contrôlés après résolution, par le résolveur.
pub fn check_url(url: &Url, policy: AddressPolicy) -> Result<(), NetError> {
    match url.scheme() {
        "http" | "https" => {}
        other => return Err(NetError::UnsupportedScheme(other.to_owned())),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(NetError::CredentialsInUrl);
    }
    let blocked = || NetError::BlockedAddress(url.host_str().unwrap_or_default().to_owned());
    match url.host() {
        None => Err(NetError::InvalidUrl),
        Some(Host::Ipv4(ip)) if !policy.allows(IpAddr::V4(ip)) => Err(blocked()),
        Some(Host::Ipv6(ip)) if !policy.allows(IpAddr::V6(ip)) => Err(blocked()),
        Some(Host::Domain(name)) if is_blocked_name(name) => Err(blocked()),
        Some(_) => Ok(()),
    }
}

/// Lit une adresse saisie par l'utilisateur : espaces retirés, `https://`
/// ajouté s'il n'y a pas de schéma, puis vérifiée.
pub fn parse_user_url(input: &str, policy: AddressPolicy) -> Result<Url, NetError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(NetError::InvalidUrl);
    }
    // « exemple.fr/blog » ou « exemple.fr:8443 » : pas de schéma, on prend https.
    // (« exemple.fr:8443 » se lirait sinon comme un schéma « exemple.fr: ».)
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| NetError::InvalidUrl)?;
    check_url(&url, policy)?;
    Ok(url)
}

/// Résolveur DNS qui écarte les adresses internes. Si un nom ne mène qu'à des
/// adresses internes, la connexion est refusée.
pub(super) struct GuardedResolver {
    policy: AddressPolicy,
}

impl GuardedResolver {
    pub(super) fn new(policy: AddressPolicy) -> Self {
        Self { policy }
    }
}

/// Garde les adresses autorisées ; erreur si aucune ne l'est.
pub(super) fn filter_resolved(
    host: &str,
    addrs: impl IntoIterator<Item = SocketAddr>,
    policy: AddressPolicy,
) -> Result<Vec<SocketAddr>, NetError> {
    let mut seen_any = false;
    let allowed: Vec<SocketAddr> = addrs
        .into_iter()
        .inspect(|_| seen_any = true)
        .filter(|addr| policy.allows(addr.ip()))
        .collect();
    if allowed.is_empty() {
        return Err(if seen_any {
            NetError::BlockedAddress(host.to_owned())
        } else {
            NetError::Network(format!("nom introuvable : {host}"))
        });
    }
    Ok(allowed)
}

impl Resolve for GuardedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy;
        Box::pin(async move {
            let host = name.as_str().to_owned();
            if is_blocked_name(&host) && !policy.allow_loopback {
                return Err(Box::new(NetError::BlockedAddress(host)) as _);
            }
            let resolved = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|_| NetError::Network(format!("nom introuvable : {host}")))?;
            let allowed = filter_resolved(&host, resolved, policy)?;
            Ok(Box::new(allowed.into_iter()) as Addrs)
        })
    }
}
