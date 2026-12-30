//! Reads a `.rayconfig` export. Ported from Tinycast (AGPL-3.0): Features/Backup/Service/{RaycastDecoder,
//! RaycastImportReader}.swift, and its snippet, quicklink and clipboard mappings.
use crate::chord::{Binding, Chord, Mods};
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
    /// `{ name, link, openWith, createdAt }`. `openWith` is a path or name in Raycast.
    pub quicklinks: Vec<Value>,
    /// `{ text, createdAt, pinnedAt }`, in milliseconds since 1970. Pictures aren't in the export, only where they were.
    pub clipboard: Vec<Value>,
    /// The app's path or id in Raycast, and its alias.
    pub aliases: Vec<(String, String)>,
    /// In the person's order.
    pub favorites: Vec<Target>,
    /// Setting title and value, as on the settings pages.
    pub settings: Vec<(&'static str, Value)>,
    pub launch_at_login: Option<bool>,
    pub hotkeys: Vec<Hotkey>,
    /// Shortcuts with nothing to go to here: from a Mac, or of a kind that isn't read.
    pub unread: usize,
    /// Niwcast's name for Raycast's Hyper Key, and whether it includes Shift.
    pub hyper: Option<(&'static str, bool)>,
    /// Raycast's Hyper Key is one that Niwcast doesn't offer.
    pub other_hyper: bool,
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
    let programs: Vec<(&str, &str)> = list(&json["quicklinks"]["openWithPlatforms"])
        .iter()
        .filter_map(|p| Some((trimmed(&p["id"])?, trimmed(&p["windows"])?)))
        .collect();
    export.quicklinks = list(quicklinks).iter().filter_map(|q| quicklink(q, &programs)).collect();
    for entry in list(&json["clipboardHistory"]["clipboardEntries"]) {
        let parts: Vec<&Value> = list(&entry["items"]).iter().flat_map(|i| list(&i["representations"])).collect();
        let kind = |p: &Value, prefix: &str| p["mimeType"].as_str().is_some_and(|m| m.starts_with(prefix));
        let text = parts.iter().find(|p| kind(p, "text/plain")).and_then(|p| p["content"].as_str());
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            let created = millis(&entry["createdAt"]);
            let pinned = created.filter(|_| entry["pinned"] == true);
            export.clipboard.push(json!({ "text": text, "createdAt": created, "pinnedAt": pinned }));
        } else if parts.iter().any(|p| kind(p, "image/")) {
            export.pictures += 1;
        }
    }
    let mut add = |raw: &Value, target: Option<Target>| match (raw.is_null(), hotkey(raw), target) {
        (true, ..) => {}
        (_, Some((mods, key)), Some(target)) => export.hotkeys.push(Hotkey { target, mods, key }),
        _ => export.unread += 1,
    };
    add(if general["windowsGlobalHotkey"].is_null() { &general["globalHotkey"] } else { &general["windowsGlobalHotkey"] }, Some(Target::Panel));
    for command in commands {
        // A Mac's shortcut has a Mac's modifiers, so it stays there.
        if command["windowsHotkey"].is_null() {
            add(&command["macosHotkey"], None);
        } else {
            add(&command["windowsHotkey"], target(command));
        }
    }
    export.other_hyper = general["hyperKeyCode"].as_str().is_some_and(|k| !matches!(k, "" | "none" | "caps_lock" | "right_control" | "right_shift"));
    let mut favorites: Vec<(i64, Target)> =
        commands.iter().filter_map(|c| Some((c["favoriteOrder"].as_i64()?, target(c)?))).collect();
    favorites.sort_by_key(|f| f.0);
    export.favorites = favorites.into_iter().map(|f| f.1).collect();
    export.hyper = match general["hyperKeyCode"].as_str() {
        Some("caps_lock") => Some("capsLock"),
        Some("right_control") => Some("rightControl"),
        Some("right_shift") => Some("rightShift"),
        _ => None,
    }
    .map(|key| (key, general["hyperKeyIncludeShift"].as_bool().unwrap_or(true)));
    for command in commands {
        let alias = command["alias"].as_str().map(str::trim).filter(|a| !a.is_empty());
        let app = command["id"].as_str().and_then(|id| id.split_once("::=::")).map(|(_, app)| app);
        if let (Some(alias), Some(app), Some("e:r:applications")) = (alias, app, command["extensionId"].as_str()) {
            export.aliases.push((app.into(), alias.into()));
        }
    }
    if let Some(shown) = general["showInMenuBar"].as_bool() {
        export.settings.push(("Show in system tray", json!(shown)));
    }
    if let Some(tone) = find(json, "skinTone").and_then(Value::as_str) {
        export.settings.push(("Emoji Skin Tone", json!(if tone == "default" { "none" } else { tone })));
    }
    if let Some(seconds) = general["popToRootTimeout"].as_u64() {
        export.settings.push(("Pop to Root Search", json!(seconds)));
    }
    if let Some(mode) = general["windowMode"].as_str() {
        export.settings.push(("Window mode", json!(if mode == "compact" { "compact" } else { "expanded" })));
    }
    export
}

