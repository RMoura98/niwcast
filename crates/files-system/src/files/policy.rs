//! What is indexed: the folders searched, the ignore rules, and how much each folder counts.
//! Ported from Tinycast: `Sources/FileIndexing/Model/{FileSearchPolicy,FileSearchScope,FileSearchIgnoreList}.swift`
//! (AGPL-3.0). The folder names are Windows'.

use std::path::{Path, MAIN_SEPARATOR as SEP};

/// Compiled in, not stored, so changing these reaches existing installs.
pub const DEFAULT_IGNORES: &[&str] = &[
    "node_modules", ".git", ".build", "build", "dist", "target", "DerivedData", "Pods", ".next", ".venv", ".vs",
    "__pycache__", "$RECYCLE.BIN", "System Volume Information", "~/AppData", "~/.cache", "~/.npm", "~/.nuget",
    "~/.cargo", "~/.rustup", "~/.gradle", "~/.vscode/extensions", "**/.claude/worktrees", "**/.codex/worktrees",
    "**/.cursor/worktrees", "**/.gemini/worktrees", "**/.windsurf/worktrees", "**/.local/share/opencode/worktree",
    "**/conductor/workspaces",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub roots: Vec<String>,
    pub home: String,
    pub include_hidden: bool,
    ignore: Ignore,
    patterns: Vec<String>,
}

impl Policy {
    /// `scopes` and `ignores` are the settings' text, separated by `;`.
    pub fn new(scopes: &str, ignores: &str, include_hidden: bool, home: &str) -> Self {
        let home = tidy(home);
        let mut all: Vec<String> = vec![];
        for scope in split(scopes) {
            let path = expand(scope, &home);
            // A network folder can't be watched reliably, and can hang.
            let local = !is_network(&path) && Path::new(&path).is_absolute();
            if local && !all.iter().any(|p| same(p, &path)) {
                all.push(path);
            }
        }
        // A scope inside another is already covered by it.
        let roots = all.iter().filter(|p| !all.iter().any(|q| !same(p, q) && contains(q, p))).cloned().collect();
        let mut patterns: Vec<String> = DEFAULT_IGNORES.iter().map(|p| p.to_string()).collect();
        for pattern in split(ignores) {
            match pattern.strip_prefix('!') {
                Some(kept) => patterns.retain(|p| !p.eq_ignore_ascii_case(kept.trim())),
                None => patterns.push(pattern.to_owned()),
            }
        }
        Self { ignore: Ignore::new(&patterns, &home), roots, home, include_hidden, patterns }
    }

    /// Stable across runs, so a stored index can be matched to its settings.
    pub fn fingerprint(&self) -> u64 {
        let text = format!("{}\n{}\n\0{}", self.include_hidden, self.roots.join("\n"), self.patterns.join("\n"));
        text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
    }

    pub fn excludes(&self, name: &str, folder: &str, hidden: bool) -> bool {
        (!self.include_hidden && (hidden || name.starts_with('.'))) || self.ignore.excludes(name, folder)
    }

    /// 2 for someone's own files, 1 for hidden ones, 0 for the system's.
    pub fn prior(&self, path: &str) -> i8 {
        let lower = path.to_lowercase();
        let parts: Vec<&str> = lower.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
        let app_data = join(&self.home, "appdata").to_lowercase();
        const SYSTEM: &[&str] =
            &["windows", "program files", "program files (x86)", "programdata", "$recycle.bin", "windows.old", "recovery"];
        let has_drive = parts.first().is_some_and(|p| p.ends_with(':'));
        if contains(&app_data, &lower) || (has_drive && parts.get(1).is_some_and(|p| SYSTEM.contains(p))) {
            0
        } else if parts.iter().any(|p| p.starts_with('.')) {
            1
        } else {
            2
        }
    }
}

fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split([';', '\n']).map(str::trim).filter(|t| !t.is_empty() && !t.contains('\0'))
}

/// `\\server\share`, in any mix of slashes. Touching one can hang, and signs in to that server.
pub fn is_network(path: &str) -> bool {
    let slash = |b: Option<&u8>| matches!(b, Some(b'/' | b'\\'));
    slash(path.as_bytes().first()) && slash(path.as_bytes().get(1))
}

