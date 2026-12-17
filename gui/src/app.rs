use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Color32, RichText, Vec2};

use crate::apps::{self, AppEntry};
use crate::family::{self, Upload, UploadMethod};
use crate::family_policy::{self, Mode, Policy};
use crate::family_reports::{self, CatalogRequest, Report};
use crate::i18n::{self, t, Lang};
use crate::model::{self, State};
use crate::tray::{Tray, TrayAction};
use crate::update::{self, UpdateInfo, UpdateState};
use crate::vpn::{self, VpnProcess};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppList {
    Black,
    White,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Server,
    Split,
    Log,
    Settings,
    About,
}

struct FamilyTrial {
    started: Instant,
    old: State,
    was_running: bool,
    revision: Option<u64>,
}

pub struct App {
    family: Option<crate::family::Sync>,
    family_key: String,
    family_status: &'static str,
    family_rollback: Option<FamilyTrial>,
    family_policy: Option<Policy>,
    family_next_server: Option<model::Server>,
    family_report_key: Option<String>,
    family_last_report: Option<(Instant, bool, u64, u64, Mode, usize)>,
    family_catalog: Option<CatalogRequest>,
    family_catalog_attempt: Option<(String, Instant, bool)>,
    family_report_retry: Option<Instant>,
    root: PathBuf,
    config: PathBuf,
    exe: PathBuf,
    state: State,
    tab: Tab,
    log: Arc<Mutex<VecDeque<String>>>,
    log_enabled: Arc<AtomicBool>,
    proc: Option<VpnProcess>,
    api_port: Option<u16>,
    started_at: Option<Instant>,
    import_text: String,
    toast: String,
    toast_at: Option<Instant>,
    error: Option<String>,
    tray: Option<Tray>,
    allow_close: bool,
    apps: Vec<AppEntry>,
    apps_slot: Arc<Mutex<Option<Vec<AppEntry>>>>,
    apps_scanned: bool,
    app_filter_black: String,
    app_filter_white: String,
    app_picker_open: [bool; 2],
    app_icons: HashMap<String, Option<egui::TextureHandle>>,
    show_requested: Arc<AtomicBool>,
    startup_shown: bool,
    site_input: String,
    update_slot: Arc<Mutex<UpdateState>>,
    update_state: UpdateState,
    setup_process: Option<update::SetupProcess>,
    update_open_error: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let root = find_root();
        let config = model::config_dir(&root);
        let mut state = load_state(&config);
        i18n::set_lang(Lang::from_code(&state.settings.language));
        let exe = std::env::current_exe().unwrap_or_else(|_| root.join("Splitray.exe"));

        let no_elevate = std::env::args().any(|a| a == "--no-elevate");
        if vpn::admin() && !no_elevate {
            vpn::set_autostart(state.settings.autostart, &exe);
        }

        cc.egui_ctx.request_repaint();

        let initial_tab = if std::env::args().any(|a| a == "--tab-about") {
            Tab::About
        } else if std::env::args().any(|a| a == "--tab-split") {
            Tab::Split
        } else if std::env::args().any(|a| a == "--tab-settings") {
            Tab::Settings
        } else if std::env::args().any(|a| a == "--tab-log") {
            Tab::Log
        } else {
            Tab::Server
        };

        let apps_slot = Arc::new(Mutex::new(None));
        apps::spawn_scan(apps_slot.clone());

        let log_enabled = Arc::new(AtomicBool::new(false));

        let update_slot = Arc::new(Mutex::new(UpdateState::Idle));
        if state.settings.auto_update {
            update::check(update_slot.clone());
        }

        let auto_start = state.settings.vpn_on_start && !no_elevate;

