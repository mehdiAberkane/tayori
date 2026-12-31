//! Plusieurs ordinateurs simulés autour d'un vrai dossier.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use tempfile::TempDir;

use super::file::{FORMAT, VERSION, file_name};
use super::*;
use crate::db::NewSource;

pub const NOW: i64 = 1_800_000_000_000;

pub struct Pc {
    pub db: Mutex<Database>,
    pub name: &'static str,
}

impl Pc {
    pub fn new(name: &'static str) -> Self {
        Self {
            db: Mutex::new(Database::open_in_memory().unwrap()),
            name,
        }
    }

    pub fn joined(name: &'static str, folder: &Path, at: i64) -> Self {
        let pc = Self::new(name);
        enable(&pc.db, folder).unwrap();
        pc.pass(at);
        pc
    }

    pub fn pass(&self, at: i64) -> Outcome {
        pass(&self.db, self.name, NOW + at, true).unwrap()
    }

    pub fn db(&self) -> MutexGuard<'_, Database> {
        lock(&self.db)
    }

    pub fn add(&self, url: &str, category: Option<&str>) -> i64 {
        let db = self.db();
        let category_id = category.map(|c| db.find_or_create_category(c, None).unwrap().0);
        db.insert_source(
            &NewSource {
                feed_url: url.into(),
                site_url: None,
                title: "Titre".into(),
                category_id,
                link_selector: None,
            },
            1,
        )
        .unwrap()
    }

    pub fn id(&self, url: &str) -> Option<i64> {
        self.db().source_id_by_feed_url(url).unwrap()
    }

    pub fn title(&self, url: &str) -> String {
        let id = self.id(url).unwrap();
        self.db().get_source(id).unwrap().unwrap().title
    }

    /// (adresse, titre, catégorie), pour comparer deux ordinateurs.
    pub fn view(&self) -> Vec<(String, String, Option<String>)> {
        let db = self.db();
        let categories = db.list_categories().unwrap();
        let mut list: Vec<_> = db
            .list_sources()
            .unwrap()
            .into_iter()
            .map(|s| {
                let category = categories.iter().find(|c| Some(c.id) == s.category_id);
                (s.feed_url, s.title, category.map(|c| c.name.clone()))
            })
            .collect();
        list.sort();
        list
    }

    pub fn categories(&self) -> Vec<String> {
        let list = self.db().list_categories().unwrap();
        list.into_iter().map(|c| c.name).collect()
    }

    pub fn own_file(&self, folder: &Path) -> PathBuf {
        let device = self.db().sync_get(SyncKey::Device).unwrap().unwrap();
        folder.join(file_name(&device))
    }

    pub fn errors(&self) -> Vec<String> {
        let peers = self.db().sync_peers().unwrap();
        peers.into_iter().filter_map(|p| p.error).collect()
    }
}

pub const A: &str = "https://a.example.com/feed";
pub const B: &str = "https://b.example.com/feed";

pub fn two() -> (TempDir, Pc, Pc) {
    let dir = tempfile::tempdir().unwrap();
    let (mac, win) = (Pc::new("Mac"), Pc::new("Windows"));
    mac.add(A, Some("IA"));
    win.add(B, Some("Sécurité"));
    enable(&mac.db, dir.path()).unwrap();
    enable(&win.db, dir.path()).unwrap();
    mac.pass(0);
    win.pass(1000);
    mac.pass(2000);
    (dir, mac, win)
}

/// Un fichier d'un autre ordinateur, écrit à la main.
fn foreign(folder: &Path, items: &str) {
    fs::write(
        folder.join(file_name("00000000000000ff")),
        format!(
            r#"{{"format":"{FORMAT}","version":{VERSION},"device":"00000000000000ff","name":"Autre","writtenAt":1,"items":{items}}}"#
        ),
    )
    .unwrap();
}

#[test]
fn la_premiere_fusion_reunit_sans_rien_supprimer() {
    let (_dir, mac, win) = two();
    assert_eq!(mac.view().len(), 2);
    assert_eq!(mac.view(), win.view());
    assert_eq!(mac.categories(), win.categories());
}

#[test]
fn arretee_elle_ne_fait_rien() {
    let pc = Pc::new("Mac");
    pc.add(A, None);
    assert_eq!(pc.pass(0), Outcome::default());
    assert!(pc.db().sync_items().unwrap().is_empty());
}

#[test]
fn un_passage_sans_changement_n_ecrit_rien() {
    let (dir, mac, win) = two();
    let before = fs::read(mac.own_file(dir.path())).unwrap();
    assert!(!mac.pass(5000).changed);
    assert!(!win.pass(6000).changed);
    assert_eq!(fs::read(mac.own_file(dir.path())).unwrap(), before);
}

