use std::net::{IpAddr, SocketAddr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::guard::filter_resolved;
use super::*;

const DEFAULT: AddressPolicy = AddressPolicy {
    allow_loopback: false,
};
const TESTS: AddressPolicy = AddressPolicy {
    allow_loopback: true,
};

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

// --- Adresses IP ------------------------------------------------------------

#[test]
fn les_adresses_internes_sont_bloquees() {
    for ip in [
        "0.0.0.0",
        "0.1.2.3",
        "127.0.0.1",
        "127.255.255.254",
        "10.0.0.1",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "192.0.0.8",
        "198.18.0.1",
        "224.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::127.0.0.1",
        "64:ff9b::a00:1",
        "2001:db8::1",
    ] {
        let ip: IpAddr = ip.parse().unwrap();
        assert!(is_blocked_ip(ip), "{ip} devrait être bloquée");
    }
}

#[test]
fn les_adresses_publiques_sont_autorisees() {
    for ip in [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.215.14",
        "172.32.0.1",
        "100.128.0.1",
        "2606:4700::1111",
        "2a00:1450:4007::200e",
    ] {
        let ip: IpAddr = ip.parse().unwrap();
        assert!(!is_blocked_ip(ip), "{ip} devrait être autorisée");
    }
}

// --- Adresses (URL) -----------------------------------------------------------

#[test]
fn seules_http_et_https_sont_acceptees() {
    assert_eq!(check_url(&url("https://exemple.fr/feed"), DEFAULT), Ok(()));
    assert_eq!(check_url(&url("http://exemple.fr/feed"), DEFAULT), Ok(()));
    for refusee in [
        "file:///etc/passwd",
        "ftp://exemple.fr/",
        "javascript:alert(1)",
        "data:text/html,<script>",
    ] {
        assert!(
            matches!(
                check_url(&url(refusee), DEFAULT),
                Err(NetError::UnsupportedScheme(_))
            ),
            "{refusee}"
        );
    }
}

#[test]
fn les_adresses_internes_sont_refusees_sous_toutes_leurs_formes() {
    for refusee in [
        "http://localhost/feed",
        "http://LOCALHOST./feed",
        "http://app.localhost/",
        "http://imprimante.local/",
        "http://nas/",
        "http://routeur.home.arpa/",
        "http://metadata.google.internal/",
        "http://127.0.0.1:8080/",
        "http://2130706433/", // 127.0.0.1 en décimal
        "http://0x7f.1/",     // 127.0.0.1 en hexadécimal abrégé
        "http://0177.0.0.1/", // 127.0.0.1 en octal
        "http://10.1.2.3/",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::1]/",
        "http://[::ffff:192.168.0.1]/",
        "http://[fe80::1]/",
    ] {
        assert!(
            matches!(
                check_url(&url(refusee), DEFAULT),
                Err(NetError::BlockedAddress(_))
            ),
            "{refusee} devrait être refusée"
        );
    }
}

#[test]
fn une_adresse_avec_identifiants_est_refusee() {
    assert_eq!(
        check_url(&url("https://moi:secret@exemple.fr/"), DEFAULT),
        Err(NetError::CredentialsInUrl)
    );
}

#[test]
fn une_adresse_saisie_sans_schema_passe_en_https() {
    assert_eq!(
        parse_user_url("  exemple.fr/blog ", DEFAULT)
            .unwrap()
            .as_str(),
        "https://exemple.fr/blog"
    );
    assert_eq!(
        parse_user_url("exemple.fr:8443", DEFAULT).unwrap().as_str(),
        "https://exemple.fr:8443/"
    );
    assert_eq!(
        parse_user_url("http://exemple.fr", DEFAULT)
            .unwrap()
            .as_str(),
        "http://exemple.fr/"
    );
    assert_eq!(parse_user_url("   ", DEFAULT), Err(NetError::InvalidUrl));
    assert!(parse_user_url("localhost:3000", DEFAULT).is_err());
    assert!(matches!(
        parse_user_url("file:///etc/passwd", DEFAULT),
        Err(NetError::UnsupportedScheme(_))
    ));
}

#[test]
fn la_politique_des_tests_n_ouvre_que_la_boucle_locale() {
    assert_eq!(check_url(&url("http://127.0.0.1:9/"), TESTS), Ok(()));
    assert!(check_url(&url("http://10.0.0.1/"), TESTS).is_err());
    assert!(check_url(&url("http://192.168.1.1/"), TESTS).is_err());
}

// --- Résolution DNS -----------------------------------------------------------

fn sock(ip: &str) -> SocketAddr {
    SocketAddr::new(ip.parse().unwrap(), 0)
}

#[test]
fn un_nom_qui_ne_mene_qu_au_reseau_local_est_refuse() {
    let r = filter_resolved("piege.exemple.fr", [sock("10.0.0.5"), sock("::1")], DEFAULT);
    assert_eq!(r, Err(NetError::BlockedAddress("piege.exemple.fr".into())));
}

