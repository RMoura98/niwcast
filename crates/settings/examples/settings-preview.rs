//! Shows the pages in an ordinary browser, with a made-up app behind them:
//! `cargo run --example settings-preview -- <the app's ui folder>`, then open http://127.0.0.1:8123/feature/settings/settings.html
//! Nothing is saved, and shortcuts are only pretended. `UPDATE=0.2.0` pretends that version was published.
#[path = "../tests/demo/mod.rs"]
mod demo;
use niwcast_feature::{json, testing::TestHost, Feature, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Stands in for Tauri. The real icons.js and bridge.js run on top of it.
const BRIDGE: &str = include_str!("bridge.js");

fn main() {
    let app_ui = PathBuf::from(std::env::args().nth(1).expect("the app's ui folder"));
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let dir = std::env::temp_dir().join(format!("niwcast-preview-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::create_dir_all(dir.join("OneDrive")).unwrap();
    let export = dir.join("shortcuts.rayconfig");
    std::fs::write(&export, demo::raycast_export(&demo::raycast_payload(), "pass")).unwrap();
    let host = TestHost::new(dir.join("data"), json!({}));
    let system = demo::FakeSystem { cloud: Some(dir.join("OneDrive")), ..Default::default() };
    system.taken.lock().unwrap().insert("Alt+Space".into());
    // Any further arguments are what the file and folder pickers answer, in order.
    // `raycast` stands for a made-up Raycast export with the passphrase "pass".
    let mut picks: Vec<PathBuf> = std::env::args().skip(2).map(|a| if a == "raycast" { export.clone() } else { a.into() }).collect();
    picks.reverse();
    *system.picks.lock().unwrap() = picks;
    let source = std::env::var("UPDATE").ok().map(|v| demo::release_server(&v, false));
    *system.installed.lock().unwrap() = source.is_some();
    let settings = niwcast_settings::create_with(host, Arc::new(demo::Demo::new()), Arc::new(system), source).unwrap();
    settings.started();
    let server = TcpListener::bind("127.0.0.1:8123").unwrap();
    for stream in server.incoming().flatten() {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let _ = reader.read_line(&mut line);
        let mut length = 0;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                break;
            }
            if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap_or(0);
            }
        }
        let path = line.split(' ').nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
        let (kind, body) = if path == "/call" {
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let ask: Value = serde_json::from_slice(&body).unwrap_or_default();
            let answer = match ask["method"].as_str() {
                Some("openTestLink") => {
                    settings.open_link(ask["args"]["address"].as_str().unwrap_or(""));
                    json!({ "ok": null })
                }
                Some(method) => match settings.call(method, ask["args"].clone()) {
                    Ok(v) => json!({ "ok": v }),
                    Err(e) => json!({ "error": e }),
                },
                None => json!({ "error": "no method" }),
            };
            ("application/json", answer.to_string().into_bytes())
        } else {
            let file = Path::new(path.trim_start_matches('/'));
            let safe = file.components().all(|c| matches!(c, Component::Normal(_)));
            let full = file.strip_prefix("feature/settings").map_or(app_ui.join(file), |f| own.join(f));
            let mut bytes = if safe { std::fs::read(full).unwrap_or_default() } else { vec![] };
            if path == "/icons.js" {
                bytes = [BRIDGE.as_bytes(), &bytes].concat();
            }
            let kind = match path.rsplit('.').next() {
                Some("html") => "text/html",
                Some("css") => "text/css",
                Some("js") => "text/javascript",
                Some("svg") => "image/svg+xml",
                _ => "application/octet-stream",
            };
            (kind, bytes)
        };
        let policy = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'";
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Security-Policy: {policy}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let _ = reader.get_mut().write_all(&[head.as_bytes(), &body].concat());
    }
}
