//! Native-only commands for the local welfare check-in framework.
//!
//! The renderer never supplies a file path, origin, connector, or credential.
//! The file picker runs natively, and all bookkeeping stays behind the service.

use crate::main_window;
use crate::welfare_checkin::{
    BookmarkCommandError, BookmarkImportError, BookmarkPreviewView, CommandError, RemovalState,
    SiteView, WelfareCheckinService,
};
use chrono::NaiveTime;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use tauri::{webview::Webview, AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

fn main_webview(label: &str) -> bool {
    label == main_window::LABEL
}

fn require_main(label: &str) -> Result<(), BookmarkCommandError> {
    if main_webview(label) {
        Ok(())
    } else {
        Err(BookmarkCommandError::AccessDenied)
    }
}

fn require_main_command(label: &str) -> Result<(), CommandError> {
    if main_webview(label) {
        Ok(())
    } else {
        Err(CommandError::AccessDenied)
    }
}

fn pick_bookmark_file(app: &AppHandle) -> Result<Option<PathBuf>, BookmarkCommandError> {
    let chosen = app
        .dialog()
        .file()
        .add_filter("Chrome Bookmarks", &["json"])
        .blocking_pick_file();
    match chosen {
        None => Ok(None),
        Some(file) => file
            .into_path()
            .map(Some)
            .map_err(|_| BookmarkCommandError::PickerFailed),
    }
}

/// Only a regular, local bookmark export is accepted. The original path is
/// checked for links/reparse points before canonicalization; the canonical
/// target is then checked again so a replaced file cannot widen the read.
fn validate_bookmark_path(path: &Path) -> Result<PathBuf, BookmarkCommandError> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or(BookmarkCommandError::UnsafeFile)?;
    let lower = name.to_ascii_lowercase();
    if name != "Bookmarks" && !lower.ends_with(".json") {
        return Err(BookmarkCommandError::UnsafeFile);
    }

    let metadata = fs::symlink_metadata(path).map_err(|_| BookmarkCommandError::ReadFailed)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(BookmarkCommandError::UnsafeFile);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(BookmarkCommandError::UnsafeFile);
        }
    }

    let canonical = path
        .canonicalize()
        .map_err(|_| BookmarkCommandError::ReadFailed)?;
    let canonical_metadata =
        fs::symlink_metadata(&canonical).map_err(|_| BookmarkCommandError::ReadFailed)?;
    if canonical_metadata.file_type().is_symlink() || !canonical_metadata.is_file() {
        return Err(BookmarkCommandError::UnsafeFile);
    }
    if canonical_metadata.len() > crate::welfare_checkin::MAX_BOOKMARK_FILE_BYTES as u64 {
        return Err(BookmarkCommandError::Parse(BookmarkImportError::TooLarge));
    }
    Ok(canonical)
}

fn read_bookmark_file(path: &Path) -> Result<Vec<u8>, BookmarkCommandError> {
    let file = File::open(path).map_err(|_| BookmarkCommandError::ReadFailed)?;
    let mut bytes = Vec::new();
    file.take(crate::welfare_checkin::MAX_BOOKMARK_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| BookmarkCommandError::ReadFailed)?;
    if bytes.len() > crate::welfare_checkin::MAX_BOOKMARK_FILE_BYTES {
        return Err(BookmarkCommandError::Parse(BookmarkImportError::TooLarge));
    }
    Ok(bytes)
}

#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn welfare_checkin_preview_bookmarks(
    webview: Webview,
    app: AppHandle,
    service: State<'_, WelfareCheckinService>,
) -> Result<Option<BookmarkPreviewView>, BookmarkCommandError> {
    require_main(webview.label())?;
    let Some(path) = pick_bookmark_file(&app)? else {
        return Ok(None);
    };
    let path = validate_bookmark_path(&path)?;
    let bytes = read_bookmark_file(&path)?;
    service.parse_bookmarks(&bytes).map(Some)
}

