//! How much of a Claude or ChatGPT plan is used up.
//! Ported from Tinycast (AGPL-3.0): Features/AI/PlanUsage/Model/*.swift
use crate::{
    cli::{self, codex, codex::Codex, plan_title, Launch},
    types::*,
};
use niwcast_feature::{lang, tr};
use serde::Serialize;
use serde_json::{json, Value};

const MINUTE: i64 = 60_000;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: String,
    pub title: String,
    pub used: f64,
    /// Milliseconds.
    pub duration: Option<i64>,
    pub resets_at: Option<i64>,
}

impl Window {
    fn new(id: &str, title: String, used: f64, duration: Option<i64>, resets_at: Option<i64>) -> Self {
        Self { id: id.into(), title, used: used.clamp(0.0, 100.0), duration, resets_at }
    }
    /// 0 normal, 1 high, 2 critical.
    pub fn level(&self) -> u8 {
        (self.used >= 80.0) as u8 + (self.used >= 95.0) as u8
    }
    fn elapsed(&self, now: i64) -> Option<f64> {
        let duration = self.duration.filter(|d| *d > 0)? as f64;
        Some(((duration - (self.resets_at? - now) as f64) / duration).clamp(0.0, 1.0))
    }
    /// When it runs out at this pace, if that is before it resets. Too early in a window says nothing.
    pub fn runs_out(&self, now: i64) -> Option<i64> {
        let elapsed = self.elapsed(now).filter(|e| *e >= 0.1)?;
        if self.used <= 0.0 || self.used >= 100.0 {
            return None;
        }
        let rate = self.used / (elapsed * self.duration? as f64);
        Some(now + ((100.0 - self.used) / rate) as i64).filter(|t| Some(*t) < self.resets_at)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub plan: Option<String>,
    pub windows: Vec<Window>,
    /// A free reset ChatGPT offers: its id, and how many there are.
    pub credit: Option<(String, u64)>,
}

impl Plan {
    pub fn view(&self, now: i64) -> Value {
        json!({
            "plan": self.plan, "resets": self.credit.as_ref().map(|c| c.1),
            "windows": self.windows.iter().map(|w| json!({
                "id": w.id, "title": w.title, "used": w.used, "level": w.level(), "resetsAt": w.resets_at,
                "elapsed": w.elapsed(now), "runsOut": w.runs_out(now),
            })).collect::<Vec<_>>(),
        })
    }
}

fn window_title(minutes: i64) -> String {
    match minutes {
        10_080 => "Weekly".into(),
        m if m % 1440 == 0 => format!("{}-day", m / 1440),
        m if m % 60 == 0 => format!("{}-hour", m / 60),
        m => format!("{m}-minute"),
    }
}

/// `None` when the account has no plan limits, such as one that pays per use.
pub fn read_claude(launch: &Launch, cancel: &Cancel) -> Result<Option<Plan>, String> {
    claude(&cli::ask_claude(launch, "niwcast-usage", json!({ "subtype": "get_usage" }), cancel)?)
}

fn claude(v: &Value) -> Result<Option<Plan>, String> {
    if v["rate_limits_available"] != true {
        return Ok(None);
    }
    let limits = &v["rate_limits"];
    let window = |w: &Value, id: &str, title: String, minutes: i64| {
        Some(Window::new(id, title, w["utilization"].as_f64()?, Some(minutes * MINUTE), w["resets_at"].as_str().and_then(parse_time)))
    };
    let mut windows: Vec<Window> = window(&limits["five_hour"], "five_hour", window_title(300), 300).into_iter().collect();
    windows.extend(window(&limits["seven_day"], "seven_day", "Weekly".into(), 10_080));
    let mut named = vec![];
    for entry in limits["model_scoped"].as_array().into_iter().flatten() {
        let Some(name) = entry["display_name"].as_str().and_then(non_empty) else { continue };
        if let Some(w) = window(entry, &format!("model:{}", name.to_lowercase()), format!("{name} weekly"), 10_080) {
            windows.push(w);
            named.push(name.to_lowercase());
        }
    }
    for (key, name) in [("seven_day_opus", "Opus"), ("seven_day_sonnet", "Sonnet")] {
        if !named.contains(&name.to_lowercase()) {
            windows.extend(window(&limits[key], key, format!("{name} weekly"), 10_080));
        }
    }
    if windows.is_empty() {
        return Err("Claude reported no limits.".into());
    }
    Ok(Some(Plan { plan: v["subscription_type"].as_str().and_then(plan_title), windows, credit: None }))
}

pub fn read_codex(launch: &Launch, cancel: &Cancel) -> Result<Option<Plan>, String> {
    let mut codex = Codex::start(launch, None, cancel)?;
    let account = codex.request("account/read", json!({ "refreshToken": false }), cancel)?;
    let kind = account["account"]["planType"].as_str().or(account["account"]["type"].as_str());
    if kind.is_none_or(|k| codex::plan(k) == "API key") {
        return Ok(None);
    }
    let limits = codex.request("account/rateLimits/read", json!({}), cancel)?;
    codex_plan(&limits).map(Some).ok_or("Codex reported no limits.".into())
}

fn codex_plan(v: &Value) -> Option<Plan> {
    let mut limits: Vec<(String, &Value)> =
        v["rateLimitsByLimitId"].as_object().into_iter().flatten().filter(|(_, l)| l.is_object()).map(|(k, l)| (k.clone(), l)).collect();
    if limits.is_empty() && v["rateLimits"].is_object() {
        limits.push(("codex".into(), &v["rateLimits"]));
    }
    limits.sort_by_key(|(k, _)| (k != "codex", k.clone()));
    let mut windows = vec![];
    for (id, limit) in &limits {
        for (slot, fallback) in [("primary", "Primary window"), ("secondary", "Secondary window")] {
            let w = &limit[slot];
            let Some(used) = w["usedPercent"].as_f64() else { continue };
            let minutes = w["windowDurationMins"].as_i64().filter(|m| *m > 0);
            let title = minutes.map_or(fallback.into(), window_title);
            let title = if id == "codex" { title } else { format!("{} · {title}", limit["limitName"].as_str().unwrap_or(id)) };
            let resets = w["resetsAt"].as_f64().filter(|t| *t > 0.0).map(|t| (t * 1000.0) as i64);
            windows.push(Window::new(&format!("{id}/{slot}"), title, used, minutes.map(|m| m * MINUTE), resets));
        }
    }
    if windows.is_empty() {
        return None;
    }
    let plan = limits.first().and_then(|(_, l)| l["planType"].as_str()).map(|p| codex::plan(p).into());
    Some(Plan { plan, windows, credit: reset_credit(v) })
}

fn reset_credit(v: &Value) -> Option<(String, u64)> {
    let summary = &v["rateLimitResetCredits"];
    let count = summary["availableCount"].as_u64().filter(|c| *c > 0)?;
    let usable = |c: &&Value| c["status"] == "available" && c["resetType"] == "codexRateLimits";
    let id = summary["credits"].as_array()?.iter().find(usable)?["id"].as_str().and_then(non_empty)?;
    Some((id.into(), count))
}

/// Spends one of the person's free resets. Only ever called after they confirmed it.
pub fn use_reset(launch: &Launch, credit: &str, cancel: &Cancel) -> Result<&'static str, String> {
    let mut codex = Codex::start(launch, None, cancel)?;
    let now = codex.request("account/rateLimits/read", json!({}), cancel)?;
    if reset_credit(&now).is_none_or(|(id, _)| id != credit) {
        return Ok("No resets available");
    }
    let answer = codex.request("account/rateLimitResetCredit/consume", json!({ "idempotencyKey": new_id(), "creditId": credit }), cancel)?;
    match answer["outcome"].as_str() {
        Some("reset" | "alreadyRedeemed") => Ok("ChatGPT limits reset"),
        Some("nothingToReset") => Ok("Nothing to reset yet"),
        Some("noCredit") => Ok("No resets available"),
        _ => Err("Couldn't reset ChatGPT limits".into()),
    }
}

