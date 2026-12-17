use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThreadId, OpenEventW, OpenMutexW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, IsUserAnAdmin, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, SetForegroundWindow, ShowWindow, GWL_STYLE,
    SET_WINDOW_POS_FLAGS, STYLESTRUCT, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNORMAL,
    WINDOWPOS, WM_NCDESTROY, WM_STYLECHANGING, WM_WINDOWPOSCHANGING, WS_VISIBLE,
};

use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TASK_NAME: &str = "Splitray";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

/// Pick a free localhost port for the Xray API.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|addr| addr.port())
        .unwrap_or(18085)
}

fn run_hidden(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
}

/// The task exists and can launch this executable elevated.
pub fn launch_task_ready(exe: &Path) -> bool {
    let mut cmd = Command::new("schtasks");
    cmd.creation_flags(CREATE_NO_WINDOW)
        .args(["/query", "/tn", TASK_NAME, "/xml"]);
    let Ok(output) = cmd.output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let text = output_text(&output.stdout);
    let path = exe.display().to_string();
    text.contains(&path) || text.contains(&xml_escape(&path))
}

/// Start the elevated task without a UAC prompt.
pub fn run_launch_task() -> bool {
    let mut cmd = Command::new("schtasks");
    cmd.args(["/run", "/tn", TASK_NAME]);
    run_hidden(&mut cmd);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Is the GUI already running? Used to bring it to the front instead of
/// starting a second instance.
pub fn gui_running() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\SplitrayGui")) {
            Ok(handle) => {
                let _ = CloseHandle(handle);
                true
            }
            Err(_) => false,
        }
    }
}

/// Ask the running GUI to show its window.
pub fn signal_show() {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\SplitrayShow")) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

const STARTUP_VISIBILITY_SUBCLASS: usize = 1;

fn own_gui_window() -> Option<HWND> {
    let mut previous = None;
    loop {
        // Only the main window on this GUI thread, never another program's
        // window (or an elevated instance in another Windows session).
        let hwnd = unsafe { FindWindowExW(None, previous, PCWSTR::null(), w!("Splitray")).ok()? };
        let thread_id = unsafe { GetWindowThreadProcessId(hwnd, None) };
        if thread_id != 0 && thread_id == unsafe { GetCurrentThreadId() } {
            return Some(hwnd);
        }
        previous = Some(hwnd);
    }
}

fn suppress_startup_show(flags: SET_WINDOW_POS_FLAGS) -> SET_WINDOW_POS_FLAGS {
    if flags.contains(SWP_SHOWWINDOW) {
        SET_WINDOW_POS_FLAGS((flags.0 & !SWP_SHOWWINDOW.0) | SWP_NOACTIVATE.0)
    } else {
        flags
    }
}

unsafe extern "system" fn startup_visibility_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        // In this message lparam points to the mutable WINDOWPOS supplied by Win32.
        if let Some(position) = unsafe { (lparam.0 as *mut WINDOWPOS).as_mut() } {
            position.flags = suppress_startup_show(position.flags);
        }
    } else if msg == WM_STYLECHANGING && wparam.0 as i32 == GWL_STYLE.0 {
        // Winit also writes the requested WS_VISIBLE style after ShowWindow.
        // Leave unrelated styles and all extended styles unchanged.
        if let Some(style) = unsafe { (lparam.0 as *mut STYLESTRUCT).as_mut() } {
            style.styleNew &= !WS_VISIBLE.0;
        }
    } else if msg == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(startup_visibility_proc), id) };
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// eframe 0.37 starts the Win32 window hidden but unconditionally shows it
/// after the first paint. Keep it genuinely out of the taskbar until Open.
pub fn hold_startup_window_hidden() {
    if let Some(hwnd) = own_gui_window() {
        let _ = unsafe {
            SetWindowSubclass(hwnd, Some(startup_visibility_proc), STARTUP_VISIBILITY_SUBCLASS, 0)
        };
    }
}

