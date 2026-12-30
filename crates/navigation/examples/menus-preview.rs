//! Answers the menu page's calls for a browser preview, with a made-up app behind them:
//! one JSON request `{method, args}` per line in, one answer per line out. See `tests/menus.mjs`.
use niwcast_feature::{json, testing::TestHost, Value};
use niwcast_navigation::menus::{menu, system, Menus};
use std::{io::BufRead, sync::Arc};

#[allow(dead_code)]
#[path = "../src/menus/pretend.rs"]
mod pretend;
use pretend::*;

fn main() {
    let app = Arc::new(Pretend::default());
    let it = Menus::new(TestHost::new(std::env::temp_dir(), json!({})), app.clone());
    for line in std::io::stdin().lock().lines() {
        let ask: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let method = ask["method"].as_str().unwrap_or_default();
        let answer = match method {
            "test.app" => {
                *app.menus.lock().unwrap() = match ask["args"]["kind"].as_str().unwrap() {
                    "closed" => Ok(["File", "Edit", "View"].map(closed).to_vec()),
                    "none" => Err(system::Trouble::NoMenu),
                    _ => Ok((0..25).map(|m| menu(&format!("Menu {m}"), (0..200).map(|i| leaf(&format!("Item {i}"), "Ctrl+I")).collect())).collect()),
                };
                Ok(Value::Null)
            }
            "test.did" => Ok(json!(*app.did.lock().unwrap())),
            _ => it.call(method.trim_start_matches("menus."), &ask["args"]),
        };
        println!("{}", match answer {
            Ok(value) => json!({ "ok": value }),
            Err(e) => json!({ "error": e }),
        });
    }
}
