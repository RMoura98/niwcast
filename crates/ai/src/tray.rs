//! Plan usage as an icon next to the clock: a ring that fills up around the provider's mark, and a menu with every limit.
//! Ported from Tinycast (AGPL-3.0): Features/AI/PlanUsage/UI/{PlanUsageMenuBarController,PlanUsageGauge}.swift,
//! Features/AI/PlanUsage/Model/{PlanUsagePin,PlanUsageEntry}.swift
use crate::{
    cli::App,
    engine::{plan_name, Engine, Reading},
    types::*,
    usage::{duration, Window},
    Goto,
};
use niwcast_feature::{lang, tr};
use niwcast_tray::{MenuItem, Picture, Tray, TrayHandler, SIZE};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

/// What the menu last pinned. Like a window's place, it is no setting.
const PIN_FILE: &str = "tray-pin.txt";
const STALE: Duration = Duration::from_secs(15 * 60);
type Plans = [(App, Reading)];

pub struct UsageTray {
    me: Weak<Self>,
    engine: Arc<Engine>,
    goto: Goto,
    icon: Mutex<Option<Tray>>,
    /// `<app>:<limit>`, or empty for the one that is used the most.
    pin: Mutex<String>,
}

impl UsageTray {
    pub fn new(engine: Arc<Engine>, goto: Goto) -> Arc<Self> {
        let pin = std::fs::read_to_string(engine.host.data_dir().join(PIN_FILE)).unwrap_or_default();
        let this = Arc::new_cyclic(|me: &Weak<Self>| Self { me: me.clone(), engine, goto, icon: Mutex::new(None), pin: Mutex::new(pin) });
        let later = this.me.clone();
        let _ = this.engine.on_usage.set(Box::new(move || {
            if let Some(tray) = later.upgrade() {
                tray.update();
            }
        }));
        this
    }

    /// Shows, redraws or takes away the icon.
    pub fn update(&self) {
        let prefs = self.engine.prefs();
        if !(prefs.enabled && prefs.usage_tray) || self.engine.is_closed() {
            return self.stop();
        }
        let plans = self.engine.plans();
        let shown = target(&plans, &lock(&self.pin));
        let tip = shown.map_or_else(|| tr!("AI Usage"), |(app, w)| format!("{} {}", plan_name(app), tr!("{0}: {1}% used", lang::tr(&w.title), w.used.round())));
        let mut icon = lock(&self.icon);
        if icon.is_none() {
            let Some(me) = self.me.upgrade() else { return };
            match Tray::start("Niwcast AI usage", me) {
                Ok(new) => *icon = Some(new),
                Err(e) => {
                    drop(icon);
                    return self.engine.host.log(&e);
                }
            }
        }
        if let Some(icon) = icon.as_ref() {
            icon.show(Some((&tip, gauge(shown))));
        }
    }

    /// Also ends the circle of references through the icon's handler.
    pub fn stop(&self) {
        drop(lock(&self.icon).take());
    }

    fn pin_file(&self) -> PathBuf {
        self.engine.host.data_dir().join(PIN_FILE)
    }
}

impl TrayHandler for UsageTray {
    fn menu(&self) -> Vec<MenuItem> {
        self.engine.read_plans();
        menu(&self.engine.plans(), &lock(&self.pin), now_ms())
    }

    fn pick(&self, id: &str) {
        let host = &self.engine.host;
        let settings = |at: Option<&str>| {
            *lock(&self.goto) = at.map(Into::into);
            host.show_view("settings");
        };
        match id {
            "refresh" => self.engine.read_plans(),
            "settings" => settings(None),
            "providers" => settings(Some("providers")),
            // It spends something, so the page asks first.
            "reset" => host.show_view("usage"),
            _ => {
                let Some(pin) = id.strip_prefix("pin:") else { return };
                *lock(&self.pin) = pin.into();
                if std::fs::write(self.pin_file(), pin).is_err() {
                    host.log("the limit for the usage icon could not be saved");
                }
                self.update();
            }
        }
    }
}

fn windows(plans: &Plans) -> impl Iterator<Item = (App, &Window)> {
    plans.iter().flat_map(|(app, r)| r.plan.iter().flat_map(|p| &p.windows).map(|w| (*app, w)))
}

fn key(app: App, w: &Window) -> String {
    format!("{}:{}", app.id(), w.id)
}

/// The pinned limit while it exists, otherwise the one that is used the most.
fn target<'a>(plans: &'a Plans, pin: &str) -> Option<(App, &'a Window)> {
    // Of two that are equal, the first.
    let most = || windows(plans).reduce(|a, b| if b.1.used > a.1.used { b } else { a });
    windows(plans).find(|(app, w)| key(*app, w) == pin).or_else(most)
}

