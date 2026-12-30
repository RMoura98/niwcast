//! What the clipboard page shows: a row for each entry, and the preview beside the list.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Clipboard/UI/ClipboardView.swift and
//! Tinycast/Features/Clipboard/Model/ClipboardFileKind.swift.
use crate::results::act;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use niwcast_core::color::{Color, ColorFormat};
use niwcast_feature::Row;
use niwcast_windows::{ClipItem, ClipKind, ClipboardHistory, TextForm};
use serde_json::{json, Value};
use std::{fs, path::Path};

/// A larger picture keeps its drawing instead of a preview.
const PICTURE_BYTES: usize = 24 * 1024 * 1024;

/// The drawing and the name of a kind of file, from its extension only.
fn file_kind(path: &str) -> (&'static str, &'static str, String) {
    let extension = Path::new(path).extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let (symbol, name) = match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" | "heic" | "tif" | "tiff" => ("image", "image"),
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "wmv" | "m4v" => ("film", "movie"),
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "aac" | "wma" => ("volume", "audio"),
        _ => ("file", "file"),
    };
    (symbol, name, extension)
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path)
}

fn section(item: &ClipItem, today: NaiveDate) -> &'static str {
    if item.pinned_at.is_some() {
        return "Pinned";
    }
    let Some(copied) = DateTime::from_timestamp_millis(item.created_at as i64) else { return "Earlier" };
    bucket(copied.with_timezone(&Local).date_naive(), today)
}

pub fn bucket(day: NaiveDate, today: NaiveDate) -> &'static str {
    if day >= today {
        "Today"
    } else if day.checked_add_days(Days::new(1)) == Some(today) {
        "Yesterday"
    } else if day.iso_week() == today.iso_week() {
        "This Week"
    } else if (day.year(), day.month()) == (today.year(), today.month()) {
        "This Month"
    } else {
        "Earlier"
    }
}

/// How a copied colour is painted.
fn css(item: &ClipItem) -> Option<String> {
    (item.form == Some(TextForm::Color)).then(|| Color::parse(&item.text))?.map(|c| ColorFormat::Rgba.text(&c))
}

/// `default` is what Enter does: `paste`, `copy` or `plain`. Paste then takes its shortcut, as in
/// Tinycast (AGPL-3.0): Features/Clipboard/Model/ClipboardStore.swift
pub fn row(item: ClipItem, today: NaiveDate, default: &str) -> Row {
    let mut actions = vec![act("paste"), act("copy")];
    if item.kind != ClipKind::Image {
        actions.push(act("plain"));
    }
    // A picture has no plain text, so it is pasted as it is.
    if let Some(at) = actions.iter().position(|a| a.id == default) {
        let keys = std::mem::replace(&mut actions[at].keys, vec!["Enter".into()]);
        if at > 0 {
            actions[0].keys = keys;
            actions.swap(0, at);
        }
    }
    actions.push(act("paste-keep"));
    if item.kind == ClipKind::Text {
        actions.push(act("edit-clip"));
    }
    actions.push(act(if item.pinned_at.is_some() { "unpin" } else { "pin" }));
    if ClipboardHistory::has_text_inside(&item) {
        actions.push(act("copy-text"));
    }
    if item.kind != ClipKind::Text {
        actions.extend([act("reveal"), act("quick-look")]);
    }
    if item.kind == ClipKind::File {
        actions.extend([act("open-file"), act("copy-path")]);
    }
    actions.extend([act("delete"), act("delete-all")]);
    let (title, symbol): (String, String) = match item.kind {
        ClipKind::Image => ("Image".into(), "image".into()),
        ClipKind::File => (file_name(&item.text).to_string(), file_kind(&item.text).0.into()),
        ClipKind::Text => {
            // Capped first: an entry can be long, and only its start shows.
            let start: String = item.text.trim_start().chars().take(200).collect();
            let symbol = css(&item).map_or("document".into(), |css| format!("color:{css}"));
            (start.split_whitespace().collect::<Vec<_>>().join(" "), symbol)
        }
    };
    Row {
        id: format!("clip:{}", item.id),
        title,
        section: section(&item, today).into(),
        has_icon: item.kind != ClipKind::Text,
        symbol,
        actions,
        ..Row::default()
    }
}

