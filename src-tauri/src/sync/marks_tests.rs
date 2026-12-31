//! Articles lus et gardés entre plusieurs ordinateurs simulés.

use std::fs;
use std::path::Path;

use super::file::{contents_name, file_name};
use super::tests::{A, B, NOW, Pc, two};
use super::*;
use crate::db::{ArticleFilter, ArticleScope, NewArticle, PurgeLimits};

pub fn article(n: usize) -> NewArticle {
    NewArticle {
        guid: Some(format!("g{n}")),
        url: Some(format!("https://a.example.com/{n}")),
        title: format!("Article {n}"),
        content: Some(format!("<p>Contenu {n}</p>")),
        ..NewArticle::default()
    }
}

impl Pc {
    /// Comme une actualisation : les articles, puis les marques déjà reçues.
    pub fn receive(&self, url: &str, articles: &[NewArticle]) {
        let id = self.id(url).unwrap();
        let mut db = self.db();
        let last = db.last_article_id().unwrap();
        db.insert_articles(id, articles, NOW / 1000).unwrap();
        db.apply_sync_marks(id, last).unwrap();
    }

    pub fn article(&self, title: &str) -> Option<crate::db::Article> {
        let list = self.db().list_articles(None, 5000).unwrap();
        list.into_iter().find(|a| a.title == title)
    }

    pub fn article_id(&self, title: &str) -> i64 {
        self.article(title).unwrap().id
    }

    pub fn read(&self, title: &str, read: bool) {
        let id = self.article_id(title);
        self.db().set_read(id, read, NOW / 1000).unwrap();
    }

    pub fn keep(&self, title: &str, kept: bool) {
        let id = self.article_id(title);
        self.db().set_kept(id, kept).unwrap();
    }

    /// (lu, gardé)
    pub fn state(&self, title: &str) -> (bool, bool) {
        let a = self.article(title).unwrap();
        (a.is_read, a.is_kept)
    }

    pub fn kept_file(&self, folder: &Path) -> std::path::PathBuf {
        let device = self.db().sync_get(SyncKey::Device).unwrap().unwrap();
        folder.join(contents_name(&device))
    }
}

/// Deux ordinateurs qui suivent les mêmes sources et ont les mêmes articles.
pub fn two_with(n: usize) -> (tempfile::TempDir, Pc, Pc) {
    let (dir, mac, win) = two();
    let articles: Vec<_> = (0..n).map(article).collect();
    mac.receive(A, &articles);
    win.receive(A, &articles);
    (dir, mac, win)
}

#[test]
fn lu_et_garde_passent_dans_les_deux_sens() {
    let (_dir, mac, win) = two_with(2);
    mac.read("Article 0", true);
    win.keep("Article 1", true);
    mac.pass(3000);
    assert!(win.pass(4000).changed);
    mac.pass(5000);
    for pc in [&mac, &win] {
        assert_eq!(pc.state("Article 0"), (true, false));
        assert_eq!(pc.state("Article 1"), (false, true));
    }
    // Et le retour en arrière, depuis l'autre ordinateur.
    win.read("Article 0", false);
    mac.keep("Article 1", false);
    win.pass(6000);
    mac.pass(7000);
    win.pass(8000);
    for pc in [&mac, &win] {
        assert_eq!(pc.state("Article 0"), (false, false));
        assert_eq!(pc.state("Article 1"), (false, false));
    }
    assert!(!mac.pass(9000).changed);
}

#[test]
fn lu_ici_et_garde_la_bas_ne_se_genent_pas() {
    let (_dir, mac, win) = two_with(1);
    mac.read("Article 0", true);
    win.keep("Article 0", true);
    mac.pass(3000);
    win.pass(4000);
    mac.pass(5000);
    assert_eq!(mac.state("Article 0"), (true, true));
    assert_eq!(win.state("Article 0"), (true, true));
}

#[test]
fn l_etat_attend_l_arrivee_de_l_article() {
    let (_dir, mac, win) = two();
    mac.receive(A, &[article(0)]);
    mac.read("Article 0", true);
    mac.pass(3000);
    win.pass(4000);
    assert!(win.article("Article 0").is_none());
    win.receive(A, &[article(0), article(1)]);
    assert_eq!(win.state("Article 0"), (true, false));
    assert_eq!(win.state("Article 1"), (false, false));
    // Lu ailleurs : il n'est pas annoncé.
    let items = win.db().new_items_after(0, 100).unwrap();
    assert_eq!(items.len(), 1);
}

#[test]
fn un_article_garde_arrive_avec_son_contenu_meme_hors_du_flux() {
    let (_dir, mac, win) = two();
    mac.receive(A, &[article(0)]);
    mac.keep("Article 0", true);
    mac.pass(3000);
    win.pass(4000);
    let found = win.article("Article 0").unwrap();
    assert!(found.is_kept && !found.is_read);
    let (content, _) = win.db().article_content(found.id).unwrap().unwrap();
    assert_eq!(content.as_deref(), Some("<p>Contenu 0</p>"));
    // Il se retrouve aussi par la recherche, et n'est pas repris comme un choix fait ici.
    assert!(win.db().sync_touched().unwrap().is_empty());
}