/// What a Raycast shortcut opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Panel,
    /// The path or id Raycast has for it.
    App(String),
    /// Raycast's group and name, such as `notes` and `createNote`.
    Command(String, String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hotkey {
    pub target: Target,
    pub mods: Mods,
    pub key: Key,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Number(u16),
    Name(String),
}

/// Raycast doesn't say how its Windows exports number their keys, and no export has been seen. So each way of reading them
/// is offered, and the person says which one shows their shortcuts right.
pub const READINGS: &[&str] = &["windows", "mac", "scan"];

impl Hotkey {
    pub fn read(&self, reading: &str) -> Option<Chord> {
        let vk = match &self.key {
            // `KeyK` and `Digit1`, as web pages name them, read the same every time.
            Key::Name(name) => named(name)?,
            Key::Number(code) => match reading {
                "windows" => Some(*code).filter(|c| matches!(c, 0x08..=0xFE)),
                "mac" => MAC.iter().find(|(mac, _)| mac == code).map(|(_, vk)| *vk),
                _ => SCAN.iter().find(|(scan, _)| scan == code).map(|(_, vk)| *vk),
            }?,
        };
        Some(Chord { mods: self.mods, vk })
    }
}

/// The ways of reading that make sense of every shortcut in the file.
pub fn readings(hotkeys: &[Hotkey]) -> Vec<&'static str> {
    let mut found: Vec<(&str, Vec<Chord>)> = vec![];
    for reading in READINGS {
        let all: Option<Vec<Chord>> = hotkeys.iter().map(|h| h.read(reading).filter(|c| Binding::parse(&c.to_string(), Mods::default()).is_ok())).collect();
        if let Some(all) = all.filter(|all| found.iter().all(|(_, other)| other != all)) {
            found.push((reading, all));
        }
    }
    found.into_iter().map(|(reading, _)| reading).collect()
}

fn hotkey(raw: &Value) -> Option<(Mods, Key)> {
    let is = |v: &Value, wanted: &str| v.is_null() || v == wanted;
    let kind = &raw["kind"];
    if !is(&raw["locality"], "Global") || !is(&kind["type"], "SingleStep") {
        return None;
    }
    let code = &kind["shortcut"]["key"]["code"];
    let key = match code {
        Value::String(name) => Key::Name(name.clone()),
        code => Key::Number(u16::try_from(code.as_u64()?).ok()?),
    };
    let mut mods = Mods::default();
    for m in kind["shortcut"]["modifiers"].as_array()? {
        // Only the left or right key would become both, and could take keys from another program.
        if !m["directionality"].is_null() {
            return None;
        }
        match m["modifier"].as_str()? {
            "Meta" => mods.win = true,
            "Ctrl" => mods.ctrl = true,
            "Alt" => mods.alt = true,
            "Shift" => mods.shift = true,
            _ => return None,
        }
    }
    Some((mods, key))
}

fn target(command: &Value) -> Option<Target> {
    let group = command["extensionId"].as_str()?.strip_prefix("e:r:")?;
    let id = command["id"].as_str()?;
    if group == "applications" {
        return id.split_once("::=::").map(|(_, app)| Target::App(app.into()));
    }
    Some(Target::Command(group.into(), id.strip_prefix(&format!("c:r:{group}::-::"))?.into()))
}

