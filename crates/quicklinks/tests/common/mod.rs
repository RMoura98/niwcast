//! A made-up Windows, shared by the tests and the preview.
use niwcast_core::LocalTime;
use niwcast_feature::Result;
use niwcast_quicklinks::system::{Program, System};
use std::{path::PathBuf, sync::Mutex};

#[derive(Default)]
pub struct Demo {
    pub opened: Mutex<Vec<String>>,
    pub selected: Mutex<Option<String>>,
    pub file: Mutex<Option<PathBuf>>,
    pub gone: Mutex<Vec<String>>,
}

impl System for Demo {
    fn home(&self) -> String {
        r"C:\Users\demo".into()
    }
    fn local_time(&self) -> LocalTime {
        LocalTime { year: 2026, month: 12, day: 30, hour: 9, minute: 5, second: 0 }
    }
    fn programs(&self) -> Vec<Program> {
        let program = |name: &str, path: &str| Program { name: name.into(), path: path.into() };
        vec![
            program("Firefox", r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            program("Microsoft Edge", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
            program("Visual Studio Code", r"C:\Apps\Code.exe"),
        ]
    }
    fn exists(&self, path: &str) -> bool {
        !self.gone.lock().unwrap().iter().any(|g| g == path)
    }
    fn open(&self, target: &str, web: bool, program: Option<&str>, new_window: bool) -> Result {
        let how = format!("{target}|{}|{}{}", program.unwrap_or("-"), if web { "web" } else { "file" }, if new_window { "|new" } else { "" });
        self.opened.lock().unwrap().push(how);
        Ok(())
    }
    fn reveal(&self, path: &str) -> Result {
        self.opened.lock().unwrap().push(format!("reveal {path}"));
        Ok(())
    }
    fn choose_file(&self) -> Result<Option<PathBuf>> {
        Ok(self.file.lock().unwrap().clone())
    }
    fn choose_destination(&self, _: &str) -> Result<Option<PathBuf>> {
        self.choose_file()
    }
    fn selection(&self, _: isize) -> Option<String> {
        self.selected.lock().unwrap().clone()
    }
}