#[test]
fn un_changement_de_source_passe_a_l_autre() {
    let (_dir, mac, win) = two();
    {
        let id = mac.id(A).unwrap();
        let db = mac.db();
        db.rename_source(id, "Nouveau").unwrap();
        db.set_source_interval(id, Some(60)).unwrap();
        db.set_source_notify(id, true).unwrap();
        db.set_source_load_full(id, true).unwrap();
        db.set_source_category(id, None).unwrap();
    }
    mac.pass(3000);
    assert!(win.pass(4000).changed);
    let there = win.id(A).unwrap();
    let s = win.db().get_source(there).unwrap().unwrap();
    assert_eq!(s.title, "Nouveau");
    assert_eq!(s.refresh_interval_minutes, Some(60));
    assert!(s.notify && s.load_full);
    assert_eq!(s.category_id, None);
}

#[test]
fn une_source_supprimee_l_est_partout_et_ne_revient_pas() {
    let (dir, mac, win) = two();
    let late = Pc::joined("Vieux", dir.path(), 2500);
    assert!(late.id(A).is_some());
    let id = mac.id(A).unwrap();
    mac.db().delete_source(id).unwrap();
    mac.pass(3000);
    win.pass(4000);
    assert_eq!(win.id(A), None);
    // Resté éteint longtemps, avec la source encore chez lui.
    late.pass(400 * 24 * 3600 * 1000);
    assert_eq!(late.id(A), None);
    mac.pass(400 * 24 * 3600 * 1000 + 1);
    assert_eq!(mac.id(A), None);
}

#[test]
fn une_source_reajoutee_apres_sa_suppression_revient() {
    let (_dir, mac, win) = two();
    let id = mac.id(A).unwrap();
    mac.db().delete_source(id).unwrap();
    mac.pass(3000);
    win.pass(4000);
    win.add(A, None);
    win.pass(5000);
    mac.pass(6000);
    assert!(mac.id(A).is_some());
}

#[test]
fn a_l_activation_ce_qui_existe_ici_prime_sur_une_suppression() {
    let (dir, mac, _win) = two();
    let id = mac.id(A).unwrap();
    mac.db().delete_source(id).unwrap();
    // L'horloge du Mac avance d'un an sur celle du nouveau venu.
    let ahead = 365 * 24 * 3600 * 1000;
    mac.pass(ahead);
    let new = Pc::new("Neuf");
    new.add(A, None);
    enable(&new.db, dir.path()).unwrap();
    new.pass(5000);
    assert!(new.id(A).is_some());
    mac.pass(ahead + 1000);
    assert!(mac.id(A).is_some());
}

#[test]
fn renommer_une_categorie_garde_ses_sources() {
    let (_dir, mac, win) = two();
    let id = mac.db().category_id_by_name("IA").unwrap().unwrap();
    mac.db().rename_category(id, "Intelligence").unwrap();
    // Pendant ce temps, l'autre y range une source.
    win.add("https://c.example.com/feed", Some("IA"));
    mac.pass(3000);
    win.pass(4000);
    mac.pass(5000);
    win.pass(6000);
    assert_eq!(mac.view(), win.view());
    assert_eq!(mac.categories(), win.categories());
    assert!(!mac.categories().contains(&"IA".to_owned()));
    let in_new = |v: &(String, String, Option<String>)| v.2.as_deref() == Some("Intelligence");
    assert_eq!(mac.view().iter().filter(|v| in_new(v)).count(), 2);
}

#[test]
fn supprimer_une_categorie_laisse_ses_sources() {
    let (_dir, mac, win) = two();
    let id = mac.db().category_id_by_name("IA").unwrap().unwrap();
    mac.db().delete_category(id).unwrap();
    mac.pass(3000);
    win.pass(4000);
    assert_eq!(win.categories(), ["Sécurité"]);
    assert_eq!(mac.view(), win.view());
    assert!(win.id(A).is_some());
}

#[test]
fn une_nouvelle_adresse_garde_la_source_et_ses_articles() {
    let (_dir, mac, win) = two();
    let there = win.id(A).unwrap();
    let id = mac.id(A).unwrap();
    let new = "https://a.example.com/nouveau";
    mac.db().set_feed_url(id, new).unwrap();
    mac.pass(3000);
    win.pass(4000);
    assert_eq!(win.id(A), None);
    assert_eq!(win.id(new), Some(there));
}