/// The titles a Raycast command may have here, best first.
pub fn titles(group: &str, name: &str) -> Vec<String> {
    let known: &[&str] = match (group, name) {
        ("clipboard-history", "history") => &["Clipboard History"],
        ("emoji-picker", _) => &["Search Emoji & Symbols", "Search Emoji"],
        ("file-search", _) => &["Search Files"],
        ("notes", "notes" | "toggleNotes") => &["Show Notes"],
        _ => &[],
    };
    // `createNote` is "Create Note".
    let mut words = String::new();
    for c in name.replace('-', " ").chars() {
        if c.is_uppercase() && !words.is_empty() && !words.ends_with(' ') {
            words.push(' ');
        }
        words.push(c);
    }
    known.iter().map(|t| t.to_string()).chain([words]).collect()
}

fn named(name: &str) -> Option<u16> {
    let letter = name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit")).unwrap_or(name);
    let plain = match letter {
        "ArrowUp" => "Up", "ArrowDown" => "Down", "ArrowLeft" => "Left", "ArrowRight" => "Right",
        "Comma" => ",", "Period" => ".", "Slash" => "/", "Semicolon" => ";", "Quote" => "'", "Minus" => "-", "Equal" => "=",
        "Backquote" => "`", "BracketLeft" => "[", "BracketRight" => "]", "Backslash" => "\\",
        other => other,
    };
    match Binding::parse(&format!("Ctrl+{plain}"), Mods::default()).ok()? {
        Binding::Combo(chord) => Some(chord.vk),
        _ => None,
    }
}

/// Apple's key codes (Carbon, `kVK_*`) and the Windows key at the same place.
const MAC: &[(u16, u16)] = &[
    (0, 0x41), (1, 0x53), (2, 0x44), (3, 0x46), (4, 0x48), (5, 0x47), (6, 0x5A), (7, 0x58), (8, 0x43), (9, 0x56), (11, 0x42),
    (12, 0x51), (13, 0x57), (14, 0x45), (15, 0x52), (16, 0x59), (17, 0x54), (18, 0x31), (19, 0x32), (20, 0x33), (21, 0x34),
    (22, 0x36), (23, 0x35), (24, 0xBB), (25, 0x39), (26, 0x37), (27, 0xBD), (28, 0x38), (29, 0x30), (30, 0xDD), (31, 0x4F),
    (32, 0x55), (33, 0xDB), (34, 0x49), (35, 0x50), (36, 0x0D), (37, 0x4C), (38, 0x4A), (39, 0xDE), (40, 0x4B), (41, 0xBA),
    (42, 0xDC), (43, 0xBC), (44, 0xBF), (45, 0x4E), (46, 0x4D), (47, 0xBE), (48, 0x09), (49, 0x20), (50, 0xC0), (51, 0x08),
    (53, 0x1B), (96, 0x74), (97, 0x75), (98, 0x76), (99, 0x72), (100, 0x77), (101, 0x78), (103, 0x7A), (109, 0x79), (111, 0x7B),
    (115, 0x24), (116, 0x21), (117, 0x2E), (118, 0x73), (119, 0x23), (120, 0x71), (121, 0x22), (122, 0x70), (123, 0x25),
    (124, 0x27), (125, 0x28), (126, 0x26),
];
/// Keyboard scan codes (set 1) and the Windows key there on a US keyboard.
const SCAN: &[(u16, u16)] = &[
    (1, 0x1B), (2, 0x31), (3, 0x32), (4, 0x33), (5, 0x34), (6, 0x35), (7, 0x36), (8, 0x37), (9, 0x38), (10, 0x39), (11, 0x30),
    (12, 0xBD), (13, 0xBB), (14, 0x08), (15, 0x09), (16, 0x51), (17, 0x57), (18, 0x45), (19, 0x52), (20, 0x54), (21, 0x59),
    (22, 0x55), (23, 0x49), (24, 0x4F), (25, 0x50), (26, 0xDB), (27, 0xDD), (28, 0x0D), (30, 0x41), (31, 0x53), (32, 0x44),
    (33, 0x46), (34, 0x47), (35, 0x48), (36, 0x4A), (37, 0x4B), (38, 0x4C), (39, 0xBA), (40, 0xDE), (41, 0xC0), (43, 0xDC),
    (44, 0x5A), (45, 0x58), (46, 0x43), (47, 0x56), (48, 0x42), (49, 0x4E), (50, 0x4D), (51, 0xBC), (52, 0xBE), (53, 0xBF),
    (57, 0x20), (59, 0x70), (60, 0x71), (61, 0x72), (62, 0x73), (63, 0x74), (64, 0x75), (65, 0x76), (66, 0x77), (67, 0x78),
    (68, 0x79), (71, 0x24), (72, 0x26), (73, 0x21), (75, 0x25), (77, 0x27), (79, 0x23), (80, 0x28), (81, 0x22), (82, 0x2D),
    (83, 0x2E), (87, 0x7A), (88, 0x7B),
];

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

