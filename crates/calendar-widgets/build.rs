//! Builds in the Google app that people sign in to, if this copy of the source has one. See "Google sign-in" in README.md.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=NIWCAST_GOOGLE_CLIENT");
    let usual = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../google-client.json");
    let chosen = env::var_os("NIWCAST_GOOGLE_CLIENT").map(PathBuf::from);
    let file = chosen.clone().unwrap_or(usual);
    println!("cargo:rerun-if-changed={}", file.display());
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if chosen.is_some() => panic!("NIWCAST_GOOGLE_CLIENT can't be read: {e}"),
        Err(_) => return,
    };
    let client: serde_json::Value = serde_json::from_str(&text).expect("google-client.json isn't JSON");
    let get = |key: &str| client["installed"][key].as_str().unwrap_or_else(|| panic!("google-client.json isn't for a desktop app: it has no {key}"));
    println!("cargo:rustc-env=NIWCAST_GOOGLE_ID={}", get("client_id"));
    println!("cargo:rustc-env=NIWCAST_GOOGLE_SECRET={}", get("client_secret"));
}