#[test]
fn un_article_garde_revient_meme_s_il_avait_ete_nettoye() {
    let (_dir, mac, win) = two_with(1);
    let limits = PurgeLimits {
        read_before: None,
        unread_before: Some(i64::MAX),
        forget_before: 0,
    };
    win.db().purge_articles(&limits, NOW / 1000).unwrap();
    assert!(win.article("Article 0").is_none());
    mac.keep("Article 0", true);
    mac.pass(3000);
    win.pass(4000);
    assert!(win.article("Article 0").unwrap().is_kept);
}

#[test]
fn le_nettoyage_d_un_ordinateur_ne_change_rien_ailleurs() {
    let (_dir, mac, win) = two_with(3);
    mac.read("Article 0", true);
    mac.pass(3000);
    win.pass(4000);
    let limits = PurgeLimits {
        read_before: Some(i64::MAX),
        unread_before: Some(i64::MAX),
        forget_before: 0,
    };
    mac.db().purge_articles(&limits, NOW / 1000).unwrap();
    mac.pass(5000);
    win.pass(6000);
    assert_eq!(win.state("Article 0"), (true, false));
    assert_eq!(win.state("Article 1"), (false, false));
    assert!(mac.article("Article 1").is_none());
}

#[test]
fn a_l_activation_un_article_lu_ou_garde_d_un_cote_l_est_des_deux() {
    let dir = tempfile::tempdir().unwrap();
    let (mac, win) = (Pc::new("Mac"), Pc::new("Windows"));
    for pc in [&mac, &win] {
        pc.add(A, None);
        pc.receive(A, &[article(0), article(1), article(2)]);
    }
    mac.read("Article 0", true);
    win.keep("Article 1", true);
    enable(&mac.db, dir.path()).unwrap();
    enable(&win.db, dir.path()).unwrap();
    mac.pass(0);
    win.pass(1000);
    mac.pass(2000);
    for pc in [&mac, &win] {
        assert_eq!(pc.state("Article 0"), (true, false));
        assert_eq!(pc.state("Article 1"), (false, true));
        assert_eq!(pc.state("Article 2"), (false, false));
    }
}

#[test]
fn a_l_activation_ce_qui_est_garde_ici_le_reste() {
    let (dir, mac, win) = two_with(1);
    mac.keep("Article 0", true);
    mac.pass(3000);
    win.pass(4000);
    mac.keep("Article 0", false);
    mac.pass(5000);
    let new = Pc::new("Neuf");
    new.add(A, None);
    new.receive(A, &[article(0)]);
    new.keep("Article 0", true);
    enable(&new.db, dir.path()).unwrap();
    new.pass(6000);
    assert_eq!(new.state("Article 0"), (false, true));
    mac.pass(7000);
    assert_eq!(mac.state("Article 0"), (false, true));
}

#[test]
fn les_articles_gardes_arrivent_avant_leur_source() {
    let (dir, mac, _win) = two();
    mac.receive(A, &[article(0)]);
    mac.keep("Article 0", true);
    mac.pass(3000);
    // Drive n'a encore transporté que le second fichier.
    let other = tempfile::tempdir().unwrap();
    let kept = mac.kept_file(dir.path());
    fs::copy(&kept, other.path().join(kept.file_name().unwrap())).unwrap();
    let new = Pc::joined("Neuf", other.path(), 4000);
    assert!(new.article("Article 0").is_none());
    let own = mac.own_file(dir.path());
    fs::copy(&own, other.path().join(own.file_name().unwrap())).unwrap();
    new.pass(5000);
    assert!(new.article("Article 0").unwrap().is_kept);
    // Tout est là : le fichier n'est plus relu.
    let peers = new.db().sync_peers().unwrap();
    assert!(peers.iter().all(|p| p.stamp.is_some()));
}

#[test]
fn le_fichier_des_gardes_ne_change_que_s_il_le_faut() {
    let (dir, mac, win) = two_with(2);
    let path = mac.kept_file(dir.path());
    mac.pass(3000);
    assert!(!path.exists(), "rien de gardé : pas de fichier");
    mac.keep("Article 0", true);
    mac.pass(4000);
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    mac.read("Article 1", true);
    mac.pass(5000);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    // Celui qui l'a reçu ne le republie pas.
    win.pass(6000);
    assert!(!win.kept_file(dir.path()).exists());
    mac.keep("Article 0", false);
    mac.pass(7000);
    assert!(!fs::read_to_string(&path).unwrap().contains("Contenu 0"));
}

#[test]
fn seuls_les_textes_gardes_sont_partages() {
    let (dir, mac, _win) = two_with(2);
    mac.read("Article 0", true);
    mac.keep("Article 1", true);
    mac.pass(3000);
    let main = fs::read_to_string(mac.own_file(dir.path())).unwrap();
    let kept = fs::read_to_string(mac.kept_file(dir.path())).unwrap();
    assert!(!main.contains("Article 0") && !main.contains("Contenu"));
    assert!(!kept.contains("Contenu 0") && kept.contains("Contenu 1"));
}

