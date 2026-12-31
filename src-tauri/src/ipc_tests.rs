//! Commandes appelées comme par la fenêtre : mêmes noms, même JSON, vraies
//! capacités, moteur factice. Rien ne part sur le réseau.

use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, WebviewWindow, WebviewWindowBuilder};

use super::*;
use crate::db::{AiProvider, Database, NewArticle, NewSource};

struct Window {
    app: App<MockRuntime>,
    view: WebviewWindow<MockRuntime>,
}

impl Window {
    fn open() -> Self {
        Self::with_label("main")
    }

    fn with_label(label: &str) -> Self {
        let app = mock_builder()
            .invoke_handler(app_handler!())
            .build(tauri::generate_context!(test = true))
            .unwrap();
        crate::manage_states(&app, Database::open_in_memory().unwrap(), None).unwrap();
        let view = WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::default())
            .build()
            .unwrap();
        Self { app, view }
    }

    fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        let request = InvokeRequest {
            cmd: cmd.to_owned(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: tauri::http::HeaderMap::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        get_ipc_response(&self.view, request).map(|body| body.deserialize().unwrap())
    }

    fn ok(&self, cmd: &str, args: Value) -> Value {
        self.call(cmd, args)
            .unwrap_or_else(|e| panic!("{cmd} refusée : {e}"))
    }

    /// Message d'erreur de la commande.
    fn err(&self, cmd: &str, args: Value) -> String {
        match self.call(cmd, args) {
            Err(e) => e.as_str().unwrap().to_owned(),
            Ok(v) => panic!("{cmd} acceptée : {v}"),
        }
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Database> {
        self.app.state::<AppDb>().inner().0.lock().unwrap()
    }

    /// Une source et deux articles ; rend l'identifiant de la source.
    fn seed(&self) -> i64 {
        let mut db = self.db();
        let source = NewSource {
            feed_url: "https://exemple.fr/feed".into(),
            site_url: None,
            title: "Exemple".into(),
            category_id: None,
            link_selector: None,
        };
        let id = db.insert_source(&source, 0).unwrap();
        let article = |n: i64, title: &str| NewArticle {
            guid: Some(n.to_string()),
            url: Some(format!("https://exemple.fr/{n}")),
            title: title.into(),
            published_at: Some(n),
            content: Some("<p onclick='x()'>Texte <script>x()</script></p>".into()),
            ..NewArticle::default()
        };
        db.insert_articles(id, &[article(1, "Rust"), article(2, "Tauri")], 10)
            .unwrap();
        id
    }
}

fn list_args(extra: &Value) -> Value {
    let mut args = json!({ "scope": { "kind": "all" }, "unreadOnly": false, "before": null,
        "limit": 50, "search": null, "since": null, "exploitedOnly": false, "productsOnly": false });
    for (k, v) in extra.as_object().unwrap() {
        args[k] = v.clone();
    }
    args
}

fn titles(list: &Value) -> Vec<&str> {
    let list = list.as_array().unwrap();
    list.iter().map(|a| a["title"].as_str().unwrap()).collect()
}

/// Une commande oubliée dans `build.rs` ou les capacités serait refusée à la
/// fenêtre ; une autorisée sans exister serait une porte ouverte pour rien.
#[test]
fn chaque_commande_est_declaree_et_autorisee() {
    let source = include_str!("lib.rs");
    let start = source.find("generate_handler![").unwrap();
    let end = source[start..].find(']').unwrap() + start;
    let mut handled: Vec<String> = source[start..end]
        .lines()
        .skip(1)
        .filter_map(|l| l.trim().trim_end_matches(',').rsplit("::").next())
        .filter(|name| !name.is_empty())
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect();
    let capability: Value =
        serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
    let mut allowed: Vec<String> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p.as_str())
        .filter(|p| p.starts_with("allow-"))
        .map(str::to_owned)
        .collect();
    handled.sort();
    allowed.sort();
    assert!(handled.len() > 50);
    assert_eq!(handled, allowed);
}

#[test]
fn une_autre_fenetre_n_a_aucun_droit() {
    let other = Window::with_label("autre");
    assert!(other.call("list_sources", json!({})).is_err());
    let main = Window::open();
    assert_eq!(main.ok("list_sources", json!({})), json!([]));
    assert_eq!(main.ok("get_app_info", json!({}))["name"], "Tayori");
}

#[test]
fn les_sources_se_gerent_et_les_saisies_sont_verifiees() {
    let w = Window::open();
    let add = |url: &str, title: &str| {
        json!({ "feedUrl": url, "siteUrl": "javascript:x()", "title": title,
                "categoryId": null, "linkSelector": null })
    };
    let source = w.ok(
        "add_source",
        add("https://exemple.fr/feed", " <b>Blog</b> "),
    );
    assert_eq!(source["title"], "Blog");
    assert_eq!(source["siteUrl"], Value::Null);
    let id = &source["id"];
    assert!(
        w.err("add_source", add("https://exemple.fr/feed", "Bis"))
            .contains("déjà")
    );
    for url in ["http://localhost/x", "file:///etc/passwd", "x"] {
        w.err("add_source", add(url, "Titre"));
    }
    w.err("add_source", add("https://exemple.fr/2", "  "));

    assert_eq!(
        w.ok("rename_source", json!({ "id": id, "title": "Nom" }))["title"],
        "Nom"
    );
    w.err("rename_source", json!({ "id": id, "title": " " }));
    w.err("rename_source", json!({ "id": 99, "title": "Nom" }));
    w.ok(
        "set_source_interval",
        json!({ "sourceId": id, "minutes": 60 }),
    );
    w.err(
        "set_source_interval",
        json!({ "sourceId": id, "minutes": 1 }),
    );
    w.ok("set_source_notify", json!({ "id": id, "notify": true }));
    let listed = w.ok("list_sources", json!({}));
    assert_eq!(listed[0]["refreshIntervalMinutes"], 60);
    assert_eq!(listed[0]["notify"], true);
    assert_eq!(w.ok("delete_source", json!({ "id": id })), true);
    assert_eq!(w.ok("delete_source", json!({ "id": id })), false);
}

