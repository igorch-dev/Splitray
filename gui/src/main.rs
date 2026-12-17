#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]


mod app;
mod family;
mod family_policy;
mod family_reports;
mod apps;
mod i18n;
mod icons;
mod model;
mod tray;
mod update;
mod vpn;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn root_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("app").join("xray.exe").exists() {
                return dir.to_path_buf();
            }
            let parent = dir.join("..");
            if parent.join("app").join("xray.exe").exists() {
                return parent.canonicalize().unwrap_or(parent);
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn load_state(config: &Path) -> model::State {
    let mut state: model::State = std::fs::read_to_string(config.join("gui.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    state.normalize();
    state
}

fn write(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let root = root_dir();
    let config = model::config_dir(&root);

    // Headless: generate runtime.json and exit.
    if let Some(pos) = args.iter().position(|a| a == "--dump-config") {
        let state = load_state(&config);
        let cfg = model::build_config(&state, vpn::free_port());
        let text = serde_json::to_string_pretty(&cfg).unwrap_or_default();
        let out = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| config.join("runtime.json"));
        write(&out, &text);
        return Ok(());
    }

    // Headless: save the default state to gui.json.
    if let Some(pos) = args.iter().position(|a| a == "--dump-state") {
        let state = load_state(&config);
        let text = serde_json::to_string_pretty(&state).unwrap_or_default();
        let out = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| config.join("gui.json"));
        write(&out, &text);
        return Ok(());
    }

    // Headless: kill-on-close check (Job Object). Exit without stop().
    if args.iter().any(|a| a == "--jobtest") {
        let state = load_state(&config);
        let cfg_path = config.join("jobtest-runtime.json");
        write(
            &cfg_path,
            &serde_json::to_string_pretty(&model::build_config(&state, vpn::free_port())).unwrap_or_default(),
        );
        let log = Arc::new(Mutex::new(VecDeque::new()));
        let log_enabled = Arc::new(AtomicBool::new(true));
        match vpn::VpnProcess::start(
            &root.join("app").join("xray.exe"),
            &cfg_path,
            log.clone(),
            log_enabled,
        ) {
            Ok(p) => {
                let report = format!("pid={}\njob={}\n", p.pid, p.has_job());
                write(&config.join("jobtest.txt"), &report);
                std::thread::sleep(Duration::from_secs(5));
                // Without p.stop() and without Drop: the OS must kill xray when the job handle closes.
                std::process::exit(0);
            }
            Err(e) => write(&config.join("jobtest.txt"), &format!("start_error={e}\n")),
        }
        return Ok(());
    }

    // Headless self-test of core start/stop (TUN, Job Object).
    if args.iter().any(|a| a == "--selftest") {
        let state = load_state(&config);
        let cfg_path = config.join("selftest-runtime.json");
        write(
            &cfg_path,
            &serde_json::to_string_pretty(&model::build_config(&state, vpn::free_port())).unwrap_or_default(),
        );

        let log = Arc::new(Mutex::new(VecDeque::new()));
        let log_enabled = Arc::new(AtomicBool::new(true));
        let mut report = String::new();
        match vpn::VpnProcess::start(
            &root.join("app").join("xray.exe"),
            &cfg_path,
            log.clone(),
            log_enabled,
        ) {
            Ok(mut p) => {
                report.push_str(&format!("pid={}\njob={}\n", p.pid, p.has_job()));
                std::thread::sleep(Duration::from_secs(6));
                report.push_str(&format!("alive_after_6s={}\n", p.alive()));
                p.stop();
                std::thread::sleep(Duration::from_secs(2));
                report.push_str("stopped\n");
            }
            Err(e) => report.push_str(&format!("start_error={e}\n")),
        }
        write(&config.join("selftest.txt"), &report);
        let _ = std::fs::remove_file(&cfg_path);
        return Ok(());
    }

    // Headless: autostart task check (create, dump XML, delete).
    if args.iter().any(|a| a == "--autostart-test") {
        let exe = std::env::current_exe().unwrap_or_else(|_| root.join("Splitray.exe"));
        vpn::set_autostart(true, &exe);
        let on = vpn::autostart_enabled();
        if let Ok(out) = std::process::Command::new("schtasks")
            .args(["/query", "/tn", "Splitray", "/xml"])
            .output()
        {
            let _ = std::fs::create_dir_all(&config);
            let _ = std::fs::write(config.join("autostart.xml"), out.stdout);
        }
        vpn::set_autostart(false, &exe);
        let remains = vpn::autostart_enabled();
        write(
            &config.join("autostart.txt"),
            &format!("created={on}\nremains={remains}\n"),
        );
        return Ok(());
    }

    // Headless: list of discovered programs.
    if args.iter().any(|a| a == "--scan-apps") {
        let list = apps::scan();
        let text = list
            .iter()
            .map(|a| format!("{}\t{}\t{}", a.name, a.key, a.path))
            .collect::<Vec<_>>()
            .join("\n");
        write(&config.join("apps.txt"), &text);
        return Ok(());
    }

    // Headless: check for updates.
    if args.iter().any(|a| a == "--check-update") {
        let text = match update::check_now() {
            Ok(Some(info)) => format!(
                "available={}\nsetup={}\nzip={}\n",
                info.version,
                info.setup_url.unwrap_or_default(),
                info.zip_url.unwrap_or_default()
            ),
            Ok(None) => format!("up_to_date={}\n", update::VERSION),
            Err(e) => format!("error={e}\n"),
        };
        write(&config.join("update.txt"), &text);
        return Ok(());
    }

    // Headless: create/refresh the elevated launch task and exit.
    if args.iter().any(|a| a == "--install-task") {
        let exe = std::env::current_exe().unwrap_or_else(|_| root.join("Splitray.exe"));
        let state = load_state(&config);
        vpn::set_autostart(state.settings.autostart, &exe);
        return Ok(());
    }

    let autostart_launch = args.iter().any(|a| a == "--autostart");

    if !vpn::admin() && !args.iter().any(|a| a == "--no-elevate") {
        let exe = std::env::current_exe().unwrap_or_else(|_| root.join("Splitray.exe"));
        if vpn::gui_running() {
            if !autostart_launch {
                vpn::signal_show();
            }
            return Ok(());
        }
        if vpn::launch_task_ready(&exe) && vpn::run_launch_task() {
            return Ok(());
        }
        if autostart_launch {
            return Ok(());
        }
        vpn::relaunch_elevated();
        return Ok(());
    }

    if !args.iter().any(|a| a == "--no-elevate") && !vpn::single_instance() {
        return Ok(());
    }

    let state = load_state(&config);
    let icon = egui::IconData {
        rgba: tray::icon_rgba(64, true),
        width: 64,
        height: 64,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([880.0, 620.0])
            .with_min_inner_size([880.0, 620.0])
            .with_title("Splitray")
            .with_visible(!state.settings.start_minimized)
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };

    eframe::run_native(
        "Splitray",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