fn menu(plans: &Plans, pin: &str, now: i64) -> Vec<MenuItem> {
    use MenuItem::{Heading, Line, Submenu};
    let mut items = vec![];
    for (app, r) in plans {
        let Some(plan) = &r.plan else { continue };
        if !items.is_empty() {
            items.push(Line);
        }
        let age = r.at.map(|t| t.elapsed()).unwrap_or_default();
        let note = match () {
            _ if r.error.is_some() => Some(tr!("Couldn't refresh")),
            _ if age >= STALE => Some(tr!("Updated {0} ago", duration(age.as_millis() as i64))),
            _ => None,
        };
        items.push(Heading([Some(plan_name(*app).into()), plan.plan.clone(), note].into_iter().flatten().collect::<Vec<String>>().join(" · ")));
        for w in &plan.windows {
            let reset = w.resets_at.map(|t| if t > now { format!(", {}", tr!("resets in {0}", duration(t - now))) } else { format!(", {}", tr!("reset due")) });
            items.push(Heading(format!("    {}{}", tr!("{0}: {1}% used", lang::tr(&w.title), w.used.round()), reset.unwrap_or_default())));
            if let Some(at) = w.runs_out(now) {
                items.push(Heading(format!("        {}", tr!("At this pace, runs out in {0}", duration(at - now)))));
            }
        }
        if let Some((_, count)) = plan.credit {
            items.push(MenuItem::pick("reset", tr!("Reset ChatGPT Limits… ({0} free)", count)));
        }
    }
    if items.is_empty() {
        items.push(match plans {
            [] => MenuItem::pick("providers", tr!("Turn On Claude or Codex…")),
            _ if plans.iter().any(|(_, r)| r.busy) => Heading(tr!("Checking usage…")),
            _ if plans.iter().all(|(_, r)| r.no_limits) => Heading(tr!("No plan limits to show")),
            _ => Heading(tr!("Couldn't read usage")),
        });
    }
    items.push(Line);
    if windows(plans).count() > 1 {
        let pinned = windows(plans).any(|(app, w)| key(app, w) == pin);
        let mut choices = vec![MenuItem::Pick { id: "pin:".into(), label: tr!("Most Used"), checked: !pinned }];
        for (app, r) in plans.iter().filter(|(_, r)| r.plan.is_some()) {
            choices.extend([Line, Heading(plan_name(*app).into())]);
            choices.extend(r.plan.iter().flat_map(|p| &p.windows).map(|w| {
                let key = key(*app, w);
                MenuItem::Pick { checked: key == pin, id: format!("pin:{key}"), label: lang::tr(&w.title) }
            }));
        }
        items.push(Submenu(tr!("Show in System Tray"), choices));
    }
    items.extend([MenuItem::pick("refresh", tr!("Refresh")), MenuItem::pick("settings", tr!("AI Settings…"))]);
    items
}

/// The marks' shapes, `MARK` x `MARK`, one byte of opacity a pixel.
const CLAUDE: &[u8; MARK * MARK] = include_bytes!("../data/claude.mask");
const OPENAI: &[u8; MARK * MARK] = include_bytes!("../data/codex.mask");
const MARK: usize = 18;

fn gauge(shown: Option<(App, &Window)>) -> Picture {
    Picture { on_dark: draw(shown, [0xff; 3]), on_light: draw(shown, [0x1f; 3]) }
}