        let family = Self::family_sync(&config, &mut state, cc.egui_ctx.clone());
        let mut app = Self {
            family,
            family_status: "Checking GitHub",
            family_key: String::new(),
            family_rollback: None,
            family_policy: None,
            family_next_server: None,
            family_report_key: None,
            family_last_report: None,
            family_catalog: None,
            family_catalog_attempt: None,
            family_report_retry: None,
            root,
            config,
            exe,
            state,
            tab: initial_tab,
            log: Arc::new(Mutex::new(VecDeque::new())),
            log_enabled,
            proc: None,
            api_port: None,
            started_at: None,
            import_text: String::new(),
            toast: String::new(),
            toast_at: None,
            error: None,
            tray: None,
            allow_close: true,
            apps: Vec::new(),
            apps_slot,
            apps_scanned: false,
            app_filter_black: String::new(),
            app_filter_white: String::new(),
            app_picker_open: [false; 2],
            app_icons: HashMap::new(),
            show_requested: vpn::spawn_show_listener(cc.egui_ctx.clone()),
            startup_shown: false,
            site_input: String::new(),
            update_slot,
            update_state: UpdateState::Idle,
            setup_process: None,
            update_open_error: None,
        };
        // Create the tray before suppressing the window: a missing tray icon must
        // never leave the user with no way to reach Splitray.
        app.ensure_tray();
        if app.state.settings.start_minimized && app.tray.is_some() {
            vpn::hold_startup_window_hidden();
        }
        if auto_start {
            app.start();
        }
        app
    }

    fn notify(&mut self, text: impl Into<String>) {
        self.toast = text.into();
        self.toast_at = Some(Instant::now());
        self.error = None;
    }

    fn set_language(&mut self, lang: Lang) {
        i18n::set_lang(lang);
        self.state.settings.language = lang.code().to_string();
        self.persist();
        self.sync_tray();
        if let Some(tray) = self.tray.as_mut() {
            tray.refresh_labels(self.proc.is_some(), self.state.settings.autostart);
        }
    }

    fn persist(&mut self) {
        if self.family_rollback.is_some() {
            return;
        }
        self.state.normalize();
        match save_state(&self.config, &self.state) {
            Ok(()) => self.notify(t("Saved")),
            Err(e) => self.error = Some(t("Could not write gui.json: {e}").replace("{e}", &e.to_string())),
        }
    }

    fn family_sync(config: &Path, state: &mut State, ctx: egui::Context) -> Option<family::Sync> {
        if !family::configured() { return None; }
        if !family_policy::valid_id(&state.family_control.id) {
            state.family_control = Default::default();
            state.family_control.id = family_reports::new_device_id().ok()?;
            if save_state(config, state).is_err() { return None; }
        }
        family::Sync::spawn(ctx, state.family_control.id.clone())
    }

    fn start(&mut self) { self.start_inner(true); }

    fn start_inner(&mut self, persist: bool) {
        if self.proc.is_some() {
            return;
        }
        let Some(server) = self.state.active_server() else {
            self.error = Some(t("Add a server").into());
            return;
        };
        if server.address.trim().is_empty() || server.uuid.trim().is_empty() {
            self.error = Some(t("Fill in the server address and UUID").into());
            return;
        }
        if server.security != "none" && server.sni.trim().is_empty() {
            self.error = Some(t("Fill in SNI / serverName").into());
            return;
        }
        if server.security == "reality" && server.public_key.trim().is_empty() {
            self.error = Some(t("Fill in the Reality publicKey").into());
            return;
        }

        if persist { self.persist(); }

        let api_port = vpn::free_port();
        let cfg = model::build_config(&self.state, api_port);
        let cfg_path = self.config.join("runtime.json");
        if let Some(dir) = cfg_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string_pretty(&cfg).unwrap_or_default();
        if let Err(e) = std::fs::write(&cfg_path, text) {
            self.error = Some(t("Could not write runtime.json: {e}").replace("{e}", &e.to_string()));
            return;
        }

        let xray = self.root.join("app").join("xray.exe");
        if !xray.exists() {
            self.error = Some(t("Not found: {}").replace("{}", &xray.display().to_string()));
            return;
        }

        match VpnProcess::start(
            &xray,
            &cfg_path,
            self.log.clone(),
            self.log_enabled.clone(),
        ) {
            Ok(p) => {
                vpn::push_log(&self.log, format!("[gui] xray started, PID {}", p.pid));
                self.proc = Some(p);
                self.api_port = Some(api_port);
                self.started_at = Some(Instant::now());
                self.notify(t("VPN started"));
            }
            Err(e) => self.error = Some(t("Could not start xray: {e}").replace("{e}", &e.to_string())),
        }
        self.sync_tray();
    }

    fn stop(&mut self) {
        if let Some(trial) = self.family_rollback.take() {
            self.state = trial.old;
        }
        if let Some(mut p) = self.proc.take() {
            vpn::push_log(&self.log, format!("[gui] stopping xray, PID {}", p.pid));
            p.stop();
            self.notify(t("VPN stopped"));
        }
        self.api_port = None;
        self.started_at = None;
        self.sync_tray();
    }

    fn apply_routing(&mut self) {
        if self.family_rollback.is_some() { return; }
        if self.state.family_control.routing.take().is_some() {
            self.persist();
        }
        let Some(port) = self.api_port else {
            return;
        };
        if self.proc.is_none() {
            return;
        }
        let xray = self.root.join("app").join("xray.exe");
        if let Ok(text) = serde_json::to_string_pretty(&model::build_config(&self.state, port)) {
            let _ = std::fs::write(self.config.join("runtime.json"), text);
        }
        let routing = model::routing_config(&self.state);
        match vpn::apply_routing(&xray, port, &routing) {
            Ok(()) => vpn::push_log(&self.log, "[gui] routing updated"),
            Err(e) => {
                vpn::push_log(&self.log, format!("[gui] routing update failed: {e}"));
                self.error = Some(
                    t("Could not apply routing: {e}").replace("{e}", &e.to_string()),
                );
            }
        }
    }

    fn sync_tray(&mut self) {
        if let Some(tray) = self.tray.as_mut() {
            tray.sync(self.proc.is_some(), self.state.settings.autostart);
        }
    }

    fn ensure_tray(&mut self) {
        self.tray = Tray::new(self.proc.is_some(), self.state.settings.autostart);
        self.allow_close = self.tray.is_none();

        if std::env::args().any(|a| a == "--tray-selftest") {
            let status = if self.tray.is_some() {
                "tray=ok"
            } else {
                "tray=failed"
            };
            let _ = std::fs::create_dir_all(&self.config);
            let _ = std::fs::write(self.config.join("trayselftest.txt"), status);
            std::process::exit(0);
        }

        if self.tray.is_some() {
            vpn::push_log(&self.log, "[gui] tray: ok");
        } else {
            vpn::push_log(&self.log, "[gui] tray: failed to create");
            self.error = Some(t("Could not create the tray icon").into());
        }
    }

    fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        vpn::force_show_window();
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if self.allow_close {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        let actions = match self.tray.as_ref() {
            Some(tray) => tray.poll(),
            None => return,
        };
        if actions.is_empty() {
            return;
        }

        for action in actions {
            match action {
                TrayAction::Open => self.show_window(ctx),
                TrayAction::Toggle => {
                    if self.proc.is_some() {
                        self.stop();
                    } else {
                        self.start();
                    }
                }
                TrayAction::Exit => {
                    self.allow_close = true;
                    self.stop();
                    std::process::exit(0);
                }
                TrayAction::Autostart(enabled) => {
                    self.state.settings.autostart = enabled;
                    vpn::set_autostart(enabled, &self.exe);
                    self.persist();
                }
            }
        }

        self.sync_tray();
    }

    fn poll_process(&mut self) {
        if let Some(p) = self.proc.as_mut() {
            if !p.alive() {
                vpn::push_log(&self.log, "[gui] xray process exited");
                self.proc = None;
                self.api_port = None;
                self.started_at = None;
                self.error = Some(t("xray exited. See the Log tab.").into());
                if let Some(trial) = self.family_rollback.take() {
                    self.restore_family(trial.old, trial.was_running);
                }
            }
        }
        if self.family_rollback.as_ref().is_some_and(|trial| trial.started.elapsed() >= Duration::from_secs(8))
            && let Some(trial) = self.family_rollback.take()
        {
            if let Some(rev) = trial.revision {
                self.state.family_control.applied = rev;
            }
            if save_state(&self.config, &self.state).is_err() {
                self.restore_family(trial.old, trial.was_running);
            } else {
                self.family_status = "Up to date";
                self.family_last_report = None;
            }
        }
        self.sync_tray();

        if let Some(t) = self.toast_at {
            if t.elapsed() > Duration::from_secs(5) {
                self.toast.clear();
                self.toast_at = None;
            }
        }
    }

    fn start_update(&mut self, info: UpdateInfo) {
        let portable = self.root.join("portable.txt").is_file();
        if update::prepare(info, portable, self.update_slot.clone()) {
            self.update_open_error = None;
            self.update_state = UpdateState::Downloading;
        }
    }

    fn open_update(&mut self, ready: &update::PreparedUpdate) {
        self.setup_process = None;
        match update::open_prepared(ready) {
            Ok(process) => {
                self.setup_process = process;
                self.update_open_error = None;
            }
            Err(e) if e == "Installer launch cancelled" => self.update_open_error = Some(t("Installer launch cancelled").into()),
            Err(e) => self.update_open_error = Some(t("Could not open update: {e}").replace("{e}", &e)),
        }
    }

    fn export_settings(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(t("Export Splitray settings"))
            .set_file_name("splitray-settings.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        let text = serde_json::to_string_pretty(&self.state).unwrap_or_default();
        match std::fs::write(&path, text) {
            Ok(_) => self.notify(t("Settings exported")),
            Err(e) => self.error = Some(t("Could not write file: {e}").replace("{e}", &e.to_string())),
        }
    }

    fn import_settings(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(t("Import Splitray settings"))
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let parsed = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<State>(&text).ok());
        match parsed {
            Some(mut state) => {
                state.normalize();
                self.state = state;
                vpn::set_autostart(self.state.settings.autostart, &self.exe);
                self.persist();
                self.sync_tray();
                self.notify(t("Settings imported"));
            }
            None => self.error = Some(t("Could not read the settings file").into()),
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        self.persist();
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.startup_shown {
            self.startup_shown = true;
            if !self.state.settings.start_minimized || self.tray.is_none() {
                vpn::force_show_window();
            }
        }
        if self.show_requested.swap(false, Ordering::Relaxed) {
            self.show_window(ctx);
        }
        self.log_enabled
            .store(self.tab == Tab::Log, Ordering::Relaxed);

        let scanned = self.apps_slot.lock().ok().and_then(|mut slot| slot.take());
        if let Some(list) = scanned {
            self.apps = list;
            self.apps_scanned = true;
        }

        self.update_state = self
            .update_slot
            .lock()
            .map(|state| state.clone())
            .unwrap_or(UpdateState::Idle);

        self.poll_process();
        self.poll_family();
        self.handle_close(ctx);
        self.poll_tray(ctx);

        let delay = if self.tab == Tab::Log {
            200
        } else if self.proc.is_some() {
            1000
        } else {
            2000
        };
        ctx.request_repaint_after(Duration::from_millis(delay));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                let (color, text) = if self.proc.is_some() {
                    (Color32::from_rgb(46, 204, 113), t("VPN on"))
                } else {
                    (Color32::from_rgb(130, 130, 130), t("VPN off"))
                };
                ui.painter().circle_filled(rect.center(), 7.0, color);
                ui.label(RichText::new(text).strong().size(16.0));
                if let Some(p) = &self.proc {
                    ui.label(RichText::new(format!("PID {}", p.pid)).weak());
                }
                if let Some(t) = self.started_at {
                    let s = t.elapsed().as_secs();
                    ui.label(
                        RichText::new(format!(
                            "{:02}:{:02}:{:02}",
                            s / 3600,
                            (s % 3600) / 60,
                            s % 60
                        ))
                        .weak(),
                    );
                }
                if let UpdateState::Available(info) = &self.update_state {
                    ui.label(
                        RichText::new(t("v{} available").replace("{}", &info.version))
                            .color(Color32::from_rgb(241, 196, 15)),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.proc.is_some() {
                        t("Stop")
                    } else {
                        t("Connect")
                    };
                    let btn = egui::Button::new(RichText::new(label).strong().size(15.0))
                        .min_size(Vec2::new(150.0, 32.0));
                    if ui.add(btn).clicked() {
                        if self.proc.is_some() {
                            self.stop();
                        } else {
                            self.start();
                        }
                    }
                });
            });
            ui.add_space(7.0);
        });

        egui::Panel::bottom("bottom").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(t("Save")).clicked() {
                    self.persist();
                }
                if ui.button(t("Open folder")).clicked() {
                    let _ = std::process::Command::new("explorer").arg(&self.root).spawn();
                }
                if !self.toast.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(&self.toast).color(Color32::from_rgb(46, 204, 113)));
                }
                if let Some(e) = &self.error {
                    ui.separator();
                    ui.label(RichText::new(e).color(Color32::from_rgb(231, 76, 60)));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(t("Version: v{}").replace("{}", update::VERSION)).weak());
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Server, t("Servers"));
                ui.selectable_value(&mut self.tab, Tab::Split, t("Split"));
                ui.selectable_value(&mut self.tab, Tab::Log, t("Log"));
                ui.selectable_value(&mut self.tab, Tab::Settings, t("Settings"));
                ui.selectable_value(&mut self.tab, Tab::About, t("About"));
            });
            ui.separator();
            match self.tab {
                Tab::Server => self.server_tab(ui),
                Tab::Split => self.split_tab(ui),
                Tab::Log => self.log_tab(ui),
                Tab::Settings => self.settings_tab(ui),
                Tab::About => self.about_tab(ui),
            }
        });
    }
}