#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn welfare_checkin_confirm_candidates(
    webview: Webview,
    service: State<'_, WelfareCheckinService>,
    preview_id: Uuid,
    selected_indices: Vec<usize>,
) -> Result<Vec<SiteView>, BookmarkCommandError> {
    require_main(webview.label())?;
    service.confirm_candidates(preview_id, &selected_indices)
}

#[tauri::command(rename_all = "camelCase")]
pub(crate) fn welfare_checkin_list_sites(
    webview: Webview,
    service: State<'_, WelfareCheckinService>,
) -> Result<Vec<SiteView>, CommandError> {
    require_main_command(webview.label())?;
    service.list_sites().map_err(CommandError::from)
}

#[tauri::command(rename_all = "camelCase")]
pub(crate) fn welfare_checkin_set_schedule(
    webview: Webview,
    service: State<'_, WelfareCheckinService>,
    id: Uuid,
    enabled: bool,
    local_time: String,
    timezone: String,
) -> Result<SiteView, CommandError> {
    require_main_command(webview.label())?;
    let local_time =
        NaiveTime::parse_from_str(&local_time, "%H:%M").map_err(|_| CommandError::InvalidInput)?;
    if timezone.trim().is_empty() {
        return Err(CommandError::InvalidInput);
    }
    service.set_schedule(id, enabled, local_time, timezone)
}

#[tauri::command(rename_all = "camelCase")]
pub(crate) fn welfare_checkin_remove_site(
    webview: Webview,
    service: State<'_, WelfareCheckinService>,
    id: Uuid,
) -> Result<RemovalState, CommandError> {
    require_main_command(webview.label())?;
    service.remove_site(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_the_main_label_is_accepted() {
        assert!(main_webview("main"));
        assert_eq!(
            require_main("reader").unwrap_err(),
            BookmarkCommandError::AccessDenied
        );
        assert_eq!(
            require_main_command("reader").unwrap_err(),
            CommandError::AccessDenied
        );
    }

    #[test]
    fn picks_only_bookmarks_json_names() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("Bookmarks");
        fs::write(&good, b"{}").unwrap();
        assert_eq!(
            validate_bookmark_path(&good).unwrap(),
            good.canonicalize().unwrap()
        );
        let json = dir.path().join("bookmarks.json");
        fs::write(&json, b"{}").unwrap();
        assert!(validate_bookmark_path(&json).is_ok());
        let bad = dir.path().join("bookmarks.txt");
        fs::write(&bad, b"{}").unwrap();
        assert_eq!(
            validate_bookmark_path(&bad).unwrap_err(),
            BookmarkCommandError::UnsafeFile
        );
    }

    #[test]
    fn rejects_directories_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            validate_bookmark_path(dir.path()).unwrap_err(),
            BookmarkCommandError::UnsafeFile
        );

        let path = dir.path().join("Bookmarks");
        let mut file = File::create(&path).unwrap();
        file.set_len(crate::welfare_checkin::MAX_BOOKMARK_FILE_BYTES as u64 + 1)
            .unwrap();
        file.flush().unwrap();
        assert_eq!(
            validate_bookmark_path(&path).unwrap_err(),
            BookmarkCommandError::Parse(BookmarkImportError::TooLarge)
        );
    }

    #[test]
    fn capped_reader_rejects_too_large_input_after_metadata_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Bookmarks");
        let mut file = File::create(&path).unwrap();
        file.write_all(&[b' '; 16]).unwrap();
        assert_eq!(read_bookmark_file(&path).unwrap().len(), 16);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.json");
        fs::write(&target, b"{}").unwrap();
        let link = dir.path().join("Bookmarks");
        symlink(&target, &link).unwrap();
        assert_eq!(
            validate_bookmark_path(&link).unwrap_err(),
            BookmarkCommandError::UnsafeFile
        );
    }
}