/// The ring starts at the top and fills clockwise. It has a colour only once the limit gets close.
fn draw(shown: Option<(App, &Window)>, ink: [u8; 3]) -> Vec<u8> {
    const LINE: f64 = 3.6;
    const FINE: usize = 4;
    // Blue, green, red.
    let tint = match shown.map_or(0, |(_, w)| w.level()) {
        0 => ink,
        1 => [0x24, 0xbf, 0xfb],
        _ => [0x71, 0x71, 0xf8],
    };
    let filled = shown.map_or(0.0, |(_, w)| w.used / 100.0);
    let mark = shown.map(|(app, _)| if app == App::Claude { CLAUDE } else { OPENAI });
    let (middle, edge) = (SIZE as f64 / 2.0, (SIZE - MARK) / 2);
    let mut out = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (mut track, mut arc) = (0u32, 0u32);
            for i in 0..FINE * FINE {
                let at = |n: usize, part: usize| n as f64 + (part as f64 + 0.5) / FINE as f64 - middle;
                let (dx, dy) = (at(x, i % FINE), at(y, i / FINE));
                if !(middle - LINE..middle).contains(&dx.hypot(dy)) {
                    continue;
                }
                let turn = (dx.atan2(-dy) / std::f64::consts::TAU).rem_euclid(1.0);
                *(if turn < filled { &mut arc } else { &mut track }) += 1;
            }
            let all = (FINE * FINE) as f64;
            let (track, arc) = (f64::from(track) / all * 0.35, f64::from(arc) / all);
            let inside = |n: usize| n.checked_sub(edge).filter(|n| *n < MARK);
            let mark = inside(x).zip(inside(y)).zip(mark).map_or(0.0, |((x, y), m)| f64::from(m[y * MARK + x]) / 255.0);
            let alpha = (track + arc + mark).min(1.0);
            let share = if alpha > 0.0 { arc / (track + arc + mark) } else { 0.0 };
            out.extend((0..3).map(|c| (f64::from(tint[c]) * share + f64::from(ink[c]) * (1.0 - share)).round() as u8));
            out.push((alpha * 255.0).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Plan;

    const HOUR: i64 = 3_600_000;

    fn limit(id: &str, title: &str, used: f64) -> Window {
        Window { id: id.into(), title: title.into(), used, duration: Some(5 * HOUR), resets_at: Some(2 * HOUR) }
    }

    fn reading(plan: &str, windows: Vec<Window>, credit: Option<(String, u64)>) -> Reading {
        Reading { plan: Some(Plan { plan: Some(plan.into()), windows, credit }), ..Default::default() }
    }

    fn two() -> Vec<(App, Reading)> {
        vec![
            (App::Claude, reading("Max", vec![limit("five_hour", "5-hour", 38.0), limit("seven_day", "Weekly", 81.0)], None)),
            (App::Codex, reading("Plus", vec![limit("codex/primary", "5-hour", 12.4)], Some(("x".into(), 2)))),
        ]
    }

    fn labels(items: &[MenuItem]) -> Vec<String> {
        let name = |i: &MenuItem| match i {
            MenuItem::Line => "-".into(),
            MenuItem::Heading(t) => t.trim().into(),
            MenuItem::Pick { label, checked, .. } => format!("{}{label}", if *checked { "✓" } else { "" }),
            MenuItem::Signed { label, .. } => label.clone(),
            MenuItem::Submenu(t, inner) => format!("{t} > {}", labels(inner).join(", ")),
        };
        items.iter().map(name).collect()
    }

    #[test]
    fn the_menu_has_every_limit() {
        assert_eq!(
            labels(&menu(&two(), "codex:codex/primary", 0)),
            [
                "Claude · Max",
                "5-hour: 38% used, resets in 2h",
                "Weekly: 81% used, resets in 2h",
                "At this pace, runs out in 42m",
                "-",
                "ChatGPT · Plus",
                "5-hour: 12% used, resets in 2h",
                "Reset ChatGPT Limits… (2 free)",
                "-",
                "Show in System Tray > Most Used, -, Claude, 5-hour, Weekly, -, ChatGPT, ✓5-hour",
                "Refresh",
                "AI Settings…",
            ]
        );
    }

    #[test]
    fn an_empty_menu_says_why() {
        let first = |plans: &Plans| labels(&menu(plans, "", 0))[0].clone();
        assert_eq!(first(&[]), "Turn On Claude or Codex…");
        assert_eq!(first(&[(App::Claude, Reading { busy: true, ..Default::default() })]), "Checking usage…");
        assert_eq!(first(&[(App::Claude, Reading { no_limits: true, ..Default::default() })]), "No plan limits to show");
        assert_eq!(first(&[(App::Claude, Reading { error: Some("x".into()), ..Default::default() })]), "Couldn't read usage");
    }

    #[test]
    fn a_pin_that_is_gone_falls_back() {
        let plans = two();
        let shown = |pin: &str| target(&plans, pin).map(|(app, w)| key(app, w)).unwrap();
        assert_eq!(shown("claude:five_hour"), "claude:five_hour");
        assert_eq!(shown("claude:gone"), "claude:seven_day");
        assert_eq!(shown(""), "claude:seven_day");
        assert!(target(&[], "").is_none());
    }

    #[test]
    fn the_ring_fills_up() {
        let solid = |used: f64| {
            let w = limit("a", "A", used);
            draw(Some((App::Codex, &w)), [0xff; 3]).chunks(4).filter(|p| p[3] == 255).count()
        };
        assert!(solid(0.0) < solid(30.0) && solid(30.0) < solid(100.0));
        assert_eq!(gauge(None).on_dark.len(), SIZE * SIZE * 4);
        // `ICON_DUMP=<folder>` writes them as pictures, on dark and on light.
        if let Ok(dir) = std::env::var("ICON_DUMP") {
            for (app, used) in [(App::Claude, 38.0), (App::Codex, 12.0), (App::Claude, 84.0), (App::Codex, 97.0)] {
                let w = limit("a", "A", used);
                let p = gauge(Some((app, &w)));
                for (name, pixels, back) in [("dark", p.on_dark, 0x20), ("light", p.on_light, 0xee)] {
                    let mix = |c: u8, a: u8| ((u32::from(c) * u32::from(a) + back * (255 - u32::from(a))) / 255) as u8;
                    let rgb: Vec<u8> = pixels.chunks(4).flat_map(|p| [mix(p[2], p[3]), mix(p[1], p[3]), mix(p[0], p[3])]).collect();
                    std::fs::write(format!("{dir}/{name}-{used}.ppm"), [format!("P6 {SIZE} {SIZE} 255\n").as_bytes(), &rgb].concat()).unwrap();
                }
            }
        }
    }
}
