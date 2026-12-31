//! Snippets are Markdown files with a small header, in one folder.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Snippets/Model/{SnippetMarkdownSerializer,SnippetRepository}.swift
use crate::{files, fold, template::Source};
use niwcast_feature::{lang, tr};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub name: String,
    pub text: String,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub show_confirmation: bool,
    #[serde(default)]
    pub pinned: bool,
}

fn yes() -> bool {
    true
}

/// `id` is the file name. `revision` changes with the file, so an edit made elsewhere is not overwritten.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    pub id: String,
    pub revision: String,
    #[serde(flatten)]
    pub snippet: Snippet,
}

impl Stored {
    pub fn source(&self) -> Source<'_> {
        let s = &self.snippet;
        Source { id: &self.id, name: &s.name, keyword: s.keyword.as_deref(), text: &s.text, enabled: s.enabled }
    }
    /// Safe in a command id whatever the file is called, and the same as long as the file name is.
    pub fn command(&self) -> String {
        format!("snippet.{:016x}", hash(&self.id))
    }
}

/// FNV-1a.
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn revision(content: &str) -> String {
    format!("{}:{:x}", content.len(), hash(content))
}

pub fn parse(content: &str, file: &str) -> Result<Snippet, String> {
    let mut snippet = Snippet {
        name: default_name(file),
        text: content.into(),
        keyword: None,
        enabled: true,
        show_confirmation: false,
        pinned: false,
    };
    // Notepad may add a byte order mark.
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut lines = content.split_inclusive('\n');
    let trim = |line: &'_ str| line.trim_end_matches('\n').trim_end_matches('\r').to_owned();
    let Some(first) = lines.next().filter(|l| trim(l) == "---") else { return Ok(snippet) };

    let mut at = first.len();
    let mut seen = vec![];
    for (i, raw) in lines.enumerate() {
        at += raw.len();
        let line = trim(raw);
        if line == "---" {
            snippet.text = content[at..].into();
            return Ok(snippet);
        }
        if line.trim().is_empty() {
            continue;
        }
        let fail = |why: &str| tr!("Line {0}: {1}", i + 2, lang::tr(why));
        let (key, value) = line.split_once(':').ok_or_else(|| fail("expected a name and a value separated by ':'."))?;
        let (key, value) = (key.trim().to_lowercase(), value.trim());
        if seen.contains(&key) {
            return Err(fail(&tr!("'{0}' is there twice.", key)));
        }
        let flag = || match value {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(fail("use true or false.")),
        };
        match key.as_str() {
            "name" => {
                let name = unquote(value).map_err(fail)?;
                if !name.trim().is_empty() {
                    snippet.name = name;
                }
            }
            "keyword" => snippet.keyword = Some(unquote(value).map_err(fail)?),
            "enabled" => snippet.enabled = flag()?,
            "show_confirmation" => snippet.show_confirmation = flag()?,
            "pinned" => snippet.pinned = flag()?,
            _ => return Err(fail(&tr!("'{0}' isn't a snippet setting.", key))),
        }
        seen.push(key);
    }
    Err("The header has no closing '---' line.".into())
}

fn unquote(value: &str) -> Result<String, &'static str> {
    let mut chars = value.strip_prefix('"').ok_or("text values need double quotes.")?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' if chars.as_str().trim().is_empty() => return Ok(out),
            '"' => return Err("there is text after the closing quote."),
            '\\' => out.push(match chars.next() {
                Some(c @ ('\\' | '"')) => c,
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                _ => return Err("unknown escape after '\\'."),
            }),
            _ => out.push(c),
        }
    }
    Err("the closing quote is missing.")
}

fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => out += "\\\\",
            '"' => out += "\\\"",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            _ => out.push(c),
        }
    }
    out + "\""
}

pub fn serialize(s: &Snippet) -> String {
    let mut out = format!("---\nname: {}\n", quote(&s.name));
    if let Some(keyword) = &s.keyword {
        out += &format!("keyword: {}\n", quote(keyword));
    }
    out += &format!("enabled: {}\nshow_confirmation: {}\n", s.enabled, s.show_confirmation);
    if s.pinned {
        out += "pinned: true\n";
    }
    out + "---\n" + &s.text
}

fn default_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let words: Vec<String> = stem
        .split(['-', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + chars.as_str())
        })
        .collect();
    words.join(" ")
}

