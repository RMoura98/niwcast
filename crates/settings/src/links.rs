//! `niwcast://` links and which of them ask first.
//! Ported from Tinycast (AGPL-3.0): Features/DeepLinks/Model/{DeepLink,DeepLinkInput,DeepLinkConsentPolicy}.swift
use niwcast_feature::{json, Arguments, Context, LinkInput, Value};
use std::collections::BTreeMap;
use url::{form_urlencoded, Url};

pub const SCHEME: &str = "niwcast";
/// Bytes, for each parameter.
const LIMIT: usize = 64 * 1024;
const SUMMARY: usize = 160;
/// Opens the note its text names. A note is known only by its file name.
const SHOW_NOTE: &str = "notes-snippets:notes.show";
pub const AI_CHAT: &str = "ai:ai-chat";

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// `niwcast://` or `niwcast://search?fallbackText=2%2B2`
    Panel(String),
    /// `niwcast://settings/backup`
    Settings(String),
    /// `niwcast://command/<area>/<id>?fallbackText=..&arguments=..&context=..`, with the key as `area:id`.
    /// `niwcast://note/<file name>` is one too.
    Command { key: String, input: LinkInput },
    /// `niwcast://chat/<id>`
    Chat(String),
    /// `niwcast://oauth?code=..`: a web page sends the browser back here after an extension's sign-in.
    SignIn,
}

/// A link that can't be read whole is refused, never run without the missing part.
pub fn parse(raw: &str) -> Option<Link> {
    if raw.len() > 12 * LIMIT {
        return None;
    }
    let url = Url::parse(raw.trim()).ok().filter(|u| u.scheme() == SCHEME)?;
    let (input, others) = read_input(url.query_pairs())?;
    let parts: Vec<String> = url
        .path()
        .split('/')
        .filter(|p| !p.is_empty())
        .map(|p| form_urlencoded::parse(format!("x={}", p.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.into_owned()))
        .collect::<Option<_>>()?;
    let host = url.host_str().unwrap_or_default().to_lowercase();
    match (host.as_str(), parts.as_slice()) {
        ("" | "search", []) => Some(Link::Panel(input.text.unwrap_or_default())),
        ("settings", []) => Some(Link::Settings("general".into())),
        ("settings", [tab]) => Some(Link::Settings(tab.to_lowercase())).filter(|_| TABS.contains(&tab.to_lowercase().as_str())),
        ("command", [area, id @ ..]) if is_slug(area) && !id.is_empty() => {
            let key = format!("{area}:{}", id.join("/"));
            // An extension gets exactly what the person is shown.
            let filled = [input.text.is_some(), input.arguments.is_some(), input.context.is_some()];
            if key.starts_with(EXTENSION) && others + filled.iter().filter(|f| **f).count() > 1 {
                return None;
            }
            Some(Link::Command { key, input })
        }
        ("note", [name]) if !name.contains(['/', '\\']) && !matches!(name.as_str(), "." | "..") => {
            Some(Link::Command { key: SHOW_NOTE.into(), input: LinkInput::text(name) })
        }
        ("chat", [id]) if is_slug(id) => Some(Link::Chat(id.clone())),
        ("oauth", []) => Some(Link::SignIn),
        _ => None,
    }
}

/// Also how many parameters were not for Niwcast. `None` when one is too long or can't be read.
fn read_input(pairs: form_urlencoded::Parse) -> Option<(LinkInput, usize)> {
    let (mut input, mut others) = (LinkInput::default(), 0);
    for (name, value) in pairs {
        if value.len() > LIMIT || value.contains('\0') {
            return None;
        }
        if value.is_empty() {
            continue;
        }
        match name.to_lowercase().as_str() {
            // `fallbackText` is the name Raycast and Tinycast links use.
            "text" | "fallbacktext" => input.text = Some(value.into_owned()),
            "arguments" => input.arguments = Some(arguments(&serde_json::from_str(&value).ok()?)?),
            "context" => input.context = Some(context(&serde_json::from_str(&value).ok()?)?),
            _ => others += 1,
        }
    }
    Some((input, others))
}

fn arguments(value: &Value) -> Option<Arguments> {
    match value {
        Value::Object(_) => fields(value).map(Arguments::Named),
        Value::Array(list) => list.iter().map(field_text).collect::<Option<_>>().map(Arguments::Ordered),
        _ => None,
    }
}

fn context(value: &Value) -> Option<Context> {
    match value {
        Value::Object(_) => fields(value).map(Context::One),
        Value::Array(list) => list.iter().map(fields).collect::<Option<_>>().map(Context::Many),
        _ => None,
    }
}

fn fields(value: &Value) -> Option<BTreeMap<String, String>> {
    value.as_object()?.iter().map(|(name, v)| Some((name.clone(), field_text(v)?))).collect()
}

/// The text a field would hold. Nothing nested has one.
fn field_text(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some(String::new()),
        Value::String(text) => Some(text.clone()).filter(|t| !t.contains('\0')),
        Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
        _ => None,
    }
}

