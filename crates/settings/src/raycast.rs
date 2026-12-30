//! Reads a `.rayconfig` export. Ported from Tinycast (AGPL-3.0): Features/Backup/Service/{RaycastDecoder,
//! RaycastImportReader}.swift, and its snippet, quicklink and clipboard mappings.
use aes_gcm::{aead::{consts::U16, Aead}, aes::Aes256, AesGcm, KeyInit, Nonce};
use niwcast_feature::{json, Result, Value};
use std::io::Read;

const MAGIC: &[u8] = b"RAYCFG3\n";
const MAX_HEADER: usize = 1024 * 1024;
const MAX_PAYLOAD: u64 = 512 * 1024 * 1024;
const DAMAGED: &str = "This Raycast export is damaged, or from a version Niwcast can't read.";

pub fn is_export(raw: &[u8]) -> bool {
    raw.starts_with(MAGIC)
}

pub fn decrypt(raw: &[u8], passphrase: &str) -> Result<Value> {
    open(raw, |salt| {
        let mut key = [0u8; 32];
        let params = scrypt::Params::new(14, 8, 1, 32).map_err(|e| e.to_string())?;
        scrypt::scrypt(passphrase.as_bytes(), salt, &params, &mut key).map_err(|e| e.to_string())?;
        Ok(key)
    })
}

fn open(raw: &[u8], key_for: impl Fn(&[u8]) -> Result<[u8; 32]>) -> Result<Value> {
    if !is_export(raw) {
        return Err("This isn't a Raycast export.".into());
    }
    let size: [u8; 4] = raw.get(8..12).and_then(|b| b.try_into().ok()).ok_or(DAMAGED)?;
    let size = u32::from_le_bytes(size) as usize;
    if size == 0 || size > MAX_HEADER {
        return Err(DAMAGED.into());
    }
    let header = raw.get(12..12 + size).ok_or(DAMAGED)?;
    let body = &raw[12 + size..];
    let header: Value =
        serde_json::from_slice(&gunzip(header, MAX_HEADER as u64)?).map_err(|_| DAMAGED.to_string())?;
    let bytes = |name: &str| header["encryption"][name].as_str().and_then(unhex).filter(|b| b.len() == 16);
    let (Some(3), Some(iv), Some(salt)) = (header["schemaVersion"].as_u64(), bytes("iv"), bytes("salt")) else {
        return Err(DAMAGED.into());
    };
    let key = key_for(&salt)?;
    let packed = AesGcm::<Aes256, U16>::new(&key.into())
        .decrypt(Nonce::<U16>::from_slice(&iv), body)
        .map_err(|_| "That passphrase doesn't open this file.".to_string())?;
    serde_json::from_slice(&gunzip(&packed, MAX_PAYLOAD)?).map_err(|_| DAMAGED.into())
}