fn quicklink(entry: &Value, programs: &[(&str, &str)]) -> Option<Value> {
    let with = trimmed(&entry["openWith"]).or_else(|| trimmed(&entry["applicationId"]));
    let with = with.map(|w| programs.iter().find(|(id, _)| *id == w).map_or(w, |p| p.1));
    Some(json!({
        "name": trimmed(&entry["name"])?, "link": query_token(trimmed(&entry["link"])?), "openWith": with,
        "createdAt": millis(&entry["createdAt"]).map(|ms| ms / 1000),
    }))
}

/// The first value with this name, however deep.
fn find<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Object(all) => all.get(name).or_else(|| all.values().find_map(|v| find(v, name))),
        Value::Array(all) => all.iter().find_map(|v| find(v, name)),
        _ => None,
    }
}

/// `2026-01-02T03:04:05.678Z` as milliseconds since 1970. Raycast writes UTC.
fn millis(value: &Value) -> Option<u64> {
    let text = value.as_str()?.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let (clock, part) = time.split_once('.').unwrap_or((time, ""));
    let numbers = |text: &str, sign: char| -> Option<[u64; 3]> {
        text.split(sign).map(|n| n.parse().ok()).collect::<Option<Vec<u64>>>()?.try_into().ok()
    };
    let ([year, month, day], [hours, minutes, seconds]) = (numbers(date, '-')?, numbers(clock, ':')?);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) || hours > 23 || minutes > 59 || seconds > 60 {
        return None;
    }
    // Counting years from March puts the leap day at the end.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 719_468;
    let part: String = part.chars().chain("000".chars()).take(3).collect();
    Some((((days * 24 + hours) * 60 + minutes) * 60 + seconds) * 1000 + part.parse::<u64>().ok()?)
}

