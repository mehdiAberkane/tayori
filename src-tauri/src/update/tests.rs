//! La vérification de signature est celle du plugin lui-même : ces tests
//! montent le plugin dans une application de test et lui soumettent des
//! paquets signés par des clés d'essai jetables (seules leurs clés publiques
//! et leurs signatures sont ici ; les clés privées n'ont jamais été gardées).

use super::release_notes;
use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

const PACKAGE: &[u8] = b"Tayori test package\n";

/// Clé d'essai A (celle que l'application de test embarque).
const PUB_A: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMzQTBBRDlGNDkxOTQ3N0QKUldSOVJ4bEpuNjJnTXpsbTN2eHc2aWh0WWRBa3Vpa0Iva3lSak43OTNOMjRBS3g0cWphRlMrYUcK";
/// Signature de PACKAGE par la clé A, pour la version 99.0.0.
const SIG_A_99: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSOVJ4bEpuNjJnTTVnNTF1VU5vK3lFUHcwNnIvUGN3L1p6ZWdCWFAzdUVyQmZ2bUNjWk5UaWw2UXJ1S3M0a1QzdzlqeXRBc0gzZ0wvQnVJOHpsQThoTEFTN3piZGx1a2d3PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2NzE5MTg5CWZpbGU6cGtnLmJpbgl2ZXJzaW9uOjk5LjAuMApldUVVdDdoT2RCaUJsTk5obVVVRHZQT1hlWURMQVEza29NTkp0Z3BoQXRwOUNOR1RvVkdFaXhRNW1wcFRaNkhUZ1h3dzFuV1REbWNUMXlpbERwQllEdz09Cg==";
/// Signature de PACKAGE par la clé A, mais pour la version 98.0.0.
const SIG_A_98: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSOVJ4bEpuNjJnTTA4RnA0K0I3VWNueTZaakpHdTkzL3ArcGgzT0RKR3h4OGZNNHhuUmt2K1d5RFNRRGY1TklRWnptczhFNTZkSzkwLzUxSlRQVUoyRjdHbnhKczh1ZVFFPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2NzE5MTkwCWZpbGU6cGtnLmJpbgl2ZXJzaW9uOjk4LjAuMAo0VWZVUEVrQWVxQkpCNXd3MVhFbFo2S1VUazl1MkQ3TUpzNGhmdTRaeHowR09xWVhZWitjSUNqSWZSQjNPZUZ4dXF0Mm92MXRNM2FSd2Z0eW9ielZDZz09Cg==";
/// Signature de PACKAGE par une autre clé (B), version 99.0.0.
const SIG_B_99: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSQWI1QzVFakk5YjA0YTlWUXlNOCsrVE5rRlUyUUpTYVpIZk9pUGFjZ2pPQStTcVZjZ1ZZR25nYUlCR2dBZEYrNTlaejZpdzB0ZmNJdys4K1JpWE1RS0VHdURtNWt6NFFnPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2NzE5MTkwCWZpbGU6cGtnLmJpbgl2ZXJzaW9uOjk5LjAuMApHNk1BejVFUlk0K3ZqNmtXUlVjTEFXYTJaQ25ZRktlMHEyK1FKTEdCeWU0b3RLN1VHSFU5Y1RTYmdLcDI2cHY2MTREYUZpcTg4M3AvMFdrWTlPQkZDQT09Cg==";

const TARGET: &str = "windows-x86_64";

fn app(pubkey: &str) -> tauri::App<MockRuntime> {
    let mut context = mock_context(noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".to_owned(),
        json!({
            "pubkey": pubkey,
            // Jamais contactée : les tests partent de `restore_update`.
            "endpoints": ["https://example.com/latest.json"]
        }),
    );
    mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("application de test")
}

fn update(app: &tauri::App<MockRuntime>, version: &str, signature: &str) -> Update {
    app.updater_builder()
        .target(TARGET)
        .build()
        .unwrap()
        .restore_update(json!({
            "version": version,
            "notes": "Notes",
            "platforms": { TARGET: { "url": "https://example.com/Tayori.exe", "signature": signature } }
        }))
        .unwrap()
        .expect("version plus récente que celle de l'application de test")
}

#[test]
fn good_signature_is_accepted() {
    let app = app(PUB_A);
    update(&app, "99.0.0", SIG_A_99).verify(PACKAGE).unwrap();
}

#[test]
fn tampered_package_is_refused() {
    let app = app(PUB_A);
    let mut tampered = PACKAGE.to_vec();
    tampered[0] ^= 1;
    assert!(matches!(
        update(&app, "99.0.0", SIG_A_99).verify(&tampered),
        Err(Error::Minisign(_))
    ));
}

#[test]
fn signature_from_another_key_is_refused() {
    let app = app(PUB_A);
    assert!(matches!(
        update(&app, "99.0.0", SIG_B_99).verify(PACKAGE),
        Err(Error::Minisign(_))
    ));
}

#[test]
fn signature_for_another_version_is_refused() {
    // Un manifeste trafiqué qui annonce 99.0.0 avec le paquet signé de 98.0.0 :
    // un ancien installeur, bien signé, ne passe pas pour une version plus
    // récente (TAY-51).
    let app = app(PUB_A);
    let refused = update(&app, "99.0.0", SIG_A_98).verify(PACKAGE);
    assert!(
        matches!(&refused, Err(Error::SignedVersionMismatch { signed, announced })
            if signed == "98.0.0" && announced == "99.0.0"),
        "{refused:?}"
    );
    assert!(matches!(
        update(&app, "99.0.0", SIG_A_98).install(PACKAGE),
        Err(Error::SignedVersionMismatch { .. })
    ));
}