/// Native separators and no closing one, except in `C:\` and `/`.
pub fn tidy(path: &str) -> String {
    let path = if SEP == '\\' { path.replace('/', "\\") } else { path.to_owned() };
    let cut = path.trim_end_matches(SEP);
    if cut.is_empty() || (cut.len() == 2 && cut.ends_with(':')) { format!("{cut}{SEP}") } else { cut.to_owned() }
}

pub fn expand(path: &str, home: &str) -> String {
    match path.strip_prefix('~') {
        Some("") => tidy(home),
        Some(rest) if rest.starts_with(['/', '\\']) => {
            let rest = rest.trim_start_matches(['/', '\\']);
            if rest.is_empty() { tidy(home) } else { tidy(&join(home, rest)) }
        }
        _ => tidy(path),
    }
}

pub fn abbreviate(path: &str, home: &str) -> String {
    if same(path, home) {
        "~".into()
    } else if contains(home, path) {
        format!("~{}", &path[home.trim_end_matches(SEP).len()..])
    } else {
        path.to_owned()
    }
}

pub fn join(folder: &str, name: &str) -> String {
    if folder.ends_with(SEP) { format!("{folder}{name}") } else { format!("{folder}{SEP}{name}") }
}

/// Windows doesn't tell upper and lower case apart.
pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Whether `path` is `root` or lies inside it.
pub fn contains(root: &str, path: &str) -> bool {
    let root = root.trim_end_matches(SEP);
    path.get(..root.len()).is_some_and(|start| same(start, root))
        && (path.len() == root.len() || path[root.len()..].starts_with(SEP))
}

/// Like .gitignore: a plain pattern matches a name anywhere, one with `/` the whole path.
#[derive(Clone, Debug, PartialEq)]
struct Ignore {
    names: Vec<String>,
    name_globs: Vec<Vec<char>>,
    paths: Vec<PathGlob>,
}

#[derive(Clone, Debug, PartialEq)]
struct PathGlob {
    glob: Vec<char>,
    /// The last part, when it has no wildcard. Comparing it first avoids building most paths.
    last: Option<String>,
}

fn normal(text: &str) -> String {
    text.to_lowercase().replace('\\', "/")
}

impl Ignore {
    fn new(patterns: &[String], home: &str) -> Self {
        let mut list = Self { names: vec![], name_globs: vec![], paths: vec![] };
        for pattern in patterns {
            let wild = |p: &str| p.contains(['*', '?', '[']);
            let text = normal(pattern);
            if text.contains('/') {
                let text = match text.strip_prefix("~/") {
                    // Brackets in a user name are not a wildcard.
                    Some(rest) => format!("{}/{rest}", normal(home).replace('[', "[[]")),
                    None => text,
                };
                let text = text.trim_end_matches('/');
                let last = text.rsplit('/').next().filter(|l| !wild(l) && !text.replace("[[]", "").contains('['));
                list.paths.push(PathGlob { glob: text.chars().collect(), last: last.map(str::to_owned) });
            } else if wild(&text) {
                list.name_globs.push(text.chars().collect());
            } else {
                list.names.push(text);
            }
        }
        list
    }

    fn excludes(&self, name: &str, folder: &str) -> bool {
        let name = name.to_lowercase();
        if self.names.contains(&name) {
            return true;
        }
        if !self.name_globs.is_empty() {
            let chars: Vec<char> = name.chars().collect();
            if self.name_globs.iter().any(|g| glob(g, &chars)) {
                return true;
            }
        }
        let mut path = None;
        self.paths.iter().filter(|p| p.last.as_ref().is_none_or(|l| *l == name)).any(|p| {
            let path = path.get_or_insert_with(|| normal(&join(folder, &name)).chars().collect::<Vec<_>>());
            glob(&p.glob, path)
        })
    }
}

