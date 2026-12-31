//! Finding, checking and installing a newer version.
//! Ported from Tinycast (AGPL-3.0): Features/Updates/Model/{AppVersion,ReleaseFeed}.swift and
//! Service/{UpdateDownloader,UpdateSignature,UpdateInstaller}.swift. In place of an app in a zip, this runs Niwcast's setup file.
//!
//! Off while [`KEY`] is `None`. `examples/sign_update.rs` makes the key and the signatures, and `.github/workflows/release.yml`
//! signs each release with it.
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use niwcast_feature::Result;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fmt, fs, io::{Read, Write}, path::{Path, PathBuf}, time::Duration};

/// GitHub's list of releases.
pub const FEED: &str = "https://api.github.com/repos/RMoura98/niwcast/releases";
/// The public half of the update key, in base64. Installed copies only accept updates signed with the other half.
pub const KEY: Option<&str> = Some("FJc2W4Hz0PwiFkIN2IPeyznHBM2XnYD2U4Do3EFXveY=");
/// Setup files are only fetched from here.
const DOWNLOADS: &str = "https://github.com/";
const SETUP: &str = "_x64-setup.exe";
const MAX_SETUP: u64 = 500 * 1024 * 1024;

/// Where updates come from and whose signature they need.
#[derive(Clone, Debug)]
pub struct Source {
    pub feed: String,
    pub downloads: String,
    pub key: VerifyingKey,
    /// How long after the start the first look waits. Tinycast's time: docs/features/updates.md
    pub first_look: std::time::Duration,
}

impl Source {
    /// `None` while updates aren't set up.
    pub fn official() -> Option<Self> {
        Some(Self { feed: FEED.into(), downloads: DOWNLOADS.into(), key: public_key(KEY?)?, first_look: std::time::Duration::from_secs(30) })
    }
}

pub fn public_key(text: &str) -> Option<VerifyingKey> {
    let raw: [u8; 32] = STANDARD.decode(text.trim()).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&raw).ok()
}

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
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub setup: String,
    pub signature: String,
    pub size: u64,
}

/// The newest full release that is newer than this build and has a signed setup file.
pub fn newer(feed: &str, running: &str, downloads: &str) -> Result<Option<Release>> {
    let entries: Vec<Entry> = serde_json::from_str(feed).map_err(|_| "The release list couldn't be read.".to_string())?;
    let running = Version::parse(running).ok_or("This build has no version.")?;
    let release = |e: &Entry| {
        let version = Version::parse(&e.tag_name).filter(|v| !v.is_beta() && *v > running)?;
        let setup = e.assets.iter().find(|a| a.name.ends_with(SETUP))?;
        let signature = e.assets.iter().find(|a| a.name == format!("{}.sig", setup.name))?;
        let ours = |a: &Asset| a.browser_download_url.starts_with(downloads);
        (ours(setup) && ours(signature)).then(|| Release {
            version, setup: setup.browser_download_url.clone(), signature: signature.browser_download_url.clone(), size: setup.size,
        })
    };
    Ok(entries.iter().filter(|e| !e.draft && !e.prerelease).filter_map(release).max_by_key(|r| r.version))
}

fn agent(limit: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_global(Some(limit)).build().into()
}

fn fetch(url: &str) -> Result<String> {
    let answer = agent(Duration::from_secs(30)).get(url).header("User-Agent", "niwcast").call();
    answer.and_then(|mut r| r.body_mut().read_to_string()).map_err(|_| "The update server couldn't be reached.".into())
}

pub fn check(source: &Source, running: &str) -> Result<Option<Release>> {
    newer(&fetch(&source.feed)?, running, &source.downloads)
}

/// What the update key signs. The version is part of it, so an old setup file can't pass for a newer one.
pub fn signed_text(version: &Version, file: &[u8; 32]) -> String {
    let hex: String = file.iter().map(|b| format!("{b:02x}")).collect();
    format!("niwcast-update\n{version}\n{hex}\n")
}

/// Whether `signature`, the text of a `.sig` file, was made for this version of this file.
pub fn is_signed(key: &VerifyingKey, version: &Version, file: &[u8; 32], signature: &str) -> bool {
    let bytes = STANDARD.decode(signature.trim()).ok().and_then(|b| Signature::from_slice(&b).ok());
    bytes.is_some_and(|s| key.verify_strict(signed_text(version, file).as_bytes(), &s).is_ok())
}

