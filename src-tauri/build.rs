fn main() {
    // Chaque commande IPC doit être déclarée ici puis autorisée explicitement
    // dans capabilities/default.json.
    let app_manifest = tauri_build::AppManifest::new().commands(&[
        "get_app_info",
        "discover_feeds",
        "preview_page",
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
        "list_categories",
        "create_category",
        "rename_category",
        "set_category_color",
        "delete_category",
        "set_source_category",
        "get_settings",
        "update_settings",
        "set_source_interval",
        "set_online",
        "read_article",
        "load_article_image",
        "open_article_link",
        "set_article_kept",
        "pick_opml",
        "confirm_opml_import",
        "cancel_pending",
        "export_opml",
        "export_backup",
        "pick_backup",
        "confirm_restore",
        "check_update",
        "install_update",
    ]);

    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app_manifest))
        .expect("failed to run tauri-build");
}