/// Bring the main window to the front after a tray or second-launch request.
pub fn force_show_window() {
    if let Some(hwnd) = own_gui_window() {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(startup_visibility_proc), STARTUP_VISIBILITY_SUBCLASS);
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Create the named event and return a flag that becomes true when another
/// launch asks the already running GUI to show itself.
pub fn spawn_show_listener(ctx: egui::Context) -> Arc<AtomicBool> {
    let requested = Arc::new(AtomicBool::new(false));
    let flag = requested.clone();
    thread::spawn(move || {
        let Ok(event) = (unsafe { CreateEventW(None, false, false, w!("Local\\SplitrayShow")) })
        else {
            return;
        };
        loop {
            if unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
                flag.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
        }
    });
    requested
}

/// Create or update the "Splitray" scheduled task. With `autostart` the task
/// also starts at logon; without it the task only runs on demand. In both
/// cases it runs with highest privileges, so `run_launch_task` needs no UAC.
pub fn set_autostart(autostart: bool, exe: &Path) {
    set_run_entry(autostart, exe);

    let path = std::env::temp_dir().join(format!("splitray-task-{}.xml", std::process::id()));
    if write_utf16(&path, &task_xml(exe)).is_err() {
        return;
    }
    let mut cmd = Command::new("schtasks");
    cmd.args(["/create", "/tn", TASK_NAME, "/xml"])
        .arg(&path)
        .arg("/f");
    run_hidden(&mut cmd);
    let _ = cmd.status();
    let _ = std::fs::remove_file(path);
}

fn set_run_entry(autostart: bool, exe: &Path) {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) else {
        return;
    };
    if autostart {
        let value = format!("\"{}\" --autostart", exe.display());
        let _ = key.set_value("Splitray", &value);
    } else {
        let _ = key.delete_value("Splitray");
    }
}

pub fn autostart_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>("Splitray"))
        .is_ok()
}

/// Replace the running core's routing rules through the Xray API.
pub fn apply_routing(
    xray: &Path,
    port: u16,
    routing: &serde_json::Value,
) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("splitray-routing-{}.json", std::process::id()));
    let payload = serde_json::json!({ "routing": routing });
    let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;

    let mut cmd = Command::new(xray);
    cmd.args(["api", "adrules"])
        .arg(format!("--server=127.0.0.1:{port}"))
        .arg(&path)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null());

    let mut last = String::new();
    for attempt in 0..3 {
        let output = cmd.output();
        let output = match output {
            Ok(output) => output,
            Err(e) => {
                last = e.to_string();
                if attempt < 2 {
                    thread::sleep(std::time::Duration::from_millis(150));
                }
                continue;
            }
        };
        if output.status.success() {
            let _ = std::fs::remove_file(&path);
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        last = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("xray api exited with {}", output.status)
        };
        if attempt < 2 {
            thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    let _ = std::fs::remove_file(&path);
    Err(last)
}

fn task_xml(exe: &Path) -> String {
    let command = xml_escape(&exe.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Splitray elevated launcher</Description>
  </RegistrationInfo>
  <Triggers />
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
    </Exec>
  </Actions>
</Task>
"#
    )
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn write_utf16(path: &Path, text: &str) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(path, bytes)
}

fn output_text(bytes: &[u8]) -> String {
    let utf16 = bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE
        || bytes.len() >= 4 && bytes[0] == b'<' && bytes[1] == 0;
    if utf16 {
        let start = if bytes[0] == 0xFF { 2 } else { 0 };
        let units: Vec<u16> = bytes[start..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Single GUI instance: otherwise two processes would share one TUN.
pub fn single_instance() -> bool {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    unsafe {
        let handle = match CreateMutexW(None, true, w!("Local\\SplitrayGui")) {
            Ok(h) => h,
            Err(_) => return true,
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return false;
        }
        // Keep the handle until the process exits — the system releases the mutex.
        let _ = handle;
        true
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn relaunch_elevated() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let file = wide(exe.as_os_str());
    let verb = wide(OsStr::new("runas"));
    let params = wide(OsStr::new("--elevated"));
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn push_log(log: &Arc<Mutex<VecDeque<String>>>, line: impl Into<String>) {
    let mut l = log.lock().unwrap();
    l.push_back(line.into());
    while l.len() > 3000 {
        l.pop_front();
    }
}

fn pipe<R: Read + Send + 'static>(
    r: R,
    log: Arc<Mutex<VecDeque<String>>>,
    enabled: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let reader = BufReader::new(r);
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if enabled.load(Ordering::Relaxed) {
                        let l = l.trim_end().to_string();
                        if !l.is_empty() {
                            push_log(&log, l);
                        }
                    }
                }
                Err(_) => break,
            }
        }
    });
}