/// Placeholders with a name, options or a default are written the same way here. The rest becomes Niwcast's `{query}`.
fn query_token(link: &str) -> String {
    let (mut out, mut rest) = (String::new(), link);
    while let Some((before, after)) = rest.split_once('{') {
        let Some((body, tail)) = after.split_once('}') else { break };
        out += before;
        let word = body.trim().split(|c: char| c.is_whitespace() || c == '=' || c == '|').next().unwrap_or_default();
        let named = word.eq_ignore_ascii_case("argument") && ["name=", "options=", "default="].iter().any(|p| body.contains(p));
        if named {
            out += &format!("{{argument{}}}", &body.trim()["argument".len()..]);
        } else if matches!(word.to_lowercase().as_str(), "query" | "argument") {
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
    fn shortcuts_are_read_each_way_that_fits() {
        let key = |code: Value, mods: &[&str]| json!({ "kind": { "type": "SingleStep", "shortcut": {
            "key": { "type": "LayoutIndependent", "code": code },
            "modifiers": mods.iter().map(|m| json!({ "modifier": m })).collect::<Vec<_>>()
        } }, "locality": "Global" });
        let file = |space: u16, v: u16| read(&json!({ "settings": {
            "general": { "globalHotkey": key(json!(space), &["Alt"]), "hyperKeyCode": "caps_lock", "hyperKeyIncludeShift": false },
            "commands": [
                { "id": "c:r:clipboard-history::-::history", "extensionId": "e:r:clipboard-history", "windowsHotkey": key(json!(v), &["Ctrl", "Shift"]) },
                { "id": "c:r:notes::-::createNote", "extensionId": "e:r:notes", "macosHotkey": key(json!(1), &["Meta"]) }
            ]
        } }));
        for (right, space, v) in [("windows", 0x20, 0x56), ("mac", 49, 9), ("scan", 57, 47)] {
            let export = file(space, v);
            assert_eq!((export.hotkeys.len(), export.unread, export.hyper), (2, 1, Some(("capsLock", false))));
            assert!(readings(&export.hotkeys).contains(&right), "{right}");
            let shown: Vec<String> = export.hotkeys.iter().map(|h| h.read(right).unwrap().to_string()).collect();
            assert_eq!(shown, ["Alt+Space", "Ctrl+Shift+V"]);
        }
        let export = read(&json!({ "settings": { "commands": [
            { "id": "c:r:notes::-::createNote", "extensionId": "e:r:notes", "windowsHotkey": key(json!("KeyK"), &["Alt"]) }
        ] } }));
        assert_eq!(readings(&export.hotkeys), ["windows"], "names need no choice");
        assert_eq!(export.hotkeys[0].read("windows").unwrap().to_string(), "Alt+K");
        assert_eq!(titles("notes", "createNote"), ["create Note"]);
        for bad in [json!({}), json!({ "kind": { "type": "Sequence" } }), key(json!(-1), &[]), key(json!(1), &["Fn"])] {
            assert_eq!(hotkey(&bad), None);
        }
    }

    #[test]
    fn dates() {
        for (text, ms) in [("1970-01-01T00:00:00Z", 0), ("2024-02-29T12:00:00.5Z", 1_709_208_000_500), ("2000-03-01T00:00:00.123456Z", 951_868_800_123)] {
            assert_eq!(millis(&json!(text)), Some(ms), "{text}");
        }
        for bad in ["", "2026-01-02", "2026-13-02T00:00:00Z", "0001-01-01T00:00:00Z", "2026-01-02T03:04Z", "x-y-zT1:2:3Z", "2026-01-02T03:04:05.é1Z"] {
            assert_eq!(millis(&json!(bad)), None, "{bad}");
        }
    }

    #[test]
    fn favorites_programs_and_settings() {
        let app = |name: &str, order: Value| json!({ "id": format!("c:r:applications::-::x::=::{name}"), "extensionId": "e:r:applications", "favoriteOrder": order });
        let export = read(&json!({
            "settings": {
                "general": { "showInMenuBar": false, "hyperKeyCode": "f18" },
                "commands": [app("b", json!(2)), app("a", json!(0)), app("none", Value::Null),
                    { "id": "c:r:notes::-::createNote", "extensionId": "e:r:notes", "favoriteOrder": 1 }]
            },
            "emoji": [{ "preferences": { "skinTone": "default" } }],
            "quicklinks": {
                "openWithPlatforms": [{ "id": "browser", "windows": "C:\\b.exe" }, { "id": "mac", "macos": "/b.app" }],
                "quicklinks": [
                    { "name": "A", "link": "https://a.example", "openWith": "browser", "createdAt": "1970-01-01T00:01:00Z" },
                    { "name": "B", "link": "https://b.example", "applicationId": "C:\\c.exe" }
                ]
            }
        }));
        assert_eq!(export.favorites, [Target::App("a".into()), Target::Command("notes".into(), "createNote".into()), Target::App("b".into())]);
        assert_eq!(export.settings, [("Show in system tray", json!(false)), ("Emoji Skin Tone", json!("none"))]);
        assert!(export.other_hyper && export.hyper.is_none());
        assert_eq!(export.quicklinks[0], json!({ "name": "A", "link": "https://a.example", "openWith": "C:\\b.exe", "createdAt": 60 }));
        assert_eq!((&export.quicklinks[1]["openWith"], &export.quicklinks[1]["createdAt"]), (&json!("C:\\c.exe"), &Value::Null));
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
        assert_eq!(export.quicklinks[0]["link"], "https://g.co/?q={query}&l={argument name=\"l\"}&x={date}");
        assert_eq!(export.clipboard, [json!({ "text": "secret", "createdAt": 1767323045678u64, "pinnedAt": 1767323045678u64 })]);
        assert_eq!(export.aliases, [("C:\\Apps\\Code.lnk".to_string(), "vs".to_string())]);
        assert_eq!((export.unread, export.pictures, export.launch_at_login), (2, 1, Some(true)));
        assert_eq!(read(&json!([1])), Export::default());
        assert_eq!(query_token("a{b"), "a{b");
    }
}
