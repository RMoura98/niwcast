//! Files and folders someone marked as favorites.
//! Follows Tinycast's `Tinycast/Features/Launcher/Service/FavoritesStore.swift` (AGPL-3.0).

use super::index::Found;
use super::policy::{abbreviate, expand, is_network, same};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Favorite {
    /// `~` stands for the home folder, so it also fits another PC.
    path: String,
    is_dir: bool,
}

pub struct Favorites {
    file: PathBuf,
    home: String,
    /// The file is there but makes no sense or can't be read. It is not replaced.
    unreadable: bool,
    list: Mutex<Vec<Favorite>>,
}

impl Favorites {
    pub fn open(file: PathBuf, home: &str) -> Self {
        let (list, unreadable) = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_or((vec![], true), |l| (l, false)),
            Err(e) => (vec![], e.kind() != std::io::ErrorKind::NotFound),
        };
        Self { file, home: home.into(), unreadable, list: Mutex::new(list) }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Favorite>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// In the order they were added, without those that are gone or on a drive that isn't there.
    pub fn all(&self) -> Vec<Found> {
        let list = self.lock().clone();
        let full = list.into_iter().map(|f| Found { path: expand(&f.path, &self.home), is_dir: f.is_dir });
        full.filter(|f| usable(&f.path) && std::fs::symlink_metadata(&f.path).is_ok()).collect()
    }

    pub fn contains(&self, path: &str) -> bool {
        let path = abbreviate(path, &self.home);
        self.lock().iter().any(|f| same(&f.path, &path))
    }

    /// Returns whether it is a favorite now.
    pub fn toggle(&self, path: &str, is_dir: bool) -> Result<bool, String> {
        let path = abbreviate(path, &self.home);
        let on = !self.lock().iter().any(|f| same(&f.path, &path));
        self.put(&path, on.then_some(is_dir))?;
        Ok(on)
    }

    fn put(&self, path: &str, is_dir: Option<bool>) -> Result<(), String> {
        if self.unreadable {
            return Err("The favorite files can't be read, so nothing was changed.".into());
        }
        let mut list = self.lock();
        let mut next = list.clone();
        let at = next.iter().position(|f| same(&f.path, path));
        match (at, is_dir) {
            (Some(i), None) => drop(next.remove(i)),
            (Some(i), Some(is_dir)) => next[i].is_dir = is_dir,
            (None, Some(is_dir)) => next.push(Favorite { path: path.into(), is_dir }),
            (None, None) => return Ok(()),
        }
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        crate::store::write(&self.file, &bytes).map_err(|e| format!("The favorite wasn't saved: {e}"))?;
        *list = next;
        Ok(())
    }

    /// For backup and sync: the path, and whether it is a folder. An error if the list was lost.
    pub fn export(&self) -> Result<BTreeMap<String, bool>, String> {
        if self.unreadable {
            return Err("The favorite files on this PC can't be read, so they weren't copied.".into());
        }
        Ok(self.lock().iter().map(|f| (f.path.clone(), f.is_dir)).collect())
    }

    pub fn import(&self, path: &str, is_dir: Option<bool>) -> Result<(), String> {
        if is_dir.is_some() && !usable(&expand(path, &self.home)) {
            return Err("That favorite isn't a file on this PC.".into());
        }
        self.put(path, is_dir)
    }
}

fn usable(path: &str) -> bool {
    !is_network(path) && !path.contains('\0') && Path::new(path).is_absolute()
}

#[test]
fn favorites_round_trip() {
    let dir = crate::testing::temp_dir("favorites");
    let home = dir.to_str().unwrap();
    let file = dir.join("favorites.json");
    let a = dir.join("a.txt");
    std::fs::write(&a, "").unwrap();
    let a = a.to_str().unwrap();
    let list = Favorites::open(file.clone(), home);
    assert!(list.toggle(a, false).unwrap() && list.contains(a));
    let gone = dir.join("gone");
    list.toggle(gone.to_str().unwrap(), true).unwrap();
    assert_eq!(list.all().iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [a]);
    let again = Favorites::open(file.clone(), home);
    assert_eq!(again.export().unwrap().into_values().collect::<Vec<_>>(), [false, true]);
    assert!(again.import(r"\\server\x", Some(false)).is_err() && again.import("x", Some(false)).is_err());
    assert!(!again.toggle(a, false).unwrap() && again.all().is_empty());
    std::fs::write(&file, "{").unwrap();
    let broken = Favorites::open(file.clone(), home);
    assert!(broken.export().is_err() && broken.toggle(a, false).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"{");
}
