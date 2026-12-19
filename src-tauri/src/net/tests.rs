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
        "2001:db8:ffff::1",
        "3fff::1",
        "3fff:fff::1",
        // NAT64 local et plages jamais attribuées.
        "64:ff9b:1::1",
        "100::1",
        "1fff::1",
        "4000::1",
        "5f00::1",
        // 6to4 : visent 192.168.1.1, 127.0.0.1, et même une IPv4 publique.
        "2002:c0a8:101::",
        "2002:7f00:1::1",
        "2002:808:808::1",
        // Teredo et le reste de 2001::/23.
        "2001::1",
        "2001:0:4136:e378:8000:63bf:3fff:fdd2",
        "2001:2::1",
        "2001:20::1",
        "2001:1ff::1",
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
        // Juste à côté des plages refusées.
        "2000::1",
        "2001:200::1",
        "2001:db7::1",
        "2001:db9::1",
        "2001:4860:4860::8888",
        "2003::1",
        "3ffe::1",
        "3fff:1000::1",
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
        "http://[2002:c0a8:101::]/",
        "http://[2001:0:4136:e378::1]/",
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
                let mut path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                // Les en-têtes conditionnels reçus sont ajoutés au chemin pour les routes.
                for line in request.lines() {
                    if let Some((name, value)) = line.split_once(':')
                        && (name.eq_ignore_ascii_case("if-none-match")
                            || name.eq_ignore_ascii_case("if-modified-since"))
                    {
                        path.push_str(&format!("#{}={}", name.to_ascii_lowercase(), value.trim()));
                    }
                }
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

fn moved(status: &str, to: &str) -> Vec<u8> {
    response(status, &[("Location", to), ("Content-Length", "0")], b"")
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
        p if p.split('#').next() == Some("/etag") && !p.contains("if-none-match=\"v1\"") => {
            response(
                "200 OK",
                &[
                    ("ETag", "\"v1\""),
                    ("Last-Modified", "Mon, 01 Dec 2026 08:00:00 GMT"),
                    ("Content-Length", "6"),
                ],
                b"<rss/>",
            )
        }
        p if p.starts_with("/etag#") && p.contains("if-none-match=\"v1\"") => {
            response("304 Not Modified", &[("ETag", "\"v1\"")], b"")
        }
        "/etag-long" => {
            let (etag, date) = (
                "x".repeat(MAX_VALIDATOR_BYTES + 1),
                "y".repeat(MAX_VALIDATOR_BYTES),
            );
            response(
                "200 OK",
                &[
                    ("ETag", &etag),
                    ("Last-Modified", &date),
                    ("Content-Length", "6"),
                ],
                b"<rss/>",
            )
        }
        "/trop-de-requetes" => response(
            "429 Too Many Requests",
            &[("Retry-After", "120"), ("Content-Length", "0")],
            b"",
        ),
        "/indisponible-sans-delai" => {
            response("503 Service Unavailable", &[("Content-Length", "0")], b"")
        }
        "/vers-feed" => redirect(&format!("http://127.0.0.1:{port}/feed")),
        "/parti" => moved("301 Moved Permanently", "/feed"),
        "/parti-308" => moved("308 Permanent Redirect", "/parti"),
        "/parti-puis-provisoire" => moved("301 Moved Permanently", "/provisoire"),
        "/provisoire" => redirect("/parti"),
        "/parti-nulle-part" => moved("301 Moved Permanently", "/absent"),
        p if p.starts_with("/parti-inchange") => moved("301 Moved Permanently", "/etag"),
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

// --- Requêtes conditionnelles et Retry-After ---------------------------------

async fn fetch_conditional(path: &str, validators: &Validators) -> Result<Conditional, NetError> {
    let port = serve(routes).await;
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    fetcher
        .fetch_conditional(
            &url(&format!("http://127.0.0.1:{port}{path}")),
            MO,
            validators,
        )
        .await
}

#[tokio::test]
async fn les_validateurs_du_serveur_sont_rendus() {
    let Conditional::Modified(r) = fetch_conditional("/etag", &Validators::default())
        .await
        .unwrap()
    else {
        panic!("contenu attendu");
    };
    assert_eq!(r.validators.etag.as_deref(), Some("\"v1\""));
    assert_eq!(
        r.validators.last_modified.as_deref(),
        Some("Mon, 01 Dec 2026 08:00:00 GMT")
    );
}

/// Un validateur trop long n'est pas gardé : il irait en base (TAY-50).
#[tokio::test]
async fn un_validateur_trop_long_est_ignore() {
    let Conditional::Modified(r) = fetch_conditional("/etag-long", &Validators::default())
        .await
        .unwrap()
    else {
        panic!("contenu attendu");
    };
    assert_eq!(r.validators.etag, None);
    assert_eq!(
        r.validators.last_modified.map(|d| d.len()),
        Some(MAX_VALIDATOR_BYTES),
        "à la limite, il est gardé"
    );
}

#[tokio::test]
async fn un_etag_connu_donne_une_reponse_inchangee() {
    let v = Validators {
        etag: Some("\"v1\"".into()),
        last_modified: Some("Mon, 01 Dec 2026 08:00:00 GMT".into()),
    };
    assert!(matches!(
        fetch_conditional("/etag", &v).await.unwrap(),
        Conditional::NotModified { moved_to: None }
    ));
}

#[tokio::test]
async fn un_etag_perime_redonne_le_contenu() {
    let v = Validators {
        etag: Some("\"v0\"".into()),
        last_modified: None,
    };
    assert!(matches!(
        fetch_conditional("/etag", &v).await.unwrap(),
        Conditional::Modified(_)
    ));
}

#[tokio::test]
async fn retry_after_est_lu_sur_un_429() {
    assert_eq!(
        fetch_conditional("/trop-de-requetes", &Validators::default())
            .await
            .unwrap_err(),
        NetError::RetryLater { after_secs: 120 }
    );
}

#[tokio::test]
async fn un_503_sans_retry_after_reste_une_erreur_http() {
    assert_eq!(
        fetch_conditional("/indisponible-sans-delai", &Validators::default())
            .await
            .unwrap_err(),
        NetError::HttpStatus(503)
    );
}

#[test]
fn retry_after_accepte_des_secondes_ou_une_date() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let now = UNIX_EPOCH + Duration::from_secs(1_765_000_000);
    assert_eq!(parse_retry_after(" 90 ", now), Some(90));
    let later = httpdate::fmt_http_date(now + Duration::from_secs(300));
    assert_eq!(parse_retry_after(&later, now), Some(300));
    let past = httpdate::fmt_http_date(now - Duration::from_secs(300));
    assert_eq!(parse_retry_after(&past, now), Some(0));
    assert_eq!(parse_retry_after("bientôt", now), None);
    let _ = SystemTime::now();
}

