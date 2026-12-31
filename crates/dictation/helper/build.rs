fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The version comes from Cargo.toml.
        tauri_winres::WindowsResource::new().set("ProductName", "Niwcast").compile().expect("the version details");
    }
}
