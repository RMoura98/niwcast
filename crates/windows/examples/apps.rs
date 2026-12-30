//! Lists installed apps, checks that icons load, and optionally launches one.
//! apps.exe                       list
//! apps.exe --icons <folder>      also save every icon there, asking for 64 pixels
//! apps.exe --launch <name>       start the app with exactly that name

use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let started = Instant::now();
    let apps = niwcast_windows::installed_apps();
    println!("found {} apps in {:?}", apps.len(), started.elapsed());
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--launch", name] => {
            let app = apps.iter().find(|a| a.name.eq_ignore_ascii_case(name));
            match app.map(niwcast_windows::launch) {
                Some(Ok(())) => println!("PASS launched {name}"),
                Some(Err(e)) => fail(&e),
                None => fail(&format!("no app called {name}")),
            }
        }
        ref rest => {
            let folder = if let ["--icons", folder] = rest { Some(folder.to_string()) } else { None };
            let started = Instant::now();
            let mut missing = 0;
            let stores = apps.iter().filter(|a| a.kind == niwcast_windows::AppKind::Store).count();
            println!("{stores} of them are Store apps");
            for (n, app) in apps.iter().enumerate() {
                let icon = niwcast_windows::icon_png(app, 64);
                if icon.is_none() {
                    missing += 1;
                }
                // A PNG holds its width in bytes 16 to 19.
                let width = icon.as_ref().and_then(|i| i.get(16..20)).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                let note = width.map_or("  (no icon)".to_owned(), |w| if w < 64 { format!("  (icon is {w})") } else { String::new() });
                println!("{:?}  {}  [{}]  {:?}{note}", app.kind, app.name, app.id, app.path);
                if let (Some(folder), Some(icon)) = (&folder, icon) {
                    let _ = std::fs::create_dir_all(folder);
                    let _ = std::fs::write(format!("{folder}/{n}.png"), icon);
                }
            }
            println!("icons took {:?}; {missing} missing", started.elapsed());
            if apps.is_empty() {
                fail("no apps found");
            }
            println!("PASS listed apps");
        }
    }
}

fn fail(why: &str) -> ! {
    println!("FAIL {why}");
    std::process::exit(1)
}