fn arguments_json(arguments: &Arguments) -> String {
    match arguments {
        Arguments::Named(values) => json!(values),
        Arguments::Ordered(values) => json!(values),
    }
    .to_string()
}

fn context_json(context: &Context) -> String {
    match context {
        Context::One(fields) => json!(fields),
        Context::Many(list) => json!(list),
    }
    .to_string()
}

/// `read_input` the other way round, always written the same way.
fn query(input: &LinkInput) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    let all = [
        ("fallbackText", input.text.clone()),
        ("arguments", input.arguments.as_ref().map(arguments_json)),
        ("context", input.context.as_ref().map(context_json)),
    ];
    for (name, value) in all {
        if let Some(value) = value {
            query.append_pair(name, &value);
        }
    }
    query.finish()
}

fn is_slug(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The link a person copies for a command. `None` for one a link may not run.
pub fn url_for(key: &str) -> Option<String> {
    let (area, id) = key.split_once(':').filter(|(area, id)| is_slug(area) && !id.is_empty())?;
    if may_never_run(key) {
        return None;
    }
    let mut url = Url::parse(&format!("{SCHEME}://command")).ok()?;
    url.path_segments_mut().ok()?.push(area).extend(id.split('/'));
    let text = url.to_string();
    (parse(&text) == Some(Link::Command { key: key.into(), input: LinkInput::default() })).then_some(text)
}

/// Quitting from a web page helps nobody.
pub fn may_never_run(key: &str) -> bool {
    key == "niwcast:quit"
}

pub const QUICKLINK: &str = "quicklinks:link.";
const EXTENSION: &str = "extensions:cmd.";

/// Commands that only open a screen or an editor of Niwcast's own, with the names they go by while they are
/// turned off. Every other command acts on the PC or on what is stored, so a link to it asks first.
/// A new command asks until it is added here.
const SCREENS: &[(&str, &str)] = &[
    ("niwcast:clipboard", "Clipboard History"),
    ("niwcast:emoji", "Search Emoji & Symbols"),
    ("niwcast:calculator", "Calculator History"),
    ("niwcast:fallbacks", "Configure Fallbacks"),
    ("settings:open", "Settings"),
    ("settings:about", "About Niwcast"),
    ("settings:export", "Export Settings & Data"),
    ("settings:import", "Import Settings & Data"),
    ("settings:raycast", "Import from Raycast"),
    ("settings:updates", "Check for Updates"),
    ("settings:welcome", "Show Welcome Guide"),
    ("files-system:search-files", "Search Files"),
    ("files-system:uninstall", "Uninstall Application"),
    ("files-system:create-command", "Create Custom Command"),
    ("files-system:search-commands", "Search Custom Commands"),
    ("files-system:command-output", "Show Command Output"),
    (SHOW_NOTE, "Show Notes"),
    ("notes-snippets:notes.create", "Create Note"),
    ("notes-snippets:notes.search", "Search Notes"),
    ("notes-snippets:snippets.search", "Search Snippets"),
    ("notes-snippets:snippets.create", "Create Snippet"),
    ("notes-snippets:define", "Define Word"),
    ("quicklinks:search", "Search Quicklinks"),
    ("quicklinks:create", "Create Quicklink"),
    ("quicklinks:import", "Import Quicklinks"),
    ("quicklinks:export", "Export Quicklinks"),
    ("navigation:switch-windows", "Switch Windows"),
    ("navigation:switch-windows-backwards", "Switch Windows Backwards"),
    ("navigation:search-menu-items", "Search Menu Bar Items"),
    ("dictation:models", "Dictation Models"),
    ("extensions:store", "Search Extensions"),
    ("extensions:manage", "Manage Extensions"),
    ("ai:settings", "AI Settings"),
    ("ai:goto.providers", "Manage Providers"),
    ("ai:goto.presets.new", "Create Chat Preset"),
    ("ai:goto.servers", "MCP Servers"),
    ("ai:goto.actions.new", "Create Quick Action"),
    ("ai:quick-ai", "Quick AI"),
    (AI_CHAT, "AI Chat"),
    ("ai:history", "Chat History"),
    ("ai:usage", "Plan Usage"),
    ("calendar-widgets:my-schedule", "My Schedule"),
    ("calendar-widgets:create-event", "Create Event"),
    ("calendar-widgets:add-calendar", "Add Calendar"),
    ("calendar-widgets:manage-calendars", "Manage Calendars"),
    ("calendar-widgets:manage-widgets", "Manage Widgets"),
    ("calendar-widgets:weather-city", "Set Weather City"),
    ("calendar-widgets:world-clocks", "World Clocks"),
    ("calendar-widgets:track-flight", "Track Flight"),
    ("calendar-widgets:flight-details", "Flight Details"),
];

/// Commands that ask, and that turning a feature off takes away.
const ACTIONS: &[(&str, &str)] = &[
    ("niwcast:paste-next", "Paste Sequentially"),
    ("files-system:rebuild-index", "Rebuild File Index"),
    ("files-system:import-scripts", "Import Raycast Scripts"),
    ("calendar-widgets:join-next-meeting", "Join Next Meeting"),
    ("calendar-widgets:copy-meeting-link", "Copy Meeting Link"),
    ("calendar-widgets:open-in-calendar", "Open in Calendar"),
];

/// Rows a person makes, by the start of their keys: the area and setting that switch them all off.
const SWITCHES: &[(&str, &str, &str, &str)] = &[
    (QUICKLINK, "quicklinks", "quicklinksEnabled", "Quicklinks"),
    (EXTENSION, "extensions", "enabled", "Extensions"),
    ("files-system:cmd.", "files-system", "customCommandsEnabled", "Custom Commands"),
    ("files-system:sys.", "files-system", "systemActionsEnabled", "System Actions"),
    ("notes-snippets:snippet.", "notes-snippets", "snippetsEnabled", "Snippets"),
];

/// The pages of the settings window, as in `ui/features/settings/pages.js`.
const TABS: &[&str] = &[
    "general", "sync", "permissions", "applications", "windows-settings", "system-actions", "commands", "quicklinks",
    "fallbacks", "widgets", "clipboard", "snippets", "file-search", "window-management", "navigation", "notes", "calendar",
    "emoji", "dictation", "ai", "quick-actions", "extensions", "backup", "about",
];

/// Text a web page chose is one Enter away from running wherever it lands, so any input asks. A note's name is
/// what the link points at, not text for it.
pub fn asks_first(key: &str, input: &LinkInput) -> bool {
    if key == SHOW_NOTE && *input == LinkInput::text(input.text.clone().unwrap_or_default()) {
        return false;
    }
    !input.is_empty() || !(key.starts_with("windows-settings:") || SCREENS.iter().any(|(k, _)| *k == key))
}

/// What to call a command that isn't there because it is turned off. `is_off` answers for an area's setting.
pub fn turned_off(key: &str, is_off: impl Fn(&str, &str) -> bool) -> Option<&'static str> {
    let known = SCREENS.iter().chain(ACTIONS).find(|(k, _)| *k == key).map(|(_, title)| *title);
    let switched = || SWITCHES.iter().find(|(start, area, setting, _)| key.starts_with(start) && is_off(area, setting));
    known.or_else(|| switched().map(|(.., name)| *name))
}