#[test]
fn le_dernier_changement_gagne_dans_tous_les_ordres() {
    for mac_first in [true, false] {
        let (_dir, mac, win) = two();
        let (m, w) = (mac.id(A).unwrap(), win.id(A).unwrap());
        mac.db().rename_source(m, "du Mac").unwrap();
        win.db().rename_source(w, "de Windows").unwrap();
        // Les deux changent sans s'être lus, au même instant.
        let written = |pc: &Pc| pass(&pc.db, pc.name, NOW + 9000, false).unwrap();
        written(&mac);
        written(&win);
        let order = if mac_first {
            [&mac, &win]
        } else {
            [&win, &mac]
        };
        for pc in [order[0], order[1], order[0]] {
            pc.pass(9000);
        }
        assert_eq!(mac.title(A), win.title(A));
        let device = |pc: &Pc| pc.db().sync_get(SyncKey::Device).unwrap().unwrap();
        let expected = if device(&mac) > device(&win) {
            "du Mac"
        } else {
            "de Windows"
        };
        assert_eq!(mac.title(A), expected);
    }
}

#[test]
fn une_horloge_en_retard_ne_perd_pas_un_changement() {
    let (_dir, mac, win) = two();
    let id = win.id(A).unwrap();
    win.db().rename_source(id, "Récent").unwrap();
    let late = -10 * 24 * 3600 * 1000;
    win.pass(late);
    mac.pass(3000);
    assert_eq!(mac.title(A), "Récent");
}

#[test]
fn un_fichier_incomplet_ne_change_rien_et_est_relu() {
    let (dir, mac, win) = two();
    let path = win.own_file(dir.path());
    let whole = fs::read(&path).unwrap();
    fs::write(&path, &whole[..whole.len() / 2]).unwrap();
    let before = mac.view();
    mac.pass(3000);
    assert_eq!(mac.view(), before);
    assert_eq!(mac.errors().len(), 1);
    fs::write(&path, &whole).unwrap();
    mac.pass(4000);
    assert!(mac.errors().is_empty());
}

