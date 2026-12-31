//! Notes are plain Markdown files in one folder. The file name is the title.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Notes/Service/NotesRepository.swift and
//! Tinycast/Features/Notes/Model/{NoteTitle,NoteSearch}.swift
use crate::{files, fold};
use niwcast_core::text::tier_match;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Read, path::PathBuf};

pub const UNTITLED: &str = "Untitled";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// The file name.
    pub id: String,
    /// The first line, while the note has no name of its own.
    pub title: String,
    pub modified: u64,
}

/// Where the notes window was: the corner in screen pixels, the size in CSS pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
}

pub struct Notes {
    pub folder: PathBuf,
}

fn stem(id: &str) -> &str {
    id.get(..id.len().saturating_sub(3)).unwrap_or(id)
}

/// Only names that `create` gives out: `Untitled`, `Untitled 2`, …
pub fn is_unnamed(id: &str) -> bool {
    stem(id).strip_prefix(UNTITLED).is_some_and(|rest| {
        rest.is_empty()
            || rest.strip_prefix(' ').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// The first line with visible text, without its Markdown.
pub fn first_line(source: &str) -> Option<String> {
    source.lines().take(200).find_map(|line| {
        let mut line = line.trim();
        let rule = line.len() >= 3 && ["-", "*", "_"].iter().any(|m| line.replace([' ', '\t'], "").replace(m, "").is_empty());
        if rule || line.starts_with("```") || line.starts_with("~~~") {
            return None;
        }
        loop {
            let before = line;
            let digits = line.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
            let hashes = line.find(|c| c != '#').unwrap_or(line.len());
            if line.starts_with('>') {
                line = &line[1..];
            } else if (1..=6).contains(&hashes) && (hashes == line.len() || line[hashes..].starts_with(' ')) {
                line = &line[hashes..];
            } else if digits > 0 && [". ", ") "].iter().any(|m| line[digits..].starts_with(m)) {
                line = &line[digits + 1..];
            } else {
                for marker in ["- ", "* ", "+ ", "[ ] ", "[x] ", "[X] "] {
                    line = line.strip_prefix(marker).unwrap_or(line);
                }
            }
            line = line.trim_start();
            if line == before {
                break;
            }
        }
        let text: String = plain(line).trim().chars().take(120).collect();
        (!text.is_empty() && !matches!(text.as_str(), "-" | "*" | "+")).then_some(text)
    })
}

/// Drops `**`, `` ` ``, `~~`, paired `_` and `*`, and the address of a link.
fn plain(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let link = rest[open..].find("](").and_then(|mid| {
            let end = rest[open + mid..].find(')')?;
            Some((&rest[open + 1..open + mid], open + mid + end + 1))
        });
        let Some((label, end)) = link else { break };
        text += &rest[..open];
        text += label;
        rest = &rest[end..];
    }
    text += rest;
    for pair in ["**", "~~", "`", "__"] {
        if text.matches(pair).count() >= 2 {
            text = text.replace(pair, "");
        }
    }
    for mark in ['*', '_'] {
        let edge = text.starts_with(mark) && text.len() > 2 && text.ends_with(mark);
        if edge && text.matches(mark).count() == 2 {
            text = text.replace(mark, "");
        }
    }
    text
}

/// Names Windows keeps for devices, with or without an extension.
pub fn is_reserved(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || base.strip_prefix("COM").or(base.strip_prefix("LPT")).is_some_and(|n| n.len() == 1 && n != "0")
}

fn valid_title(raw: &str) -> Result<String, String> {
    let mut title = raw.trim();
    if title.to_lowercase().ends_with(".md") {
        title = title[..title.len() - 3].trim_end();
    }
    if title.is_empty() {
        return Err("A note needs a title.".into());
    }
    if title.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) || title.chars().any(char::is_control) {
        return Err("A title can't contain < > : \" / \\ | ? or *.".into());
    }
    if title.starts_with('.') || title.ends_with('.') || is_reserved(title) || title.chars().count() > 150 {
        return Err("Windows doesn't allow that name for a file. Try another title.".into());
    }
    Ok(title.into())
}

/// The file name, or the first line while the note has no name of its own.
pub fn title(id: &str, text: &str) -> String {
    is_unnamed(id).then(|| first_line(text)).flatten().unwrap_or_else(|| stem(id).into())
}

fn numbered(title: &str, n: usize) -> String {
    if n == 1 { format!("{title}.md") } else { format!("{title} {n}.md") }
}

impl Notes {
    /// Newest first.
    pub fn list(&self) -> Result<Vec<Note>, String> {
        let mut notes: Vec<Note> = files::list(&self.folder)?
            .into_iter()
            .map(|file| {
                let mut head = vec![];
                if is_unnamed(&file.name) {
                    let _ = std::fs::File::open(&file.path).and_then(|f| f.take(4096).read_to_end(&mut head));
                }
                Note { title: title(&file.name, &String::from_utf8_lossy(&head)), id: file.name, modified: file.modified }
            })
            .collect();
        notes.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| fold(&a.title).cmp(&fold(&b.title))));
        Ok(notes)
    }

    /// Every word must be in the title, where letters may be skipped, or as it is in the text. Notes with every
    /// word in the title come first, then those with some, and within each the better matches.
    pub fn search(&self, query: &str) -> Result<Vec<Note>, String> {
        let query = fold(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<(i64, Note)> = vec![];
        for note in self.list()? {
            let title = fold(&note.title);
            let (mut missing, mut score) = (vec![], 0);
            for word in &words {
                match tier_match(word, &title) {
                    Some(hit) => score += hit.score(),
                    None => missing.push(*word),
                }
            }
            if !missing.is_empty() {
                let Ok(text) = self.read(&note.id).map(|t| fold(&t)) else { continue };
                if missing.iter().any(|w| !text.contains(w)) {
                    continue;
                }
            }
            let band = if missing.is_empty() { 2 } else { i64::from(missing.len() < words.len()) };
            found.push((band * 1_000_000 + score, note));
        }
        // Stable, so equal ones stay newest first.
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        Ok(found.into_iter().map(|(_, note)| note).take(200).collect())
    }

    pub fn read(&self, id: &str) -> Result<String, String> {
        files::read(&files::inside(&self.folder, id)?)
    }

    pub fn save(&self, id: &str, text: &str) -> Result<(), String> {
        let path = files::inside(&self.folder, id)?;
        std::fs::create_dir_all(&self.folder).map_err(|e| files::error("Couldn't create {}: {}", &self.folder, &e))?;
        files::save(&path, text)
    }

    pub fn create(&self, text: &str) -> Result<String, String> {
        files::create(&self.folder, |n| numbered(UNTITLED, n), text)
    }

    /// Returns the new id. A title another note has gets a number.
    pub fn rename(&self, id: &str, title: &str) -> Result<String, String> {
        let from = files::inside(&self.folder, id)?;
        let title = valid_title(title)?;
        let others: Vec<String> =
            files::list(&self.folder)?.into_iter().filter(|f| f.name != id).map(|f| fold(&f.name)).collect();
        let name = (1..).map(|n| numbered(&title, n)).find(|n| !others.contains(&fold(n))).unwrap_or_default();
        if name == id {
            return Ok(name);
        }
        let to = files::inside(&self.folder, &name)?;
        // Changing only capitals finds the note itself there.
        if to.exists() && name.to_lowercase() != id.to_lowercase() {
            return Err("There is already a file with that name.".into());
        }
        std::fs::rename(&from, &to).map_err(|e| files::error("Couldn't rename {}: {}", &from, &e))?;
        Ok(name)
    }

    /// A note as it is on another PC. The same file name is the same note there.
    pub fn put(&self, id: &str, text: &str) -> Result<(), String> {
        valid_title(stem(id))?;
        let path = files::inside(&self.folder, id)?;
        if path.exists() && self.read(id)? == text { Ok(()) } else { self.save(id, text) }
    }

    /// A note from a backup. A different note with that name stays, and this one gets a number.
    pub fn restore(&self, id: &str, text: &str) -> Result<(), String> {
        let title = valid_title(stem(id))?;
        let here: BTreeMap<String, String> = files::list(&self.folder)?.into_iter().map(|f| (fold(&f.name), f.name)).collect();
        let mut same_title = (1..).map_while(|n| here.get(&fold(&numbered(&title, n))));
        // Restoring the same backup again adds nothing.
        if same_title.any(|name| self.read(name).is_ok_and(|t| t == text)) {
            return Ok(());
        }
        files::create(&self.folder, |n| numbered(&title, n), text).map(drop)
    }

    /// Goes to the Recycle Bin.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        files::recycle(&files::inside(&self.folder, id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_from_the_first_line() {
        for (source, title) in [
            ("\n\n# **Plan** for `x`\nmore", Some("Plan for x")),
            ("---\n```js\n- [ ] Buy [milk](http://a.b)", Some("Buy milk")),
            ("> 1. _Quoted_", Some("Quoted")),
            ("snake_case and 2 * 3", Some("snake_case and 2 * 3")),
            ("#hashtag", Some("#hashtag")),
            ("é ção", Some("é ção")),
            ("12", Some("12")),
            ("#\n- \n***", None),
            ("", None),
        ] {
            assert_eq!(first_line(source).as_deref(), title, "{source}");
        }
        assert!(is_unnamed("Untitled.md") && is_unnamed("Untitled 12.md"));
        assert!(!is_unnamed("Untitled plan.md") && !is_unnamed("Untitled .md"));
    }

    #[test]
    fn title_rules() {
        assert_eq!(valid_title(" Plan.md ").unwrap(), "Plan");
        for bad in ["", " ", "a/b", "a\\b", "c:d", "nul", "COM1.txt", ".hidden", "dot.", "a\nb", ".md"] {
            assert!(valid_title(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_folder_of_notes() {
        let folder = files::test_folder();
        let notes = Notes { folder: folder.join("Notes") };
        assert_eq!(notes.list().unwrap(), []);
        let first = notes.create("# Shopping\nmilk and Pão").unwrap();
        let second = notes.create("").unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("Untitled.md", "Untitled 2.md"));
        assert_eq!(notes.search("pao shop").unwrap()[0].title, "Shopping");
        assert!(notes.search("bread").unwrap().is_empty());
        // Letters may be skipped in a title, not in the text.
        assert_eq!(notes.search("shpng").unwrap()[0].title, "Shopping");
        assert!(notes.search("mlk").unwrap().is_empty());

        let named = notes.rename(&second, "Plán").unwrap();
        assert_eq!(notes.rename(&first, "plan").unwrap(), "plan 2.md");
        assert_eq!(notes.rename(&named, "PLÁN").unwrap(), "PLÁN.md");
        notes.save("PLÁN.md", "text\r\n").unwrap();
        assert_eq!(notes.read("PLÁN.md").unwrap(), "text\r\n");
        for bad in ["../x.md", "..\\x.md", "C:x.md", "x.txt", ".md", "/etc/x.md"] {
            assert!(notes.read(bad).is_err() && notes.save(bad, "").is_err() && notes.delete(bad).is_err(), "{bad}");
        }
        notes.delete("PLÁN.md").unwrap();
        assert_eq!(notes.list().unwrap().len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
