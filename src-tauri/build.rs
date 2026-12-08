fn main() {
    // Chaque commande IPC doit être déclarée ici puis autorisée explicitement
    // dans capabilities/default.json.
    let app_manifest = tauri_build::AppManifest::new().commands(&[
        "get_app_info",
        "discover_feeds",
        "add_source",
        "list_sources",
        "rename_source",
        "delete_source",
        "refresh_all_sources",
        "refresh_source",
        "list_articles",
        "unread_counts",
        "set_article_read",
        "mark_all_read",
        "open_article",
    ]);

    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app_manifest))
        .expect("failed to run tauri-build");
}
