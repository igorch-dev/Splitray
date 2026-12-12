use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const REPO: &str = "igorch-dev/Splitray";

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub setup_url: Option<String>,
    pub zip_url: Option<String>,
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
    std::thread::spawn(move || {
        if let Ok(mut state) = slot.lock() {
            *state = UpdateState::Checking;
        }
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

fn do_check() -> Result<Option<UpdateInfo>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "25",
            "-H",
            "User-Agent: Splitray",
            "-H",
            "Accept: application/vnd.github+json",
        ])
        .arg(&url)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("curl: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let value: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("JSON: {e}"))?;

    let Some(tag) = value.get("tag_name").and_then(|v| v.as_str()) else {
        let message = value
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("GitHub API: no release data");
        return Err(message.to_string());
    };

    let version = tag.trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("Empty tag_name".into());
    }
    if !is_newer(&version, VERSION) {
        return Ok(None);
    }

    let mut setup_url = None;
    let mut zip_url = None;
    if let Some(assets) = value.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if name.ends_with("-setup.exe") {
                setup_url = Some(url);
            } else if name.ends_with(".zip") {
                zip_url = Some(url);
            }
        }
    }

    Ok(Some(UpdateInfo {
        version,
        setup_url,
        zip_url,
    }))
}

pub fn install(
    info: UpdateInfo,
    root: PathBuf,
    exe: PathBuf,
    portable: bool,
    slot: Arc<Mutex<UpdateState>>,
) {
    std::thread::spawn(move || {
        if let Ok(mut state) = slot.lock() {
            *state = UpdateState::Downloading;
        }

        let result = if portable {
            install_portable(&info, &root, &exe)
        } else {
            install_setup(&info, &exe)
        };

        match result {
            Ok(()) => {
                std::thread::sleep(Duration::from_millis(400));
                // The Job Object kills xray; the updater restarts Splitray.
                std::process::exit(0);
            }
            Err(e) => {
                if let Ok(mut state) = slot.lock() {
                    *state = UpdateState::Error(e);
                }
            }
        }
    });
}

fn install_setup(info: &UpdateInfo, exe: &Path) -> Result<(), String> {
    let url = info
        .setup_url
        .as_ref()
        .ok_or("No installer in the release")?;
    let setup = std::env::temp_dir().join("Splitray-update-setup.exe");
    download(url, &setup)?;

    let script = std::env::temp_dir().join("splitray-update.cmd");
    let body = format!(
        "@echo off\r\n\
         start \"\" /wait \"{}\" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS\r\n\
         start \"\" \"{}\"\r\n\
         del \"%~f0\" >nul 2>&1\r\n",
        setup.display(),
        exe.display()
    );
    std::fs::write(&script, body).map_err(|e| format!("cmd file: {e}"))?;
    Command::new("cmd")
        .arg("/c")
        .arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("starting the installer: {e}"))?;
    Ok(())
}

fn install_portable(info: &UpdateInfo, root: &Path, exe: &Path) -> Result<(), String> {
    let url = info.zip_url.as_ref().ok_or("No zip archive in the release")?;
    let zip = std::env::temp_dir().join("Splitray-update.zip");
    download(url, &zip)?;

    let script = std::env::temp_dir().join("splitray-update.ps1");
    let body = format!(
        "Start-Sleep -Seconds 2\r\n\
         $tmp = Join-Path $env:TEMP ('splitray-upd-' + [guid]::NewGuid().ToString())\r\n\
         Expand-Archive -LiteralPath '{}' -DestinationPath $tmp -Force\r\n\
         Copy-Item (Join-Path $tmp 'Splitray\\*') '{}' -Recurse -Force\r\n\
         Remove-Item $tmp -Recurse -Force\r\n\
         Start-Process '{}'\r\n\
         Remove-Item $MyInvocation.MyCommand.Path -Force\r\n",
        ps(&zip),
        ps(root),
        ps(exe)
    );
    std::fs::write(&script, body).map_err(|e| format!("ps file: {e}"))?;
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("starting the update: {e}"))?;
    Ok(())
}

fn download(url: &str, path: &Path) -> Result<(), String> {
    let out = Command::new("curl")
        .args([
            "-L",
            "--fail",
            "-sS",
            "--max-time",
            "900",
            "-H",
            "User-Agent: Splitray",
            "-o",
        ])
        .arg(path)
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("curl: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err("The downloaded file is empty".into());
    }
    Ok(())
}

fn ps(path: &Path) -> String {
    path.display().to_string().replace('\'', "''")
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let a = parse(candidate);
    let b = parse(current);
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = *a.get(i).unwrap_or(&0);
        let y = *b.get(i).unwrap_or(&0);
        if x != y {
            return x > y;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.4.0", "0.3.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.3.0", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0"));
    }
}