/// A data URL of a copied picture, or of a copied picture file.
pub fn picture(item: &ClipItem, png: Option<Vec<u8>>) -> Option<String> {
    let (kind, bytes) = match item.kind {
        ClipKind::Image => ("png".to_string(), png?),
        ClipKind::File => {
            let mime = match file_kind(&item.text) {
                ("image", _, extension) => match extension.as_str() {
                    "jpg" => "jpeg".into(),
                    "svg" => "svg+xml".into(),
                    "ico" => "x-icon".into(),
                    "heic" | "tif" | "tiff" => return None, // The panel can't show these.
                    _ => extension,
                },
                _ => return None,
            };
            if fs::metadata(&item.text).ok()?.len() > PICTURE_BYTES as u64 {
                return None;
            }
            (mime, fs::read(&item.text).ok()?)
        }
        ClipKind::Text => return None,
    };
    (bytes.len() <= PICTURE_BYTES).then(|| format!("data:image/{kind};base64,{}", STANDARD.encode(bytes)))
}

/// `source` is the name of the program it was copied from, and its id when it is a known app.
pub fn detail(item: &ClipItem, png: Option<Vec<u8>>, source: Option<(String, Option<String>)>) -> Value {
    let mut out = json!({ "copiedAt": item.created_at });
    if let Some((name, id)) = source {
        out["source"] = json!({ "name": name, "id": id });
    }
    match item.kind {
        ClipKind::Text => {
            let color = css(item);
            out["text"] = json!(item.text);
            out["type"] = json!(if color.is_some() { "Color" } else { "Text" });
            out["color"] = json!(color);
            if color.is_none() {
                out["characters"] = json!(item.text.chars().count());
                out["words"] = json!(item.text.split_whitespace().count());
            }
        }
        ClipKind::Image => {
            out["type"] = json!("Image");
            out["size"] = json!(item.size);
            out["bytes"] = json!(png.as_ref().map(Vec::len));
            out["picture"] = json!(true);
        }
        ClipKind::File => {
            let found = fs::metadata(&item.text).ok();
            let (symbol, name, extension) = file_kind(&item.text);
            let folder = found.as_ref().is_some_and(|m| m.is_dir());
            out["type"] = json!(match (folder, extension.is_empty()) {
                (true, _) => "Folder".into(),
                (_, true) => "File".into(),
                _ => format!("{} {name}", extension.to_uppercase()),
            });
            out["symbol"] = json!(if folder { "folder" } else { symbol });
            out["picture"] = json!(symbol == "image");
            out["path"] = json!(item.text);
            out["bytes"] = json!(found.as_ref().filter(|_| !folder).map(|m| m.len()));
            out["missing"] = json!(found.is_none());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str, form: TextForm) -> ClipItem {
        ClipItem {
            id: "1".into(),
            kind: ClipKind::Text,
            text: text.into(),
            form: Some(form),
            size: None,
            created_at: 0,
            pinned_at: Some(1),
            source_app: None,
        }
    }

    #[test]
    fn groups_by_day() {
        let day = |d| NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
        let wednesday = day("2026-12-30");
        let groups = ["2026-12-30", "2026-12-29", "2026-12-28", "2026-12-20", "2026-11-30", "2025-12-30"]
            .map(|d| bucket(day(d), wednesday));
        assert_eq!(groups, ["Today", "Yesterday", "This Week", "This Month", "Earlier", "Earlier"]);
    }

    #[test]
    fn colours_get_a_swatch_and_other_text_a_page() {
        let today = Local::now().date_naive();
        let color = row(text("#9452FF", TextForm::Color), today, "paste");
        assert_eq!((color.symbol.as_str(), color.section.as_str()), ("color:rgba(148, 82, 255, 1)", "Pinned"));
        let link = row(text("  https://a.example\n b ", TextForm::Link), today, "copy");
        assert_eq!((link.symbol.as_str(), link.title.as_str()), ("document", "https://a.example b"));
        let ids = |row: &Row| row.actions.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&link), ["copy", "paste", "plain", "paste-keep", "edit", "pin", "delete", "delete-all"]);
        let file = ClipItem { kind: ClipKind::File, form: None, ..text("C:\\a.zip", TextForm::Plain) };
        let file = ids(&row(file, today, "paste"));
        assert!(file.contains(&"quick-look".into()) && file.contains(&"folder".into()) && !file.contains(&"edit".into()));
    }

    #[test]
    fn files() {
        assert_eq!(file_name("C:\\a\\photo.JPG"), "photo.JPG");
        assert_eq!(file_name("C:\\a\\b\\"), "b");
        assert_eq!(file_kind("C:\\a\\photo.JPG").0, "image");
    }
}