/// `3d 1h`, `2h 14m`, and never less than a minute.
pub fn duration(ms: i64) -> String {
    let minutes = (ms / MINUTE).max(1);
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => tr!("{0}m", m),
        (0, h, 0) => tr!("{0}h", h),
        (0, h, m) => tr!("{0}h {1}m", h, m),
        (d, 0, _) => tr!("{0}d", d),
        (d, h, _) => tr!("{0}d {1}h", d, h),
    }
}

/// What to say when a limit crosses 80 or 95%, or starts over. The first reading has nothing to compare with.
pub fn alert(provider: &str, old: Option<&Plan>, new: &Plan) -> Option<String> {
    let old = old?;
    let pairs: Vec<_> = new.windows.iter().filter_map(|w| Some((old.windows.iter().find(|o| o.id == w.id)?, w))).collect();
    let reached = pairs.iter().filter(|(o, w)| w.level() > o.level()).max_by_key(|(_, w)| w.level());
    if let Some((_, w)) = reached {
        return Some(tr!("{0} {1} limit at {2}%", provider, lang::tr(&w.title), w.used.round()));
    }
    let reset = pairs.iter().find(|(o, w)| o.level() > 0 && w.used < o.used / 2.0)?;
    Some(tr!("{0} {1} limit reset", provider, lang::tr(&reset.1.title)))
}