impl App {
    fn family_panel(&mut self, ui: &mut egui::Ui) {
        let revision = self.state.servers.iter().find(|s| s.family_revision > 0)
            .map(|s| s.family_revision).unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            if self.family.is_some() {
                ui.strong(t("Family sync"));
                if revision != 0 {ui.label(format!("№{revision}"));}
                ui.label(t(self.family_status));
                ui.label(format!("{}: {}", t("Installation ID"), self.state.family_control.id));
                if let Some(routes) = &self.state.family_control.routing {
                    let mode = match routes.mode {
                        Mode::All => "All applications",
                        Mode::Include => "Through VPN",
                        Mode::Exclude => "Bypass VPN",
                    };
                    ui.label(format!("{}: {} ({})", t("Coordinator routing"), t(mode), routes.apps.len()));
                }
                if ui.button(t("Refresh")).clicked() {
                    self.family = Self::family_sync(&self.config, &mut self.state, ui.ctx().clone());
                    self.family_report_key = None;
                    self.family_policy = None;
                    self.family_catalog = None;
                    self.family_next_server = None;
                    self.family_status = "Checking GitHub";
                }
                if ui.button(t("Disconnect sync")).clicked() {
                    if crate::family::forget().is_ok() {
                        self.family = None;
                        self.family_policy = None;
                        self.family_next_server = None;
                        self.family_catalog = None;
                        self.family_report_key = None;
                        self.family_status = "";
                    } else {self.error = Some(t("Family sync failed").into());}
                }
            }
        });
        if self.family.is_none() {
            ui.collapsing(t("Family sync"), |ui| {
                ui.label(t("Read-only token for CreateVpsVpnKotlinConfig. Signals via ntfy.sh. The family server will be selected."));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.family_key).password(true)
                        .hint_text("github_pat_…").desired_width(310.0));
                    if ui.button(t("Enable sync")).clicked() {
                        let key = std::mem::take(&mut self.family_key);
                        match crate::family::save_key(key.trim().to_owned()) {
                            Ok(()) => {
                                self.family = Self::family_sync(&self.config, &mut self.state, ui.ctx().clone());
                                self.family_status = "Checking GitHub";
                            }
                            Err(e) => self.error = Some(t(e).into()),
                        }
                    }
                });
            });
        }
    }

    fn poll_family(&mut self) {
        let mut publication = None;
        while let Some(event) = self.family.as_ref().and_then(|sync| sync.events.try_recv().ok()) {
            match event {
                Err(e) if publication.is_none() => self.family_status = e,
                Ok(next) => publication = Some(next),
                _ => {}
            }
        }
        if let Some(next) = publication {
            let Some(server) = next.server else {
                self.family_status = "Waiting for coordinator";
                return;
            };
            // Do not lose a newer publication received while checking Xray startup.
            self.family_next_server = Some(server);
            if self.family_report_key != next.report_key {
                self.family_last_report = None;
                self.family_catalog_attempt = None;
            }
            self.family_report_key = next.report_key;
            let catalog = next.catalog.ok().flatten();
            if catalog.as_ref().is_some_and(|request| self.family_catalog.as_ref().is_none_or(|old| old.nonce != request.nonce))
                && self.apps_scanned
            {
                self.apps_scanned = false;
                apps::spawn_scan(self.apps_slot.clone());
            }
            self.family_catalog = catalog;
            match next.policy {
                Ok(p) => self.family_policy = p,
                Err(e) => { self.family_policy = None; self.family_status = e; }
            }
        }
        if self.family.is_none() || self.family_rollback.is_some() { return; }
        if let Some(server) = self.family_next_server.take() {
            self.apply_family_publication(server);
        } else if self.apps_scanned && self.family_policy.is_some() {
            // A targeted routing change may have arrived before the app scan.
            if let Some(server) = self.state.servers.iter().find(|s| s.family_revision > 0).cloned() {
                self.apply_family_publication(server);
            }
        }
        if self.family_rollback.is_none() { self.send_family_reports(); }
    }

    fn apply_family_publication(&mut self, server: model::Server) {
        let old = self.state.clone();
        let was_running = self.proc.is_some();
        let old_active = old.active_server().cloned();
        if let Err(e) = family::apply(&mut self.state, server) {
            self.family_status = e;
            self.family_policy = None;
            return;
        }
        // Opt-in via Credential Manager and an actual coordinator report key are both required.
        let mut revision = None;
        let mut desired = was_running;
        if self.family_report_key.is_some()
            && let Some(policy) = self.family_policy.take()
            && policy.rev > old.family_control.applied
        {
            if policy.routing.as_ref().is_some_and(|r| r.mode != Mode::All) && !self.apps_scanned {
                self.family_policy = Some(policy);
            } else {
                let routes = policy.routing.as_ref().map(|r| family_policy::resolve(r, &old.family_control.id, &self.apps)).transpose();
                match routes {
                    Err(e) => self.family_status = e,
                    Ok(_) if policy.enabled == Some(true) && !vpn::admin() => {
                        self.family_status = "Administrator required";
                    }
                    Ok(routes) => {
                        if let Some(routes) = routes { self.state.family_control.routing = Some(routes); }
                        desired = policy.enabled.unwrap_or(was_running);
                        if policy.enabled == Some(true)
                            && let Some(index) = self.state.servers.iter().position(|v| v.family_revision > 0)
                        {
                            self.state.active = index;
                        }
                        revision = Some(policy.rev);
                    }
                }
            }
        }
        let same_server = old_active.as_ref().zip(self.state.active_server()).is_some_and(|(previous, next)| {
            let mut previous = previous.clone();
            previous.family_revision = next.family_revision;
            previous == *next
        });
        let changed = !same_server || self.state.family_control.routing != old.family_control.routing;
        if desired && (!was_running || changed) {
            self.stop();
            self.start_inner(false);
            if self.proc.is_none() {
                self.restore_family(old, was_running);
            } else {
                self.family_status = "Checking VPN start";
                self.family_rollback = Some(FamilyTrial { started: Instant::now(), old, was_running, revision });
            }
        } else {
            if !desired && was_running { self.stop(); }
            if let Some(rev) = revision { self.state.family_control.applied = rev; }
            if (revision.is_some() || self.state.servers != old.servers)
                && save_state(&self.config, &self.state).is_err()
            {
                self.restore_family(old, was_running);
            } else if revision.is_some() || self.state.servers != old.servers {
                self.family_status = "Up to date";
            }
        }
    }

    fn restore_family(&mut self, previous: State, was_running: bool) {
        if self.proc.is_some() { self.stop(); }
        self.state = previous;
        if was_running { self.start_inner(false); }
        self.family_status = "Family sync failed";
    }

    fn send_family_reports(&mut self) {
        let (Some(sync), Some(key)) = (&self.family, &self.family_report_key) else { return };
        let Ok(topic) = family_reports::report_topic(key) else { return };
        let id = &self.state.family_control.id;
        let (mode, apps) = family_policy::snapshot(&self.state, &self.apps);
        let on = self.proc.is_some();
        let revision = self.state.servers.iter().find(|s| s.family_revision > 0).map_or(0, |s| s.family_revision);
        let applied = self.state.family_control.applied;
        let current = (on, revision, applied, mode, apps.len());
        while let Ok(okay) = sync.report_acks.try_recv() {
            if okay { self.family_report_retry = None; }
            else { self.family_report_retry = Some(Instant::now()); self.family_last_report = None; }
        }
        let report_due = self.family_last_report.is_none_or(|(time, a, b, c, d, e)| {
            time.elapsed() >= Duration::from_secs(1500)
                || ((a,b,c,d,e) != current && time.elapsed() >= Duration::from_secs(2))
        });
        if report_due && self.family_report_retry.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
            let mode_label = match mode { Mode::All => "Все приложения", Mode::Include => "Через VPN", Mode::Exclude => "В обход" };
            let report = Report { id, on, revision, applied, mode: mode_label, app_count: apps.len(),
                session_seconds: self.started_at.map_or(0, |start| start.elapsed().as_secs()) };
            if let Ok(payload) = family_reports::encode_report(key, &report)
                && sync.upload(Upload { topic: topic.clone(), method: UploadMethod::Report, payload: payload.into_bytes() })
            {
                self.family_last_report = Some((Instant::now(), on, revision, applied, mode, apps.len()));
            }
        }
        while let Ok((nonce, okay)) = sync.catalog_acks.try_recv() {
            if let Some(attempt) = &mut self.family_catalog_attempt
                && attempt.0 == nonce { attempt.2 = okay; }
        }
        if let Some(req) = &self.family_catalog
            && self.apps_scanned
            && self.family_catalog_attempt.as_ref().is_none_or(|(nonce, at, ok)| {
                *nonce != req.nonce || (!*ok && at.elapsed() >= Duration::from_secs(60))
            })
            && let Ok(payload) = family_reports::encode_catalog(key, id, req, family_reports::now(), mode.wire(), &apps, &self.apps)
            && sync.upload(Upload { topic, method: UploadMethod::Catalog {
                title: family_reports::catalog_title(&req.nonce), nonce: req.nonce.clone(),
            }, payload })
        {
            self.family_catalog_attempt = Some((req.nonce.clone(), Instant::now(), false));
        }
    }

    fn server_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading(t("Servers"));
                self.family_panel(ui);
                ui.add_space(6.0);

                let labels: Vec<String> = self
                    .state
                    .servers
                    .iter()
                    .enumerate()
                    .map(|(i, s)| s.label(i))
                    .collect();
                let mut add = false;
                let mut remove = false;

                ui.horizontal(|ui| {
                    let current = labels.get(self.state.active).cloned().unwrap_or_default();
                    egui::ComboBox::from_id_salt("server_select")
                        .selected_text(current)
                        .width(280.0)
                        .show_ui(ui, |ui| {
                            for (i, label) in labels.iter().enumerate() {
                                if ui
                                    .selectable_label(i == self.state.active, label)
                                    .clicked()
                                {
                                    self.state.active = i;
                                }
                            }
                        });
                    if ui.button("+").on_hover_text(t("Add server")).clicked() {
                        add = true;
                    }
                    let managed = self.family.is_some() && self.state.servers[self.state.active].family_revision > 0;
                    if ui.add_enabled(!managed,egui::Button::new("−")).on_hover_text(t("Delete server")).clicked() {
                        remove = true;
                    }
                });

                if add {
                    let n = self.state.servers.len() + 1;
                    let mut server = model::Server::default();
                    server.name = t("Server {n}").replace("{n}", &n.to_string());
                    self.state.servers.push(server);
                    self.state.active = self.state.servers.len() - 1;
                    self.persist();
                }
                if remove && self.state.servers.len() > 1 {
                    self.state.servers.remove(self.state.active);
                    if self.state.active >= self.state.servers.len() {
                        self.state.active = self.state.servers.len() - 1;
                    }
                    self.persist();
                }
                if self.state.servers.is_empty() {
                    self.state.servers.push(model::Server::default());
                }
                if self.state.active >= self.state.servers.len() {
                    self.state.active = self.state.servers.len() - 1;
                }

                if self.proc.is_some() {
                    ui.label(
                        RichText::new(
                            t("Changing the server will apply after reconnect."),
                        )
                        .weak(),
                    );
                }

                ui.add_space(8.0);
                let active = self.state.active;
                let server = &mut self.state.servers[active];
                if self.family.is_some() && server.family_revision > 0 {
                    ui.strong(format!("{}:{}  ·  VLESS / {}",server.address,server.port,server.security.to_uppercase()));
                    ui.label(format!("SNI  ·  {}",server.sni));
                    return;
                }

                egui::Grid::new("server_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(t("Name"));
                        ui.add(
                            egui::TextEdit::singleline(&mut server.name)
                                .desired_width(420.0)
                                .hint_text(t("e.g. Netherlands")),
                        );
                        ui.end_row();

                        ui.label(t("Address"));
                        ui.add(
                            egui::TextEdit::singleline(&mut server.address)
                                .desired_width(420.0),
                        );
                        ui.end_row();

                        ui.label(t("Port"));
                        ui.add(egui::DragValue::new(&mut server.port).range(1..=65535));
                        ui.end_row();

                        ui.label("UUID");
                        ui.add(
                            egui::TextEdit::singleline(&mut server.uuid)
                                .desired_width(420.0),
                        );
                        ui.end_row();

                        ui.label("Flow");
                        ui.add(
                            egui::TextEdit::singleline(&mut server.flow)
                                .desired_width(420.0)
                                .hint_text(t("xtls-rprx-vision or empty")),
                        );
                        ui.end_row();

                        ui.label(t("Transport"));
                        egui::ComboBox::from_id_salt("net")
                            .selected_text(server.network.clone())
                            .show_ui(ui, |ui| {
                                for v in ["tcp", "ws", "grpc"] {
                                    ui.selectable_value(
                                        &mut server.network,
                                        v.to_string(),
                                        v,
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label(t("Security"));
                        egui::ComboBox::from_id_salt("sec")
                            .selected_text(server.security.clone())
                            .show_ui(ui, |ui| {
                                for v in ["reality", "tls", "none"] {
                                    ui.selectable_value(
                                        &mut server.security,
                                        v.to_string(),
                                        v,
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label("SNI / serverName");
                        ui.add(
                            egui::TextEdit::singleline(&mut server.sni)
                                .desired_width(420.0),
                        );
                        ui.end_row();

                        ui.label("Reality publicKey");
                        ui.add(
                            egui::TextEdit::singleline(&mut server.public_key)
                                .desired_width(420.0),
                        );
                        ui.end_row();

                        ui.label("Reality shortId");
                        ui.add(
                            egui::TextEdit::singleline(&mut server.short_id)
                                .desired_width(420.0),
                        );
                        ui.end_row();

                        ui.label("Fingerprint");
                        egui::ComboBox::from_id_salt("fp")
                            .selected_text(server.fingerprint.clone())
                            .show_ui(ui, |ui| {
                                for v in
                                    ["chrome", "firefox", "edge", "safari", "ios", "android"]
                                {
                                    ui.selectable_value(
                                        &mut server.fingerprint,
                                        v.to_string(),
                                        v,
                                    );
                                }
                            });
                        ui.end_row();
                    });

                if server.network == "ws" {
                    ui.add_space(6.0);
                    egui::Grid::new("ws_grid")
                        .num_columns(2)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("WS path");
                            ui.add(
                                egui::TextEdit::singleline(&mut server.ws_path)
                                    .desired_width(420.0),
                            );
                            ui.end_row();
                            ui.label("WS Host");
                            ui.add(
                                egui::TextEdit::singleline(&mut server.ws_host)
                                    .desired_width(420.0),
                            );
                            ui.end_row();
                        });
                }
                if server.network == "grpc" {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("gRPC serviceName");
                        ui.add(
                            egui::TextEdit::singleline(&mut server.grpc_service)
                                .desired_width(420.0),
                        );
                    });
                }

                ui.add_space(12.0);
                ui.collapsing(t("Import from Xray config (JSON)"), |ui| {
                    ui.label(t("Paste the whole JSON — the server will be added or replace the current one."));
                    ui.add(
                        egui::TextEdit::multiline(&mut self.import_text)
                            .code_editor()
                            .desired_rows(9)
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal(|ui| {
                        if ui.button(t("Replace current")).clicked() {
                            match model::import_xray_json(&self.import_text) {
                                Ok(mut s) => {
                                    s.name = self.state.servers[active].name.clone();
                                    self.state.servers[active] = s;
                                    self.persist();
                                    self.notify(t("Server imported"));
                                }
                                Err(e) => self.error = Some(e),
                            }
                        }
                        if ui.button(t("Add as new")).clicked() {
                            match model::import_xray_json(&self.import_text) {
                                Ok(s) => {
                                    self.state.servers.push(s);
                                    self.state.active = self.state.servers.len() - 1;
                                    self.persist();
                                    self.notify(t("Server added"));
                                }
                                Err(e) => self.error = Some(e),
                            }
                        }
                    });
                });
            });
    }

    fn split_tab(&mut self, ui: &mut egui::Ui) {
        let servers: Vec<(String, String)> = self
            .state
            .servers
            .iter()
            .enumerate()
            .map(|(i, s)| (format!("srv-{i}"), s.label(i)))
            .collect();

        ui.heading(t("Split tunneling"));
        ui.add_space(6.0);

        let mut enabled = self.state.settings.split_enabled;
        if ui
            .checkbox(&mut enabled, t("Enable split tunneling"))
            .changed()
        {
            self.state.settings.split_enabled = enabled;
            self.persist();
            self.apply_routing();
        }

        if !self.state.settings.split_enabled {
            return;
        }

        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::CollapsingHeader::new(t("Through VPN"))
                    .default_open(true)
                    .show(ui, |ui| {
                        self.list_section(ui, AppList::White);
                    });
                ui.add_space(4.0);

                egui::CollapsingHeader::new(t("Bypass VPN")).show(ui, |ui| {
                    self.list_section(ui, AppList::Black);
                });
                ui.add_space(4.0);

                egui::CollapsingHeader::new(t("Everything else")).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(t("Tunnel:"));
                        let previous = self.state.lists.default_target.clone();
                        target_combo(
                            ui,
                            "default_target",
                            &servers,
                            &mut self.state.lists.default_target,
                        );
                        if self.state.lists.default_target != previous {
                            self.persist();
                            self.apply_routing();
                        }
                    });
                });
                ui.add_space(8.0);

                ui.collapsing(t("Advanced settings"), |ui| {
                    ui.checkbox(&mut self.state.settings.ipv6, t("Tunnel IPv6"));
                    if ui
                        .checkbox(
                            &mut self.state.settings.block_ads,
                            t("Block ads (geosite:category-ads-all)"),
                        )
                        .changed()
                    {
                        self.persist();
                        self.apply_routing();
                    }
                    ui.horizontal(|ui| {
                        ui.label("MTU");
                        ui.add(
                            egui::DragValue::new(&mut self.state.settings.mtu)
                                .range(1280..=9000),
                        );
                    });
                    ui.label(RichText::new(t("IPv6 and MTU apply after reconnect.")).weak());
                });
            });
    }

    fn list_section(&mut self, ui: &mut egui::Ui, which: AppList) {
        self.app_picker(ui, which);
        ui.add_space(4.0);
        self.site_editor(ui, which);
    }

    fn site_editor(&mut self, ui: &mut egui::Ui, which: AppList) {
        let current = model::lines(match which {
            AppList::Black => &self.state.lists.black_domains,
            AppList::White => &self.state.lists.white_domains,
        });

        ui.label(RichText::new(t("Sites")).strong());
        let mut add = false;
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.site_input)
                    .hint_text(t("example.com or https://example.com/page"))
                    .desired_width(380.0),
            );
            let clicked = ui.button(t("Add")).clicked();
            let enter =
                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            add = clicked || enter;
            if add {
                resp.request_focus();
            }
        });

        if add {
            let site = normalize_site(&self.site_input);
            if !site.is_empty() {
                self.add_site(which, &site);
                self.site_input.clear();
            }
        }

        let mut remove: Option<String> = None;
        if current.is_empty() {
            ui.label(RichText::new(t("Empty for now — add a domain above.")).weak());
        } else {
            ui.horizontal_wrapped(|ui| {
                for site in &current {
                    if chip(ui, site, None) {
                        remove = Some(site.clone());
                    }
                }
            });
        }
        if let Some(site) = remove {
            self.remove_site(which, &site);
        }
    }

    fn app_picker(&mut self, ui: &mut egui::Ui, which: AppList) {
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Applications")).strong());
            if ui
                .small_button(t("Refresh"))
                .on_hover_text(t("Refresh the list of found programs"))
                .clicked()
            {
                refresh = true;
            }
            let count = if self.apps_scanned {
                t("found: {}").replace("{}", &self.apps.len().to_string())
            } else {
                t("scanning…").to_string()
            };
            ui.label(RichText::new(count).weak());
        });

        let current = model::lines(match which {
            AppList::Black => &self.state.lists.black_apps,
            AppList::White => &self.state.lists.white_apps,
        });
        let entries: Vec<(String, String, Option<String>)> = current
            .iter()
            .map(|value| {
                let label = self.app_label(value);
                let path = if value.contains('\\') || value.contains('/') {
                    Some(value.clone())
                } else {
                    self.apps
                        .iter()
                        .find(|app| app.key.eq_ignore_ascii_case(value))
                        .map(|app| app.path.clone())
                };
                (value.clone(), label, path)
            })
            .collect();
        let labeled: Vec<(String, String, Option<egui::TextureHandle>)> = entries
            .into_iter()
            .map(|(value, label, path)| {
                let icon = path.and_then(|path| self.app_icon(ui.ctx(), &value, &path));
                (value, label, icon)
            })
            .collect();

        let apps = self.apps.clone();
        let index = match which {
            AppList::Black => 1,
            AppList::White => 0,
        };
        let was_open = self.app_picker_open[index];
        let mut filter = match which {
            AppList::Black => std::mem::take(&mut self.app_filter_black),
            AppList::White => std::mem::take(&mut self.app_filter_white),
        };

        let mut add: Option<String> = None;
        let mut other = false;
        let mut popup_open = false;
        egui::ComboBox::from_id_salt(match which {
            AppList::Black => "black_apps",
            AppList::White => "white_apps",
        })
        .selected_text(t("Add application…"))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            popup_open = true;
            if !was_open {
                filter.clear();
            }
            let search = ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .hint_text(t("Search apps…"))
                    .desired_width(f32::INFINITY),
            );
            search.request_focus();

            let needle = filter.to_lowercase();
            ui.set_min_width(340.0);
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    let mut any = false;
                    for app in &apps {
                        if !needle.is_empty()
                            && !app.name.to_lowercase().contains(&needle)
                            && !app.key.to_lowercase().contains(&needle)
                        {
                            continue;
                        }
                        any = true;
                        let icon = self.app_icon(ui.ctx(), &app.key, &app.path);
                        let clicked = ui
                            .horizontal(|ui| {
                                if let Some(icon) = &icon {
                                    ui.add(egui::Image::new(
                                        egui::load::SizedTexture::new(
                                            icon.id(),
                                            egui::vec2(16.0, 16.0),
                                        ),
                                    ));
                                }
                                ui.selectable_label(
                                    false,
                                    format!("{}  ·  {}", app.name, app.key),
                                )
                                .clicked()
                            })
                            .inner;
                        if clicked {
                            add = Some(app.key.clone());
                            ui.close();
                        }
                    }
                    if !any {
                        ui.label(
                            RichText::new(if apps.is_empty() {
                                t("Scanning programs…")
                            } else {
                                t("Nothing found")
                            })
                            .weak(),
                        );
                    }
                });
            ui.separator();
            if ui
                .selectable_label(false, t("Other… (choose .exe)"))
                .clicked()
            {
                other = true;
                ui.close();
            }
        });

        match which {
            AppList::Black => self.app_filter_black = filter,
            AppList::White => self.app_filter_white = filter,
        }
        self.app_picker_open[index] = popup_open;

        if let Some(value) = add {
            self.add_app(which, &value);
        }
        if other {
            if let Some(path) = rfd::FileDialog::new()
                .set_title(t("Choose a program"))
                .add_filter(t("Programs"), &["exe"])
                .pick_file()
            {
                self.add_app(which, &path.display().to_string());
            }
        }
        if refresh {
            self.rescan_apps();
        }

        ui.add_space(4.0);
        if labeled.is_empty() {
            ui.label(RichText::new(t("Empty")).weak());
        } else {
            let mut remove: Option<String> = None;
            ui.horizontal_wrapped(|ui| {
                for (value, label, icon) in &labeled {
                    if chip(ui, label, icon.as_ref()) {
                        remove = Some(value.clone());
                    }
                }
            });
            if let Some(value) = remove {
                self.remove_app(which, &value);
            }
        }
    }

    fn rescan_apps(&mut self) {
        if let Ok(mut slot) = self.apps_slot.lock() {
            *slot = None;
        }
        self.apps_scanned = false;
        apps::spawn_scan(self.apps_slot.clone());
    }

    fn add_app(&mut self, which: AppList, value: &str) {
        let text = match which {
            AppList::Black => &mut self.state.lists.black_apps,
            AppList::White => &mut self.state.lists.white_apps,
        };
        model::add_app(text, value);
        self.persist();
        self.apply_routing();
    }

    fn remove_app(&mut self, which: AppList, value: &str) {
        let text = match which {
            AppList::Black => &mut self.state.lists.black_apps,
            AppList::White => &mut self.state.lists.white_apps,
        };
        model::remove_app(text, value);
        self.persist();
        self.apply_routing();
    }

    fn add_site(&mut self, which: AppList, value: &str) {
        let text = match which {
            AppList::Black => &mut self.state.lists.black_domains,
            AppList::White => &mut self.state.lists.white_domains,
        };
        model::add_app(text, value);
        self.persist();
        self.apply_routing();
    }

    fn remove_site(&mut self, which: AppList, value: &str) {
        let text = match which {
            AppList::Black => &mut self.state.lists.black_domains,
            AppList::White => &mut self.state.lists.white_domains,
        };
        model::remove_app(text, value);
        self.persist();
        self.apply_routing();
    }

    fn app_label(&self, value: &str) -> String {
        if value.contains('\\') || value.contains('/') {
            return Path::new(value)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| value.to_string());
        }
        self.apps
            .iter()
            .find(|a| a.key.eq_ignore_ascii_case(value))
            .map(|a| a.name.clone())
            .unwrap_or_else(|| value.to_string())
    }

    fn app_icon(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        path: &str,
    ) -> Option<egui::TextureHandle> {
        if let Some(icon) = self.app_icons.get(key) {
            return icon.clone();
        }
        let icon = crate::icons::load(path).map(|image| {
            ctx.load_texture(
                format!("app-icon:{key}"),
                image,
                egui::TextureOptions::LINEAR,
            )
        });
        self.app_icons.insert(key.to_string(), icon.clone());
        icon
    }

    fn log_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button(t("Clear")).clicked() {
                self.log.lock().unwrap().clear();
            }
            if ui.button(t("Copy")).clicked() {
                let text = self
                    .log
                    .lock()
                    .unwrap()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                ui.ctx().copy_text(text);
            }
            ui.label(RichText::new(t("rows: {}").replace("{}", &self.log.lock().unwrap().len().to_string())).weak());
        });
        ui.separator();
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let log = self.log.lock().unwrap();
        let total = log.len();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, row_height, total, |ui, range| {
                for index in range {
                    if let Some(line) = log.get(index) {
                        ui.label(RichText::new(line.as_str()).monospace().size(12.0));
                    }
                }
            });
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading(t("Settings"));
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(t("Language"));
                    let current = i18n::current_lang();
                    egui::ComboBox::from_id_salt("language")
                        .selected_text(current.name())
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(current == Lang::En, "English")
                                .clicked()
                            {
                                self.set_language(Lang::En);
                            }
                            if ui
                                .selectable_label(current == Lang::Ru, "Русский")
                                .clicked()
                            {
                                self.set_language(Lang::Ru);
                            }
                        });
                });
                ui.separator();

                ui.horizontal(|ui| {
                    if ui.button(t("Export settings…")).clicked() {
                        self.export_settings();
                    }
                    if ui.button(t("Import settings…")).clicked() {
                        self.import_settings();
                    }
                });
                ui.label(
                    RichText::new(
                        t("The file contains server addresses, UUIDs and keys — keep it safe."),
                    )
                    .weak(),
                );

                ui.separator();

                let mut autostart = self.state.settings.autostart;
                if ui
                    .checkbox(
                        &mut autostart,
                        t("Start with Windows (no UAC)"),
                    )
                    .changed()
                {
                    self.state.settings.autostart = autostart;
                    vpn::set_autostart(autostart, &self.exe);
                    self.persist();
                    self.sync_tray();
                }

                let mut vpn_on_start = self.state.settings.vpn_on_start;
                if ui
                    .checkbox(&mut vpn_on_start, t("Connect on startup"))
                    .changed()
                {
                    self.state.settings.vpn_on_start = vpn_on_start;
                    self.persist();
                }

                let mut start_min = self.state.settings.start_minimized;
                if ui
                    .checkbox(&mut start_min, t("Start minimized to tray"))
                    .changed()
                {
                    self.state.settings.start_minimized = start_min;
                    self.persist();
                }

                ui.add_space(10.0);
                ui.label(
                    RichText::new(t(
                        "Closing the window minimizes Splitray to the tray. To exit completely, use Exit in the tray menu.",
                    ))
                    .weak(),
                );

                ui.separator();
                ui.heading(t("Updates"));
                let mut auto_update = self.state.settings.auto_update;
                if ui
                    .checkbox(&mut auto_update, t("Check for updates on startup"))
                    .changed()
                {
                    self.state.settings.auto_update = auto_update;
                    self.persist();
                    if auto_update && matches!(&self.update_state, UpdateState::Idle) {
                        update::check(self.update_slot.clone());
                    }
                }
                ui.add_space(10.0);
                ui.label(t("Settings folder:"));
                ui.label(RichText::new(self.config.display().to_string()).monospace());

                if self.tray.is_none() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            t("The tray icon could not be created: closing the window will exit the app."),
                        )
                        .color(Color32::from_rgb(231, 76, 60)),
                    );
                }
            });
    }

    fn about_tab(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(width);
                self.about_content(ui);
            });
    }

    fn about_content(&mut self, ui: &mut egui::Ui) {
        ui.heading("Splitray");
        ui.add_space(8.0);
        let (about_1, about_2) = i18n::about();
        ui.add(egui::Label::new(RichText::new(about_1)).wrap());
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(about_2)).wrap());
        ui.add_space(10.0);

        egui::Grid::new("about_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(t("Folder"));
                ui.label(self.root.display().to_string());
                ui.end_row();
                ui.label(t("Core"));
                ui.label(self.root.join("app").join("xray.exe").display().to_string());
                ui.end_row();
                ui.label(t("Config"));
                ui.label(self.config.join("runtime.json").display().to_string());
                ui.end_row();
                ui.label(t("Settings"));
                ui.label(self.config.join("gui.json").display().to_string());
                ui.end_row();
                ui.label(t("Admin"));
                ui.label(if vpn::admin() { t("yes") } else { t("no") });
                ui.end_row();
            });

        ui.add_space(12.0);
        ui.separator();
        ui.heading(t("Updates"));
        let status = match &self.update_state {
            UpdateState::Idle => t("No check has been run yet.").to_string(),
            UpdateState::Checking => t("Checking GitHub Releases…").to_string(),
            UpdateState::UpToDate => t("The latest version is installed.").to_string(),
            UpdateState::Available(info) => t("Version v{} is available.").replace("{}", &info.version),
            UpdateState::Downloading => t("Downloading update…").to_string(),
            UpdateState::Ready(ready) => t("Update v{} downloaded and verified.").replace("{}", &ready.version),
            UpdateState::Error(e) => t("Update error: {e}").replace("{e}", e),
        };
        ui.label(status);

        let busy = matches!(&self.update_state, UpdateState::Checking | UpdateState::Downloading);
        let setup_running = self.setup_process.as_ref().is_some_and(update::SetupProcess::running);
        if let Some(error) = &self.update_open_error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
        let state = self.update_state.clone();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!busy && !setup_running, egui::Button::new(t("Check for updates"))).clicked() {
                self.update_open_error = None;
                self.setup_process = None;
                update::check(self.update_slot.clone());
                self.update_state = UpdateState::Checking;
            }
            match state {
                UpdateState::Available(info) => {
                    if ui.button(t("Download v{}").replace("{}", &info.version)).clicked() {
                        self.start_update(info);
                    }
                }
                UpdateState::Ready(ready) => {
                    let label = if ready.portable { "Show downloaded archive" } else { "Open installer" };
                    if ui.add_enabled(!setup_running, egui::Button::new(t(label))).clicked() {
                        self.open_update(&ready);
                    }
                    if self.setup_process.is_some() && ui.button(t("Close Splitray for installation")).clicked() {
                        self.allow_close = true;
                        self.stop();
                        self.persist();
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                UpdateState::Error(_) => {
                    if ui.button(t("Open releases page")).clicked()
                        && let Err(e) = update::open_releases()
                    { self.update_open_error = Some(e); }
                }
                _ => {}
            }
        });
        if setup_running {
            ui.label(t("The installer is open. Close Splitray using the button above, then continue in Setup."));
        }
        if self.setup_process.is_some() {
            ui.label(t("Closing Splitray also stops its VPN."));
        }
    }
}

