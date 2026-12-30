//! What the pane beside the file list shows.
//! Follows Tinycast's `Tinycast/Features/FileSearch/UI/FileSearchPreview.swift` (AGPL-3.0).

use crate::files::policy::abbreviate;
use crate::ops::Ops;
use niwcast_feature::{json, Value};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

const TEXT_BYTES: u64 = 32 * 1024;
const TEXT_MAX_FILE: u64 = 64 << 20;

pub fn preview(ops: &dyn Ops, path: &str, home: &str) -> Value {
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
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 12 => format!("{} file", ext.to_uppercase()),
        _ => "File".to_owned(),
    };
    // Reading an online-only file would download it.
    let text = if meta.is_file() && !online && meta.len() <= TEXT_MAX_FILE { text(path) } else { None };
    let image = if text.is_none() && meta.is_file() && !online { ops.thumbnail(path, 640) } else { None };
    json!({
        "name": name,
        "where": abbreviate(folder, home),
        "type": kind,
        // A folder's own record is a few bytes, which is never what the row means.
        "size": meta.is_file().then(|| bytes(meta.len())),
        "created": millis(meta.created()),
        "modified": millis(meta.modified()),
        "online": online,
        "text": text,
        "image": image.map(|p| data_url(&p)),
    })
}

/// The start of a text file, or `None` if it isn't text.
fn text(path: &str) -> Option<String> {
    let mut bytes = vec![];
    std::fs::File::open(path).ok()?.take(TEXT_BYTES).read_to_end(&mut bytes).ok()?;
    if let Some(utf16) = bytes.strip_prefix(b"\xff\xfe") {
        let units: Vec<u16> = utf16.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let good = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        // Only the last character may be cut.
        Err(e) if e.error_len().is_none() && bytes.len() as u64 == TEXT_BYTES => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    (!good.is_empty() && !good.contains('\0')).then(|| good.trim_start_matches('\u{feff}').to_owned())
}

pub fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if value < 1024.0 {
            return if unit == "bytes" || value >= 100.0 { format!("{value:.0} {unit}") } else { format!("{value:.1} {unit}") };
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