#[test]
fn une_base_de_vulnerabilites_ne_s_ajoute_que_par_un_choix_connu() {
    let w = Window::open();
    let add = |provider: Value| json!({ "provider": provider, "categoryId": null });
    let kev = w.ok("add_vuln_source", add(json!({ "kind": "kev" })));
    assert_eq!(kev["kind"], "vuln");
    w.err(
        "add_vuln_source",
        add(json!({ "kind": "nvd", "keyword": "a&b=c" })),
    );
    w.err(
        "add_vuln_source",
        add(json!({ "kind": "github", "ecosystem": "cobol" })),
    );
    w.err("add_vuln_source", add(json!({ "kind": "autre" })));
}

#[test]
fn les_categories_se_gerent_et_les_saisies_sont_verifiees() {
    let w = Window::open();
    let source = w.seed();
    let created = w.ok(
        "create_category",
        json!({ "name": " IA ", "color": "#AABBCC" }),
    );
    assert_eq!(
        (&created["name"], &created["color"]),
        (&json!("IA"), &json!("#aabbcc"))
    );
    let id = &created["id"];
    w.err("create_category", json!({ "name": "IA", "color": null }));
    w.err("create_category", json!({ "name": "X", "color": "red" }));
    w.ok("rename_category", json!({ "id": id, "name": "Veille" }));
    w.err("rename_category", json!({ "id": id, "name": "" }));
    w.ok("set_category_color", json!({ "id": id, "color": null }));
    w.err("set_category_color", json!({ "id": id, "color": "url(x)" }));
    w.ok("set_category_notify", json!({ "id": id, "notify": true }));
    w.ok(
        "set_source_category",
        json!({ "sourceId": source, "categoryId": id }),
    );
    w.err(
        "set_source_category",
        json!({ "sourceId": source, "categoryId": 99 }),
    );
    let scope = json!({ "scope": { "kind": "category", "id": id } });
    assert_eq!(titles(&w.ok("list_articles", list_args(&scope))).len(), 2);
    let listed = w.ok("list_categories", json!({}));
    assert_eq!(
        (&listed[0]["name"], &listed[0]["notify"]),
        (&json!("Veille"), &json!(true))
    );
    w.ok("delete_category", json!({ "id": id }));
    assert_eq!(
        w.ok("list_sources", json!({}))[0]["categoryId"],
        Value::Null
    );
}

#[test]
fn le_fil_se_filtre_se_lit_et_se_garde() {
    let w = Window::open();
    let source = w.seed();
    w.ok(
        "add_keyword",
        json!({ "word": "tauri", "mode": "watch", "wholeWord": true, "notify": false }),
    );
    let all = w.ok("list_articles", list_args(&json!({})));
    assert_eq!(titles(&all), ["Tauri", "Rust"]);
    assert_eq!(all[0]["watched"], json!(["tauri"]));
    let first = &all[0];

    let page = json!({ "before": { "sortAt": first["sortAt"], "id": first["id"] }, "limit": 0 });
    assert_eq!(titles(&w.ok("list_articles", list_args(&page))), ["Rust"]);
    let found = w.ok("list_articles", list_args(&json!({ "search": "rust" })));
    assert_eq!(titles(&found), ["Rust"]);
    w.err(
        "list_articles",
        list_args(&json!({ "search": "x".repeat(201) })),
    );
    w.err(
        "list_articles",
        list_args(&json!({ "scope": { "kind": "autre" } })),
    );
    for flag in ["exploitedOnly", "productsOnly"] {
        assert_eq!(
            w.ok("list_articles", list_args(&json!({ flag: true }))),
            json!([])
        );
    }

    let id = &first["id"];
    w.ok("set_article_kept", json!({ "id": id, "kept": true }));
    w.ok("set_article_read", json!({ "id": id, "read": true }));
    let counts = w.ok("unread_counts", json!({}));
    assert_eq!((&counts["total"], &counts["kept"]), (&json!(1), &json!(1)));
    let mark = json!({ "scope": { "kind": "source", "id": source }, "search": null, "since": null,
        "exploitedOnly": false, "productsOnly": false });
    assert_eq!(w.ok("mark_all_read", mark), 1);
    assert_eq!(w.ok("unread_counts", json!({}))["total"], 0);
}

#[test]
fn le_lecteur_recoit_un_contenu_nettoye() {
    let w = Window::open();
    w.seed();
    let view = w.ok("read_article", json!({ "id": 1 }));
    assert_eq!(view["article"]["title"], "Rust");
    assert_eq!(
        (&view["loadImages"], &view["summarizer"]),
        (&json!(false), &Value::Null)
    );
    let content = view["content"].to_string();
    assert!(content.contains("Texte") && !content.contains("onclick") && !content.contains("x()"));
    assert_eq!(
        w.ok("unread_counts", json!({}))["total"],
        1,
        "ouvrir marque comme lu"
    );
    w.err("read_article", json!({ "id": 99 }));
    assert_eq!(view["fullText"], "available");
    w.err("load_full_article", json!({ "id": 99 }));
    w.db()
        .save_full_text(1, "<p>Article entier</p>", "Article entier")
        .unwrap();
    // Déjà chargé : rendu sans réseau.
    let full = w.ok("load_full_article", json!({ "id": 1 }));
    assert_eq!(full["fullText"], "loaded");
    assert_eq!(full["content"][0]["children"][0]["text"], "Article entier");
    let source = &full["article"]["sourceId"];
    w.ok(
        "set_source_load_full",
        json!({ "id": source, "load": true }),
    );
    assert_eq!(
        w.ok("read_article", json!({ "id": 2 }))["fullText"],
        "automatic"
    );
    // Un lien ou une image ne se demande que par son numéro.
    w.err("open_article_link", json!({ "articleId": 1, "index": 5 }));
    w.err("load_article_image", json!({ "articleId": 1, "index": 5 }));
    w.err("open_article", json!({ "id": 99 }));
}