fn gunzip(bytes: &[u8], limit: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let read = flate2::read::GzDecoder::new(bytes).take(limit + 1).read_to_end(&mut out);
    match read {
        Ok(n) if n as u64 > limit => Err("This Raycast export is too large to import.".into()),
        Ok(_) => Ok(out),
        Err(_) => Err(DAMAGED.into()),
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// What an export holds that Niwcast has a place for.
#[derive(Debug, Default, PartialEq)]
pub struct Export {
    /// `{ name, text, keyword }`
    pub snippets: Vec<Value>,
    /// `{ name, link }`
    pub quicklinks: Vec<Value>,
    /// `{ text, createdAt, pinned }`. Pictures aren't in the export, only where they were.
    pub clipboard: Vec<Value>,
    /// The app's path or id in Raycast, and its alias.
    pub aliases: Vec<(String, String)>,
    /// Setting title and value, as on the settings pages.
    pub settings: Vec<(&'static str, Value)>,
    pub launch_at_login: Option<bool>,
    /// Shortcuts the export holds. They aren't imported: see the README.
    pub shortcuts: usize,
    pub pictures: usize,
}

pub fn read(json: &Value) -> Export {
    let general = &json["settings"]["general"];
    let commands = list(&json["settings"]["commands"]);
    let mut export = Export {
        snippets: list(&json["snippets"]["snippets"]).iter().filter_map(snippet).collect(),
        launch_at_login: general["openAtLogin"].as_bool(),
        ..Export::default()
    };
    let quicklinks = if json["quicklinks"].is_array() { &json["quicklinks"] } else { &json["quicklinks"]["quicklinks"] };
    export.quicklinks = list(quicklinks).iter().filter_map(quicklink).collect();
    for entry in list(&json["clipboardHistory"]["clipboardEntries"]) {
        let parts: Vec<&Value> = list(&entry["items"]).iter().flat_map(|i| list(&i["representations"])).collect();
        let kind = |p: &Value, prefix: &str| p["mimeType"].as_str().is_some_and(|m| m.starts_with(prefix));
        let text = parts.iter().find(|p| kind(p, "text/plain")).and_then(|p| p["content"].as_str());
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            export.clipboard.push(json!({
                "text": text, "createdAt": entry["createdAt"], "pinned": entry["pinned"] == true
            }));
        } else if parts.iter().any(|p| kind(p, "image/")) {
            export.pictures += 1;
        }
    }
    let has_hotkey = |v: &Value| {
        v.as_object().is_some_and(|o| o.iter().any(|(k, v)| k.to_lowercase().ends_with("hotkey") && !v.is_null()))
    };
    export.shortcuts = commands.iter().filter(|c| has_hotkey(c)).count() + usize::from(has_hotkey(general));
    for command in commands {
        let alias = command["alias"].as_str().map(str::trim).filter(|a| !a.is_empty());
        let app = command["id"].as_str().and_then(|id| id.split_once("::=::")).map(|(_, app)| app);
        if let (Some(alias), Some(app), Some("e:r:applications")) = (alias, app, command["extensionId"].as_str()) {
            export.aliases.push((app.into(), alias.into()));
        }
    }
    if let Some(seconds) = general["popToRootTimeout"].as_u64() {
        export.settings.push(("Pop to Root Search", json!(seconds)));
    }
    if let Some(mode) = general["windowMode"].as_str() {
        export.settings.push(("Window mode", json!(if mode == "compact" { "compact" } else { "expanded" })));
    }
    export
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn trimmed(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|t| !t.is_empty())
}

fn snippet(entry: &Value) -> Option<Value> {
    Some(json!({
        "name": trimmed(&entry["title"])?, "text": entry["text"].as_str()?, "keyword": trimmed(&entry["keyword"])
    }))
}

fn quicklink(entry: &Value) -> Option<Value> {
    Some(json!({ "name": trimmed(&entry["name"])?, "link": query_token(trimmed(&entry["link"])?) }))
}

/// `{Query}` and `{argument name="x"}` both become Niwcast's `{query}`.
fn query_token(link: &str) -> String {
    let (mut out, mut rest) = (String::new(), link);
    while let Some((before, after)) = rest.split_once('{') {
        let Some((body, tail)) = after.split_once('}') else { break };
        out += before;
        let word = body.trim().split(|c: char| c.is_whitespace() || c == '=' || c == '|').next().unwrap_or_default();
        if matches!(word.to_lowercase().as_str(), "query" | "argument") {
            out += "{query}";
        } else {
            out += &format!("{{{body}}}");
        }
        rest = tail;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(bytes).unwrap();
        gz.finish().unwrap()
    }

    pub fn seal(payload: &Value, passphrase: &str) -> Vec<u8> {
        let mut key = [0u8; 32];
        scrypt::scrypt(passphrase.as_bytes(), &[7; 16], &scrypt::Params::new(14, 8, 1, 32).unwrap(), &mut key).unwrap();
        let header = json!({ "schemaVersion": 3, "encryption": { "iv": "0b".repeat(16), "salt": "07".repeat(16) } });
        let header = gzip(header.to_string().as_bytes());
        let body = AesGcm::<Aes256, U16>::new(&key.into())
            .encrypt(Nonce::<U16>::from_slice(&[0x0b; 16]), gzip(payload.to_string().as_bytes()).as_slice())
            .unwrap();
        [MAGIC, &(header.len() as u32).to_le_bytes(), &header, &body].concat()
    }

    // RFC 7914, section 12.
    #[test]
    fn scrypt_vector() {
        let mut out = [0u8; 64];
        let params = scrypt::Params::new(14, 8, 1, 64).unwrap();
        scrypt::scrypt(b"pleaseletmein", b"SodiumChloride", &params, &mut out).unwrap();
        assert_eq!(out[..8], [0x70, 0x23, 0xbd, 0xcb, 0x3a, 0xfd, 0x73, 0x48]);
    }

    #[test]
    fn opens_and_refuses() {
        let payload = json!({ "settings": {} });
        let file = seal(&payload, "correct horse");
        assert_eq!(decrypt(&file, "correct horse").unwrap(), payload);
        assert!(decrypt(&file, "wrong").unwrap_err().contains("passphrase"));
        assert!(decrypt(b"{}", "x").unwrap_err().contains("isn't a Raycast"));
        for cut in [8, 11, 12, 20, 60] {
            assert!(decrypt(&file[..cut], "correct horse").is_err());
        }
        let mut huge = file.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decrypt(&huge, "correct horse").is_err());
    }

    #[test]
    fn maps() {
        let export = read(&json!({
            "settings": {
                "general": { "openAtLogin": true, "popToRootTimeout": 90, "windowMode": "compact", "globalHotkey": {} },
                "commands": [
                    { "id": "c:r:applications::-::x::=::C:\\Apps\\Code.lnk", "extensionId": "e:r:applications", "alias": " vs " },
                    { "id": "c:r:notes::-::notes", "extensionId": "e:r:notes", "windowsHotkey": { "kind": {} }, "alias": "n" },
                    { "id": 5, "macosHotkey": null }
                ]
            },
            "snippets": { "snippets": [{ "title": "Sig", "text": "Hi", "keyword": " " }, { "title": "", "text": "x" }] },
            "quicklinks": { "quicklinks": [{ "name": "G", "link": "https://g.co/?q={Query}&l={argument name=\"l\"}&x={date}" }] },
            "clipboardHistory": { "clipboardEntries": [
                { "createdAt": "2026-01-02T03:04:05.678Z", "pinned": true,
                  "items": [{ "representations": [{ "mimeType": "text/plain;charset=utf-8", "content": "secret" }] }] },
                { "items": [{ "representations": [{ "mimeType": "image/png", "contentType": "url", "content": "C:\\x.png" }] }] }
            ] }
        }));
        assert_eq!(export.snippets, [json!({ "name": "Sig", "text": "Hi", "keyword": null })]);
        assert_eq!(export.quicklinks[0]["link"], "https://g.co/?q={query}&l={query}&x={date}");
        assert_eq!(export.clipboard, [json!({ "text": "secret", "createdAt": "2026-01-02T03:04:05.678Z", "pinned": true })]);
        assert_eq!(export.aliases, [("C:\\Apps\\Code.lnk".to_string(), "vs".to_string())]);
        assert_eq!((export.shortcuts, export.pictures, export.launch_at_login), (2, 1, Some(true)));
        assert_eq!(read(&json!([1])), Export::default());
        assert_eq!(query_token("a{b"), "a{b");
    }
}
