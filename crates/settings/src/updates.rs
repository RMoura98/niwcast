//! Finding a newer version. Nothing is ever downloaded or run.
//! Ported from Tinycast (AGPL-3.0): Features/Updates/Model/{AppVersion,ReleaseFeed}.swift
use niwcast_feature::Result;
use serde::Deserialize;
use std::{fmt, time::Duration};

/// The releases list, once there are releases. The repository is private and has none, so this is off.
pub const FEED: Option<&str> = None;

/// `1.2.3` or `1.2.3-beta.4`. A beta comes before the release it leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    triple: (u32, u32, u32),
    beta: u32,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (triple, beta) = match text.split_once('-') {
            Some((triple, suffix)) => (triple, number(suffix.strip_prefix("beta.")?)?),
            None => (text, u32::MAX),
        };
        let numbers: Vec<u32> = triple.split('.').map(number).collect::<Option<_>>()?;
        let [major, minor, patch] = numbers[..] else { return None };
        Some(Self { triple: (major, minor, patch), beta })
    }
    pub fn is_beta(&self) -> bool {
        self.beta != u32::MAX
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (a, b, c) = self.triple;
        write!(f, "{a}.{b}.{c}")?;
        if self.is_beta() { write!(f, "-beta.{}", self.beta) } else { Ok(()) }
    }
}

/// Refuses signs and padding, which `parse` would accept.
fn number(text: &str) -> Option<u32> {
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok()).flatten().filter(|n| *n < u32::MAX)
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The newest full release that is newer than this build.
pub fn newer(feed: &str, running: &str) -> Result<Option<Version>> {
    let entries: Vec<Entry> = serde_json::from_str(feed).map_err(|_| "The release list couldn't be read.".to_string())?;
    let running = Version::parse(running).ok_or("This build has no version.")?;
    Ok(entries
        .iter()
        .filter(|e| !e.draft && !e.prerelease)
        .filter_map(|e| Version::parse(&e.tag_name))
        .filter(|v| !v.is_beta() && *v > running)
        .max())
}

pub fn check(running: &str) -> Result<Option<Version>> {
    let url = FEED.ok_or("Updates aren't set up yet, because Niwcast has no published releases.")?;
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let body = agent
        .get(url)
        .header("User-Agent", "niwcast")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|_| "The update server couldn't be reached.".to_string())?;
    newer(&body, running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order() {
        let v = |t| Version::parse(t).unwrap();
        assert!(v("1.0.0-beta.10") > v("1.0.0-beta.9") && v("1.0.0") > v("1.0.0-beta.10") && v("v1.10.0") > v("1.9.9"));
        for bad in ["1.0", "1.0.0.0", "1.0.0-rc.1", "+1.0.0", "1.0.x", "", "1..0"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert_eq!(v("1.2.3-beta.4").to_string(), "1.2.3-beta.4");
    }

    #[test]
    fn offers_only_newer_full_releases() {
        let feed = r#"[{"tag_name":"v0.3.0","draft":true},{"tag_name":"v0.9.0-beta.1","prerelease":true},
            {"tag_name":"v0.2.0"},{"tag_name":"nightly"},{"tag_name":"v0.1.5"}]"#;
        assert_eq!(newer(feed, "0.1.0").unwrap(), Version::parse("0.2.0"));
        assert_eq!(newer(feed, "0.2.0").unwrap(), None);
        assert!(newer("{}", "0.1.0").is_err());
        assert!(check("0.1.0").is_err());
    }
}