#[test]
fn les_reglages_hors_limites_ne_sont_pas_enregistres() {
    let w = Window::open();
    let settings = w.ok("get_settings", json!({}));
    let with = |key: &str, value: Value| {
        let mut s = settings.clone();
        s[key] = value;
        s
    };
    w.err("update_settings", with("refreshIntervalMinutes", json!(1)));
    w.err("update_settings", with("keepReadDays", json!(100_000)));
    assert_eq!(w.ok("get_settings", json!({})), settings);
    let saved = w.ok("update_settings", with("loadImages", json!(true)));
    assert_eq!(saved["loadImages"], true);
    assert_eq!(w.ok("get_settings", json!({})), saved);
    assert!(w.ok("get_database_size", json!({})).as_u64().unwrap() > 0);
}

#[test]
fn les_regles_de_tri_se_gerent() {
    let w = Window::open();
    let source = w.seed();
    let rule = |word: &str, keep: bool| {
        json!({ "rule": {
            "sourceId": source, "categoryId": null, "word": word, "wholeWord": false,
            "minSeverity": "high", "markRead": false, "keep": keep, "notify": false,
        } })
    };
    let list = w.ok("add_rule", rule(" CVE ", true));
    assert_eq!(list[0]["word"], "CVE");
    assert_eq!(list[0]["minSeverity"], "high");
    w.err("add_rule", rule("CVE", true));
    w.err("add_rule", rule("CVE", false));
    assert_eq!(w.ok("list_rules", json!({})), list);
    let left = w.ok("delete_rule", json!({ "id": list[0]["id"] }));
    assert_eq!(left, json!([]));
}

#[test]
fn les_mots_cles_et_les_produits_se_gerent() {
    let w = Window::open();
    let word = |word: &str, mode: &str| json!({ "word": word, "mode": mode, "wholeWord": false, "notify": true });
    let list = w.ok("add_keyword", word("  CVE ", "watch"));
    assert_eq!(list[0]["word"], "CVE");
    w.err("add_keyword", word("CVE", "watch"));
    w.err("add_keyword", word(" ", "watch"));
    w.err("add_keyword", word("x", "autre"));
    assert_eq!(
        w.ok("delete_keyword", json!({ "id": list[0]["id"] })),
        json!([])
    );
    assert_eq!(w.ok("list_keywords", json!({})), json!([]));

    let list = w.ok("add_product", json!({ "name": "MariaDB" }));
    assert_eq!(list["products"][0]["label"], "MariaDB");
    w.err("add_product", json!({ "name": "mariadb" }));
    w.err("add_product", json!({ "name": "-" }));
    w.ok("set_products_notify", json!({ "notify": false }));
    let id = &list["products"][0]["id"];
    let list = w.ok("delete_product", json!({ "id": id }));
    assert_eq!(
        (&list["products"], &list["notify"]),
        (&json!([]), &json!(false))
    );
    w.ok("delete_project", json!({ "id": 99 }));
    assert_eq!(w.ok("get_watchlist", json!({})), list);
}

#[test]
fn un_import_ne_s_ecrit_qu_apres_confirmation() {
    use crate::commands::transfer::{stage_backup, stage_opml};
    let w = Window::open();
    let db = w.app.state::<AppDb>();
    let pending = w.app.state::<crate::commands::AppPending>();
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, content: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    };
    let opml = file(
        "a.opml",
        r#"<opml version="2.0"><body><outline type="rss" text="Blog" xmlUrl="https://exemple.fr/feed"/></body></opml>"#,
    );
    w.err("confirm_opml_import", json!({}));
    stage_opml(&opml, &db, &pending).unwrap();
    assert_eq!(w.ok("list_sources", json!({})), json!([]));
    // Une confirmation de l'autre type ne vaut rien, et vide l'attente.
    w.err("confirm_restore", json!({}));
    w.err("confirm_opml_import", json!({}));
    stage_opml(&opml, &db, &pending).unwrap();
    w.ok("cancel_pending", json!({}));
    w.err("confirm_opml_import", json!({}));
    stage_opml(&opml, &db, &pending).unwrap();
    assert_eq!(w.ok("confirm_opml_import", json!({}))["added"], 1);

    let backup = crate::transfer::build_backup(&w.db(), 0).unwrap();
    let backup = file("b.json", &serde_json::to_string(&backup).unwrap());
    w.ok("delete_source", json!({ "id": 1 }));
    stage_backup(&backup, &db, &pending).unwrap();
    assert_eq!(w.ok("confirm_restore", json!({}))["sourcesAdded"], 1);
    assert!(stage_backup(&opml, &db, &pending).is_err());
    assert!(stage_opml(&backup, &db, &pending).is_err());
}

#[test]
fn les_resumes_sont_coupes_par_defaut() {
    let w = Window::open();
    w.seed();
    assert!(
        w.err("summarize_article", json!({ "articleId": 99 }))
            .contains("n'existe plus")
    );
    w.err("summarize_article", json!({ "articleId": 1 }));
    let model = |name: &str| json!({ "provider": "ollama", "ollamaModel": name });
    w.err("update_ai_settings", model(&"x".repeat(201)));
    assert_eq!(w.ok("get_ai_settings", json!({}))["provider"], "off");
    assert_eq!(
        w.ok("update_ai_settings", model(" mistral "))["ollamaModel"],
        "mistral"
    );
    assert!(
        !w.err("set_claude_key", json!({ "key": "pas une clé" }))
            .is_empty()
    );
    w.ok("cancel_summary", json!({}));
    w.err("install_update", json!({}));
}

