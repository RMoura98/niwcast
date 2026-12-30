//! Watches the clipboard until Enter is pressed. Uses a throwaway history folder, and prints
//! what kind of thing was copied and from where, never the content.

use niwcast_windows::{ClipFilter, ClipboardHistory};

fn main() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("niwcast-clipboard-test-{}", std::process::id()));
    let history = ClipboardHistory::open(&dir)?;
    let seen = history.clone();
    let watcher = history.watch(move || {
        if let Some(i) = seen.search("", ClipFilter::All).first() {
            println!("recorded {:?} {:?} length {} from {:?}", i.kind, i.form, i.text.chars().count(), i.source_app);
        }
    })?;
    println!("Copy some text, a file and a screenshot. A password manager's copy must NOT appear.");
    println!("Press Enter to stop.");
    let _ = std::io::stdin().read_line(&mut String::new());
    drop(watcher);
    println!("{} entries recorded; deleting them", history.search("", ClipFilter::All).len());
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())
}