/// `*`, `?` and `[a-z]`. `*` crosses folders. Runs in pattern times text at worst.
fn glob(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star = None;
    while t < text.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, t));
            p += 1;
            continue;
        }
        if let Some(next) = one(pattern, p, text[t]) {
            p = next;
            t += 1;
            continue;
        }
        match &mut star {
            Some((at, from)) => {
                *from += 1;
                (p, t) = (*at + 1, *from);
            }
            None => return false,
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// Matches one character and returns where the pattern goes on.
fn one(pattern: &[char], p: usize, c: char) -> Option<usize> {
    match pattern.get(p)? {
        '?' => Some(p + 1),
        '[' => {
            // The first character may be `]` itself.
            let Some(len) = pattern[p + 1..].iter().skip(1).position(|c| *c == ']') else {
                return (c == '[').then_some(p + 1);
            };
            let set = &pattern[p + 1..p + 2 + len];
            let (negated, set) = match set {
                ['!' | '^', rest @ ..] if !rest.is_empty() => (true, rest),
                _ => (false, set),
            };
            let mut found = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == '-' {
                    found |= (set[i]..=set[i + 2]).contains(&c);
                    i += 3;
                } else {
                    found |= set[i] == c;
                    i += 1;
                }
            }
            (found != negated).then_some(p + 3 + len)
        }
        x => (*x == c).then_some(p + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        glob(&pattern.chars().collect::<Vec<_>>(), &text.chars().collect::<Vec<_>>())
    }

    #[test]
    fn globs() {
        assert!(matches("*.tmp", "a.tmp") && !matches("*.tmp", "a.tmpx"));
        assert!(matches("a?c", "abc") && !matches("a?c", "ac"));
        assert!(matches("**/[ck]ache/**", "/x/kache/y/z") && !matches("**/[!c]ache", "/x/cache"));
        assert!(matches("x[a-c]", "xb") && !matches("x[a-c]", "xd"));
        assert!(matches("a[", "a[") && matches("[[]x]", "[x]"));
        assert!(matches("*", "") && matches("", "") && !matches("", "a"));
        assert!(!matches(&"*a".repeat(30), &"a".repeat(25)));
    }

    #[test]
    fn ignore_rules() {
        let home = tidy("/home/me [x]");
        let p = Policy::new("~", "*.bak; ~/Movies ;!build", false, &home);
        assert!(p.excludes("Node_Modules", &home, false));
        assert!(p.excludes("x.BAK", &home, false));
        assert!(p.excludes("movies", &home, false));
        assert!(!p.excludes("movies", &join(&home, "a"), false));
        assert!(p.excludes("AppData", &home, false));
        assert!(!p.excludes("build", &home, false));
        assert!(p.excludes(".env", &home, false) && p.excludes("a", &home, true));
        let all = Policy::new("~", "", true, &home);
        assert!(!all.excludes(".env", &home, true));
        assert!(all.excludes("worktrees", &join(&home, ".claude"), false));
        assert_ne!(all.fingerprint(), p.fingerprint());
    }

    #[test]
    fn scopes_fold_into_their_parents() {
        let drive = if cfg!(windows) { "D:" } else { "" };
        let home = tidy(&format!("{drive}/home/me"));
        let p = Policy::new(&format!("~/docs;~;~/docs2;{drive}/srv;relative;{drive}/srv/;//server/x"), "", false, &home);
        assert_eq!(p.roots, [home.clone(), tidy(&format!("{drive}/srv"))]);
        assert_eq!(abbreviate(&join(&home, "a"), &home), format!("~{SEP}a"));
        assert_eq!(abbreviate(&format!("{home}2"), &home), format!("{home}2"));
        assert!(!contains(&home, &format!("{home}2")));
    }

    #[test]
    fn priors() {
        let home = tidy(r"C:/Users/me");
        let p = Policy::new("~", "", true, &home);
        assert_eq!(p.prior(&join(&home, "Documents")), 2);
        assert_eq!(p.prior(&join(&home, ".ssh")), 1);
        assert_eq!(p.prior(&join(&home, "AppData")), 0);
        assert_eq!(p.prior(r"C:\Program Files\x"), 0);
        assert_eq!(p.prior(r"D:\Work"), 2);
    }
}