/// Downloads the setup file and checks its signature. `progress` answers whether to go on.
pub fn download(source: &Source, release: &Release, folder: &Path, mut progress: impl FnMut(u64, u64) -> bool) -> Result<PathBuf> {
    // Whatever an earlier try left.
    let _ = fs::remove_dir_all(folder);
    fs::create_dir_all(folder).map_err(|e| format!("The download did not finish. {e}"))?;
    let path = folder.join(format!("Niwcast_{}{SETUP}", release.version));
    let result = fetch(&release.signature).and_then(|signature| {
        let hash = receive(release, &path, &mut progress)?;
        is_signed(&source.key, &release.version, &hash, &signature).then_some(()).ok_or_else(|| "The downloaded update isn't signed by Niwcast. Nothing was installed.".to_string())
    });
    match result {
        Ok(()) => Ok(path),
        Err(e) => {
            let _ = fs::remove_dir_all(folder);
            Err(e)
        }
    }
}

fn receive(release: &Release, path: &Path, progress: &mut impl FnMut(u64, u64) -> bool) -> Result<[u8; 32]> {
    let failed = |e: &dyn fmt::Display| format!("The download did not finish. {e}");
    let mut answer = agent(Duration::from_secs(30 * 60)).get(&release.setup).header("User-Agent", "niwcast").call().map_err(|e| failed(&e))?;
    let total = answer.body().content_length().unwrap_or(release.size);
    let mut from = answer.body_mut().with_config().limit(MAX_SETUP).reader();
    let mut to = fs::File::create(path).map_err(|e| failed(&e))?;
    let (mut hash, mut done, mut buffer) = (Sha256::new(), 0u64, vec![0u8; 128 * 1024]);
    loop {
        if !progress(done, total) {
            return Err(CANCELLED.into());
        }
        let n = from.read(&mut buffer).map_err(|e| failed(&e))?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        to.write_all(&buffer[..n]).map_err(|e| failed(&e))?;
        done += n as u64;
    }
    to.sync_all().map_err(|e| failed(&e))?;
    Ok(hash.finalize().into())
}

pub const CANCELLED: &str = "Cancelled.";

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
    fn offers_only_newer_signed_full_releases_from_the_right_place() {
        let entry = |tag: &str, host: &str, signed: bool, more: &str| {
            let name = format!("Niwcast_{tag}_x64-setup.exe");
            let sig = if signed { format!(r#",{{"name":"{name}.sig","browser_download_url":"{host}{name}.sig"}}"#) } else { String::new() };
            format!(r#"{{"tag_name":"v{tag}"{more},"assets":[{{"name":"{name}","browser_download_url":"{host}{name}","size":5}}{sig}]}}"#)
        };
        let good = "https://github.com/x/";
        let feed = [
            entry("0.3.0", good, true, r#","draft":true"#), entry("0.9.0-beta.1", good, true, ""), entry("0.8.0", good, true, r#","prerelease":true"#),
            entry("0.7.0", good, false, ""), entry("0.6.0", "https://github.com.evil.example/", true, ""), entry("0.2.0", good, true, ""),
            entry("0.1.5", good, true, ""), r#"{"tag_name":"nightly"}"#.into(),
        ];
        let feed = format!("[{}]", feed.join(","));
        let found = |running| newer(&feed, running, DOWNLOADS).unwrap().map(|r| r.version.to_string());
        assert_eq!(found("0.1.0").as_deref(), Some("0.2.0"));
        assert_eq!(found("0.2.0"), None);
        assert!(newer("{}", "0.1.0", DOWNLOADS).is_err());
    }

    #[test]
    fn this_build_is_set_up_right() {
        assert!(Source::official().is_some(), "KEY can be read");
        // With two different versions, an updated copy would offer the same update again.
        let app: serde_json::Value = serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json")).unwrap();
        assert_eq!(app["version"], env!("CARGO_PKG_VERSION"));
        assert!(!Version::parse(env!("CARGO_PKG_VERSION")).unwrap().is_beta());
    }
}
