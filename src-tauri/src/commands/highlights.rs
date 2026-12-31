//! Surlignages et notes du lecteur (TAY-69).

use tauri::{AppHandle, Runtime, State};

use super::transfer::{save_file, write_file};
use super::{AppDb, lock, now, read};
use crate::db::{Database, Highlight, HighlightEntry, MAX_HIGHLIGHT_CHARS};
use crate::markdown::{self, Clock};

/// Passage tel que sélectionné, sans les blancs du début et de la fin.
pub(crate) fn validate_quote(quote: &str) -> Result<&str, String> {
    let quote = quote.trim();
    if quote.is_empty() {
        return Err("sélectionnez d'abord un passage du texte".to_owned());
    }
    if quote.chars().count() > MAX_HIGHLIGHT_CHARS {
        return Err(format!(
            "passage trop long : {MAX_HIGHLIGHT_CHARS} caractères au plus"
        ));
    }
    Ok(quote)
}

pub(crate) fn validate_note(note: &str) -> Result<&str, String> {
    let note = note.trim();
    if note.chars().count() > MAX_HIGHLIGHT_CHARS {
        return Err(format!(
            "note trop longue : {MAX_HIGHLIGHT_CHARS} caractères au plus"
        ));
    }
    Ok(note)
}

pub(crate) fn add(
    db: &Database,
    article_id: i64,
    quote: &str,
    note: &str,
    now: i64,
) -> Result<Highlight, String> {
    let (quote, note) = (validate_quote(quote)?, validate_note(note)?);
    db.add_highlight(article_id, quote, note, now)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            "impossible de surligner : article disparu, ou trop de surlignages".to_owned()
        })
}

/// Texte du fichier exporté ; erreur s'il n'y a rien à exporter.
pub(crate) fn export_text(db: &Database, clock: Clock) -> Result<String, String> {
    let entries = db.all_highlights().map_err(|e| e.to_string())?;
    if entries.is_empty() {
        return Err("aucun surlignage à exporter".to_owned());
    }
    let sources = db.list_sources().map_err(|e| e.to_string())?;
    Ok(markdown::highlights_markdown(&entries, &sources, clock))
}

#[tauri::command(async)]
pub fn add_highlight(
    db: State<'_, AppDb>,
    article_id: i64,
    quote: String,
    note: String,
) -> Result<Highlight, String> {
    add(&*lock(&db)?, article_id, &quote, &note, now())
}

#[tauri::command(async)]
pub fn set_highlight_note(db: State<'_, AppDb>, id: i64, note: String) -> Result<bool, String> {
    let note = validate_note(&note)?;
    lock(&db)?
        .set_highlight_note(id, note)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn delete_highlight(db: State<'_, AppDb>, id: i64) -> Result<bool, String> {
    lock(&db)?.delete_highlight(id).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn list_highlights(db: State<'_, AppDb>) -> Result<Vec<HighlightEntry>, String> {
    read(&db)?.all_highlights().map_err(|e| e.to_string())
}

/// Exporte tous les surlignages en Markdown ; `false` si annulé.
#[tauri::command]
pub async fn export_highlights<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    utc_offset: i32,
) -> Result<bool, String> {
    let clock = Clock::new(now(), utc_offset);
    let text = export_text(&*lock(&db)?, clock)?;
    let name = format!("tayori-surlignages-{}.md", clock.today());
    let Some(path) = save_file(&app, &name, "Markdown", &["md"]).await else {
        return Ok(false);
    };
    write_file(&path, &text)?;
    Ok(true)
}