#[test]
fn les_marques_et_articles_abimes_sont_ecartes() {
    let (dir, mac, _win) = two_with(1);
    let device = "00000000000000ff";
    let key = crate::db::mark_key("guid:g0");
    fs::write(
        dir.path().join(file_name(device)),
        format!(
            r#"{{"format":"tayori-sync","version":1,"device":"{device}","name":"x","writtenAt":1,
            "items":[],"articles":[{{"feed":"{A}","marks":[
                ["{key}",0,1,9223372036854775807,"{device}"],["{key}",7,1,5,"{device}"],
                ["{key}",0,3,5,"{device}"],["../x",0,1,5,"{device}"],["{key}",0,1,5,"moi"]]}},
              {{"feed":"http://127.0.0.1/","marks":[["{key}",0,1,5,"{device}"]]}}]}}"#
        ),
    )
    .unwrap();
    let record = |feed: &str, key: &str, url: &str| {
        format!(
            r#"{{"key":"{key}","kept":1900000000000,"article":{{"feedUrl":"{feed}","guid":null,
            "url":"{url}","title":"<b>Piège</b>","summary":null,"publishedAt":null,
            "receivedAt":99999999999,"read":false,"kept":true,"content":"<script>x</script>"}}}}"#
        )
    };
    let good = crate::db::mark_key("url:https://a.example.com/piege");
    let records = [
        record(A, &key, "https://a.example.com/faux"),
        record(A, &good, "https://a.example.com/piege"),
        record("http://127.0.0.1/", &good, "https://a.example.com/piege"),
        record(A, &good, "javascript:alert(1)"),
    ];
    fs::write(
        dir.path().join(contents_name(device)),
        format!(
            r#"{{"format":"tayori-sync","version":1,"device":"{device}","name":"x","articles":[{}]}}"#,
            records.join(",")
        ),
    )
    .unwrap();
    mac.pass(3000);
    assert!(mac.errors().is_empty(), "{:?}", mac.errors());
    let list = mac.db().list_articles(None, 100).unwrap();
    let mut titles: Vec<_> = list.iter().map(|a| a.title.as_str()).collect();
    titles.sort_unstable();
    // Texte brut, comme celui d'un flux ; un seul des quatre est cohérent.
    assert_eq!(titles, ["Article 0", "Piège"]);
    assert!(!mac.state("Article 0").0);
    assert!(list.iter().all(|a| a.received_at <= NOW / 1000 + 3));
}

#[test]
fn les_lectures_vieillissent_mais_pas_les_gardes() {
    let (_dir, mac, _win) = two_with(2);
    mac.read("Article 0", true);
    mac.keep("Article 1", true);
    mac.pass(3000);
    assert_eq!(mac.db().sync_marks().unwrap().len(), 2);
    mac.pass(201 * 24 * 3600 * 1000);
    let marks = mac.db().sync_marks().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].1.1, crate::db::MarkKind::Kept);
    // L'article, lui, reste lu.
    assert!(mac.state("Article 0").0);
}

#[test]
fn le_nombre_de_marques_est_borne() {
    let (_dir, mac, _win) = two_with(5);
    for n in 0..4 {
        mac.read(&format!("Article {n}"), true);
    }
    mac.keep("Article 4", true);
    mac.pass(3000);
    mac.db().trim_sync_marks(0, 2).unwrap();
    let marks = mac.db().sync_marks().unwrap();
    assert_eq!(marks.len(), 2);
    assert!(marks.iter().any(|m| m.1.1 == crate::db::MarkKind::Kept));
}

#[test]
fn arretee_rien_n_est_note() {
    let pc = Pc::new("Mac");
    pc.add(B, None);
    pc.receive(B, &[article(0)]);
    pc.read("Article 0", true);
    assert!(pc.db().sync_touched().unwrap().is_empty());
}

#[test]
fn tout_marquer_comme_lu_passe_d_un_coup() {
    let (_dir, mac, win) = two_with(2000);
    let n = mac
        .db()
        .mark_all_read(&ArticleFilter::scope(ArticleScope::All), i64::MAX)
        .unwrap();
    assert_eq!(n, 2000);
    mac.pass(3000);
    win.pass(4000);
    assert_eq!(win.db().unread_total().unwrap(), 0);
}

#[test]
fn une_regle_ne_defait_pas_un_choix_fait_ailleurs() {
    let (_dir, mac, win) = two();
    mac.receive(A, &[article(0)]);
    mac.keep("Article 0", true);
    mac.pass(3000);
    mac.keep("Article 0", false);
    mac.pass(3500);
    win.pass(4000);
    let id = win.id(A).unwrap();
    {
        let mut db = win.db();
        let last = db.last_article_id().unwrap();
        db.insert_articles(id, &[article(0)], NOW / 1000).unwrap();
        // Ce que ferait une règle « garder ».
        let new = db.last_article_id().unwrap();
        db.set_kept(new, true).unwrap();
        db.apply_sync_marks(id, last).unwrap();
    }
    assert_eq!(win.state("Article 0"), (false, false));
    win.pass(5000);
    mac.pass(6000);
    assert_eq!(mac.state("Article 0"), (false, false));
}