fn assign_job(child: &Child) -> Option<HANDLE> {
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size,
        )
        .is_err()
        {
            let _ = CloseHandle(job);
            return None;
        }
        let handle = HANDLE(child.as_raw_handle() as _);
        if AssignProcessToJobObject(job, handle).is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(job)
    }
}

pub struct VpnProcess {
    child: Child,
    job: Option<HANDLE>,
    pub pid: u32,
}

impl VpnProcess {
    pub fn start(
        xray: &Path,
        config: &Path,
        log: Arc<Mutex<VecDeque<String>>>,
        log_enabled: Arc<AtomicBool>,
    ) -> std::io::Result<Self> {
        let mut child = Command::new(xray)
            .arg("run")
            .arg("-c")
            .arg(config)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let pid = child.id();
        let job = assign_job(&child);

        if let Some(out) = child.stdout.take() {
            pipe(out, log.clone(), log_enabled.clone());
        }
        if let Some(err) = child.stderr.take() {
            pipe(err, log, log_enabled);
        }

        Ok(Self { child, job, pid })
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn has_job(&self) -> bool {
        self.job.is_some()
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(job) = self.job.take() {
            unsafe {
                let _ = CloseHandle(job);
            }
        }
    }
}

impl Drop for VpnProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_guard_filters_only_window_show_and_activation() {
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOSIZE};
        assert_eq!(suppress_startup_show(SWP_NOMOVE | SWP_NOSIZE), SWP_NOMOVE | SWP_NOSIZE);
        assert_eq!(
            suppress_startup_show(SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE),
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE
        );
    }

    #[test]
    fn startup_guard_keeps_real_win32_window_hidden_until_released() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetWindowLongW, IsWindowVisible, SetWindowLongW,
            SetWindowPos, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        };
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }
        // A genuine User32 window on this test thread; no Explorer, Winit, or OpenGL.
        let window = TestWindow(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Splitray isolated visibility fixture"),
                WS_OVERLAPPEDWINDOW,
                0, 0, 64, 64,
                None, None, None, None,
            )
        }.expect("create isolated Win32 test window"));
        let hwnd = window.0;
        let show = || unsafe {
            SetWindowPos(
                hwnd, None, 0, 0, 0, 0,
                SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
            ).expect("try showing isolated Win32 test window");
        };
        assert!(unsafe {
            SetWindowSubclass(hwnd, Some(startup_visibility_proc), STARTUP_VISIBILITY_SUBCLASS, 0)
        }.as_bool());
        show();
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
        // This is the second first-show path used by winit.
        unsafe { SetWindowLongW(hwnd, GWL_STYLE, style | WS_VISIBLE.0 as i32) };
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert_eq!(unsafe { GetWindowLongW(hwnd, GWL_STYLE) }, style);
        assert!(unsafe {
            RemoveWindowSubclass(hwnd, Some(startup_visibility_proc), STARTUP_VISIBILITY_SUBCLASS)
        }.as_bool());
        show();
        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
    }

    #[test]
    fn task_xml_has_no_trigger() {
        let exe = Path::new(r"C:\Program Files\Splitray\Splitray.exe");
        let xml = task_xml(exe);
        assert!(xml.contains("<Triggers />"));
        assert!(!xml.contains("<LogonTrigger>"));
        assert!(xml.contains(r"<Command>C:\Program Files\Splitray\Splitray.exe</Command>"));
    }

    #[test]
    fn xml_escape_handles_ampersands() {
        assert_eq!(xml_escape(r"C:\A&B\app.exe"), r"C:\A&amp;B\app.exe");
    }

    #[test]
    fn output_text_decodes_utf8_and_utf16() {
        assert_eq!(output_text(b"hello"), "hello");
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "hello".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(output_text(&utf16), "hello");
    }
}
