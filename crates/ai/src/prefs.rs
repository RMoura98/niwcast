//! The settings page. Titles, choices and defaults follow Tinycast's.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Settings/{AISettingsView,AISettingsStore}.swift,
//! Features/MCP/Settings/MCPSettingsSection.swift, Features/QuickActions/Settings/QuickActionsSettingsView.swift
use crate::{config::Selection, quick};
use niwcast_feature::{Control, Field};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub enabled: bool,
    pub default_model: String,
    pub default_effort: String,
    pub web_search: bool,
    pub choices: bool,
    pub expand_thinking: bool,
    /// Choices are text in the page's select, so numbers are kept as text too.
    pub tool_rounds: String,
    pub usage_tray: bool,
    pub usage_alerts: bool,
    pub opens_to: String,
    pub new_chat_after: String,
    pub retention: String,
    pub system_prompt_enabled: bool,
    pub system_prompt: String,
    pub mcp_enabled: bool,
    pub quick_enabled: bool,
    /// Empty follows the default model.
    pub quick_model: String,
    pub quick_effort: String,
    pub target_language: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: false,
            default_model: String::new(),
            default_effort: String::new(),
            web_search: false,
            choices: true,
            expand_thinking: false,
            tool_rounds: "25".into(),
            usage_tray: false,
            usage_alerts: true,
            opens_to: "recent".into(),
            new_chat_after: "5".into(),
            retention: "forever".into(),
            system_prompt_enabled: true,
            system_prompt: String::new(),
            mcp_enabled: false,
            quick_enabled: false,
            quick_model: String::new(),
            quick_effort: String::new(),
            target_language: String::new(),
        }
    }
}

impl Prefs {
    /// Quick actions have a switch of their own, and work with the chat turned off.
    pub fn any_on(&self) -> bool {
        self.enabled || self.quick_enabled
    }
    pub fn watches_plans(&self) -> bool {
        self.usage_alerts || self.usage_tray
    }
    /// A value of the wrong kind falls back to its default, and leaves the others alone.
    pub fn read(v: &Value) -> Self {
        let mut all = json!(Self::default());
        for (k, new) in v.as_object().into_iter().flatten() {
            if let Some(old) = all.get_mut(k).filter(|old| std::mem::discriminant(*old) == std::mem::discriminant(new)) {
                *old = new.clone();
            }
        }
        serde_json::from_value(all).unwrap_or_default()
    }
    pub fn rounds(&self) -> Option<u32> {
        match self.tool_rounds.as_str() {
            "unlimited" => None,
            n => Some(n.parse().unwrap_or(25)),
        }
    }
    /// Minutes; negative is never.
    pub fn new_after(&self) -> i64 {
        self.new_chat_after.parse().unwrap_or(-1)
    }
    pub fn keep_days(&self) -> Option<i64> {
        self.retention.parse().ok().filter(|d| *d > 0)
    }
    pub fn default_selection(&self) -> Option<Selection> {
        Selection::parse(&self.default_model, &self.default_effort)
    }
}

/// `models` is value and label of each model that can be picked now.
pub fn schema(models: Vec<(String, String)>) -> Vec<Field> {
    let field = |key: &str, label: &str, help: &str, control: Control| Field {
        key: key.into(),
        label: label.into(),
        help: help.into(),
        control,
    };
    let choice = |options: &[(&str, &str)]| Control::Choice { options: options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect() };
    let with = |first: &str| Control::Choice {
        options: std::iter::once((String::new(), first.to_string())).chain(models.clone()).collect(),
    };
    let efforts = || {
        choice(&[
            ("", "Default"),
            ("none", "None"),
            ("minimal", "Minimal"),
            ("low", "Low"),
            ("medium", "Medium"),
            ("high", "High"),
            ("xhigh", "Extra high"),
            ("max", "Max"),
        ])
    };
    let languages = Control::Choice {
        options: std::iter::once((String::new(), "Same as this PC".to_string()))
            .chain(quick::LANGUAGES.iter().map(|(c, n)| (c.to_string(), n.to_string())))
            .collect(),
    };
    vec![
        field("enabled", "Enable AI", "Nothing is loaded or sent while it is off. Add a provider with the AI Settings command.", Control::Toggle),
        field("defaultModel", "Default model", "What a new chat starts with. AI Settings adds providers and their models.", with("Choose Model")),
        field("defaultEffort", "Reasoning effort", "Used where the model offers it.", efforts()),
        field("webSearch", "Web search", "Lets a model that can search the web do so.", Control::Toggle),
        field("choices", "Suggested replies", "Next steps the model offers as buttons after a reply.", Control::Toggle),
        field("expandThinking", "Expand thinking", "Thinking blocks start expanded instead of collapsed.", Control::Toggle),
        field(
            "toolRounds",
            "Tool call rounds",
            "How often one reply may call tools before it stops.",
            choice(&[("10", "10"), ("25", "25"), ("50", "50"), ("100", "100"), ("unlimited", "Unlimited")]),
        ),
        field(
            "usageTray",
            "Show usage in system tray",
            "An icon next to the clock that fills up with your Claude or ChatGPT plan. Its menu has every limit.",
            Control::Toggle,
        ),
        field(
            "usageAlerts",
            "Usage alerts",
            "A message when a Claude or ChatGPT plan limit reaches 80% and 95%, and when it resets. Only while Claude or Codex is on.",
            Control::Toggle,
        ),
        field("opensTo", "Opens to", "", choice(&[("recent", "Recent Conversation"), ("new", "A New Conversation")])),
        field(
            "newChatAfter",
            "Start a new conversation after",
            "",
            choice(&[("2", "2 Minutes"), ("5", "5 Minutes"), ("10", "10 Minutes"), ("30", "30 Minutes"), ("never", "Never")]),
        ),
        field(
            "retention",
            "Keep conversations",
            "Older ones are deleted, except pinned chats.",
            choice(&[("7", "7 Days"), ("30", "30 Days"), ("90", "3 Months"), ("forever", "Forever")]),
        ),
        field("systemPromptEnabled", "Send a system prompt", "Tells the model where it is running, and what you add below.", Control::Toggle),
        field("systemPrompt", "System prompt", "Sent with every message.", Control::Text),
        field("mcpEnabled", "Enable MCP servers", "Lets a chat use the tools of the servers you add in AI Settings.", Control::Toggle),
        field("quickEnabled", "Enable Quick Actions", "Act on selected text. Nothing is read until you run one.", Control::Toggle),
        field("quickModel", "Quick Action model", "Unless an action sets its own.", with("Same as chat")),
        field("quickEffort", "Quick Action reasoning effort", "", efforts()),
        field("targetLanguage", "Translate to", "", languages),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_value_spoils_nothing_else() {
        let p = Prefs::read(&json!({ "enabled": "yes", "choices": false, "toolRounds": "unlimited", "other": 1 }));
        assert!(!p.enabled && !p.choices && p.rounds().is_none());
        assert_eq!((p.new_after(), p.keep_days()), (5, None));
    }

    #[test]
    fn every_setting_has_a_field_and_a_default() {
        let defaults = json!(Prefs::default());
        let fields = schema(vec![]);
        assert_eq!(fields.len(), defaults.as_object().unwrap().len());
        for f in fields {
            let default = &defaults[&f.key];
            match f.control {
                Control::Toggle => assert!(default.is_boolean(), "{}", f.key),
                Control::Choice { options } => assert!(options.iter().any(|(v, _)| default == v.as_str()), "{}", f.key),
                _ => assert!(default.is_string()),
            }
        }
    }
}