/// Rouvrir un article déjà résumé n'appelle aucun modèle (TAY-58) : le
/// résumé gardé revient tel quel, sans joindre Ollama.
#[test]
fn un_article_deja_resume_rend_son_resume_garde() {
    let w = Window::open();
    let source = w.seed();
    let html = format!("<p>{}</p>", "Un long texte d'article. ".repeat(30));
    w.ok(
        "update_ai_settings",
        json!({ "provider": "ollama", "ollamaModel": "mistral" }),
    );
    {
        let mut db = w.db();
        let long = NewArticle {
            guid: Some("long".into()),
            title: "Long".into(),
            content: Some(html.clone()),
            ..NewArticle::default()
        };
        db.insert_articles(source, &[long], 10).unwrap();
        let input = crate::summary::prepare("Long", &html).unwrap();
        let fingerprint = input.fingerprint(AiProvider::Ollama, "mistral");
        db.save_article_summary(
            3,
            AiProvider::Ollama,
            "mistral",
            &fingerprint,
            ("- Gardé.", false),
            5,
        )
        .unwrap();
    }
    let summary = w.ok("summarize_article", json!({ "articleId": 3 }));
    assert_eq!(
        summary,
        json!({ "text": "- Gardé.", "truncated": false, "provider": "ollama" })
    );
}

#[test]
fn le_resume_du_jour_se_lance_et_rend_son_etat() {
    let w = Window::open();
    let state = |w: &Window| w.ok("get_digests", json!({}));
    assert_eq!(
        state(&w),
        json!({ "provider": null, "topics": 0, "running": null, "error": null, "digests": [] })
    );
    assert!(w.err("start_digest", json!({})).contains("coupés"));
    w.ok("cancel_digest", json!({}));
    w.ok(
        "update_ai_settings",
        json!({ "provider": "ollama", "ollamaModel": "mistral" }),
    );
    assert_eq!(state(&w)["provider"], "ollama");
    // Sans article récent, aucun modèle n'est joint.
    w.ok("start_digest", json!({}));
    let error = (0..200)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            state(&w)["error"].as_str().map(str::to_owned)
        })
        .unwrap();
    assert!(error.contains("aucun article non lu"), "{error}");
    assert!(state(&w)["running"].is_null());
}

#[test]
fn l_apparence_se_regle_et_un_theme_invalide_redevient_celui_de_base() {
    let w = Window::open();
    let base =
        json!({ "palette": "base", "mode": "system", "compact": false, "imageStrength": 100 });
    assert_eq!(w.ok("get_appearance", json!({})), base);
    let neon = json!({ "palette": "neon", "mode": "light", "compact": true, "imageStrength": 35 });
    assert_eq!(w.ok("set_appearance", neon.clone()), neon);
    assert_eq!(w.ok("get_appearance", json!({})), neon);
    for bad in ["", "Néon", "a b", "x\"]{}", &"a".repeat(21)] {
        let saved = w.ok(
            "set_appearance",
            json!({ "palette": bad, "mode": "dark", "compact": false, "imageStrength": 100 }),
        );
        assert_eq!(saved["palette"], "base", "{bad}");
    }
    w.err(
        "set_appearance",
        json!({ "palette": "base", "mode": "rose", "compact": false, "imageStrength": 100 }),
    );
    for theme in [json!("dark"), json!("light"), json!(null)] {
        w.ok("set_title_bar", json!({ "theme": theme }));
    }
}

#[test]
fn une_annonce_reprise_ailleurs_se_deplie() {
    let w = Window::open();
    for n in 1..=2 {
        let source = NewSource {
            feed_url: format!("https://s{n}.fr/feed"),
            site_url: None,
            title: format!("Source {n}"),
            category_id: None,
            link_selector: None,
        };
        let article = NewArticle {
            url: Some(format!("https://exemple.fr/annonce?utm_source=s{n}")),
            title: "Annonce".into(),
            ..NewArticle::default()
        };
        let mut db = w.db();
        let id = db.insert_source(&source, 1).unwrap();
        db.insert_articles(id, &[article], 1).unwrap();
    }
    let page = w.ok(
        "list_articles",
        json!({ "scope": { "kind": "all" }, "unreadOnly": false, "before": null, "limit": 10,
            "search": null, "since": null, "exploitedOnly": false, "productsOnly": false }),
    );
    assert_eq!(page.as_array().unwrap().len(), 1);
    assert_eq!(page[0]["sources"], 2);
    let twins = w.ok("list_article_twins", json!({ "id": page[0]["id"] }));
    assert_eq!(twins.as_array().unwrap().len(), 1);
    assert_eq!(twins[0]["groupId"], page[0]["groupId"]);
}

#[test]
fn l_export_refuse_avant_d_ouvrir_une_fenetre() {
    let w = Window::open();
    let filter = json!({ "scope": { "kind": "kept" }, "unreadOnly": false, "search": null,
        "since": null, "exploitedOnly": false, "productsOnly": false });
    let args = json!({ "filter": filter, "utcOffset": 60 });
    assert_eq!(w.err("export_articles", args), "aucun article à exporter");
    let args = json!({ "id": 1, "utcOffset": 60 });
    assert_eq!(w.err("export_article", args), "cet article n'existe plus");
}

#[test]
fn une_source_deplacee_se_voit_et_s_adopte() {
    let w = Window::open();
    let source = NewSource {
        feed_url: "https://a.fr/feed".into(),
        site_url: None,
        title: "A".into(),
        category_id: None,
        link_selector: None,
    };
    let id = w.db().insert_source(&source, 1).unwrap();
    w.db()
        .note_move(id, Some("https://b.fr/feed"), true, 0)
        .unwrap();
    assert_eq!(
        w.ok("list_sources", json!({}))[0]["movedTo"],
        "https://b.fr/feed"
    );
    let health = w.ok("sources_health", json!({}));
    assert_eq!(health[0]["sourceId"], id);
    assert_eq!(health[0]["intervalMinutes"], 30);
    let adopted = w.ok("adopt_source_address", json!({ "id": id }));
    assert_eq!(adopted["feedUrl"], "https://b.fr/feed");
    assert!(adopted["movedTo"].is_null());
}