#[test]
fn un_format_plus_recent_est_signale_et_laisse_intact() {
    let (dir, mac, _win) = two();
    let path = dir.path().join(file_name("00000000000000ff"));
    let newer = format!(r#"{{"format":"{FORMAT}","version":99,"name":"Futur","data":{{}}}}"#);
    fs::write(&path, &newer).unwrap();
    mac.pass(3000);
    assert!(mac.errors()[0].contains("version plus récente"));
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn les_champs_et_types_inconnus_sont_supportes() {
    let (dir, mac, win) = two();
    foreign(
        dir.path(),
        r#"[{"kind":"futur","key":"x","clock":1,"device":"00000000000000ff","value":{}},
            {"kind":"source","key":"https://a.example.com/feed","clock":1900000000000,
             "device":"00000000000000ff","value":{"title":"Futur","nouveau":42}}]"#,
    );
    mac.pass(3000);
    assert_eq!(mac.title(A), "Futur");
    // Un changement fait ici garde le champ que cette version ne connaît pas.
    let id = mac.id(A).unwrap();
    mac.db().rename_source(id, "Ici").unwrap();
    mac.pass(4000);
    let written = fs::read_to_string(mac.own_file(dir.path())).unwrap();
    assert!(written.contains(r#""nouveau":42"#));
    win.pass(5000);
    assert_eq!(win.title(A), "Ici");
}

#[test]
fn les_valeurs_dangereuses_sont_refusees() {
    let (dir, mac, _win) = two();
    let before = mac.view();
    let item = |key: &str, clock: &str| {
        format!(
            r#"{{"kind":"source","key":"{key}","clock":{clock},"device":"00000000000000ff","value":{{"title":"x"}}}}"#
        )
    };
    let items = [
        item("http://127.0.0.1/feed", "1800000000000"),
        item("http://192.168.1.1/feed", "1800000000000"),
        item("file:///etc/passwd", "1800000000000"),
        item("javascript:alert(1)", "1800000000000"),
        // Heures impossibles.
        item("https://c.example.com/feed", "9223372036854775807"),
        item("https://d.example.com/feed", "-1"),
    ];
    foreign(dir.path(), &format!("[{}]", items.join(",")));
    mac.pass(3000);
    assert_eq!(mac.view(), before);
    // Refusées, elles ne passent pas non plus pour des suppressions faites ici.
    mac.pass(4000);
    assert_eq!(mac.view(), before);
}

#[test]
fn une_copie_de_conflit_est_fusionnee() {
    let (dir, mac, win) = two();
    let id = win.id(A).unwrap();
    win.db().rename_source(id, "Du conflit").unwrap();
    win.pass(3000);
    let path = win.own_file(dir.path());
    let copy = path.to_str().unwrap().replace(".json", " (1).json");
    fs::rename(&path, copy).unwrap();
    mac.pass(4000);
    assert_eq!(mac.title(A), "Du conflit");
}

#[test]
fn un_dossier_absent_donne_un_message_et_ne_perd_rien() {
    let (dir, mac, _win) = two();
    let before = mac.view();
    let away = dir.path().with_extension("ailleurs");
    fs::rename(dir.path(), &away).unwrap();
    let error = pass(&mac.db, "Mac", NOW + 3000, true).unwrap_err();
    assert!(error.contains("introuvable"));
    assert!(!dir.path().exists(), "le dossier ne doit pas être recréé");
    fs::rename(&away, dir.path()).unwrap();
    mac.pass(4000);
    assert_eq!(mac.view(), before);
}

#[test]
fn un_dossier_vide_ne_supprime_rien() {
    let (dir, mac, _win) = two();
    let before = mac.view();
    for (_, path) in file::list(dir.path()).unwrap() {
        fs::remove_file(path).unwrap();
    }
    mac.pass(3000);
    assert_eq!(mac.view(), before);
    assert!(mac.own_file(dir.path()).is_file());
}

#[cfg(unix)]
#[test]
fn aucun_lien_n_est_suivi() {
    let (dir, mac, _win) = two();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("ailleurs.json");
    fs::write(&secret, "secret").unwrap();
    let link = dir.path().join(file_name("00000000000000ff"));
    std::os::unix::fs::symlink(&secret, link).unwrap();
    let own = mac.own_file(dir.path());
    let name = own.file_name().unwrap().to_str().unwrap().to_owned();
    std::os::unix::fs::symlink(&secret, dir.path().join(format!(".{name}.tmp"))).unwrap();
    mac.add("https://c.example.com/feed", None);
    mac.pass(3000);
    assert!(mac.errors().is_empty());
    assert_eq!(fs::read_to_string(&secret).unwrap(), "secret");
}

#[test]
fn une_base_copiee_prend_un_autre_identifiant() {
    let (dir, mac, _win) = two();
    let copy_dir = tempfile::tempdir().unwrap();
    let path = copy_dir.path().join("copie.db");
    mac.db().copy_to(&path).unwrap();
    let copy = Pc {
        db: Mutex::new(Database::open(&path).unwrap()),
        name: "Copie",
    };
    mac.add("https://c.example.com/feed", None);
    mac.pass(3000);
    copy.pass(4000);
    assert_ne!(mac.own_file(dir.path()), copy.own_file(dir.path()));
    assert_eq!(mac.view(), copy.view());
}

#[test]
fn l_apercu_compte_sans_rien_ecrire() {
    let (dir, mac, _win) = two();
    let new = Pc::new("Neuf");
    new.add(A, None);
    new.add("https://c.example.com/feed", None);
    let before = fs::read_dir(dir.path()).unwrap().count();
    let p = preview(&new.db, dir.path(), NOW + 3000).unwrap();
    assert_eq!(p.computers, ["Mac", "Windows"]);
    assert_eq!(
        (p.sources_received, p.categories_received, p.sources_sent),
        (1, 2, 1)
    );
    assert_eq!(new.view().len(), 2);
    assert!(new.db().sync_items().unwrap().is_empty());
    assert_eq!(new.db().sync_get(SyncKey::Folder).unwrap(), None);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), before);
    drop(mac);
}

#[test]
fn arreter_ne_supprime_rien_et_on_peut_revenir() {
    let (dir, mac, win) = two();
    let file = mac.own_file(dir.path());
    disable(&mac.db).unwrap();
    assert_eq!(mac.view().len(), 2);
    assert!(file.is_file());
    win.add("https://c.example.com/feed", None);
    win.pass(3000);
    enable(&mac.db, dir.path()).unwrap();
    mac.pass(4000);
    assert_eq!(mac.own_file(dir.path()), file);
    assert_eq!(mac.view(), win.view());
}

#[test]
fn les_traces_de_suppression_sont_bornees() {
    let pc = Pc::new("Mac");
    let db = pc.db();
    for n in 0..5 {
        db.save_sync_item(&SyncItem {
            kind: items::SOURCE.into(),
            key: format!("k{n}"),
            value: "{}".into(),
            deleted: n > 0,
            clock: n,
            device: "d".into(),
            local: None,
            local_id: None,
        })
        .unwrap();
    }
    db.trim_sync_deletions(2).unwrap();
    let keys: Vec<_> = db
        .sync_items()
        .unwrap()
        .into_iter()
        .map(|i| i.key)
        .collect();
    assert_eq!(keys, ["k0", "k3", "k4"]);
}

#[test]
fn le_fichier_ne_contient_ni_dossier_ni_cle() {
    let (dir, mac, _win) = two();
    let text = fs::read_to_string(mac.own_file(dir.path())).unwrap();
    assert!(!text.contains(dir.path().to_str().unwrap()));
    assert!(!text.contains("sync_"));
}