/// Une version qui n'est pas plus récente que celle installée n'est jamais
/// proposée : avec la précédente, un ancien installeur ne peut servir qu'à sa
/// propre version, que l'application refuse (TAY-51).
#[test]
fn an_older_or_equal_release_is_never_offered() {
    let app = app(PUB_A);
    let current = app.package_info().version.to_string();
    let offered = |version: &str| {
        app.updater_builder()
            .target(TARGET)
            .build()
            .unwrap()
            .restore_update(json!({
                "version": version,
                "platforms": { TARGET: { "url": "https://example.com/Tayori.exe", "signature": SIG_A_98 } }
            }))
            .unwrap()
            .is_some()
    };
    assert!(!offered(&current), "même version que {current}");
    assert!(!offered("0.0.1"));
    assert!(!offered("0.0.0"));
    assert!(offered("98.0.0"));
}

#[test]
fn garbage_signature_is_refused() {
    let app = app(PUB_A);
    assert!(
        update(&app, "99.0.0", "pas une signature")
            .verify(PACKAGE)
            .is_err()
    );
    assert!(update(&app, "99.0.0", "").verify(PACKAGE).is_err());
}

#[test]
fn install_verifies_before_installing() {
    // `install` refuse le paquet avant toute écriture quand la signature est fausse.
    let app = app(PUB_A);
    assert!(matches!(
        update(&app, "99.0.0", SIG_B_99).install(PACKAGE),
        Err(Error::Minisign(_))
    ));
}

// ---- Configuration embarquée ----

fn conf() -> Value {
    serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap()
}

#[test]
fn embedded_public_key_is_a_minisign_key() {
    use base64::Engine;
    let conf = conf();
    let pubkey = conf["plugins"]["updater"]["pubkey"].as_str().unwrap();
    assert_ne!(pubkey, PUB_A, "jamais une clé d'essai");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(pubkey)
        .expect("clé publique en base64");
    let text = String::from_utf8(decoded).unwrap();
    assert!(
        text.starts_with("untrusted comment: minisign public key"),
        "{text}"
    );
    // La vraie clé ne vérifie pas un paquet signé par la clé d'essai.
    let app = app(pubkey);
    assert!(update(&app, "99.0.0", SIG_A_99).verify(PACKAGE).is_err());
}

#[test]
fn update_endpoints_are_fixed_https_on_the_forge() {
    let conf = conf();
    let updater = &conf["plugins"]["updater"];
    let endpoints = updater["endpoints"].as_array().unwrap();
    assert!(!endpoints.is_empty());
    for e in endpoints {
        let url = url::Url::parse(e.as_str().unwrap()).unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("github.com"));
        assert!(url.path().starts_with("/mehdiAberkane/tayori/releases/"));
    }
    assert_eq!(updater["requireSignedVersion"], json!(true));
    assert_ne!(updater["dangerousInsecureTransportProtocol"], json!(true));
    assert_ne!(updater["dangerousAcceptInvalidCerts"], json!(true));
    assert_ne!(updater["dangerousAcceptInvalidHostnames"], json!(true));
    // Ni retour en arrière permis, ni comparaison de versions maison : seule
    // une version plus récente est proposée (TAY-51).
    assert_ne!(updater["allowDowngrades"], json!(true));
    let lib = include_str!("../lib.rs");
    assert!(lib.contains(".plugin(tauri_plugin_updater::Builder::new().build())"));
    assert!(!lib.contains("version_comparator"));
    assert_eq!(conf["bundle"]["createUpdaterArtifacts"], json!(true));
}

// Le job « build » de release.yml n'a pas la clé : cette configuration ne doit
// faire que retirer les fichiers de mise à jour à signer (TAY-46), jamais
// toucher à la clé publique, au point de mise à jour ou à la construction.
#[test]
fn unsigned_release_config_only_skips_updater_artifacts() {
    let unsigned: Value =
        serde_json::from_str(include_str!("../../tauri.unsigned.conf.json")).unwrap();
    assert_eq!(
        unsigned,
        json!({ "bundle": { "createUpdaterArtifacts": false } })
    );
}

#[test]
fn version_lives_in_package_json_only() {
    let conf = conf();
    assert_eq!(conf["version"], json!("../package.json"));
    let package: Value = serde_json::from_str(include_str!("../../../package.json")).unwrap();
    assert_eq!(
        package["version"].as_str().unwrap(),
        env!("CARGO_PKG_VERSION"),
        "Cargo.toml doit suivre package.json"
    );
}

#[test]
fn window_gets_no_updater_or_process_permission() {
    let caps: Value =
        serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
    for p in caps["permissions"].as_array().unwrap() {
        let p = p.as_str().unwrap_or_default();
        // Greffons utilisés depuis Rust seulement : aucune permission pour la
        // fenêtre (mises à jour, fichiers, notifications, démarrage, instance unique).
        let forbidden = [
            "updater:",
            "process:",
            "dialog:",
            "notification:",
            "autostart:",
            "single-instance:",
        ];
        assert!(!forbidden.iter().any(|f| p.starts_with(f)), "{p}");
    }
}

// ---- Notes de version ----

#[test]
fn notes_are_plain_bounded_text() {
    assert_eq!(release_notes(None), "");
    assert_eq!(
        release_notes(Some("\n\n- Un\r\n- Deux\u{7}\u{202e}  \n\n")),
        "- Un\n- Deux"
    );
    // Le HTML reste du texte : c'est l'interface qui l'affiche sans l'interpréter.
    assert_eq!(release_notes(Some("<b>gras</b>")), "<b>gras</b>");
    let long = "é".repeat(super::MAX_NOTES_CHARS + 10);
    assert_eq!(
        release_notes(Some(&long)).chars().count(),
        super::MAX_NOTES_CHARS
    );
}