#[test]
fn l_image_de_fond_est_gardee_verifiee_et_enlevee() {
    let w = Window::open();
    assert_eq!(w.ok("get_background", json!({})), Value::Null);
    let image = "data:image/jpeg;base64,/9j/4AA=";
    w.ok("set_background", json!({ "image": image }));
    assert_eq!(w.ok("get_background", json!({})), image);
    w.err(
        "set_background",
        json!({ "image": "https://evil.fr/a.jpg" }),
    );
    assert_eq!(w.ok("get_background", json!({})), image);
    w.ok("set_background", json!({ "image": null }));
    assert_eq!(w.ok("get_background", json!({})), Value::Null);

    let weak = json!({ "palette": "base", "mode": "dark", "compact": false, "imageStrength": 0 });
    assert_eq!(w.ok("set_appearance", weak)["imageStrength"], 10);
}

#[cfg(not(windows))]
#[test]
fn sans_windows_11_la_fenetre_reste_opaque() {
    let w = Window::open();
    assert_eq!(w.ok("set_glass", json!({ "shown": true })), false);
}

#[test]
fn l_agenda_est_coupe_par_defaut_et_ses_rappels_se_reglent() {
    let w = Window::open();
    let view = w.ok("get_agenda", json!({}));
    assert_eq!(
        view,
        json!({ "enabled": false, "fetchedAt": null, "error": null, "releases": [], "reminders": [] })
    );
    assert_eq!(
        w.ok("set_agenda_enabled", json!({ "enabled": true }))["enabled"],
        true
    );
    let release = crate::db::Release {
        id: 1,
        series_id: 42,
        title: "Une série".into(),
        alt_title: None,
        episode: Some(3),
        episodes: None,
        airs_at: commands::now() + 60,
        cover: None,
    };
    w.db().save_releases(&[release], commands::now()).unwrap();
    let remind = |id: i64, on: bool| json!({ "seriesId": id, "remind": on });
    let view = w.ok("set_reminder", remind(42, true));
    assert_eq!(view["releases"][0]["seriesId"], 42);
    assert_eq!(
        view["reminders"],
        json!([{ "seriesId": 42, "title": "Une série" }])
    );
    // Un numéro inconnu n'est ni rappelé ni ouvert.
    assert!(
        w.err("set_reminder", remind(7, true))
            .contains("n'est plus")
    );
    assert!(
        w.err("open_series", json!({ "seriesId": 7 }))
            .contains("n'est plus")
    );
    // Sans affiche enregistrée, rien n'est demandé (TAY-70).
    assert_eq!(view["releases"][0]["hasCover"], false);
    for id in [42, 7] {
        assert_eq!(
            w.err("load_series_cover", json!({ "seriesId": id })),
            "pas d'affiche pour cette série"
        );
    }
    w.ok("set_agenda_enabled", json!({ "enabled": false }));
    assert_eq!(w.ok("get_agenda", json!({}))["releases"], json!([]));
    assert_eq!(
        w.ok("set_reminder", remind(42, false))["reminders"],
        json!([])
    );
}

#[test]
fn l_actualisation_sans_source_ne_demande_rien() {
    let w = Window::open();
    w.ok("refresh_all_sources", json!({}));
    w.ok("set_online", json!({ "online": false }));
    assert!(!w.app.state::<AppScheduler>().0.is_online());
    w.err("discover_feeds", json!({ "url": "http://localhost/" }));
    w.err(
        "preview_page",
        json!({ "url": "http://127.0.0.1/", "selector": "a" }),
    );
    // Sans icône ni fenêtre à montrer, rien ne casse.
    crate::tray::update_unread(w.app.handle());
    crate::window::show(w.app.handle());
}

/// Critère du ticket : gardé, sauvegardé, restauré sur une base vide, puis lu.
#[test]
fn un_article_garde_se_lit_encore_apres_une_restauration() {
    use crate::commands::transfer::stage_backup;
    let old = Window::open();
    old.seed();
    old.ok("set_article_kept", json!({ "id": 2, "kept": true }));
    let backup = crate::transfer::build_backup(&old.db(), 20).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.json");
    std::fs::write(&path, serde_json::to_string_pretty(&backup).unwrap()).unwrap();

    let new = Window::open();
    let pending = new.app.state::<commands::AppPending>();
    stage_backup(&path, &new.app.state::<AppDb>(), &pending).unwrap();
    new.ok("confirm_restore", json!({}));
    // Le texte est aussi retrouvé par la recherche.
    let found = new.ok("list_articles", list_args(&json!({ "search": "texte" })));
    assert_eq!(titles(&found), ["Tauri"]);
    let view = new.ok("read_article", json!({ "id": found[0]["id"] }));
    let content = view["content"].to_string();
    assert!(content.contains("Texte") && !content.contains("onclick") && !content.contains("x()"));
}

#[test]
fn fermer_la_fenetre_oublie_ce_qui_ne_servait_qu_a_elle() {
    use crate::commands::transfer::stage_opml;
    let w = Window::open();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.opml");
    let opml = r#"<opml version="2.0"><body><outline type="rss" text="Blog" xmlUrl="https://exemple.fr/feed"/></body></opml>"#;
    std::fs::write(&path, opml).unwrap();
    let pending = w.app.state::<commands::AppPending>();
    stage_opml(&path, &w.app.state::<AppDb>(), &pending).unwrap();
    w.ok("set_online", json!({ "online": false }));

    window::release(w.app.handle());
    w.err("confirm_opml_import", json!({}));
    // « Hors ligne » dit par une fenêtre fermée ne bloque pas l'actualisation.
    let scheduler = Arc::clone(&w.app.state::<AppScheduler>().0);
    assert_eq!(scheduler.is_online(), net::has_route());
}