// --- HTTP et HTTPS -------------------------------------------------------------

#[test]
fn une_adresse_en_http_a_son_equivalent_en_https() {
    assert_eq!(
        https_upgrade(&url("http://exemple.fr/feed?a=1")),
        Some(url("https://exemple.fr/feed?a=1"))
    );
    // Le port 80 est celui de HTTP : retiré ; un autre port est gardé.
    assert_eq!(
        https_upgrade(&url("http://exemple.fr:80/feed")),
        Some(url("https://exemple.fr/feed"))
    );
    assert_eq!(
        https_upgrade(&url("http://exemple.fr:8080/feed")),
        Some(url("https://exemple.fr:8080/feed"))
    );
    assert_eq!(https_upgrade(&url("https://exemple.fr/feed")), None);
}

#[test]
fn une_redirection_de_https_vers_http_est_une_retrogradation() {
    let https = url("https://exemple.fr/feed");
    let http = url("http://exemple.fr/feed");
    assert!(is_downgrade(std::slice::from_ref(&https), &http));
    // Même plus loin dans la chaîne.
    assert!(is_downgrade(
        &[http.clone(), https.clone()],
        &url("http://autre.fr/")
    ));
    assert!(!is_downgrade(std::slice::from_ref(&http), &https));
    assert!(!is_downgrade(
        std::slice::from_ref(&http),
        &url("http://autre.fr/")
    ));
    assert!(!is_downgrade(
        std::slice::from_ref(&https),
        &url("https://autre.fr/")
    ));
}

#[test]
fn le_refus_d_une_retrogradation_est_explique() {
    let e = NetError::InsecureRedirect("exemple.fr".to_owned()).to_string();
    assert!(e.contains("HTTPS") && e.contains("exemple.fr"), "{e}");
}

// --- Ce que les sites apprennent de nous ----------------------------------------

/// Serveur qui garde les en-têtes reçus ; `/vers` redirige vers `/fin`.
async fn serve_recording() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let request = String::from_utf8_lossy(&request).to_ascii_lowercase();
            let reply = if request.starts_with("get /vers") {
                response("302 Found", &[("Location", "/fin")], b"")
            } else {
                response("200 OK", &[], b"ok")
            };
            log.lock().unwrap().push(request);
            let _ = socket.write_all(&reply).await;
            let _ = socket.shutdown().await;
        }
    });
    (port, seen)
}

#[tokio::test]
async fn aucun_referer_ne_part_meme_apres_une_redirection() {
    let (port, seen) = serve_recording().await;
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    fetcher
        .fetch(&url(&format!("http://127.0.0.1:{port}/vers?jeton=1")), MO)
        .await
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "la redirection est suivie");
    for request in seen.iter() {
        assert!(!request.contains("referer"), "{request}");
    }
}

