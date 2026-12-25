//! A newer Mantra from the release page on GitHub. Asked for only when the person presses the button,
//! or at every start if they turned that on.
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use std::{fs, io};

use serde_json::Value;

use crate::voice::fetch;

const RELEASES: &str = "https://api.github.com/repos/pa1iot/mantra/releases?per_page=10";
const FILES: &str = "https://github.com/pa1iot/mantra/releases/download/";
/// The new copy gets this word and waits for the old one to close.
pub const AFTER_UPDATE: &str = "--after-update";

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    size: u64,
    sha256: String,
}

fn number(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// The newest release above `current`. Early releases count, because so far there are no others.
fn newest(releases: &Value, current: &str) -> Option<Release> {
    let found = releases.as_array()?.iter().filter(|r| r["draft"] != true).filter_map(|r| {
        let version = r["tag_name"].as_str()?.strip_prefix('v')?;
        let file = r["assets"].as_array()?.iter().find(|a| a["name"] == "mantra.exe")?;
        let release = Release {
            version: version.into(),
            url: file["browser_download_url"].as_str().filter(|u| u.starts_with(FILES))?.into(),
            size: file["size"].as_u64()?,
            sha256: file["digest"].as_str()?.strip_prefix("sha256:")?.into(),
        };
        Some((number(version)?, release))
    });
    let (version, release) = found.max_by_key(|(version, _)| *version)?;
    (version > number(current)?).then_some(release)
}

pub fn check() -> Result<Option<Release>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(crate::windows_trust())
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let releases: Value =
        agent.get(RELEASES).call().and_then(|mut r| r.body_mut().read_json()).map_err(|e| format!("GitHub: {e}"))?;
    Ok(newest(&releases, env!("CARGO_PKG_VERSION")))
}

/// Puts the new program where this one is and returns its path.
pub fn install(release: &Release, stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let new = me.with_extension("new");
    let size = release.size.max(1);
    fetch(&release.url, release.size, &release.sha256, &new, stop, &|n| progress(n * 100 / size))?;
    swap(&me, &new).map_err(|e| format!("{}: {e}", me.display()))?;
    Ok(me)
}

/// Windows lets a running program be renamed, but not overwritten.
fn swap(me: &Path, new: &Path) -> io::Result<()> {
    let old = me.with_extension("old");
    fs::rename(me, &old)?;
    fs::rename(new, me).inspect_err(|_| {
        let _ = fs::rename(&old, me);
    })
}

/// The replaced program can go once it no longer runs.
pub fn clean() {
    if let Ok(me) = std::env::current_exe() {
        let _ = fs::remove_file(me.with_extension("old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, url: &str) -> Value {
        json!({"tag_name":tag,"draft":false,"prerelease":true,"assets":[
            {"name":"THIRD-PARTY-LICENSES.txt","size":1,"digest":"sha256:00","browser_download_url":"x"},
            {"name":"mantra.exe","size":5,"digest":"sha256:ab","browser_download_url":url}]})
    }

    #[test]
    fn only_a_newer_release_from_our_page_counts() {
        let ours = |v: &str| release(v, &format!("{FILES}{v}/mantra.exe"));
        let list = json!([ours("v0.1.9"), ours("v0.1.10"), ours("nightly")]);
        assert_eq!(newest(&list, "0.1.9").unwrap().version, "0.1.10");
        assert_eq!(newest(&list, "0.1.10"), None);
        assert_eq!(newest(&list, "0.2.0"), None);
        assert_eq!(newest(&json!([release("v9.0.0", "https://example.com/mantra.exe")]), "0.1.0"), None);
        assert_eq!(newest(&json!({"message":"rate limit"}), "0.1.0"), None);
        let mut draft = ours("v9.0.0");
        draft["draft"] = json!(true);
        assert_eq!(newest(&json!([draft]), "0.1.0"), None);
    }

    #[test]
    fn a_failed_swap_keeps_the_old_program() {
        let dir = std::env::temp_dir().join(format!("mantra-swap-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (me, new) = (dir.join("mantra.exe"), dir.join("mantra.new"));
        fs::write(&me, "old").unwrap();
        assert!(swap(&me, &new).is_err());
        assert_eq!(fs::read(&me).unwrap(), b"old");
        fs::write(&new, "new").unwrap();
        swap(&me, &new).unwrap();
        assert_eq!(fs::read(&me).unwrap(), b"new");
        fs::remove_dir_all(&dir).unwrap();
    }
}