/// `2026-01-02T03:04:05.678+01:00`, as milliseconds since 1970.
fn parse_time(s: &str) -> Option<i64> {
    let n = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let seconds = n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?;
    let zone = s.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone.split_at_checked(1)? {
        ("Z", "") => 0,
        (sign @ ("+" | "-"), rest) => {
            let (h, m) = rest.split_once(':')?;
            (h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60) * if sign == "+" { 1 } else { -1 }
        }
        _ => return None,
    };
    // Days since 1970, counting years from March so the leap day comes last.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some((days * 86_400 + seconds - offset) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2024-02-29T12:00:00.123456+01:00"), Some(1_709_204_400_000));
        assert_eq!(parse_time("2026-12-30T20:00:00-05:00"), Some(1_798_678_800_000));
        assert_eq!(parse_time("soon"), None);
    }

    #[test]
    fn durations() {
        let said = [0, 59, 60, 134, 1440, 4380].map(|m| duration(m * MINUTE));
        assert_eq!(said, ["1m", "59m", "1h", "2h 14m", "1d", "3d 1h"]);
    }

    #[test]
    fn claude_limits() {
        let v = json!({ "rate_limits_available": true, "subscription_type": "max", "rate_limits": {
            "five_hour": { "utilization": 81.5, "resets_at": "2026-01-01T05:00:00Z" }, "seven_day": { "utilization": 10 },
            "model_scoped": [{ "display_name": "Opus", "utilization": 5 }], "seven_day_opus": { "utilization": 5 }, "seven_day_sonnet": null } });
        let p = claude(&v).unwrap().unwrap();
        assert_eq!(p.windows.iter().map(|w| w.title.as_str()).collect::<Vec<_>>(), ["5-hour", "Weekly", "Opus weekly"]);
        assert_eq!((p.plan.as_deref(), p.windows[0].level()), (Some("Max"), 1));
        // Half way through at 81.5%, it runs out before it resets.
        let half = p.windows[0].resets_at.unwrap() - 150 * MINUTE;
        assert!(p.windows[0].runs_out(half).is_some() && p.windows[0].runs_out(half - 140 * MINUTE).is_none());
        assert_eq!(claude(&json!({})), Ok(None));
    }

    #[test]
    fn codex_limits_and_alerts() {
        let with = |used: f64| {
            codex_plan(&json!({
                "rateLimitsByLimitId": { "a": { "limitName": "Spark", "primary": { "usedPercent": 1 } },
                    "codex": { "planType": "plus", "primary": { "usedPercent": used, "windowDurationMins": 300, "resetsAt": 1 } } },
                "rateLimitResetCredits": { "availableCount": 2, "credits": [{ "status": "used", "id": "x" }, { "status": "available", "resetType": "codexRateLimits", "id": "y" }] },
            }))
            .unwrap()
        };
        let p = with(79.0);
        assert_eq!((p.windows[0].title.as_str(), p.windows[1].title.as_str()), ("5-hour", "Spark · Primary window"));
        assert_eq!((p.plan.as_deref(), p.credit.clone()), (Some("Plus"), Some(("y".into(), 2))));
        assert_eq!(alert("ChatGPT", None, &with(99.0)), None);
        assert_eq!(alert("ChatGPT", Some(&p), &with(95.4)).as_deref(), Some("ChatGPT 5-hour limit at 95%"));
        assert_eq!(alert("ChatGPT", Some(&with(96.0)), &with(99.0)), None);
        assert_eq!(alert("ChatGPT", Some(&with(96.0)), &with(2.0)).as_deref(), Some("ChatGPT 5-hour limit reset"));
    }
}
