//! Clipboard history in Backup, Sync and the import from Raycast. Both parts start unticked there, because copies can
//! hold passwords and leave this PC's encryption this way.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Clipboard/Service/ClipboardSyncSource.swift.
//! As there, copied files stay out: a path means nothing elsewhere.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use niwcast_feature::{Collection, Result};
use niwcast_windows::{ClipItem, ClipKind, ClipboardHistory};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The import from Raycast looks for this name.
const TEXT: &str = "clipboard";
const IMAGES: &str = "clipboard-images";
/// They are all in memory at once while a backup is written.
const IMAGE_BYTES: usize = 200 << 20;

pub fn collections() -> Vec<Collection> {
    let part = |id: &str, title: &str| Collection { id: id.into(), title: title.into(), sensitive: true };
    vec![part(TEXT, "Clipboard History"), part(IMAGES, "Clipboard Images")]
}

/// The same text has the same key on every PC, so two of them agree on what is one entry.
fn text_key(text: &str) -> String {
    Sha256::digest(text).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn describe(item: &ClipItem) -> Value {
    let mut value = json!({ "createdAt": item.created_at, "pinnedAt": item.pinned_at, "sourceApp": item.source_app });
    if item.kind == ClipKind::Text {
        value["text"] = json!(item.text);
    }
    value
}

pub fn export(history: &ClipboardHistory, collection: &str) -> Result<BTreeMap<String, Value>> {
    // Oldest first, so of two entries with the same text the newest one stays. A pinned one stays either way.
    let mut all = history.all();
    all.reverse();
    all.sort_by_key(|i| i.pinned_at.is_some());
    match collection {
        TEXT => Ok(all.iter().filter(|i| i.kind == ClipKind::Text).map(|i| (text_key(&i.text), describe(i))).collect()),
        IMAGES => {
            let (mut out, mut total) = (BTreeMap::new(), 0);
            for item in all.iter().filter(|i| i.kind == ClipKind::Image) {
                let Some(png) = history.image_png(&item.id) else { continue };
                total += png.len();
                if total > IMAGE_BYTES {
                    return Err("The copied pictures are larger than 200 MB together. Delete some first.".into());
                }
                let mut value = describe(item);
                value["png"] = json!(STANDARD.encode(png));
                out.insert(item.id.clone(), value);
            }
            Ok(out)
        }
        _ => Err("Unknown category.".into()),
    }
}

/// `None` as the value means that another PC deleted it.
pub fn import(history: &ClipboardHistory, collection: &str, key: &str, value: Option<&Value>) -> Result {
    let kind = match collection {
        TEXT => ClipKind::Text,
        IMAGES => ClipKind::Image,
        _ => return Err("Unknown category.".into()),
    };
    let Some(value) = value else {
        history.remove_where(|i| i.kind == kind && if kind == ClipKind::Text { text_key(&i.text) == key } else { i.id == key });
        return Ok(());
    };
    // Raycast's own entries say only whether they are pinned, so they never unpin one that is here.
    let ours = value.get("pinnedAt").is_some();
    let item = item(kind, key, value).ok_or("Some entries can't be read.")?;
    let png = value["png"].as_str().and_then(|p| STANDARD.decode(p).ok());
    history.restore(item, png, ours)
}

fn item(kind: ClipKind, key: &str, value: &Value) -> Option<ClipItem> {
    let created_at = moment(&value["createdAt"])?;
    let text = if kind == ClipKind::Text { value["text"].as_str()?.to_owned() } else { String::new() };
    Some(ClipItem {
        id: if kind == ClipKind::Image { key.into() } else { String::new() },
        kind,
        text,
        form: None,
        size: None,
        created_at,
        pinned_at: value["pinnedAt"].as_u64().or((value["pinned"] == true).then_some(created_at)),
        source_app: value["sourceApp"].as_str().map(Into::into),
    })
}

/// Milliseconds, or a date as Raycast writes it.
fn moment(value: &Value) -> Option<u64> {
    let written = || chrono::DateTime::parse_from_rfc3339(value.as_str()?).ok()?.timestamp_millis().try_into().ok();
    value.as_u64().or_else(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_entries_and_raycasts() {
        let made = ClipItem {
            id: "a1".into(), kind: ClipKind::Text, text: "hello".into(), form: None, size: None,
            created_at: 5, pinned_at: Some(6), source_app: Some("a.exe".into()),
        };
        let read = item(ClipKind::Text, &text_key("hello"), &describe(&made)).unwrap();
        assert_eq!((read.id.as_str(), read.text.as_str(), read.created_at, read.pinned_at), ("", "hello", 5, Some(6)));
        assert_eq!(read.source_app.as_deref(), Some("a.exe"));
        let raycast = json!({ "text": "x", "createdAt": "2026-01-02T03:04:05.678Z", "pinned": true });
        let read = item(ClipKind::Text, "raycast-1", &raycast).unwrap();
        assert_eq!((read.created_at, read.pinned_at), (1_767_323_045_678, Some(1_767_323_045_678)));
        assert!(item(ClipKind::Text, "x", &json!({ "text": "x" })).is_none());
        assert!(item(ClipKind::Text, "x", &json!({ "createdAt": 5 })).is_none());
    }
}
