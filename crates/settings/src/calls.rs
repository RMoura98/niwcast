//! What the pages can ask for. Arguments come from a web page, so each one is checked here.
use crate::{
    backup::{self, Store},
    chord::Binding,
    library::{SETTINGS, SHORTCUTS},
    links, lock, now_ms,
    raycast,
    shell::{Area, InstalledApp},
    sync,
    system::Pick,
    Inner, PendingLink, AREA,
};
use niwcast_feature::{json, Control, Result, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path, sync::{atomic::Ordering, Arc}};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BACKUP: (&str, &str) = ("Niwcast backup", "niwcast");
const RAYCAST: (&str, &str) = ("Raycast export", "rayconfig");
const MAX_RAYCAST: u64 = 1024 * 1024 * 1024;

fn text<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args[name].as_str().ok_or_else(|| format!("Missing {name}."))
}
fn flag(args: &Value, name: &str) -> Result<bool> {
    args[name].as_bool().ok_or_else(|| format!("Missing {name}."))
}
fn choices(args: &Value) -> Result<BTreeSet<String>> {
    let list = args["categories"].as_array().ok_or("Missing categories.")?;
    Ok(list.iter().filter_map(|v| v.as_str().map(String::from)).collect())
}
fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl Inner {
    pub(crate) fn call(self: &Arc<Self>, method: &str, args: &Value) -> Result<Value> {
        match method {
            "state" => return Ok(self.state()),
            // For other areas: the key caps of these commands, or null.
            "shortcuts" => {
                let keys: Vec<String> = serde_json::from_value(args["commands"].clone()).map_err(|e| e.to_string())?;
                let window = crate::Settings(self.clone());
                return Ok(json!(keys.iter().map(|k| window.shortcut(k)).collect::<Vec<_>>()));
            }
            "apps" => return serde_json::to_value(self.shell.apps()).map_err(|e| e.to_string()),
            "setField" => {
                let _one = lock(&self.changing);
                self.save_field(text(args, "area")?, text(args, "key")?, &args["value"])?;
            }
            "setSecret" => {
                let (area, key) = (text(args, "area")?, text(args, "key")?);
                let schema = self.shell.areas().into_iter().find(|a| a.id == area).map(|a| a.schema);
                let known = schema.is_some_and(|s| s.iter().any(|f| f.key == key && f.control == Control::Secret));
                if !known {
                    return Err("That setting isn't available.".into());
                }
                self.shell.set_secret(area, key, args["value"].as_str().map(str::trim).filter(|v| !v.is_empty()))?;
            }
            "pickFolder" => {
                let (area, key) = (text(args, "area")?, text(args, "key")?);
                let Some(folder) = self.system.pick(Pick::Folder)? else { return Ok(Value::Null) };
                let _one = lock(&self.changing);
                self.save_field(area, key, &json!(folder.to_string_lossy()))?;
            }
            "record" => self.record(flag(args, "on")?),
            "setShortcut" => {
                // While paused, a clash with another program can't be seen.
                self.record(false);
                return self.set_shortcut(text(args, "command")?, args["text"].as_str());
            }
            "setAlias" | "setHidden" => {
                let command = text(args, "command")?;
                if self.title(command).is_none() {
                    return Err("That command isn't available.".into());
                }
                let (kind, value) = match method {
                    "setAlias" => ("alias", args["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| json!(t))),
                    _ => ("hidden", flag(args, "on")?.then(|| json!(true))),
                };
                self.import(SHORTCUTS, &format!("{kind}/{command}"), value.as_ref())?;
            }
            "setHyper" => self.import(SHORTCUTS, "hyper", Some(args))?,
            "setLaunchAtLogin" => self.system.set_launch_at_login(flag(args, "on")?)?,
            // Sets the keys up again, such as after another program took them.
            "restartHyper" => {
                *lock(&self.plan) = crate::Plan::default();
                self.apply();
            }
            "quitRaycast" => return Ok(json!(self.system.quit_raycast()?)),
            // Which of a setting's folders are gone. Only what the setting holds is looked at.
            "missing" => {
                let (area, key) = (text(args, "area")?, text(args, "key")?);
                let known = self.shell.areas().into_iter().find(|a| a.id == area).ok_or("That setting isn't available.")?;
                let list = known.settings[key].as_str().unwrap_or_default().to_string();
                let gone = |path: &&str| {
                    let home = std::env::var("USERPROFILE").unwrap_or_default();
                    let full = path.strip_prefix('~').map_or(path.to_string(), |rest| format!("{home}{rest}"));
                    !Path::new(&full).exists()
                };
                return Ok(json!(list.split(';').map(str::trim).filter(|p| !p.is_empty()).filter(gone).collect::<Vec<_>>()));
            }
            "renameThisPc" => {
                let name: String = text(args, "name")?.trim().chars().take(60).collect();
                self.change_local(|l| l.sync.name = name)?;
                self.ask_for_sync();
            }
            "removePc" => {
                let _one = lock(&self.syncing);
                let choice = lock(&self.local).sync.clone();
                self.syncer(&choice).remove_device(text(args, "id")?)?;
            }
            "resetRanking" => self.shell.reset_ranking()?,
            "copyLink" => {
                self.copy_link(text(args, "command")?)?;
                return Ok(Value::Null);
            }
            // For quicklinks, whose own `niwcast://` addresses open here instead of going through Windows.
            "openOwnLink" => return self.open_link(text(args, "url")?, true).map(|()| Value::Null),
            "removeLink" => {
                let key = text(args, "key")?;
                self.change_local(|l| {
                    l.allowed_links.remove(key);
                })?;
            }
            "welcome" => self.show_welcome(),
            "showSettings" => self.show_settings(args["tab"].as_str().unwrap_or("general")),
            "finishWelcome" => {
                self.change_local(|l| l.onboarded = true)?;
                self.host.close_window("welcome");
                self.shell.show_panel("");
            }
            "welcomeSeen" => self.change_local(|l| l.onboarded = true)?,
            "exportBackup" => return self.export_backup(&choices(args)?),
            "chooseBackup" => return self.choose_backup(),
            "importBackup" => return self.import_backup(&choices(args)?, args["confirmed"] == true),
            "chooseRaycast" => {
                let Some(path) = self.system.pick(Pick::Open(RAYCAST.0, RAYCAST.1))? else { return Ok(Value::Null) };
                let mut start = [0u8; 8];
                let read = std::fs::File::open(&path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut start));
                let valid = read.is_ok() && raycast::is_export(&start);
                let answer = json!({ "name": file_name(&path), "valid": valid });
                lock(&self.page).raycast = valid.then_some(path);
                return Ok(answer);
            }
            "importRaycast" => return self.import_raycast(text(args, "passphrase")?, &choices(args)?, args["reading"].as_str()),
            "chooseSyncFolder" => {
                let Some(folder) = self.system.pick(Pick::Folder)? else { return Ok(Value::Null) };
                self.set_sync_folder(folder.to_string_lossy().into_owned())?;
            }
            "useCloudFolder" => {
                let folder = self.system.cloud_folder().ok_or("OneDrive isn't set up on this PC.")?;
                self.set_sync_folder(folder.to_string_lossy().into_owned())?;
            }
            "setSync" => {
                let on = flag(args, "on")?;
                if on && lock(&self.local).sync.folder.is_empty() {
                    return Err("Choose a folder first.".into());
                }
                let _one = lock(&self.syncing);
                self.change_local(|l| l.sync.enabled = on)?;
                if !on {
                    // Both this PC's data and the folder stay as they are. Turning it on again merges.
                    sync::forget(&self.host.data_dir());
                }
                self.ask_for_sync();
            }
            "setSyncCategory" => {
                let (id, on) = (text(args, "id")?, flag(args, "on")?);
                let source = self.sources().into_iter().find(|s| s.id == id && s.sync);
                let source = source.ok_or("That can't be synced.")?;
                self.change_local(|l| {
                    let list = if source.sensitive { &mut l.sync.opted_in } else { &mut l.sync.off };
                    if on == source.sensitive { list.insert(source.id) } else { list.remove(&source.id) };
                })?;
                self.ask_for_sync();
            }
            "syncNow" => self.ask_for_sync(),
            "deleteSyncData" => {
                let _one = lock(&self.syncing);
                let folder = lock(&self.local).sync.folder.clone();
                self.change_local(|l| l.sync.enabled = false)?;
                sync::forget(&self.host.data_dir());
                sync::delete_data(Path::new(&folder))?;
            }
            "link" => {
                let link = lock(&self.page).link.clone();
                return Ok(link.map_or(Value::Null, |l| {
                    json!({ "id": l.id, "title": self.title(&l.key), "symbol": self.symbol(&l.key), "text": links::summary(&l.input) })
                }));
            }
            "answerLink" => {
                // Only the link that was on screen when the button was pressed.
                let link = lock(&self.page).link.take_if(|l| args["id"].as_u64() == Some(l.id));
                let Some(PendingLink { key, input, .. }) = link else { return Err("That link is gone.".into()) };
                let answer = args["answer"].as_str();
                self.host.close_window(crate::LINK_WINDOW);
                if answer == Some("always") {
                    self.change_local(|l| {
                        l.allowed_links.insert(links::consent_key(&key, &input));
                    })?;
                }
                if matches!(answer, Some("always" | "once")) {
                    if let Err(e) = self.run_link(&key, &input) {
                        self.host.toast(&e);
                    }
                }
            }
            "checkUpdates" if self.source.is_none() => return Err(crate::NO_UPDATES.into()),
            "checkUpdates" => self.check_updates(false),
            "downloadUpdate" => self.download_update()?,
            "cancelUpdate" => self.cancel_update(),
            "installUpdate" => self.install_update()?,
            "setAutoUpdates" => {
                let on = flag(args, "on")?;
                self.change_prefs(|p| p.checks_for_updates = on)?;
            }
            "setLanguage" => {
                let language = text(args, "language")?;
                if language != "system" && !crate::prefs::LANGUAGES.contains(&language) {
                    return Err("Unknown language.".into());
                }
                self.change_prefs(|p| p.language = language.into())?;
            }
            "runCommand" => {
                let command = text(args, "command")?;
                if self.title(command).is_none() {
                    return Err("That command isn't available.".into());
                }
                self.shell.run(command, "")?;
            }
            "addToList" => return self.add_to_list(text(args, "area")?, text(args, "key")?, text(args, "kind")?),
            "items" => {
                let (area, collection) = (text(args, "area")?, text(args, "collection")?);
                return serde_json::to_value(self.shell.export(area, collection)?).map_err(|e| e.to_string());
            }
            "setItem" => self.set_item(text(args, "area")?, text(args, "collection")?, text(args, "key")?, args["on"].as_bool())?,
            "rows" => return serde_json::to_value(self.shell.rows(text(args, "area")?, text(args, "view")?)?).map_err(|e| e.to_string()),
            "actOnRow" => self.shell.act(text(args, "area")?, text(args, "id")?, text(args, "action")?)?,
            "showView" => self.shell.show_view(text(args, "area")?, text(args, "view")?),
            "fallbacks" => return serde_json::to_value(self.shell.fallbacks()).map_err(|e| e.to_string()),
            "setFallbacks" => {
                let list = |name: &str| serde_json::from_value::<Vec<String>>(args[name].clone()).map_err(|_| format!("Missing {name}."));
                self.shell.set_fallbacks(list("order")?, list("off")?)?;
            }
            "clearClipboard" => self.shell.clear_clipboard()?,
            "openPrivacy" => self.system.open_privacy(text(args, "page")?)?,
            "revealSettingsFile" => {
                let folder = std::env::var_os("APPDATA").ok_or("The settings file can't be found.")?;
                self.system.reveal(&Path::new(&folder).join("app.niwcast.launcher").join("settings.json"))?;
            }
            "website" => self.host.open_url("https://rmoura98.github.io/niwcast-website/")?,
            "openSource" => self.host.open_url("https://github.com/abue-ammar/tinycast")?,
            "sponsor" => self.host.open_url("https://github.com/sponsors/RMoura98")?,
            _ => return Err(format!("Unknown call {method}.")),
        }
        Ok(Value::Null)
    }

    /// Everything the settings pages show.
    fn state(&self) -> Value {
        // Another program may have let go of the keys since.
        if !lock(&self.failures).is_empty() && !self.paused.load(Ordering::SeqCst) {
            self.apply();
        }
        let prefs = lock(&self.prefs).clone();
        let local = lock(&self.local).clone();
        let hyper = prefs.hyper().map(|h| h.mods);
        let failures = lock(&self.failures).clone();
        let shortcuts: serde_json::Map<String, Value> = self
            .all_shortcuts()
            .into_iter()
            .map(|(command, text)| {
                let caps = Binding::parse(&text, prefs.hyper_mods()).map_or(vec![text.clone()], |b| b.caps(hyper));
                let mut shown = json!({ "text": text, "caps": caps, "problem": failures.get(&command) });
                if command == crate::PANEL && self.standing_in.load(Ordering::SeqCst) {
                    // What opens the panel right now.
                    shown["now"] = json!(Binding::parse(crate::STAND_IN, prefs.hyper_mods()).map_or(vec![], |b| b.caps(hyper)));
                }
                (command, shown)
            })
            .collect();
        let mut areas = self.shell.areas();
        areas.push(Area { id: AREA.into(), title: "Settings".into(), commands: crate::commands(), ..Area::default() });
        let areas: Vec<Value> = areas
            .iter()
            .map(|area| {
                let mut value = serde_json::to_value(area).unwrap_or_default();
                // Which keys are saved, never what they are.
                let secrets: Vec<&str> = area
                    .schema
                    .iter()
                    .filter(|f| f.control == Control::Secret && self.shell.has_secret(&area.id, &f.key))
                    .map(|f| f.key.as_str())
                    .collect();
                value["secrets"] = json!(secrets);
                value
            })
            .collect();
        let links: Vec<Value> = local
            .allowed_links
            .iter()
            .map(|consent| {
                let (key, input) = links::consent_parts(consent);
                json!({ "key": consent, "title": self.title(&key).unwrap_or(key), "text": links::summary(&input) })
            })
            .collect();
        let syncer = self.syncer(&local.sync);
        let sources = self.sources();
        let chosen = self.synced_sources(&local.sync);
        let update_checked = local.update_checked;
        let sync = lock(&self.sync);
        let page = lock(&self.page);
        json!({
            "tab": page.tab, "version": VERSION, "areas": areas, "shortcuts": shortcuts,
            "aliases": prefs.aliases, "hidden": prefs.hidden,
            "hyper": { "key": prefs.hyper_key, "quickPress": prefs.hyper_quick_press, "includesShift": prefs.hyper_includes_shift,
                "blocked": self.hyper_blocked.load(Ordering::SeqCst), "tools": if hyper.is_some() { self.system.key_tools() } else { vec![] } },
            "allowed": { "microphone": self.system.is_allowed("privacy-microphone"), "webcam": self.system.is_allowed("privacy-webcam") },
            "ranked": self.shell.has_ranking(), "updateChecked": (update_checked > 0).then_some(update_checked),
            "launchAtLogin": self.system.launch_at_login(), "links": links, "sources": sources,
            "raycastRunning": self.system.raycast_is_running(), "updates": self.source.is_some(),
            "update": *lock(&self.update), "autoUpdates": prefs.checks_for_updates, "installed": self.system.is_installed(),
            // The choice, and what it comes to when that is `system`.
            "language": self.language(), "shownLanguage": niwcast_feature::lang::code(),
            "sync": {
                "enabled": local.sync.enabled, "folder": local.sync.folder, "chosen": chosen, "last": sync.last,
                "cloudFolder": self.system.cloud_folder().map(|p| p.to_string_lossy().into_owned()),
                "error": sync.error, "problems": sync.outcome.problems, "counts": sync.outcome.counts,
                "devices": if local.sync.folder.is_empty() { vec![] } else { syncer.device_list() },
                "thisDevice": syncer.this_device(), "name": syncer.device_name,
            },
        })
    }

    fn set_shortcut(&self, command: &str, wanted: Option<&str>) -> Result<Value> {
        let _one = lock(&self.changing);
        if self.title(command).is_none() {
            return Err("That command isn't available.".into());
        }
        // The page may still be recording, and keys that are let go can't be tried.
        self.paused.store(false, Ordering::SeqCst);
        self.system.pause(false);
        let before = self.all_shortcuts().remove(command);
        self.store_shortcut(command, wanted)?;
        // On its own line, so the lock is let go before the shortcut is put back.
        let problem = lock(&self.failures).get(command).cloned();
        if let Some(problem) = problem {
            // Put back what worked, so a refused shortcut never costs the old one.
            self.store_shortcut(command, before.as_deref())?;
            if command == crate::PANEL && before.as_deref() != wanted && problem.contains(crate::STAND_IN) {
                // The old keys are back, so nothing stands in for these.
                let mods = lock(&self.prefs).hyper_mods();
                let keys = wanted.and_then(|t| Binding::parse(t, mods).ok()).map_or(String::new(), |b| b.to_string());
                return Err(format!("{keys} is held by another program, so it can't open Show Launcher. Choose another shortcut."));
            }
            return Err(problem);
        }
        let mods = lock(&self.prefs).hyper_mods();
        let binding = wanted.and_then(|t| Binding::parse(t, mods).ok());
        let types = matches!(binding, Some(Binding::Combo(chord)) if chord.may_type_with_altgr());
        Ok(json!({ "warning": types.then_some("On some keyboards AltGr with this key types a character. This shortcut would take its place.") }))
    }

    /// Adds a folder, or a program's file name, to a setting that holds a list with `;` between its entries.
    fn add_to_list(&self, area: &str, key: &str, kind: &str) -> Result<Value> {
        let pick = if matches!(kind, "app" | "program") { Pick::Open("Programs", "exe") } else { Pick::Folder };
        let Some(path) = self.system.pick(pick)? else { return Ok(Value::Null) };
        let new = if kind == "app" { file_name(&path) } else { path.to_string_lossy().into_owned() };
        if new.contains(';') {
            return Err("A name with a semicolon can't be added.".into());
        }
        let _one = lock(&self.changing);
        let known = self.shell.areas().into_iter().find(|a| a.id == area).ok_or("That setting isn't available.")?;
        let old = known.settings[key].as_str().unwrap_or_default().to_string();
        let mut list: Vec<&str> = old.split(';').map(str::trim).filter(|t| !t.is_empty()).collect();
        if !list.iter().any(|t| t.eq_ignore_ascii_case(&new)) {
            list.push(&new);
        }
        self.save_field(area, key, &json!(list.join("; ")))?;
        Ok(json!(new))
    }

    /// Switches one item of a feature's own list on or off, or deletes it when `on` is missing.
    fn set_item(&self, area: &str, collection: &str, key: &str, on: Option<bool>) -> Result {
        let new = match on {
            None => None,
            Some(on) => {
                let mut item = self.shell.export(area, collection)?.remove(key).ok_or("That is no longer here.")?;
                let switch = ["isEnabled", "enabled"].into_iter().find(|k| item[k].is_boolean());
                item[switch.ok_or("That can't be switched off.")?] = json!(on);
                Some(item)
            }
        };
        self.shell.import(area, collection, key, new.as_ref())?;
        self.shell.items_changed(area);
        self.ask_for_sync();
        Ok(())
    }

    fn set_sync_folder(&self, folder: String) -> Result {
        let _one = lock(&self.syncing);
        self.change_local(|l| l.sync.folder = folder)?;
        self.ask_for_sync();
        Ok(())
    }

    /// The page shows settings and shortcuts as one row, as Tinycast does.
    fn expand(&self, mut chosen: BTreeSet<String>) -> BTreeSet<String> {
        if chosen.contains(SETTINGS) {
            chosen.insert(SHORTCUTS.into());
        }
        chosen
    }

    fn export_backup(&self, chosen: &BTreeSet<String>) -> Result<Value> {
        let (bytes, count) = backup::write(self, &self.expand(chosen.clone()), VERSION, now_ms())?;
        let pick = Pick::Save(BACKUP.0, BACKUP.1, "Niwcast.niwcast".into());
        let Some(path) = self.system.pick(pick)? else { return Ok(Value::Null) };
        crate::prefs::write_file(&path, &bytes)?;
        self.host.log(&format!("backup: {count} items exported"));
        Ok(json!({ "name": file_name(&path), "count": count }))
    }

    fn choose_backup(&self) -> Result<Value> {
        let Some(path) = self.system.pick(Pick::Open(BACKUP.0, BACKUP.1))? else { return Ok(Value::Null) };
        lock(&self.page).backup = None;
        let mut answer = backup::open(&path)?.describe();
        answer["name"] = json!(file_name(&path));
        lock(&self.page).backup = Some(path);
        Ok(answer)
    }

    fn import_backup(&self, chosen: &BTreeSet<String>, confirmed: bool) -> Result<Value> {
        let path = lock(&self.page).backup.clone().ok_or("Choose a backup first.")?;
        let chosen = self.expand(chosen.clone());
        let mut file = backup::open(&path)?;
        let runs: Vec<_> = self.sources().into_iter().filter(|s| s.executable && chosen.contains(&s.id)).collect();
        let runs: Vec<Value> = runs.iter().flat_map(|s| file.peek(&s.id)).map(|(key, v)| json!(v["name"].as_str().unwrap_or(&key))).collect();
        if !runs.is_empty() && !confirmed {
            let shortcuts = if chosen.contains(SHORTCUTS) { file.peek(SHORTCUTS) } else { vec![] };
            let shortcuts: Vec<Value> = shortcuts
                .iter()
                .filter_map(|(key, chord)| {
                    let command = key.strip_prefix("shortcut/")?;
                    let title = self.title(command).unwrap_or_else(|| command.rsplit(':').next().unwrap_or_default().into());
                    Some(json!([title, chord.as_str()?]))
                })
                .collect();
            return Ok(json!({ "confirm": true, "commands": runs, "shortcuts": shortcuts }));
        }
        let report = file.apply(self, &chosen);
        self.imported("backup", &report);
        serde_json::to_value(report).map_err(|e| e.to_string())
    }

    fn imported(&self, what: &str, report: &backup::Report) {
        let count: usize = report.applied.iter().map(|(_, n)| n).sum();
        self.host.log(&format!("{what}: {count} items imported, {} notes", report.skipped.len()));
        self.host.emit("changed", json!({}));
        self.ask_for_sync();
    }

    fn import_raycast(&self, passphrase: &str, chosen: &BTreeSet<String>, reading: Option<&str>) -> Result<Value> {
        let path = lock(&self.page).raycast.clone().ok_or("Choose a Raycast export first.")?;
        if std::fs::metadata(&path).map_or(0, |m| m.len()) > MAX_RAYCAST {
            return Err("This Raycast export is too large to import.".into());
        }
        let raw = std::fs::read(&path).map_err(|e| format!("The file couldn't be opened: {e}"))?;
        let export = raycast::read(&raycast::decrypt(&raw, passphrase)?);
        drop(raw);
        let shortcuts = chosen.contains("shortcuts") && !export.hotkeys.is_empty();
        if shortcuts && reading.is_none() {
            let ways = raycast::readings(&export.hotkeys);
            if !ways.is_empty() {
                let example = |way: &&str| {
                    let shown = export.hotkeys.iter().take(4).filter_map(|h| Some([raycast_name(&h.target), h.read(way)?.to_string()]));
                    json!({ "id": way, "examples": shown.collect::<Vec<_>>() })
                };
                return Ok(json!({ "readings": ways.iter().map(example).collect::<Vec<_>>() }));
            }
        }
        let mut report = backup::Report::default();
        let (sources, apps) = (self.sources(), self.shell.apps());
        let mut unknown_programs = 0;
        for (id, title, items) in [
            ("snippets", "Snippets", &export.snippets),
            ("quicklinks", "Quicklinks", &export.quicklinks),
            ("clipboard", "Clipboard History", &export.clipboard),
        ] {
            if !chosen.contains(id) || items.is_empty() {
                continue;
            }
            let Some(source) = sources.iter().find(|s| s.id.rsplit('/').next() == Some(id)) else {
                report.skipped.push(format!("{title}: this part of Niwcast isn't available yet."));
                continue;
            };
            let (mut done, mut why) = (0, None);
            for item in items {
                // The same item always gets the same key, so importing twice adds nothing.
                let hash: String = Sha256::digest(item.to_string()).iter().take(12).map(|b| format!("{b:02x}")).collect();
                let mut item = item.clone();
                if id == "clipboard" && item["createdAt"].is_null() {
                    item["createdAt"] = json!(now_ms());
                }
                if let Some(program) = item["openWith"].as_str() {
                    // Only a program that Niwcast lists as an app, never any path the file names.
                    let path = installed(&apps, program).and_then(|a| a.path.clone());
                    unknown_programs += usize::from(path.is_none());
                    item["openWith"] = json!(path);
                }
                match self.import(&source.id, &format!("raycast-{hash}"), Some(&item)) {
                    Ok(()) => done += 1,
                    Err(e) => drop(why.get_or_insert(e)),
                }
            }
            if let Some(why) = why {
                report.skipped.push(format!("{title}: {} skipped. {why}", items.len() - done));
            }
            if done > 0 && id == "quicklinks" {
                self.turn_on(&source.id, "Enable quicklinks");
            }
            report.applied.push((title.into(), done));
        }
        if unknown_programs > 0 {
            report.skipped.push(format!("Quicklinks that open in the default app, because theirs isn't installed here: {unknown_programs}"));
        }
        if chosen.contains("clipboard") && export.pictures > 0 {
            report.skipped.push(format!("{} copied pictures: the export doesn't contain them.", export.pictures));
        }
        if chosen.contains("aliases") && !export.aliases.is_empty() {
            let mut done = 0;
            for (app, alias) in &export.aliases {
                if let Some(found) = installed(&apps, app) {
                    self.import(SHORTCUTS, &format!("alias/app:{}", found.id), Some(&json!(alias)))?;
                    done += 1;
                }
            }
            if done < export.aliases.len() {
                report.skipped.push(format!("{} aliases for apps that aren't installed here.", export.aliases.len() - done));
            }
            report.applied.push(("Aliases".into(), done));
        }
        if chosen.contains("favorites") && !export.favorites.is_empty() {
            self.import_raycast_favorites(&export.favorites, &apps, &mut report)?;
        }
        if chosen.contains("settings") {
            let mut done = 0;
            if let Some(on) = export.launch_at_login {
                self.system.set_launch_at_login(on)?;
                done += 1;
            }
            let general = self.general();
            for (label, value) in &export.settings {
                let field = general.iter().flat_map(|a| &a.schema).find(|f| f.label.eq_ignore_ascii_case(label));
                let Some(field) = field else { continue };
                // A choice holds text, so a number of seconds becomes "90".
                let value = match (&field.control, value) {
                    (Control::Choice { .. }, Value::Number(n)) => json!(n.to_string()),
                    (Control::Toggle, Value::String(mode)) => json!(mode == "compact"),
                    _ => value.clone(),
                };
                let _one = lock(&self.changing);
                done += usize::from(self.save_field("general", &field.key, &value).is_ok());
            }
            report.applied.push(("Settings".into(), done));
        }
        if shortcuts {
            let reading = reading.filter(|r| raycast::READINGS.contains(r));
            self.import_raycast_shortcuts(&export, reading, &apps, &mut report)?;
        }
        if chosen.contains("shortcuts") && export.other_hyper {
            report.skipped.push("Hyper Key: Raycast uses a key that Niwcast doesn't offer for it.".into());
        }
        if chosen.contains("shortcuts") && export.unread > 0 {
            report.skipped.push(format!("{} shortcuts that can't be read.", export.unread));
        }
        self.imported("raycast", &report);
        serde_json::to_value(report).map_err(|e| e.to_string())
    }

    /// As Tinycast does with quicklinks, because they do nothing until someone picks one.
    fn turn_on(&self, source: &str, switch: &str) {
        let id = source.split('/').next().unwrap_or_default();
        let Some(area) = self.shell.areas().into_iter().find(|a| a.id == id) else { return };
        if let Some(field) = area.schema.iter().find(|f| f.label == switch && area.settings[&f.key] == false) {
            let _one = lock(&self.changing);
            let _ = self.save_field(id, &field.key, &json!(true));
        }
    }

    /// Adds to the end of the favorites there are.
    fn import_raycast_favorites(&self, favorites: &[raycast::Target], apps: &[InstalledApp], report: &mut backup::Report) -> Result {
        const FAVORITES: (&str, &str, &str) = ("niwcast", "favorites", "launcher");
        let areas = self.shell.areas();
        let mut all: Vec<String> = match self.shell.export(FAVORITES.0, FAVORITES.1) {
            Ok(now) => now.get(FAVORITES.2).and_then(|ids| serde_json::from_value(ids.clone()).ok()).unwrap_or_default(),
            Err(_) => {
                report.skipped.push("Favorites: this part of Niwcast isn't available yet.".into());
                return Ok(());
            }
        };
        let (mut done, mut missing) = (0, vec![]);
        for favorite in favorites {
            let Some(command) = raycast_command(favorite, &areas, apps) else {
                missing.push(raycast_name(favorite));
                continue;
            };
            // Results are named a little differently from commands.
            let row = match command.split_once(':') {
                Some(("niwcast", id)) => format!("cmd:{id}"),
                Some(("windows-settings", id)) => format!("win:{id}"),
                Some((area, id)) if area != "app" => format!("f:{area}/{id}"),
                _ => command,
            };
            done += 1;
            if !all.contains(&row) {
                all.push(row);
            }
        }
        self.shell.import(FAVORITES.0, FAVORITES.1, FAVORITES.2, Some(&json!(all)))?;
        if !missing.is_empty() {
            report.skipped.push(format!("Favorites that Niwcast doesn't have: {}", some_of(&missing)));
        }
        report.applied.push(("Favorites".into(), done));
        Ok(())
    }

    fn import_raycast_shortcuts(&self, export: &raycast::Export, reading: Option<&str>, apps: &[InstalledApp], report: &mut backup::Report) -> Result {
        let Some(reading) = reading else {
            report.skipped.push(format!("{} shortcuts: left out, because they couldn't be read for certain.", export.hotkeys.len()));
            return Ok(());
        };
        let areas = self.shell.areas();
        let (mut done, mut missing) = (0, vec![]);
        for hotkey in &export.hotkeys {
            let command = raycast_command(&hotkey.target, &areas, apps);
            let (Some(command), Some(chord)) = (command, hotkey.read(reading)) else {
                missing.push(raycast_name(&hotkey.target));
                continue;
            };
            let text = chord.to_string();
            let result = if command == crate::PANEL {
                // The panel is never left without a shortcut that works, so this one is tried first.
                self.set_shortcut(&command, Some(&text)).map(drop)
            } else if self.all_shortcuts().contains_key(&command) {
                Err(format!("{} keeps the shortcut it has.", raycast_name(&hotkey.target)))
            } else {
                // Raycast may still hold these keys. The row says so until it lets go.
                self.import(SHORTCUTS, &format!("shortcut/{command}"), Some(&json!(text)))
            };
            match result {
                Ok(()) => done += 1,
                Err(e) => report.skipped.push(e),
            }
        }
        if let Some((key, shift)) = export.hyper.filter(|_| lock(&self.prefs).hyper().is_none()) {
            self.import(SHORTCUTS, "hyper", Some(&json!({ "key": key, "quickPress": "none", "includesShift": shift })))?;
        }
        if !missing.is_empty() {
            report.skipped.push(format!("Shortcuts for things Niwcast doesn't have: {}", some_of(&missing)));
        }
        report.applied.push(("Shortcuts".into(), done));
        Ok(())
    }
}

fn installed<'a>(apps: &'a [InstalledApp], wanted: &str) -> Option<&'a InstalledApp> {
    apps.iter().find(|a| a.id.eq_ignore_ascii_case(wanted) || a.path.as_ref().is_some_and(|p| p.eq_ignore_ascii_case(wanted)))
}

