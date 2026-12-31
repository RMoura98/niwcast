//! What the pane beside the file list shows.
//! Follows Tinycast's `Tinycast/Features/FileSearch/UI/FileSearchPreview.swift` (AGPL-3.0).

use crate::files::policy::abbreviate;
use crate::ops::Ops;
use niwcast_feature::{json, tr, Value};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

const TEXT_BYTES: u64 = 32 * 1024;
const LARGE_TEXT_BYTES: u64 = 256 * 1024;
const PDF_PAGES: u32 = 300;
/// What the page can play. Others show a still picture.
const AUDIO: &[&str] = &["mp3", "m4a", "aac", "wav", "flac", "ogg", "opus"];
const VIDEO: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv"];
const TEXT_MAX_FILE: u64 = 64 << 20;

/// `play` gives an address for a sound or a video. `large` is for the Quick Look window.
pub fn preview(ops: &dyn Ops, path: &str, home: &str, large: bool, play: impl Fn(&str) -> Option<String>) -> Value {
    let (folder, name) = crate::split_path(path);
    let Ok(meta) = std::fs::metadata(path) else {
        return json!({ "name": name, "where": abbreviate(folder, home), "type": "Missing" });
    };
    let millis = |t: std::io::Result<SystemTime>| {
        t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64)
    };
    let online = ops.is_online_only(path);
    let kind = match name.rsplit_once('.') {
        _ if meta.is_dir() => "Folder".to_owned(),
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 12 => tr!("{0} file", ext.to_uppercase()),
        _ => "File".to_owned(),
    };
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
    // Reading an online-only file would download it.
    let readable = meta.is_file() && !online;
    let media = [("audio", AUDIO), ("video", VIDEO)].into_iter().find(|(_, list)| readable && list.contains(&ext.as_str()));
    let media = media.and_then(|(kind, _)| Some(json!({ "kind": kind, "url": play(path)? })));
    let pages = if readable && ext == "pdf" { ops.pdf_pages(path, PDF_PAGES) } else { None };
    let limit = if large { LARGE_TEXT_BYTES } else { TEXT_BYTES };
    let text = if readable && media.is_none() && pages.is_none() && meta.len() <= TEXT_MAX_FILE { text(path, limit) } else { None };
    let image = if readable && text.is_none() && pages.is_none() { ops.thumbnail(path, if large { 1600 } else { 640 }) } else { None };
    json!({
        "name": name,
        "where": abbreviate(folder, home),
        "type": kind,
        // A folder's own record is a few bytes, which is never what the row means.
        "size": meta.is_file().then(|| bytes(meta.len())),
        "created": millis(meta.created()),
        "modified": millis(meta.modified()),
        "online": online,
        "isDir": meta.is_dir(),
        "media": media,
        "pages": pages,
        "text": text,
        "image": image.map(|p| data_url(&p)),
    })
}

/// The start of a text file, or `None` if it isn't text.
fn text(path: &str, limit: u64) -> Option<String> {
    let mut bytes = vec![];
    std::fs::File::open(path).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    if let Some(utf16) = bytes.strip_prefix(b"\xff\xfe") {
        let units: Vec<u16> = utf16.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let good = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        // Only the last character may be cut.
        Err(e) if e.error_len().is_none() && bytes.len() as u64 == limit => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    (!good.is_empty() && !good.contains('\0')).then(|| good.trim_start_matches('\u{feff}').to_owned())
}

pub fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if value < 1024.0 {
            return if unit == "bytes" { tr!("{0} bytes", n) } else if value >= 100.0 { format!("{value:.0} {unit}") } else { format!("{value:.1} {unit}") };
        }
        value /= 1024.0;
    }
    format!("{value:.1} TB")
}

pub fn data_url(png: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("data:image/png;base64,");
    for chunk in png.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[test]
fn small_helpers() {
    assert!(data_url(b"Man").ends_with(",TWFu") && data_url(b"Ma").ends_with(",TWE=") && data_url(b"M").ends_with(",TQ=="));
    assert_eq!((bytes(12), bytes(1536), bytes(200 << 20)), ("12 bytes".into(), "1.5 KB".into(), "200 MB".into()));
}