#[tokio::test]
async fn le_user_agent_generique_s_applique_aussitot_a_tous_les_clones() {
    let (port, seen) = serve_recording().await;
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    let clone = fetcher.clone();
    let address = url(&format!("http://127.0.0.1:{port}/vers"));
    clone.fetch(&address, MO).await.unwrap();
    fetcher.set_generic_user_agent(true);
    clone.fetch(&address, MO).await.unwrap();
    fetcher.set_generic_user_agent(false);
    clone.fetch(&address, MO).await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 6);
    for (i, request) in seen.iter().enumerate() {
        let agents: Vec<_> = request
            .lines()
            .filter_map(|l| l.strip_prefix("user-agent: "))
            .collect();
        // Les deux requêtes du milieu (redirection comprise) sont génériques.
        if i / 2 == 1 {
            assert_eq!(agents, ["mozilla/5.0"]);
            assert!(!request.contains("tayori"), "{request}");
        } else {
            assert!(agents.len() == 1 && agents[0].starts_with("tayori/"));
        }
    }
}

// --- Demande en JSON ------------------------------------------------------------

#[tokio::test]
async fn une_demande_en_json_suit_les_memes_regles() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.ends_with(b"{\"a\":1}") {
            let n = socket.read(&mut buf).await.unwrap();
            assert!(n > 0, "corps absent");
            request.extend_from_slice(&buf[..n]);
        }
        let reply = response("200 OK", &[], b"{}");
        socket.write_all(&reply).await.unwrap();
        String::from_utf8(request).unwrap().to_ascii_lowercase()
    });
    let body = serde_json::json!({ "a": 1 });
    let to = |path: &str| url(&format!("http://127.0.0.1:{port}{path}"));
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    let answer = fetcher.post_json(&to("/"), &body, MO).await.unwrap();
    assert_eq!(answer, b"{}");
    let request = seen.await.unwrap();
    assert!(request.starts_with("post / "));
    assert!(request.contains("content-type: application/json"));
    assert!(request.contains("user-agent: tayori/") && !request.contains("referer"));

    let local = Fetcher::new().unwrap().post_json(&to("/"), &body, MO).await;
    assert!(matches!(local, Err(NetError::BlockedAddress(_))));
    let port = serve(routes).await;
    let at = |path: &str| url(&format!("http://127.0.0.1:{port}{path}"));
    assert_eq!(
        fetcher.post_json(&at("/absent"), &body, MO).await,
        Err(NetError::HttpStatus(404))
    );
    assert_eq!(
        fetcher.post_json(&at("/gros-cache"), &body, MO).await,
        Err(NetError::TooLarge { max_bytes: MO })
    );
}

// --- Adresses déplacées pour de bon -------------------------------------------

#[tokio::test]
async fn seule_une_redirection_definitive_donne_une_nouvelle_adresse() {
    for (path, expected) in [
        ("/feed", None),
        ("/vers-feed", None),
        ("/parti", Some("/feed")),
        ("/parti-308", Some("/feed")),
        // Après une redirection provisoire, la suite ne compte plus.
        ("/parti-puis-provisoire", Some("/provisoire")),
        ("/provisoire", None),
    ] {
        let fetched = fetch(path).await.unwrap();
        assert_eq!(fetched.url.path(), "/feed");
        let to = fetched.moved_to.as_ref().map(Url::path);
        assert_eq!(to, expected, "{path}");
    }
    assert_eq!(
        fetch("/parti-nulle-part").await.unwrap_err(),
        NetError::HttpStatus(404)
    );
}

#[tokio::test]
async fn une_reponse_inchangee_dit_aussi_que_l_adresse_a_change() {
    let port = serve(routes).await;
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    let validators = Validators {
        etag: Some("\"v1\"".to_owned()),
        last_modified: None,
    };
    let asked = url(&format!("http://127.0.0.1:{port}/parti-inchange"));
    match fetcher.fetch_conditional(&asked, MO, &validators).await {
        Ok(Conditional::NotModified { moved_to }) => {
            assert_eq!(moved_to.unwrap().path(), "/etag");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn les_requetes_simultanees_ne_se_melangent_pas() {
    let port = serve(routes).await;
    let fetcher = Fetcher::with_policy(TESTS).unwrap();
    let asked: Vec<Url> = (0..20)
        .map(|i| if i % 2 == 0 { "/parti" } else { "/vers-feed" })
        .map(|path| url(&format!("http://127.0.0.1:{port}{path}")))
        .collect();
    let all = futures_util::future::join_all(asked.iter().map(|u| fetcher.fetch(u, MO))).await;
    for (asked, fetched) in asked.iter().zip(all) {
        assert_eq!(
            fetched.unwrap().moved_to.is_some(),
            asked.path() == "/parti"
        );
    }
}