#[test]
fn la_fenetre_est_recreee_quand_on_la_demande() {
    let w = Window::with_label("autre");
    assert!(w.app.get_webview_window("main").is_none());
    window::show(w.app.handle());
    window::show(w.app.handle());
    for _ in 0..500 {
        if w.app.get_webview_window("main").is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("la fenêtre n'a pas été recréée");
}

#[test]
fn tayori_demarre_sans_fenetre_sauf_apres_une_mise_a_jour() {
    let w = Window::open();
    let opens = |minimized| startup::opens_window(w.app.handle(), minimized);
    assert!(opens(false));
    assert!(!opens(true));
    w.db().set_window_after_update(true).unwrap();
    assert!(opens(true));
    assert!(!opens(true), "une seule fois");
    assert!(!w.db().autostart_upgraded().unwrap());
    w.db().set_autostart_upgraded().unwrap();
    assert!(w.db().autostart_upgraded().unwrap());
}

#[test]
fn la_fenetre_fermee_revient_et_les_autres_sont_ignorees() {
    let w = Window::with_label("autre");
    // Une place est retenue, mais son écran n'est plus là : la fenêtre s'ouvre quand même.
    window::remember(&w.view.as_ref().window());
    let view = window::create(w.app.handle()).unwrap();
    let main = view.as_ref().window();
    w.app.state::<AppScheduler>().0.set_online(false);
    let online = || w.app.state::<AppScheduler>().0.is_online();

    let other = w.view.as_ref().window();
    window::on_event(&other, &tauri::WindowEvent::Destroyed);
    assert!(!online(), "une autre fenêtre ne change rien");
    window::on_event(&main, &tauri::WindowEvent::Destroyed);
    assert_eq!(online(), net::has_route());
}

/// La fenêtre simulée est en 0, 0 avec une taille nulle : elle est enregistrée
/// telle quelle, puis refusée à la relecture.
#[test]
fn la_place_de_la_fenetre_est_enregistree_et_absente_de_la_sauvegarde() {
    let w = Window::open();
    assert_eq!(w.db().window_place().unwrap(), None);
    window::on_exit(w.app.handle());
    let saved = w.db().window_place().unwrap().unwrap();
    assert_eq!(saved.split(' ').count(), 5, "{saved}");
    let backup = crate::transfer::build_backup(&w.db(), 20).unwrap();
    assert!(!serde_json::to_string(&backup).unwrap().contains("window"));

    // Un déplacement est enregistré une fois la fenêtre posée, sans quitter.
    let w = Window::open();
    let main = w.view.as_ref().window();
    let moved = tauri::WindowEvent::Moved(tauri::PhysicalPosition::new(1, 1));
    window::on_event(&main, &moved);
    window::on_event(&main, &moved);
    assert_eq!(w.db().window_place().unwrap(), None);
    for _ in 0..500 {
        if w.db().window_place().unwrap().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("la place n'a pas été enregistrée");
}

#[test]
fn en_developpement_le_lancement_automatique_n_est_pas_reecrit() {
    let w = Window::open();
    startup::upgrade_autostart(w.app.handle());
    assert!(!w.db().autostart_upgraded().unwrap());
}

/// Une commande sans `async` tourne sur le fil de la fenêtre : si elle attend le
/// verrou de la base pendant une actualisation, toute la fenêtre se fige
/// (TAY-52). Toute commande qui touche la base est donc asynchrone.
#[test]
fn aucune_commande_ne_touche_la_base_depuis_le_fil_de_la_fenetre() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("ipc_tests.rs")
            {
                out.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut paths,
    );
    let mut sync_with_db = Vec::new();
    let mut seen = 0;
    for path in paths {
        let text = std::fs::read_to_string(&path).unwrap();
        for (_, rest) in text
            .match_indices("#[tauri::command")
            .map(|(i, _)| text.split_at(i))
        {
            seen += 1;
            let head = &rest[..rest.find('{').unwrap()];
            let is_async =
                head.starts_with("#[tauri::command(async)]") || head.contains("async fn");
            if !is_async && head.contains("AppDb") {
                sync_with_db.push(format!(
                    "{}: {}",
                    path.display(),
                    head.lines().nth(1).unwrap_or("")
                ));
            }
        }
    }
    assert!(seen > 80, "{seen} commandes trouvées");
    assert!(sync_with_db.is_empty(), "{sync_with_db:#?}");
}

#[test]
fn une_recherche_enregistree_garde_ses_filtres_et_compte_ses_non_lus() {
    let w = Window::open();
    let source = w.seed();
    let save = |name: &str, search: &str, scope: Value| {
        json!({ "name": name, "search": search, "scope": scope,
                "exploitedOnly": false, "productsOnly": false })
    };
    let saved = w.ok(
        "save_search",
        save("  Rust ", "rust", json!({ "kind": "source", "id": source })),
    );
    assert_eq!(saved["name"], "Rust", "nom sans espaces autour");
    assert_eq!(saved["scope"], json!({ "kind": "source", "id": source }));
    assert_eq!(saved["unread"], 1);
    w.ok(
        "save_search",
        save("Tout", "tauri", json!({ "kind": "all" })),
    );

    // Refus : sans nom, sans rien à chercher, nom ou recherche trop longs.
    w.err("save_search", save(" ", "rust", json!({ "kind": "all" })));
    w.err("save_search", save("Vide", "  ", json!({ "kind": "all" })));
    w.err(
        "save_search",
        save(&"n".repeat(81), "rust", json!({ "kind": "all" })),
    );
    w.err(
        "save_search",
        save("Longue", &"x".repeat(201), json!({ "kind": "all" })),
    );

    w.ok("set_article_read", json!({ "id": 1, "read": true }));
    let list = w.ok("saved_searches", json!({}));
    let unread: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["unread"])
        .collect();
    assert_eq!(unread, [&json!(0), &json!(1)]);

    assert_eq!(
        w.ok("delete_saved_search", json!({ "id": saved["id"] })),
        true
    );
    assert_eq!(
        w.ok("delete_saved_search", json!({ "id": saved["id"] })),
        false
    );
    // Supprimer la source emporte les recherches qui la parcourent.
    w.ok(
        "save_search",
        save("Rust", "rust", json!({ "kind": "source", "id": source })),
    );
    w.ok("delete_source", json!({ "id": source }));
    let names: Vec<_> = w
        .ok("saved_searches", json!({}))
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].clone())
        .collect();
    assert_eq!(names, [json!("Tout")]);
}