fn target_combo(
    ui: &mut egui::Ui,
    id: &str,
    servers: &[(String, String)],
    target: &mut String,
) {
    let label = {
        let current = target.as_str();
        if current == "direct" {
            t("Direct").to_string()
        } else if current.is_empty() {
            t("Active server").to_string()
        } else if let Some((_, name)) = servers.iter().find(|(tag, _)| tag == current) {
            name.clone()
        } else {
            t("Active server").to_string()
        }
    };

    egui::ComboBox::from_id_salt(id)
        .selected_text(label)
        .width(190.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(target.is_empty(), t("Active server"))
                .clicked()
            {
                *target = String::new();
                ui.close();
            }
            if ui
                .selectable_label(target.as_str() == "direct", t("Direct"))
                .clicked()
            {
                *target = "direct".to_string();
                ui.close();
            }
            for (tag, name) in servers {
                if ui
                    .selectable_label(target.as_str() == tag.as_str(), name)
                    .clicked()
                {
                    *target = tag.clone();
                    ui.close();
                }
            }
        });
}

fn chip(ui: &mut egui::Ui, text: &str, icon: Option<&egui::TextureHandle>) -> bool {
    let style = ui.style().clone();
    let font_id = egui::TextStyle::Body.resolve(&style);
    let text_color = style.visuals.text_color();
    let painter = ui.painter().clone();
    let label = painter.layout_no_wrap(text.to_owned(), font_id.clone(), text_color);
    let cross = painter.layout_no_wrap("×".to_owned(), font_id, text_color);

    let border = style.visuals.widgets.noninteractive.bg_stroke;
    let edge = 6.0 + border.width;
    let gap = 8.0;
    let icon_size = 16.0;
    let icon_width = if icon.is_some() { icon_size + 6.0 } else { 0.0 };
    let remove_size = egui::vec2(cross.size().x + 12.0, cross.size().y + 2.0);
    let desired = egui::vec2(
        edge * 2.0 + icon_width + label.size().x + gap + remove_size.x,
        edge * 2.0 + label.size().y.max(remove_size.y).max(icon_size),
    );

    let (rect, response) = ui.allocate_at_least(desired, egui::Sense::hover());
    painter.rect(
        rect,
        style.visuals.widgets.noninteractive.corner_radius,
        egui::Color32::TRANSPARENT,
        border,
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink(edge);
    if let Some(icon) = icon {
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(inner.left(), rect.center().y - icon_size / 2.0),
            egui::vec2(icon_size, icon_size),
        );
        painter.image(
            icon.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    painter.galley(
        egui::pos2(
            inner.left() + icon_width,
            rect.center().y - label.size().y / 2.0,
        ),
        label,
        text_color,
    );

    let remove_rect = egui::Rect::from_min_size(
        egui::pos2(
            inner.right() - remove_size.x,
            rect.center().y - remove_size.y / 2.0,
        ),
        remove_size,
    );
    let remove = ui
        .interact(remove_rect, response.id.with("remove"), egui::Sense::click())
        .on_hover_text(t("Remove"));
    let remove_style = if remove.hovered() {
        &style.visuals.widgets.hovered
    } else {
        &style.visuals.widgets.inactive
    };
    painter.rect(
        remove_rect,
        remove_style.corner_radius,
        remove_style.weak_bg_fill,
        egui::Stroke::NONE,
        egui::StrokeKind::Inside,
    );
    painter.galley(
        egui::pos2(
            remove_rect.center().x - cross.size().x / 2.0,
            remove_rect.center().y - cross.size().y / 2.0,
        ),
        cross,
        text_color,
    );

    remove.clicked()
}

fn normalize_site(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return String::new();
    }
    let lower = s.to_lowercase();
    if lower.starts_with("domain:")
        || lower.starts_with("full:")
        || lower.starts_with("geosite:")
        || lower.starts_with("regexp:")
        || lower.starts_with("keyword:")
        || lower.starts_with("ext:")
    {
        return s.to_string();
    }
    let s = if lower.starts_with("https://") {
        &s[8..]
    } else if lower.starts_with("http://") {
        &s[7..]
    } else {
        s
    };
    let s = s.split('/').next().unwrap_or(s);
    s.trim_end_matches('.').to_string()
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(mut p) = self.proc.take() {
            p.stop();
        }
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut order: Vec<String> = Vec::new();

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        order.push("segoe".to_owned());
    }

    fonts.font_data.insert(
        "emoji".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/NotoEmoji-Regular.ttf"
        ))),
    );
    order.push("emoji".to_owned());

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts.font_data.insert(
            "seguisym".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        order.push("seguisym".to_owned());
    }

    fonts.font_data.insert(
        "symbols".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/NotoSansSymbols2-Regular.ttf"
        ))),
    );
    order.push("symbols".to_owned());

    for family in [
        egui::FontFamily::Proportional,
        egui::FontFamily::Monospace,
    ] {
        if let Some(f) = fonts.families.get_mut(&family) {
            for name in order.iter().rev() {
                f.insert(0, name.clone());
            }
        }
    }

    ctx.set_fonts(fonts);
}

fn save_state(config: &Path, state: &State) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(config)?;
    let temp = config.join(format!("gui-{}-{}.tmp", std::process::id(), std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        serde_json::to_writer_pretty(&mut file, state)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, config.join("gui.json"))
    })();
    if result.is_err() { let _ = std::fs::remove_file(&temp); }
    result
}

fn load_state(config: &Path) -> State {
    let mut state: State = std::fs::read_to_string(config.join("gui.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    state.normalize();
    state
}

fn find_root() -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::normalize_site;

    #[test]
    fn normalizes_sites() {
        assert_eq!(normalize_site(" example.com "), "example.com");
        assert_eq!(normalize_site("https://example.com/path?q=1"), "example.com");
        assert_eq!(normalize_site("http://sub.example.com/"), "sub.example.com");
        assert_eq!(normalize_site("domain:google.com"), "domain:google.com");
        assert_eq!(normalize_site(".ru"), ".ru");
        assert_eq!(normalize_site(""), "");
    }
}
