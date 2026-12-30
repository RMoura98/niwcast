//! Shows this feature's pages in an ordinary browser, with sample data and the real Rust calls behind them:
//! `cargo run --example calendar-widgets-preview <folder with style.css, icons.js and bridge.js>`, then open the address it prints.
use niwcast_calendar_widgets::create;
use niwcast_feature::{json, testing::TestHost, Feature, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
};

fn main() {
    let app = std::env::args().nth(1).unwrap_or_else(|| "../app-ui".into());
    let data = std::env::temp_dir().join(format!("niwcast-cw-preview-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let feature = create(TestHost::new(data, json!({ "sampleData": true }))).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 8123)).unwrap();
    println!("http://127.0.0.1:8123/preview.html");
    // A browser opens spare connections that say nothing, so each has its own thread.
    std::thread::scope(|all| {
        for stream in listener.incoming().flatten() {
            all.spawn(|| answer(stream, &*feature, &app));
        }
    });
}

fn answer(mut stream: TcpStream, feature: &dyn Feature, app: &str) {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
    let path = line.split([' ', '?']).nth(1).unwrap_or("/").to_string();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) < 3 {
            break;
        }
        if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap_or(0).min(1 << 20);
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let (code, kind, answer) = if path == "/call" {
        let ask: Value = parse(&body);
        match feature.call(ask["method"].as_str().unwrap_or(""), ask["args"].clone()) {
            Ok(v) => (200, "application/json", v.to_string().into_bytes()),
            Err(e) => (500, "text/plain", e.into_bytes()),
        }
    } else {
        let name = path.rsplit('/').next().unwrap_or("");
        let folder = if path.starts_with("/features/") {
            Path::new(app).join("features/calendar-widgets")
        } else if name.starts_with("preview.") {
            here.join("examples")
        } else {
            app.into()
        };
        let kind = match name.rsplit('.').next() {
            Some("html") => "text/html",
            Some("js") => "text/javascript",
            Some("css") => "text/css",
            _ => "text/plain",
        };
        match std::fs::read(folder.join(name)) {
            Ok(bytes) => (200, kind, bytes),
            Err(_) => (404, "text/plain", vec![]),
        }
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {code} X\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Security-Policy: default-src 'self'; img-src 'self' data:\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(&answer);
}

fn parse(body: &[u8]) -> Value {
    std::str::from_utf8(body).ok().and_then(|s| s.parse().ok()).unwrap_or_default()
}
