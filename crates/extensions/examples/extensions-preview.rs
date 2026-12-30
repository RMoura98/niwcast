//! The real views in a browser, on the real feature, without the app: `cargo run --example extensions-preview <empty folder> <app-ui folder>`,
//! then open http://127.0.0.1:4173. For development; it answers this PC only.
use niwcast_extensions::create;
use niwcast_feature::{json, testing::TestHost, HostRef, Outcome, Value};
use std::{io::{BufRead, BufReader, Read, Write}, net::{TcpListener, TcpStream}, path::{Component, Path, PathBuf}, sync::Arc};

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [data, app_ui] = &args[..] else { panic!("usage: preview <data folder> <app-ui folder>") };
    std::fs::create_dir_all(data).unwrap();
    let host = TestHost::new(data, json!({ "enabled": false, "packageManager": "automatic", "searchPaths": "" }));
    let feature = Arc::new(create(host.clone() as HostRef).unwrap());
    let app_ui = Arc::new(app_ui.clone());
    for stream in TcpListener::bind("127.0.0.1:4173").unwrap().incoming().flatten() {
        let (host, feature, app_ui) = (host.clone(), feature.clone(), app_ui.clone());
        std::thread::spawn(move || {
            let Some((path, body)) = read(&stream) else { return };
            let answer = match path.as_str() {
                "/call" => match feature.call(body["method"].as_str().unwrap_or(""), body["args"].clone()) {
                    Ok(v) => json!({ "ok": v }),
                    Err(e) => json!({ "error": e }),
                },
                "/run" => match feature.run(body["id"].as_str().unwrap_or(""), "open", "") {
                    Ok(Outcome::View(v)) => json!({ "ok": v }),
                    Ok(other) => json!({ "ok": other }),
                    Err(e) => json!({ "error": e }),
                },
                "/events" => {
                    let calls = host.calls.lock().unwrap();
                    json!({ "at": calls.len(), "calls": calls.iter().skip(body["from"].as_u64().unwrap_or(0) as usize).collect::<Vec<_>>() })
                }
                _ => return file(stream, &path, &app_ui),
            };
            send(stream, "application/json", answer.to_string().as_bytes());
        });
    }
}

fn read(stream: &TcpStream) -> Option<(String, Value)> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() { break }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") { length = n.trim().parse().ok()? }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some((first.split(' ').nth(1)?.split('?').next()?.to_owned(), serde_json::from_slice(&body).unwrap_or_default()))
}

fn file(stream: TcpStream, path: &str, app_ui: &Path) {
    let path = Path::new(path.trim_start_matches('/'));
    if path.components().any(|c| !matches!(c, Component::Normal(_))) { return }
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = if path.as_os_str().is_empty() { own.join("examples/preview.html") } else if let Ok(rest) = path.strip_prefix("app") { app_ui.join(rest) } else if path.starts_with("preview.js") { own.join("examples/preview.js") } else { own.join("ui").join(path) };
    let kind = match file.extension().and_then(|e| e.to_str()) { Some("js") => "text/javascript", Some("css") => "text/css", _ => "text/html" };
    send(stream, kind, &std::fs::read(file).unwrap_or_default());
}

fn send(mut stream: TcpStream, kind: &str, body: &[u8]) {
    // The same policy as the app's page: nothing from the internet.
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body));
}