#[test]
fn la_fiche_d_une_cve_reunit_ses_articles_scores_et_produits() {
    use crate::kinds::vulns::{Advisory, Severity};
    use crate::products::Affected;
    let w = Window::open();
    {
        let mut db = w.db();
        let blog = db
            .insert_source(
                &NewSource {
                    feed_url: "https://blog.fr/feed".into(),
                    site_url: None,
                    title: "Blog".into(),
                    category_id: None,
                    link_selector: None,
                },
                0,
            )
            .unwrap();
        let post =
            |n: i64, title: &str, advisory: Option<Advisory>, affected: Vec<Affected>| NewArticle {
                guid: Some(n.to_string()),
                title: title.into(),
                published_at: Some(n),
                advisory,
                affected,
                ..NewArticle::default()
            };
        db.insert_articles(
            blog,
            &[
                post(1, "Log4Shell : CVE-2021-44228", None, vec![]),
                post(
                    2,
                    "Avis CVE-2021-44228",
                    Some(Advisory {
                        severity: Some(Severity::Critical),
                        cvss: Some(10.0),
                        epss: Some(0.97),
                    }),
                    vec![Affected {
                        ecosystem: "maven".into(),
                        name: "log4j-core".into(),
                        range: "< 2.15.0".into(),
                    }],
                ),
                post(
                    3,
                    "Autre faille CVE-2024-3094",
                    Some(Advisory {
                        severity: Some(Severity::Low),
                        cvss: Some(2.0),
                        epss: None,
                    }),
                    vec![],
                ),
            ],
            10,
        )
        .unwrap();
        db.replace_exploited(&["CVE-2021-44228".to_owned()], None, None)
            .unwrap();
    }
    let view = w.ok("read_article", json!({ "id": 1 }));
    assert_eq!(view["cves"], json!(["CVE-2021-44228"]));

    let sheet = w.ok("cve_sheet", json!({ "cve": " cve-2021-44228 " }));
    assert_eq!(sheet["cve"], "CVE-2021-44228");
    assert_eq!(sheet["exploited"], true);
    let titles: Vec<_> = sheet["articles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["title"].clone())
        .collect();
    assert_eq!(
        titles,
        [
            json!("Log4Shell : CVE-2021-44228"),
            json!("Avis CVE-2021-44228")
        ],
        "du plus ancien au plus récent"
    );
    assert_eq!(
        (&sheet["severity"], &sheet["cvss"], &sheet["epss"]),
        (&json!("critical"), &json!(10.0), &json!(0.97))
    );
    assert_eq!(
        sheet["products"],
        json!([{ "ecosystem": "maven", "name": "log4j-core", "range": "< 2.15.0" }])
    );

    let other = w.ok("cve_sheet", json!({ "cve": "CVE-2024-3094" }));
    assert_eq!(
        (&other["exploited"], &other["severity"]),
        (&json!(false), &json!("low"))
    );
    let unknown = w.ok("cve_sheet", json!({ "cve": "CVE-2020-0001" }));
    assert_eq!(unknown["articles"], json!([]));
    assert_eq!(unknown["cvss"], Value::Null);
    for bad in ["", "CVE-2021", "CVE-2021-44228 OR 1=1", "x CVE-2021-44228"] {
        w.err("cve_sheet", json!({ "cve": bad }));
    }
}

#[test]
fn le_suivi_d_un_avis_passe_par_la_fenetre() {
    let w = Window::open();
    w.seed();
    assert_eq!(
        w.ok("set_article_triage", json!({ "id": 1, "triage": "fixed" })),
        true
    );
    assert_eq!(
        w.ok("read_article", json!({ "id": 1 }))["article"]["triage"],
        "fixed"
    );
    assert_eq!(
        w.ok(
            "set_article_triage",
            json!({ "id": 1, "triage": "not_affected" })
        ),
        true
    );
    assert_eq!(
        w.ok("set_article_triage", json!({ "id": 1, "triage": null })),
        true
    );
    assert_eq!(
        w.ok("read_article", json!({ "id": 1 }))["article"]["triage"],
        Value::Null
    );
    w.err("set_article_triage", json!({ "id": 1, "triage": "ignore" }));
    let list = w.ok(
        "list_articles",
        json!({ "scope": { "kind": "all" }, "unreadOnly": false, "before": null, "limit": 10,
                "search": null, "since": null, "exploitedOnly": false, "productsOnly": false,
                "pendingOnly": true }),
    );
    assert_eq!(list, json!([]), "aucun produit surveillé : rien à traiter");
}

#[test]
fn les_surlignages_passent_par_la_fenetre() {
    let w = Window::open();
    w.seed();
    let h = w.ok(
        "add_highlight",
        json!({ "articleId": 1, "quote": "  un passage  ", "note": " vu " }),
    );
    assert_eq!(
        (&h["quote"], &h["note"]),
        (&json!("un passage"), &json!("vu"))
    );
    let view = w.ok("read_article", json!({ "id": 1 }));
    assert_eq!(view["highlights"][0]["quote"], "un passage");
    assert_eq!(
        w.ok(
            "set_highlight_note",
            json!({ "id": h["id"], "note": "relu" })
        ),
        true
    );
    let list = w.ok("list_highlights", json!({}));
    assert_eq!(
        (&list[0]["note"], &list[0]["articleTitle"]),
        (&json!("relu"), &json!("Rust"))
    );

    let text = crate::commands::highlights::export_text(&w.db(), crate::markdown::Clock::new(0, 0))
        .unwrap();
    assert!(
        text.contains("> un passage") && text.contains("Note : relu"),
        "{text}"
    );

    w.err(
        "add_highlight",
        json!({ "articleId": 1, "quote": "   ", "note": "" }),
    );
    w.err(
        "add_highlight",
        json!({ "articleId": 1, "quote": "a".repeat(2001), "note": "" }),
    );
    w.err(
        "add_highlight",
        json!({ "articleId": 999, "quote": "x", "note": "" }),
    );
    w.err(
        "set_highlight_note",
        json!({ "id": h["id"], "note": "n".repeat(2001) }),
    );
    assert_eq!(w.ok("delete_highlight", json!({ "id": h["id"] })), true);
    assert_eq!(w.ok("list_highlights", json!({})), json!([]));
    assert!(
        crate::commands::highlights::export_text(&w.db(), crate::markdown::Clock::new(0, 0))
            .is_err()
    );
}

#[test]
fn les_vignettes_ne_se_chargent_qu_en_cartes_et_pour_un_article_qui_a_une_image() {
    let w = Window::open();
    w.seed();
    assert_eq!(w.ok("feed_cards", json!({})), false);
    let refused = w.err("load_article_thumbnail", json!({ "id": 1 }));
    assert!(refused.contains("cartes"), "{refused}");
    assert_eq!(
        w.ok("set_feed_cards", json!({ "cards": true })),
        Value::Null
    );
    assert_eq!(w.ok("feed_cards", json!({})), true);
    let list = w.ok(
        "list_articles",
        json!({ "scope": { "kind": "all" }, "unreadOnly": false, "before": null, "limit": 10,
                "search": null, "since": null, "exploitedOnly": false, "productsOnly": false }),
    );
    assert_eq!(list[0]["hasImage"], false);
    let none = w.err("load_article_thumbnail", json!({ "id": 1 }));
    assert!(none.contains("pas d'image"), "{none}");
}

#[test]
fn une_serie_trouvee_sur_anilist_peut_avoir_son_rappel() {
    use crate::agenda::{Agenda, search::Found};
    let w = Window::open();
    let short = w.err("search_series", json!({ "text": "a" }));
    assert!(short.contains("caractères"), "{short}");
    let off = w.err("search_series", json!({ "text": "frieren" }));
    assert!(off.contains("coupé"), "{off}");

    // Inconnue de l'agenda et de la recherche : refusée.
    w.err("set_reminder", json!({ "seriesId": 77, "remind": true }));
    w.err("open_series", json!({ "seriesId": 77 }));
    w.app.state::<Agenda>().remember_found(&[Found {
        series_id: 77,
        title: "Sousou no Frieren".into(),
        alt_title: None,
        episodes: None,
        next_airs_at: None,
        next_episode: None,
        cover: None,
    }]);
    let view = w.ok("set_reminder", json!({ "seriesId": 77, "remind": true }));
    assert_eq!(
        view["reminders"],
        json!([{ "seriesId": 77, "title": "Sousou no Frieren" }])
    );
    let none = w.err("load_series_cover", json!({ "seriesId": 77 }));
    assert!(none.contains("affiche"), "{none}");
}

#[test]
fn la_synchronisation_se_regle_depuis_la_fenetre() {
    use crate::commands::sync::{copy_database, stage_folder};
    let w = Window::open();
    w.seed();
    let status = w.ok("sync_status", json!({}));
    assert_eq!(status["folder"], Value::Null);
    assert_eq!(status["computers"], json!([]));
    assert_eq!(w.err("confirm_sync", json!({})), "aucun dossier choisi");
    // Arrêtée, un passage ne fait rien.
    assert_eq!(w.ok("sync_now", json!({}))["lastAt"], Value::Null);

    let dir = tempfile::tempdir().unwrap();
    let db = w.app.state::<AppDb>();
    let sync = w.app.state::<crate::sync::service::AppSync>();
    let preview = stage_folder(dir.path(), &db, &sync).unwrap();
    assert_eq!(preview.sources_sent, 1);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

    // `confirm_sync` copierait la base dans le vrai dossier de l'application.
    let copies = tempfile::tempdir().unwrap();
    copy_database(&db, copies.path()).unwrap();
    copy_database(&db, copies.path()).unwrap();
    let copy = Database::open(&copies.path().join("tayori-avant-synchronisation.db")).unwrap();
    assert_eq!(copy.list_sources().unwrap().len(), 1);

    crate::sync::enable(&db.0, dir.path()).unwrap();
    let status = w.ok("sync_now", json!({}));
    assert!(status["lastAt"].is_i64());
    assert_eq!(status["lastError"], Value::Null);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    let folder = dir.path().to_owned();
    dir.close().unwrap();
    let status = w.ok("sync_now", json!({}));
    assert!(
        status["lastError"]
            .as_str()
            .unwrap()
            .contains("introuvable")
    );
    assert!(!folder.exists());
    crate::sync::service::on_exit(w.app.handle());

    let status = w.ok("stop_sync", json!({}));
    assert_eq!(status["folder"], Value::Null);
    assert_eq!(w.db().list_sources().unwrap().len(), 1);
}
