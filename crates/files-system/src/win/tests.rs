//! Real calls that change nothing, or only their own files. Nothing here ends a session, empties the
//! Recycle Bin, closes a window or removes a program. The ones marked `ignore` touch what the person sees.

use super::*;
use crate::files::Change;
use crate::testing::temp_dir;
use std::time::Duration;

#[test]
fn watcher_reports_the_folder() {
    watches("");
}

#[test]
fn watcher_reports_subfolders() {
    // Wine never reports a change below the folder itself.
    if std::env::var_os("WINEPREFIX").is_none() {
        watches(r"\sub");
    }
}

fn watches(sub: &str) {
    let dir = temp_dir("watch");
    std::fs::create_dir(dir.join("sub")).unwrap();
    let root = dir.to_str().unwrap().to_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    let watch = watch::start(&[root.clone()], tx).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let want = format!("{root}{sub}");
    std::fs::write(format!(r"{want}\ü.txt"), "x").unwrap();
    while !matches!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Change::Folder(f) if f == want) {}
    drop(watch);
    // Its threads are gone, so nothing holds the other end.
    while rx.recv_timeout(Duration::from_secs(5)).is_ok() {}
}

#[test]
fn reads_without_changing() {
    let apps = apps::installed();
    println!("{} programs, {} from the Store", apps.len(), apps.iter().filter(|a| matches!(a.removal, Removal::Store(_))).count());
    assert!(apps.iter().filter(|a| matches!(a.removal, Removal::Command(_))).all(apps::is_installed));
    println!("roots {:?}", apps::leftover_roots());
    assert!(apps::leftover_roots().len() >= 6);
    println!("volume {:?}, bin {:?}, {} windows", audio::volume(), shell::recycle_bin_items(), shell::open_windows().len());
    assert!(!shell::is_online_only(r"C:\Windows"));
    let no_app = Installed {
        id: "user/niwcast-no-such-key".into(), name: "x".into(), publisher: String::new(), version: String::new(),
        folder: None, icon: None, bytes: None, removal: Removal::Command(String::new()),
    };
    assert!(!apps::is_installed(&no_app) && apps::uninstall(&no_app).is_err());
}

/// Moves one file of its own to the Recycle Bin, where it stays.
#[test]
#[ignore = "leaves a small file in the Recycle Bin"]
fn recycles_its_own_file() {
    let file = temp_dir("recycle").join("niwcast test, safe to delete.txt");
    std::fs::write(&file, "x").unwrap();
    let before = shell::recycle_bin_items().unwrap();
    shell::recycle(&[file.to_str().unwrap().to_owned()]).unwrap();
    assert!(!file.exists());
    assert_eq!(shell::recycle_bin_items().unwrap(), before + 1);
    assert!(shell::recycle(&[r"C:\no\such\file".into()]).is_err());
}

#[test]
#[ignore = "replaces the clipboard"]
fn copies_a_file() {
    shell::copy_file(r"C:\Windows\win.ini").unwrap();
}

/// Sets the volume to what it is.
#[test]
#[ignore = "touches the volume"]
fn volume_round_trip() {
    let v = audio::volume().unwrap();
    if !v.muted {
        audio::set_volume(v.level).unwrap();
        assert!((audio::volume().unwrap().level - v.level).abs() < 0.02);
    }
}