fn slug(name: &str) -> String {
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let slug: String = words.join("-").chars().take(80).collect();
    match slug.trim_end_matches('-') {
        "" => "snippet".into(),
        // Windows keeps some names, such as `con`, for itself.
        s if crate::notes::is_reserved(s) => format!("{s}-snippet"),
        s => s.into(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    pub folder: PathBuf,
    /// Pinned ones first, then by name.
    pub snippets: Vec<Stored>,
    /// Files that couldn't be read, with the reason.
    pub problems: Vec<String>,
}

impl Library {
    pub fn load(folder: PathBuf) -> Result<Self, String> {
        let mut library = Self { folder, ..Self::default() };
        for file in files::list(&library.folder)? {
            let read = files::read(&file.path)
                .and_then(|content| Ok((parse(&content, &file.name).map_err(|e| format!("{}: {e}", file.name))?, content)));
            match read {
                Ok((snippet, content)) => {
                    library.snippets.push(Stored { id: file.name, revision: revision(&content), snippet })
                }
                Err(problem) => library.problems.push(problem),
            }
        }
        library.sort();
        library.problems.sort();
        Ok(library)
    }

    fn sort(&mut self) {
        self.snippets.sort_by_cached_key(|s| (!s.snippet.pinned, fold(&s.snippet.name), s.id.clone()));
    }

    pub fn get(&self, id: &str) -> Result<&Stored, String> {
        self.snippets.iter().find(|s| s.id == id).ok_or_else(|| "That snippet no longer exists.".into())
    }

    /// Fails if the file was changed by another program since `expected`.
    fn check(&self, id: &str, expected: &str) -> Result<PathBuf, String> {
        let path = files::inside(&self.folder, id)?;
        if !path.exists() {
            return Err("That snippet's file no longer exists.".into());
        }
        if revision(&files::read(&path)?) != expected {
            return Err("That snippet was changed in another program. Open it again to see the new version.".into());
        }
        Ok(path)
    }

    /// Creates a snippet, or changes the one named by `at` (id and revision).
    pub fn save(&mut self, mut snippet: Snippet, at: Option<(&str, &str)>) -> Result<Stored, String> {
        snippet.name = snippet.name.trim().into();
        if snippet.name.is_empty() {
            return Err("Give the snippet a name.".into());
        }
        snippet.keyword = snippet.keyword.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
        let content = serialize(&snippet);
        let id = match at {
            Some((id, expected)) => {
                files::save(&self.check(id, expected)?, &content)?;
                self.snippets.retain(|s| s.id != id);
                id.to_owned()
            }
            None => {
                let slug = slug(&snippet.name);
                let name = |n| if n == 1 { format!("{slug}.md") } else { format!("{slug}-{n}.md") };
                files::create(&self.folder, name, &content)?
            }
        };
        let stored = Stored { id, revision: revision(&content), snippet };
        self.snippets.push(stored.clone());
        self.sort();
        Ok(stored)
    }

    /// A snippet file as it is on another PC.
    pub fn put(&mut self, id: &str, snippet: Snippet) -> Result<(), String> {
        let path = files::inside(&self.folder, id)?;
        if crate::notes::is_reserved(id) {
            return Err("Windows doesn't allow that file name.".into());
        }
        let content = serialize(&snippet);
        if !path.exists() || files::read(&path)? != content {
            std::fs::create_dir_all(&self.folder).map_err(|e| files::error("Couldn't create {}: {}", &self.folder, &e))?;
            files::save(&path, &content)?;
        }
        self.snippets.retain(|s| !s.id.eq_ignore_ascii_case(id));
        self.snippets.push(Stored { id: id.into(), revision: revision(&content), snippet });
        self.sort();
        Ok(())
    }

    /// A snippet from a backup. A different one with that file name stays, and this one gets another name.
    pub fn restore(&mut self, id: &str, snippet: Snippet) -> Result<(), String> {
        let taken = files::inside(&self.folder, id)?.exists();
        if taken || self.has(&snippet) { self.import(vec![snippet]).map(drop) } else { self.put(id, snippet) }
    }

    fn has(&self, s: &Snippet) -> bool {
        self.snippets.iter().any(|o| (&o.snippet.name, &o.snippet.text, &o.snippet.keyword) == (&s.name, &s.text, &s.keyword))
    }

    /// Goes to the Recycle Bin.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        files::recycle(&files::inside(&self.folder, id)?)?;
        self.snippets.retain(|s| s.id != id);
        Ok(())
    }

    /// Adds snippets from another program. Ones already here are skipped. Returns how many were added.
    pub fn import(&mut self, snippets: Vec<Snippet>) -> Result<usize, String> {
        let mut added = 0;
        for mut s in snippets {
            s.name = s.name.trim().into();
            s.keyword = s.keyword.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
            if s.name.is_empty() || self.has(&s) {
                continue;
            }
            self.save(s, None)?;
            added += 1;
        }
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(name: &str, text: &str) -> Snippet {
        serde_json::from_value(serde_json::json!({ "name": name, "text": text })).unwrap()
    }

    #[test]
    fn round_trip() {
        let s = Snippet {
            keyword: Some("!\"\\\t".into()),
            enabled: false,
            pinned: true,
            show_confirmation: true,
            ..snippet("Line\nbreak", "\n---\n\r\n body \n")
        };
        assert_eq!(parse(&serialize(&s), "x.md").unwrap(), s);
        assert_eq!(serialize(&snippet("A", "b")), "---\nname: \"A\"\nenabled: true\nshow_confirmation: false\n---\nb");
    }

    #[test]
    fn reading_files_made_by_hand() {
        assert_eq!(parse("just text", "my-first note.md").unwrap(), snippet("My First Note", "just text"));
        let s = parse("\u{feff}---\r\nKeyword: \"!k\"\r\n---\r\nbody\r\n", "a.md").unwrap();
        assert_eq!((s.text.as_str(), s.keyword.as_deref(), s.name.as_str()), ("body\r\n", Some("!k"), "A"));
        for bad in [
            "---\nname: \"a\"", "---\nname: a\n---\n", "---\nenabled: yes\n---\n", "---\nname: \"a\"\nname: \"b\"\n---\n",
            "---\ncolor: \"a\"\n---\n", "---\nname: \"a\" b\n---\n", "---\nname: \"\\x\"\n---\n", "---\nname\n---\n",
        ] {
            assert!(parse(bad, "a.md").is_err(), "{bad}");
        }
    }

    #[test]
    fn library() {
        let folder = files::test_folder();
        let mut library = Library::load(folder.join("new")).unwrap();
        let a = library.save(snippet(" Hello, World ", "1"), None).unwrap();
        let b = library.save(snippet("hello world", "2"), None).unwrap();
        assert_eq!((a.id.as_str(), b.id.as_str()), ("hello-world.md", "hello-world-2.md"));
        assert_eq!(library.save(snippet("CON", ""), None).unwrap().id, "con-snippet.md");
        assert!(library.save(snippet(" ", ""), None).is_err());

        // Another program changes the file.
        std::fs::write(library.folder.join(&a.id), "changed").unwrap();
        assert!(library.save(snippet("Hello", "3"), Some((&a.id, &a.revision))).unwrap_err().contains("another program"));
        let mut library = Library::load(folder.join("new")).unwrap();
        let a = library.get("hello-world.md").unwrap().clone();
        let pinned = Snippet { pinned: true, ..snippet("Zed", "3") };
        library.save(pinned, Some((&a.id, &a.revision))).unwrap();
        assert_eq!(library.snippets[0].snippet.name, "Zed");

        assert!(library.save(snippet("x", ""), Some(("../x.md", ""))).is_err());
        library.delete(&b.id).unwrap();
        assert!(library.delete(&b.id).is_err());
        std::fs::write(library.folder.join("broken.md"), "---\nnope").unwrap();
        let mut library = Library::load(folder.join("new")).unwrap();
        assert_eq!((library.snippets.len(), library.problems.len()), (2, 1));

        library.restore("hello-world.md", snippet("Zed", "3")).unwrap();
        assert_eq!(library.snippets.len(), 2);
        library.restore("hello-world.md", snippet("Zed", "from the backup")).unwrap();
        library.restore("other.md", snippet("Other", "o")).unwrap();
        assert_eq!(library.get("hello-world.md").unwrap().snippet.text, "3");
        assert_eq!(library.get("zed.md").unwrap().snippet.text, "from the backup");
        assert!(library.get("other.md").is_ok());

        assert_eq!(library.import(vec![snippet("New", "n"), snippet("New", "n"), snippet("Zed", "3"), snippet("", "")]).unwrap(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
