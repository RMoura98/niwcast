//! What an extension may reach outside its own folders.
//! Tinycast's titles come from `Features/Extensions/Model/ExtensionPermission+Title.swift` (AGPL-3.0,
//! commit c492d6ea). Tinycast lists what a native extension declares. Extensions in the Raycast format declare
//! nothing, so Niwcast asks at first use and enforces the answer in Rust.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    Network,
    ClipboardRead,
    Selection,
    FileAccess,
    Programs,
}

#[allow(non_upper_case_globals)]
impl Permission {
    pub const Files: Permission = Permission::FileAccess;
    pub const ALL: [Permission; 5] = [Self::Network, Self::ClipboardRead, Self::Selection, Self::FileAccess, Self::Programs];

    pub fn id(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::ClipboardRead => "clipboard-read",
            Self::Selection => "selection",
            Self::FileAccess => "file-access",
            Self::Programs => "programs",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Network => "Connects to the network",
            Self::ClipboardRead => "Reads the clipboard",
            Self::Selection => "Reads selected text and files",
            Self::FileAccess => "Reads and changes your files",
            Self::Programs => "Runs programs and opens apps",
        }
    }
    /// The question shown at first use.
    pub fn question(self, extension: &str) -> String {
        match self {
            Self::Network => format!("Let {extension} connect to the network?"),
            Self::ClipboardRead => format!("Let {extension} read the clipboard?"),
            Self::Selection => format!("Let {extension} read what you select?"),
            Self::FileAccess => format!("Let {extension} read and change your files?"),
            Self::Programs => format!("Let {extension} run programs?"),
        }
    }
    pub fn explanation(self) -> &'static str {
        match self {
            Self::Network => "It can send and receive anything it can read.",
            Self::ClipboardRead => "It can see what you copied, including passwords.",
            Self::Selection => "It can see the text you selected in the app you came from, and which files you selected in Explorer.",
            Self::FileAccess => "Not only the file it asks for now: every file you can open.",
            Self::Programs => "A program it starts can do anything you can do on this PC, also what you did not allow here.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    #[default]
    Ask,
    Allow,
    Deny,
}
