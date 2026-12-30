//! The cards that show another area's things: recent notes, recent AI chats and plan usage.
//! Follows Tinycast (AGPL-3.0): Tinycast/Features/Widgets/UI/{WidgetCoordinator,WidgetActions}.swift
use crate::live::Inner;
use chrono::Utc;
use niwcast_feature::{json, Result, Value};

/// The card, the area that has the data, and the call for it. Each answers `{ on, items }`.
const SOURCES: [(&str, &str, &str); 3] =
    [("notes", "notes-snippets", "widget.notes"), ("chatSessions", "ai", "widget.chats"), ("aiUsage", "ai", "widget.plans")];

impl Inner {
    pub fn other_card(&self, card: &str) -> Result<Value> {
        let (_, area, method) = SOURCES.iter().find(|s| s.0 == card).ok_or("There is no widget by that name.")?;
        if self.config().sample_data {
            return Ok(json!({ "on": true, "items": sample(card) }));
        }
        self.host.ask(area, method, json!({}))
    }

    /// Opens a note, a chat, or a page of the area the card belongs to.
    pub fn open_other(&self, what: &str, id: &str) -> Result<Value> {
        let (area, method, args) = match what {
            "note" | "chat" if self.config().sample_data => {
                self.host.toast("This one is made up. Turn off “Use sample data” to see your own.");
                return Ok(Value::Null);
            }
            "note" => ("notes-snippets", "widget.note", json!({ "id": id })),
            "newNote" => ("notes-snippets", "widget.note", json!({})),
            "searchNotes" => ("notes-snippets", "widget.search", json!({})),
            "chat" => ("ai", "widget.chat", json!({ "id": id })),
            "chatHistory" => ("ai", "widget.open", json!({ "view": "history" })),
            "aiSettings" => ("ai", "widget.open", json!({ "view": "settings" })),
            _ => return Err("That can't be opened.".into()),
        };
        self.host.ask(area, method, args)
    }
}

fn sample(card: &str) -> Value {
    let now = Utc::now().timestamp_millis();
    let ago = |minutes: i64| now - minutes * 60_000;
    let limit = |id: &str, title: &str, used: f64, level: u8, hours: i64| json!({ "id": id, "title": title, "used": used, "level": level, "resetsAt": ago(-hours * 60) });
    match card {
        "notes" => json!([
            { "id": "1", "title": "Weekend plans", "at": ago(4) }, { "id": "2", "title": "Reading list", "at": ago(130) },
            { "id": "3", "title": "Packing for Porto", "at": ago(1500) }, { "id": "4", "title": "Recipe ideas", "at": ago(9000) },
            { "id": "5", "title": "Questions for the landlord", "at": ago(20_000) },
        ]),
        "chatSessions" => json!([
            { "id": "1", "title": "Design review", "at": ago(0), "busy": true }, { "id": "2", "title": "Trip to the Azores", "at": ago(47), "busy": false },
            { "id": "3", "title": "Explain a regular expression", "at": ago(700), "busy": false }, { "id": "4", "title": "Birthday message", "at": ago(4000), "busy": false },
        ]),
        _ => json!([
            { "id": "claude", "title": "Claude", "busy": false, "seconds": 20, "plan": { "windows": [limit("five_hour", "5-hour", 38.0, 0, 2), limit("seven_day", "Weekly", 84.0, 1, 50)] } },
            { "id": "codex", "title": "ChatGPT", "busy": false, "seconds": 20, "plan": { "windows": [limit("codex/primary", "5-hour", 12.0, 0, 4), limit("codex/secondary", "Weekly", 96.0, 2, 90)] } },
        ]),
    }
}