/// What Always Allow remembers: the command with this exact input, so it never covers another.
pub fn consent_key(key: &str, input: &LinkInput) -> String {
    let key: String = form_urlencoded::byte_serialize(key.as_bytes()).collect();
    if input.is_empty() { key } else { format!("{key}?{}", query(input)) }
}

pub fn consent_parts(consent: &str) -> (String, LinkInput) {
    let (key, query) = consent.split_once('?').unwrap_or((consent, ""));
    let key = form_urlencoded::parse(format!("x={key}").as_bytes()).next().map_or(String::new(), |(_, v)| v.into_owned());
    (key, read_input(form_urlencoded::parse(query.as_bytes())).map(|(input, _)| input).unwrap_or_default())
}

/// The input as the person checks it. A long one is cut.
pub fn summary(input: &LinkInput) -> Value {
    let all = [input.text.clone(), input.arguments.as_ref().map(arguments_json), input.context.as_ref().map(context_json)];
    let text = all.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let short: String = text.chars().take(SUMMARY).collect();
    Value::from(if short.len() < text.len() { short + "…" } else { short })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(key: &str, input: LinkInput) -> Option<Link> {
        Some(Link::Command { key: key.into(), input })
    }
    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn reads_links() {
        assert_eq!(parse("niwcast://"), Some(Link::Panel(String::new())));
        assert_eq!(parse("niwcast://search?fallbackText=2%2B2"), Some(Link::Panel("2+2".into())));
        assert_eq!(parse("NIWCAST://settings/backup"), Some(Link::Settings("backup".into())));
        assert_eq!(parse("niwcast://command/notes/create?text=a%20b"), command("notes:create", LinkInput::text("a b")));
        assert_eq!(parse("niwcast://command/notes/create?FALLBACKTEXT=&other=1"), command("notes:create", LinkInput::default()));
        assert_eq!(parse("niwcast://note/Ol%C3%A1%20%26%201.md"), command(SHOW_NOTE, LinkInput::text("Olá & 1.md")));
        assert_eq!(parse("niwcast://chat/a1-b2"), Some(Link::Chat("a1-b2".into())));
        for address in ["niwcast://oauth?code=a&state=b", "niwcast://oauth/?code=a&state=b", "niwcast://oauth?error=no&state=b"] {
            assert_eq!(parse(address), Some(Link::SignIn), "{address}");
        }
        for bad in [
            "https://x", "niwcast://nope/x", "niwcast://command/notes", "niwcast://settings/a/b", "niwcast://settings/nope", "", "niwcast",
            "niwcast://note/..", "niwcast://note/a%2Fb", "niwcast://note/a%5Cb", "niwcast://chat/a%20b", "niwcast://oauth/x?code=a",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&format!("niwcast://search?text={}", "a".repeat(LIMIT + 1))), None);
    }

    #[test]
    fn reads_values() {
        let with = |query: &str| parse(&format!("niwcast://command/a/b?{query}"));
        let named = Arguments::Named(map(&[("n", "5"), ("no", ""), ("q", "x y"), ("yes", "true")]));
        assert_eq!(
            with("arguments=%7B%22q%22%3A%22x%20y%22%2C%22n%22%3A5%2C%22yes%22%3Atrue%2C%22no%22%3Anull%7D"),
            command("a:b", LinkInput { arguments: Some(named), ..LinkInput::default() })
        );
        let ordered = Arguments::Ordered(vec!["50".into(), "b".into()]);
        assert_eq!(with("Arguments=[50,%22b%22]"), command("a:b", LinkInput { arguments: Some(ordered), ..LinkInput::default() }));
        let many = Context::Many(vec![map(&[("name", "A")]), map(&[])]);
        assert_eq!(with("context=[{%22name%22:%22A%22},{}]"), command("a:b", LinkInput { context: Some(many), ..LinkInput::default() }));
        // Broken, nested, not a list or an object, or holding a null character: nothing runs.
        for bad in ["arguments={", "arguments=%22x%22", "arguments=[[1]]", "context={%22a%22:{}}", "context=[1]", "text=ok&context=x", "arguments=[%22%5Cu0000%22]"] {
            assert_eq!(with(bad), None, "{bad}");
        }
    }

    #[test]
    fn extensions_get_one_parameter() {
        let with = |query: &str| parse(&format!("niwcast://command/extensions/cmd.a.b?{query}"));
        assert!(with("text=a").is_some() && with("arguments={}").is_some() && with("").is_some());
        assert!(with("text=a&arguments={}").is_none() && with("text=a&x=1").is_none());
    }

    #[test]
    fn copied_links_always_read_back() {
        for key in ["notes:create", "app:C:\\Pro gram\\ü+?#%.lnk", "snippets:a/b", "quicklinks:link.a-1", "windows-settings:ms-settings:display"] {
            let link = url_for(key).unwrap();
            assert_eq!(parse(&link), command(key, LinkInput::default()), "{link}");
        }
        assert_eq!(url_for("niwcast:quit"), None);
        assert_eq!(url_for("nocolon"), None);
        assert_eq!(url_for("notes:a//b"), None);
    }

    #[test]
    fn only_screens_without_input_open_unasked() {
        let none = LinkInput::default();
        for quiet in ["niwcast:clipboard", "notes-snippets:notes.create", "windows-settings:ms-settings:display", "ai:quick-ai"] {
            assert!(!asks_first(quiet, &none), "{quiet}");
            assert!(asks_first(quiet, &LinkInput::text("x")), "{quiet} with text");
        }
        for asks in ["niwcast:paste-next", "app:notepad", "files-system:sys.lock-screen", "quicklinks:link.a", "extensions:cmd.a.b", "dictation:dictate", "new:thing"] {
            assert!(asks_first(asks, &none), "{asks}");
        }
        assert!(!asks_first(SHOW_NOTE, &LinkInput::text("Plan.md")));
        assert!(asks_first(SHOW_NOTE, &LinkInput { context: Some(Context::One(map(&[]))), ..LinkInput::text("Plan.md") }));
    }

    #[test]
    fn names_what_is_off() {
        let off = |area: &str, setting: &str| (area, setting) == ("quicklinks", "quicklinksEnabled");
        assert_eq!(turned_off("niwcast:clipboard", off), Some("Clipboard History"));
        assert_eq!(turned_off("quicklinks:link.x", off), Some("Quicklinks"));
        assert_eq!(turned_off("extensions:cmd.a.b", off), None);
        assert_eq!(turned_off("nope:x", off), None);
    }

    #[test]
    fn consent_is_for_that_input_only() {
        let input = LinkInput {
            text: Some("a&b".into()),
            arguments: Some(Arguments::Named(map(&[("q", "x=1?")]))),
            context: Some(Context::Many(vec![map(&[("name", "é")])])),
        };
        let key = consent_key("snippets:what?", &input);
        assert_eq!(consent_parts(&key), ("snippets:what?".into(), input.clone()));
        assert_ne!(key, consent_key("snippets:what?", &LinkInput::default()));
        assert_eq!(consent_parts(&consent_key("a:b", &LinkInput::default())), ("a:b".into(), LinkInput::default()));
        assert_eq!(summary(&input), "a&b · {\"q\":\"x=1?\"} · [{\"name\":\"é\"}]");
        assert_eq!(summary(&LinkInput::text("é".repeat(200))).as_str().unwrap().chars().count(), SUMMARY + 1);
    }
}
