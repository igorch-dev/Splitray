use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const REPO: &str = "igorch-dev/Splitray";
const MAX_ASSET: u64 = 512 * 1024 * 1024;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
struct Asset {
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub setup_url: Option<String>,
    pub zip_url: Option<String>,
    setup: Option<Asset>,
    zip: Option<Asset>,
}

#[derive(Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading,
    Error(String),
}

pub fn check(slot: Arc<Mutex<UpdateState>>) {
    {
        let Ok(mut state) = slot.lock() else { return };
        if matches!(*state, UpdateState::Checking | UpdateState::Downloading) {
            return;
        }
        *state = UpdateState::Checking;
    }
    std::thread::spawn(move || {
        let result = match do_check() {
            Ok(Some(info)) => UpdateState::Available(info),
            Ok(None) => UpdateState::UpToDate,
            Err(e) => UpdateState::Error(e),
        };
        if let Ok(mut state) = slot.lock() {
            *state = result;
        }
    });
}

pub fn check_now() -> Result<Option<UpdateInfo>, String> {
    do_check()
}

fn system_tool(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join(name)
}

fn curl() -> Command {
    let mut c = Command::new(system_tool("curl.exe"));
    // --disable must be the first argument so per-user curl configuration
    // can't silently change verification, proxy, headers or output handling.
    c.args(["--disable", "--proto", "=https", "--proto-redir", "=https",
        "--fail", "--silent", "--show-error", "--user-agent", "Splitray"]);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn do_check() -> Result<Option<UpdateInfo>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let out = curl()
        .args(["--max-time", "25", "--max-filesize", "2097152", "-H",
            "Accept: application/vnd.github+json"])
        .arg(&url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("GitHub: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("JSON: {e}"))?;
    validate_release(&value, VERSION)
}

fn validate_release(value: &serde_json::Value, current: &str) -> Result<Option<UpdateInfo>, String> {
    let tag = value.get("tag_name").and_then(|v| v.as_str()).ok_or("GitHub API: no release tag")?;
    let version = tag.strip_prefix('v').ok_or("Invalid release tag")?;
    if parse_version(version).is_none() {
        return Err("Invalid stable release version".into());
    }
    if value.get("draft").and_then(|v| v.as_bool()) != Some(false) ||
        value.get("prerelease").and_then(|v| v.as_bool()) != Some(false) {
        return Err("Not a public stable release".into());
    }
    if !is_newer(version, current) {
        return Ok(None);
    }
    let read = |filename: &str| -> Result<Option<Asset>, String> {
        let expected = format!("https://github.com/{REPO}/releases/download/{tag}/{filename}");
        let mut found = None;
        for a in value.get("assets").and_then(|v| v.as_array()).into_iter().flatten() {
            if a.get("name").and_then(|v| v.as_str()) != Some(filename) { continue; }
            if found.is_some() {
                return Err(format!("Duplicate release asset: {filename}"));
            }
            if a.get("browser_download_url").and_then(|v| v.as_str()) != Some(expected.as_str()) {
                return Err(format!("Invalid GitHub download URL: {filename}"));
            }
            let size = a.get("size").and_then(|v| v.as_u64())
                .filter(|n| (1..=MAX_ASSET).contains(n))
                .ok_or_else(|| format!("Invalid asset size: {filename}"))?;
            let sha256 = a.get("digest").and_then(|v| v.as_str()).and_then(|s| s.strip_prefix("sha256:"))
                .filter(|s| is_sha256(s)).ok_or_else(|| format!("Missing SHA-256: {filename}"))?;
            found = Some(Asset {url: expected.clone(), size, sha256: sha256.to_owned()});
        }
        Ok(found)
    };
    let setup = read(&format!("Splitray-{version}-setup.exe"))?;
    let zip = read("Splitray-windows-x64.zip")?;
    if setup.is_none() && zip.is_none() {
        return Err("No verified Splitray assets in the release".into());
    }
    Ok(Some(UpdateInfo {
        version: version.to_owned(),
        setup_url: setup.as_ref().map(|a| a.url.clone()),
        zip_url: zip.as_ref().map(|a| a.url.clone()),
        setup,
        zip,
    }))
}

pub fn install(
    info: UpdateInfo,
    root: PathBuf,
    exe: PathBuf,
    portable: bool,
    slot: Arc<Mutex<UpdateState>>,
) {
    {
        let Ok(mut state) = slot.lock() else { return };
        if matches!(*state, UpdateState::Checking | UpdateState::Downloading) {
            return;
        }
        *state = UpdateState::Downloading;
    }
    std::thread::spawn(move || {
        match prepare_update(&info, &root, &exe, portable) {
            // The updater holds a handle to this PID before waiting. Exiting
            // also closes the Xray job; the updater never kills other apps.
            Ok(()) => std::process::exit(0),
            Err(e) => {
                if let Ok(mut state) = slot.lock() {
                    *state = UpdateState::Error(e);
                }
            }
        }
    });
}

fn prepare_update(info: &UpdateInfo, root: &Path, exe: &Path, portable: bool) -> Result<(), String> {
    let (asset, name) = if portable {
        (info.zip.as_ref().ok_or("No verified portable archive in the release")?, "Splitray-update.zip")
    } else {
        (info.setup.as_ref().ok_or("No verified installer in the release")?, "Splitray-update-setup.exe")
    };

    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
    let dir = std::env::temp_dir().join(format!("Splitray-update-{}-{now}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| format!("Creating update directory: {e}"))?;
    let file = dir.join(name);
    let result = (|| {
        download(asset, &file)?;
        let script = format!(
            "$root='{}'; $exe='{}'; $work='{}'; $package='{}'; $sha256='{}'; $parentId={}; $portable=${};\n{}",
            ps(root), ps(exe), ps(&dir), ps(&file), asset.sha256, std::process::id(),
            if portable {"true"} else {"false"},
            include_str!("update.ps1")
        );
        Command::new(system_tool(r"WindowsPowerShell\v1.0\powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command"])
            .arg(script)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Starting update: {e}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(file);
        let _ = std::fs::remove_dir(dir);
    }
    result
}

fn download(asset: &Asset, path: &Path) -> Result<(), String> {
    let out = curl()
        .args(["--location", "--max-redirs", "5", "--max-time", "900", "--max-filesize"])
        .arg(asset.size.to_string())
        .arg("--output").arg(path).arg(&asset.url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Download: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(asset.size) {
        return Err("Incorrect download size".into());
    }
    let out = Command::new(system_tool("certutil.exe")).arg("-hashfile").arg(path).arg("SHA256")
        .creation_flags(CREATE_NO_WINDOW).output().map_err(|e| format!("SHA-256: {e}"))?;
    if !out.status.success() || !String::from_utf8_lossy(&out.stdout).lines()
        .map(str::trim).any(|line| is_sha256(line) && line.eq_ignore_ascii_case(&asset.sha256)) {
        return Err("Download SHA-256 does not match GitHub".into());
    }
    Ok(())
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ps(path: &Path) -> String {
    path.display().to_string().replace('\'', "''")
}

fn parse_version(v: &str) -> Option<[u64; 3]> {
    let mut parts = v.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) ||
            (p.len() > 1 && p.as_bytes()[0] == b'0') { return None; }
        *n = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_only_stable_versions() {
        assert!(is_newer("0.4.0", "0.3.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.3.0", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        for bad in ["99.0.0-rc.1", "99.0", "99.0.0.foo", "+99.0.0", "99..0", "099.0.0", "99.0.0\n"] {
            assert!(!is_newer(bad, "0.4.0"), "{bad}");
        }
    }

    fn release() -> serde_json::Value {
        json!({"tag_name":"v1.0.0", "draft":false, "prerelease":false,
          "assets":[{"name":"Splitray-1.0.0-setup.exe", "size":12345,
            "browser_download_url": "https://github.com/igorch-dev/Splitray/releases/download/v1.0.0/Splitray-1.0.0-setup.exe",
            "digest":format!("sha256:{}", "a".repeat(64))}]})
    }

    #[test]
    fn accepts_canonical_release_and_never_downgrades() {
        let r = release();
        let info = validate_release(&r, "0.9.9").unwrap().unwrap();
        assert_eq!(info.version, "1.0.0");
        assert_eq!(info.setup.unwrap().size, 12345);
        assert!(info.zip.is_none());
        assert!(validate_release(&r, "1.1.0").unwrap().is_none());
    }

    #[test]
    fn rejects_wrong_url_digest_size_duplicates_and_prerelease() {
        for (field, wrong) in [
            ("browser_download_url", json!("https://example.com/fake.exe")),
            ("digest", json!("sha256:00")), ("digest", json!(null)),
            ("size", json!(0)), ("size", json!(MAX_ASSET+1)),
        ] {
            let mut r = release();
            r["assets"][0][field] = wrong;
            assert!(validate_release(&r, "0.9.9").is_err(), "{field}");
        }
        let mut r = release();
        let a = r["assets"][0].clone();
        r["assets"].as_array_mut().unwrap().push(a);
        assert!(validate_release(&r, "0.9.9").is_err());
        let mut r = release();
        r["prerelease"] = json!(true);
        assert!(validate_release(&r, "0.9.9").is_err());
    }
}