#[test]
fn seules_les_adresses_publiques_d_un_nom_sont_gardees() {
    let r = filter_resolved(
        "mixte.exemple.fr",
        [sock("192.168.0.10"), sock("93.184.215.14")],
        DEFAULT,
    )
    .unwrap();
    assert_eq!(r, vec![sock("93.184.215.14")]);
}

#[test]
fn un_nom_sans_adresse_donne_une_erreur_reseau() {
    assert!(matches!(
        filter_resolved("rien.exemple.fr", [], DEFAULT),
        Err(NetError::Network(_))
    ));
}

// --- Requêtes réelles sur un serveur local ------------------------------------

/// Petit serveur HTTP de test : chaque connexion reçoit la réponse brute
/// renvoyée par `route` pour le chemin demandé.
async fn serve(route: fn(&str, u16) -> Vec<u8>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let mut read = 0;
                while !buf[..read].windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf[read..]).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => read += n,
                    }
                }
                let request = String::from_utf8_lossy(&buf[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let _ = socket.write_all(&route(&path, port)).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    port
}

fn response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out
}

fn redirect(to: &str) -> Vec<u8> {
    response(
        "302 Found",
        &[("Location", to), ("Content-Length", "0")],
        b"",
    )
}

fn routes(path: &str, port: u16) -> Vec<u8> {
    match path {
        "/feed" => response(
            "200 OK",
            &[
                ("Content-Type", "application/rss+xml"),
                ("Content-Length", "6"),
            ],
            b"<rss/>",
        ),
        "/vers-feed" => redirect(&format!("http://127.0.0.1:{port}/feed")),
        "/vers-reseau-local" => redirect("http://192.168.1.1/feed"),
        "/vers-localhost" => redirect("http://localhost/feed"),
        "/vers-fichier" => redirect("file:///etc/passwd"),
        "/boucle" => redirect("/boucle"),
        "/gros-annonce" => response(
            "200 OK",
            &[("Content-Length", "2000000")],
            &vec![b'a'; 2_000_000],
        ),
        // Pas de Content-Length : la taille n'est connue qu'en lisant.
        "/gros-cache" => response("200 OK", &[], &vec![b'a'; 2_000_000]),
        _ => response("404 Not Found", &[("Content-Length", "0")], b""),
    }
}

const MO: usize = 1024 * 1024;

async fn fetch(path: &str) -> Result<Fetched, NetError> {
    let port = serve(routes).await;
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    fetcher
        .fetch(&url(&format!("http://127.0.0.1:{port}{path}")), MO)
        .await
}

#[tokio::test]
async fn une_reponse_est_lue_avec_son_type() {
    let r = fetch("/feed").await.unwrap();
    assert_eq!(r.body, b"<rss/>");
    assert_eq!(r.content_type.as_deref(), Some("application/rss+xml"));
}

#[tokio::test]
async fn une_redirection_autorisee_est_suivie() {
    let r = fetch("/vers-feed").await.unwrap();
    assert_eq!(r.url.path(), "/feed", "l'adresse finale est rendue");
    assert_eq!(r.body, b"<rss/>");
}

#[tokio::test]
async fn une_redirection_vers_le_reseau_local_est_refusee() {
    assert_eq!(
        fetch("/vers-reseau-local").await.unwrap_err(),
        NetError::BlockedAddress("192.168.1.1".into())
    );
}

#[tokio::test]
async fn une_redirection_vers_localhost_est_refusee() {
    assert_eq!(
        fetch("/vers-localhost").await.unwrap_err(),
        NetError::BlockedAddress("localhost".into())
    );
}

#[tokio::test]
async fn une_redirection_vers_un_autre_schema_est_refusee() {
    assert!(fetch("/vers-fichier").await.is_err());
}

#[tokio::test]
async fn les_redirections_sont_limitees() {
    assert_eq!(
        fetch("/boucle").await.unwrap_err(),
        NetError::TooManyRedirects
    );
}

#[tokio::test]
async fn une_reponse_trop_grosse_est_refusee_qu_elle_soit_annoncee_ou_non() {
    assert_eq!(
        fetch("/gros-annonce").await.unwrap_err(),
        NetError::TooLarge { max_bytes: MO }
    );
    assert_eq!(
        fetch("/gros-cache").await.unwrap_err(),
        NetError::TooLarge { max_bytes: MO }
    );
}

#[tokio::test]
async fn une_erreur_http_est_signalee() {
    assert_eq!(
        fetch("/absent").await.unwrap_err(),
        NetError::HttpStatus(404)
    );
}

#[tokio::test]
async fn sans_la_politique_des_tests_le_serveur_local_est_injoignable() {
    let port = serve(routes).await;
    let fetcher = Fetcher::new().unwrap();
    assert!(matches!(
        fetcher
            .fetch(&url(&format!("http://127.0.0.1:{port}/feed")), MO)
            .await,
        Err(NetError::BlockedAddress(_))
    ));
}
