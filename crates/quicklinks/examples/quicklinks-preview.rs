//! Answers the views' calls for a browser preview, with a made-up Windows behind them:
//! one JSON request `{method, args}` per line in, one answer per line out. See `tests/ui.mjs`.
#[path = "../tests/common/mod.rs"]
mod common;
use niwcast_feature::{json, testing::TestHost, Value};
use std::{io::BufRead, sync::Arc};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder for the data"));
    std::fs::create_dir_all(&dir).unwrap();
    let (host, system) = (TestHost::new(&dir, json!({})), Arc::new(common::Demo::default()));
    let it = niwcast_quicklinks::create_with(host.clone(), system.clone());
    for line in std::io::stdin().lock().lines() {
        let ask: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let method = ask["method"].as_str().unwrap_or_default();
        let answer = match method {
            "test.run" => it.run(ask["args"]["id"].as_str().unwrap(), "open", "").map(|o| json!(o)),
            "test.file" => {
                *system.file.lock().unwrap() = ask["args"]["path"].as_str().map(Into::into);
                Ok(Value::Null)
            }
            "test.gone" => {
                system.gone.lock().unwrap().push(ask["args"]["path"].as_str().unwrap().into());
                Ok(Value::Null)
            }
            "test.opened" => Ok(json!(*system.opened.lock().unwrap())),
            _ => it.call(method, ask["args"].clone()),
        };
        println!("{}", match answer {
            Ok(value) => json!({ "ok": value }),
            Err(e) => json!({ "error": e }),
        });
    }
}
