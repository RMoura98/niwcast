//! Says what Search Menu Bar Items can read of the window in front, for checking on a real PC.
//! `cargo run -p niwcast-navigation --example read-menus -- [seconds to wait] [--names]`
//! It presses nothing. Without `--names` it prints only numbers, never what the menus say.
#[cfg(windows)]
fn main() {
    use niwcast_navigation::menus::{menu, system::System, win::Windows};
    use std::{sync::Arc, time::{Duration, Instant}};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wait = args.iter().find_map(|a| a.parse().ok()).unwrap_or(3);
    println!("Bring the app to the front. Reading in {wait} s.");
    std::thread::sleep(Duration::from_secs(wait));
    // SAFETY: no pointers involved.
    let window = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
    let system = Windows(Arc::default());
    println!("App: {}", system.front(window).map_or("none".into(), |f| f.file));
    let start = Instant::now();
    match system.read(window) {
        Err(trouble) => println!("Nothing: {trouble:?}, after {} ms", start.elapsed().as_millis()),
        Ok(roots) => {
            let items = menu::collect(&roots);
            let closed = items.iter().filter(|i| i.opens).count();
            println!("{} entries, {closed} of them closed menus, in {} ms", items.len(), start.elapsed().as_millis());
            if args.iter().any(|a| a == "--names") {
                items.iter().for_each(|i| println!("  {}  {}", i.path(), i.keys.join("+")));
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {
    println!("This reads the menus of Windows apps, so it needs Windows.");
}
