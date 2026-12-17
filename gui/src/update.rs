use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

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
pub struct PreparedUpdate {
    pub version: String,
    path: PathBuf,
    asset: Asset,
    pub portable: bool,
}

#[derive(Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading,
    Ready(PreparedUpdate),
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
    c.args([
        "--disable",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--fail",
        "--silent",
        "--show-error",
        "--user-agent",
        "Splitray",
    ]);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn do_check() -> Result<Option<UpdateInfo>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let out = curl()
        .args([
            "--max-time",
            "25",
            "--max-filesize",
            "2097152",
            "-H",
            "Accept: application/vnd.github+json",
        ])
        .arg(&url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "GitHub: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("JSON: {e}"))?;
    validate_release(&value, VERSION)
}

fn validate_release(
    value: &serde_json::Value,
    current: &str,
) -> Result<Option<UpdateInfo>, String> {
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or("GitHub API: no release tag")?;
    let version = tag.strip_prefix('v').ok_or("Invalid release tag")?;
    if parse_version(version).is_none() {
        return Err("Invalid stable release version".into());
    }
    if value.get("draft").and_then(|v| v.as_bool()) != Some(false)
        || value.get("prerelease").and_then(|v| v.as_bool()) != Some(false)
    {
        return Err("Not a public stable release".into());
    }
    if !is_newer(version, current) {
        return Ok(None);
    }
    let read = |filename: &str| -> Result<Option<Asset>, String> {
        let expected = format!("https://github.com/{REPO}/releases/download/{tag}/{filename}");
        let mut found = None;
        for a in value
            .get("assets")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if a.get("name").and_then(|v| v.as_str()) != Some(filename) {
                continue;
            }
            if found.is_some() {
                return Err(format!("Duplicate release asset: {filename}"));
            }
            if a.get("browser_download_url").and_then(|v| v.as_str()) != Some(expected.as_str()) {
                return Err(format!("Invalid GitHub download URL: {filename}"));
            }
            let size = a
                .get("size")
                .and_then(|v| v.as_u64())
                .filter(|n| (1..=MAX_ASSET).contains(n))
                .ok_or_else(|| format!("Invalid asset size: {filename}"))?;
            let sha256 = a
                .get("digest")
                .and_then(|v| v.as_str())
                .and_then(|s| s.strip_prefix("sha256:"))
                .filter(|s| is_sha256(s))
                .ok_or_else(|| format!("Missing SHA-256: {filename}"))?;
            found = Some(Asset {
                url: expected.clone(),
                size,
                sha256: sha256.to_owned(),
            });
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

/// Download and verify only. A worker cannot start setup or exit Splitray.
pub fn prepare(info: UpdateInfo, portable: bool, slot: Arc<Mutex<UpdateState>>) -> bool {
    {
        let Ok(mut state) = slot.lock() else {
            return false;
        };
        if !matches!(&*state, UpdateState::Available(available) if available.version == info.version)
        {
            return false;
        }
        *state = UpdateState::Downloading;
    }
    std::thread::spawn(move || {
        let result = match prepare_update(&info, portable) {
            Ok(ready) => UpdateState::Ready(ready),
            Err(e) => UpdateState::Error(e),
        };
        if let Ok(mut state) = slot.lock() {
            *state = result;
        }
    });
    true
}

fn prepare_update(info: &UpdateInfo, portable: bool) -> Result<PreparedUpdate, String> {
    let (asset, name) = if portable {
        (
            info.zip
                .as_ref()
                .ok_or("No verified portable archive in the release")?,
            format!("Splitray-{}-windows-x64.zip", info.version),
        )
    } else {
        (
            info.setup
                .as_ref()
                .ok_or("No verified installer in the release")?,
            format!("Splitray-{}-setup.exe", info.version),
        )
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("Splitray-update-{}-{now}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| format!("Creating update directory: {e}"))?;
    let path = dir.join(name);
    let result = download(asset, &path)
        .and_then(|_| verify_file(&path, asset))
        .map(|_| ());
    if let Err(e) = result {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
        return Err(e);
    }
    Ok(PreparedUpdate {
        version: info.version.clone(),
        path,
        asset: asset.clone(),
        portable,
    })
}

pub struct SetupProcess(HANDLE);

impl SetupProcess {
    pub fn running(&self) -> bool {
        (unsafe { WaitForSingleObject(self.0, 0) }) == WAIT_TIMEOUT
    }
}

impl Drop for SetupProcess {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Open the visible setup wizard, never a hidden helper. The GUI decides when to close.
pub fn open_prepared(update: &PreparedUpdate) -> Result<Option<SetupProcess>, String> {
    let _locked = verify_file(&update.path, &update.asset)?;
    if update.portable {
        return open_shell(update.path.parent().ok_or("No download folder")?).map(|_| None);
    }
    let path = HSTRING::from(update.path.as_os_str());
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(path.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut launch) }.map_err(|e| {
        if e.code() == windows::core::HRESULT::from_win32(1223) {
            "Installer launch cancelled".to_owned()
        } else {
            format!("Starting setup: {e}")
        }
    })?;
    if launch.hProcess.is_invalid() {
        return Err("Windows did not start the installer".into());
    }
    Ok(Some(SetupProcess(launch.hProcess)))
}

pub fn open_releases() -> Result<(), String> {
    open_shell(Path::new("https://github.com/igorch-dev/Splitray/releases"))
}

fn open_shell(target: &Path) -> Result<(), String> {
    let file = HSTRING::from(target.as_os_str());
    let result = unsafe { ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL) };
    if (result.0 as isize) > 32 {
        Ok(())
    } else {
        Err("Windows could not open the target".into())
    }
}

fn download(asset: &Asset, path: &Path) -> Result<(), String> {
    let out = curl()
        .args([
            "--location",
            "--max-redirs",
            "5",
            "--max-time",
            "900",
            "--max-filesize",
        ])
        .arg(asset.size.to_string())
        .arg("--output")
        .arg(path)
        .arg(&asset.url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Download: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(asset.size) {
        return Err("Incorrect download size".into());
    }
    Ok(())
}

fn verify_file(path: &Path, asset: &Asset) -> Result<File, String> {
    // Deny writes and replacement while hashing and handing the installer to Windows.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .map_err(|e| format!("Opening the download: {e}"))?;
    if file.metadata().map(|m| m.len()).ok() != Some(asset.size) {
        return Err("Incorrect download size".into());
    }
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Reading the download: {e}"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&asset.sha256) {
        return Err("Download SHA-256 does not match GitHub".into());
    }
    Ok(file)
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_version(v: &str) -> Option<[u64; 3]> {
    let mut parts = v.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let p = parts.next()?;
        if p.is_empty()
            || !p.bytes().all(|b| b.is_ascii_digit())
            || (p.len() > 1 && p.as_bytes()[0] == b'0')
        {
            return None;
        }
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
    #[ignore = "requires the actual built Inno installer on an isolated GitHub Windows runner"]
    fn verified_installer_handoff_opens_a_visible_wizard() {
        use std::time::{Duration, Instant};
        use windows::Win32::System::Threading::GetProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowTextW, IsWindowVisible,
        };
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        assert_eq!(
            std::env::var("RUNNER_ENVIRONMENT").as_deref(),
            Ok("github-hosted")
        );
        let path = PathBuf::from(std::env::var_os("SPLITRAY_TEST_SETUP").expect("compiled setup"))
            .canonicalize()
            .unwrap();
        assert_eq!(
            path.file_name().unwrap(),
            format!("Splitray-{VERSION}-setup.exe").as_str()
        );
        // This is the locally built CI artifact, not a third-party download.
        let bytes = std::fs::read(&path).unwrap();
        let package = PreparedUpdate {
            version: VERSION.into(),
            path,
            portable: false,
            asset: Asset {
                url: String::new(),
                size: bytes.len() as u64,
                sha256: format!("{:x}", Sha256::digest(&bytes)),
            },
        };
        let process = open_prepared(&package).unwrap().expect("Setup process");
        let pid = unsafe { GetProcessId(process.0) };
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut visible = false;
        while Instant::now() < deadline {
            if let Ok(window) = unsafe { FindWindowW(w!("TWizardForm"), PCWSTR::null()) } {
                let mut title = [0u16; 120];
                let len = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
                if unsafe { IsWindowVisible(window) }.as_bool()
                    && String::from_utf16_lossy(&title[..len]).contains("Splitray")
                {
                    visible = true;
                    break;
                }
            }
            if !process.running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Only the isolated fixture process tree, never the product or a user's process.
        if pid != 0 && process.running() {
            let _ = Command::new(system_tool("taskkill.exe"))
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let _ = unsafe { WaitForSingleObject(process.0, 5000) };
        }
        assert!(
            visible,
            "verified package did not open a visible Splitray setup wizard"
        );
    }

    #[test]
    fn download_state_cannot_start_an_unrequested_install() {
        let info = validate_release(&release(), "0.9.9").unwrap().unwrap();
        let slot = Arc::new(Mutex::new(UpdateState::Idle));
        assert!(!prepare(info.clone(), false, slot.clone()));
        assert!(matches!(*slot.lock().unwrap(), UpdateState::Idle));
        *slot.lock().unwrap() = UpdateState::Downloading;
        assert!(!prepare(info, false, slot.clone()));
        assert!(matches!(*slot.lock().unwrap(), UpdateState::Downloading));
    }

    #[test]
    fn launch_rechecks_size_and_sha256_and_locks_payload() {
        let name = format!(
            "splitray-sha-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(name);
        let bytes = b"fixture, never executed";
        std::fs::write(&path, bytes).unwrap();
        let asset = Asset {
            url: String::new(),
            size: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        };
        let guard = verify_file(&path, &asset).unwrap();
        assert!(std::fs::OpenOptions::new().write(true).open(&path).is_err());
        drop(guard);
        let mut bad = asset.clone();
        bad.size += 1;
        assert!(verify_file(&path, &bad).is_err());
        bad = asset.clone();
        bad.sha256 = "0".repeat(64);
        assert!(verify_file(&path, &bad).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn compares_only_stable_versions() {
        assert!(is_newer("0.4.0", "0.3.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.3.0", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        for bad in [
            "99.0.0-rc.1",
            "99.0",
            "99.0.0.foo",
            "+99.0.0",
            "99..0",
            "099.0.0",
            "99.0.0\n",
        ] {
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
            (
                "browser_download_url",
                json!("https://example.com/fake.exe"),
            ),
            ("digest", json!("sha256:00")),
            ("digest", json!(null)),
            ("size", json!(0)),
            ("size", json!(MAX_ASSET + 1)),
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