/// What a Raycast command is here, as `area:command`.
fn raycast_command(target: &raycast::Target, areas: &[Area], apps: &[InstalledApp]) -> Option<String> {
    match target {
        raycast::Target::Panel => Some(crate::PANEL.to_string()),
        raycast::Target::App(app) => installed(apps, app).map(|a| format!("app:{}", a.id)),
        raycast::Target::Command(group, name) => raycast::titles(group, name).iter().find_map(|title| {
            areas.iter().find_map(|area| {
                area.commands.iter().find(|c| c.title.eq_ignore_ascii_case(title)).map(|c| format!("{}:{}", area.id, c.id))
            })
        }),
    }
}

/// The first few names, and how many more there are.
fn some_of(names: &[String]) -> String {
    let shown = names[..names.len().min(6)].join(", ");
    if names.len() > 6 { format!("{shown} +{}", names.len() - 6) } else { shown }
}

fn raycast_name(target: &raycast::Target) -> String {
    match target {
        raycast::Target::Panel => "Show Launcher".into(),
        raycast::Target::App(app) => {
            let name = app.rsplit(['\\', '/']).next().unwrap_or(app);
            name.strip_suffix(".lnk").or_else(|| name.strip_suffix(".exe")).unwrap_or(name).into()
        }
        raycast::Target::Command(group, name) => {
            let title = raycast::titles(group, name).swap_remove(0);
            let mut letters = title.chars();
            letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
        }
    }
}
