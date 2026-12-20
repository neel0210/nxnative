#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;

use core::{
    file_kind_badge, find_python, find_repo, format_seconds, human_bytes, is_game_file,
    kill_process_tree, load_settings, reveal_in_explorer, save_settings, settings_path,
    spawn_build, spawn_doctor, stage_folder, DoctorCheck, GuiSettings, LogKind, LogLine,
    WorkerMsg, GUI_VERSION,
};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use serde_json::Value;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

// macOS-native dark slate palette (matches NxNative.app / gui/make_icon.swift)
const BG: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x22);
const CARD: Color32 = Color32::from_rgb(0x26, 0x26, 0x2B);
const FIELD: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1E);
const FIELD_HI: Color32 = Color32::from_rgb(0x2F, 0x2F, 0x36);
const BORDER: Color32 = Color32::from_rgb(0x38, 0x38, 0x3F);
const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF7);
const MUTED: Color32 = Color32::from_rgb(0x98, 0x98, 0x9D);
const FAINT: Color32 = Color32::from_rgb(0x6E, 0x6E, 0x73);
const ACCENT: Color32 = Color32::from_rgb(0x0A, 0x84, 0xFF);
const ACCENT_BG: Color32 = Color32::from_rgb(0x18, 0x32, 0x52);
const OK: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
const WARN: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
const BAD: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
const RESULT_BG: Color32 = Color32::from_rgb(0x19, 0x29, 0x1F);
const RESULT_BORDER: Color32 = Color32::from_rgb(0x2C, 0x5D, 0x3F);

const LOGO_PNG: &[u8] = include_bytes!("../../../docs/images/logo.png");

fn stage_display_name(name: &str) -> String {
    match name {
        "rewrite" => "Rewriting game code".to_string(),
        "IPA pack" => "Packing the IPA".to_string(),
        "app build" => "Building the app".to_string(),
        "" => "Building…".to_string(),
        other => {
            let mut c = other.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        }
    }
}

struct NxNativeApp {
    repo: Option<PathBuf>,
    cfg_path: PathBuf,
    settings: GuiSettings,
    logo_tex: Option<egui::TextureHandle>,

    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,

    env_checks: Vec<DoctorCheck>,
    checking_env: bool,
    show_env_panel: bool,
    show_more_options: bool,
    show_build_output: bool,
    show_settings_modal: bool,

    staging: bool,
    stage_cancel: Arc<AtomicBool>,
    building: bool,
    build_pid: Option<u32>,
    cancelled: bool,
    build_started: Option<Instant>,

    stage_k: usize,
    stage_n: usize,
    stage_label: String,
    progress_frac: f32,
    status_text: String,
    eta_text: String,
    out_ipa: Option<String>,
    warnings: Vec<String>,
    last_ok: Option<bool>,
    logs: Vec<LogLine>,
    error_popup: Option<String>,
}

impl NxNativeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_visuals(&cc.egui_ctx);

        let initial_repo = find_repo(None);
        let cfg_path = settings_path(initial_repo.as_deref());
        let mut settings = load_settings(&cfg_path);
        settings.files.retain(|f| Path::new(f).exists());
        if !settings.keys.is_empty() && !Path::new(&settings.keys).is_file() {
            settings.keys.clear();
        }
        let repo = find_repo(Some(&settings.repo_override)).or(initial_repo);

        let logo_tex = image::load_from_memory(LOGO_PNG).ok().map(|img| {
            let rgba = img.into_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx.load_texture("nxnative_logo", ci, egui::TextureOptions::LINEAR)
        });

        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            repo,
            cfg_path,
            settings,
            logo_tex,
            tx,
            rx,
            env_checks: Vec::new(),
            checking_env: true,
            show_env_panel: false,
            show_more_options: false,
            show_build_output: false,
            show_settings_modal: false,
            staging: false,
            stage_cancel: Arc::new(AtomicBool::new(false)),
            building: false,
            build_pid: None,
            cancelled: false,
            build_started: None,
            stage_k: 0,
            stage_n: 1,
            stage_label: String::new(),
            progress_frac: 0.0,
            status_text: String::new(),
            eta_text: String::new(),
            out_ipa: None,
            warnings: Vec::new(),
            last_ok: None,
            logs: Vec::new(),
            error_popup: None,
        };
        app.push_intro();
        app.recheck_env(&cc.egui_ctx);
        app
    }

    fn push_intro(&mut self) {
        self.logs.push(LogLine {
            text: "nxnative for Windows".to_string(),
            kind: LogKind::Accent,
        });
        for (k, v) in [
            ("App name", "the game's own name (override in More Options)"),
            ("Bundle ID", "org.nxnativewindows.<title ID>"),
            ("Language", "the game's default (en-US when it has it)"),
            ("Output", "saved next to your game files"),
            ("Package", "Single IPA, or App + Data folder"),
            ("Signing", "ad-hoc; SideStore / Sideloadly re-signs on install"),
        ] {
            self.logs.push(LogLine {
                text: format!("  {k:<11}{v}"),
                kind: LogKind::Dim,
            });
        }
    }

    fn is_busy(&self) -> bool {
        self.staging || self.building
    }

    fn save(&self) {
        save_settings(&self.cfg_path, &self.settings);
    }

    fn required_issue_count(&self) -> usize {
        self.env_checks.iter().filter(|c| c.required && !c.ok).count()
    }

    fn recheck_env(&mut self, ctx: &egui::Context) {
        self.checking_env = true;
        self.repo = find_repo(Some(&self.settings.repo_override));
        let py = find_python(Some(&self.settings.python_override));
        spawn_doctor(self.repo.clone(), py, self.tx.clone(), ctx.clone());
    }

    fn initial_dir(&self) -> PathBuf {
        if !self.settings.dir.is_empty() && Path::new(&self.settings.dir).is_dir() {
            PathBuf::from(&self.settings.dir)
        } else {
            env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
        }
    }

    fn add_files_dialog(&mut self) {
        if self.is_busy() {
            return;
        }
        let picked = rfd::FileDialog::new()
            .set_title("Choose game files")
            .set_directory(self.initial_dir())
            .add_filter("Switch games", &["nsp", "xci", "nsz", "xcz"])
            .pick_files();
        if let Some(files) = picked {
            if let Some(first) = files.first() {
                if let Some(p) = first.parent() {
                    self.settings.dir = p.to_string_lossy().to_string();
                }
            }
            for f in files {
                let s = f.to_string_lossy().to_string();
                if !self.settings.files.contains(&s) {
                    self.settings.files.push(s);
                }
            }
            self.auto_find_keys();
            NxNativeApp::save(self);
        }
    }

    fn add_folder_dialog(&mut self) {
        if self.is_busy() {
            return;
        }
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Choose game folder")
            .set_directory(self.initial_dir())
            .pick_folder()
        {
            self.settings.dir = dir.to_string_lossy().to_string();
            let mut found = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if is_game_file(&p) {
                        found.push(p.to_string_lossy().to_string());
                    }
                }
            }
            found.sort();
            if found.is_empty() {
                self.error_popup = Some(format!(
                    "No NSP / XCI / NSZ / XCZ files found in:\n{}",
                    dir.display()
                ));
                return;
            }
            self.settings.files = found;
            let k = dir.join("prod.keys");
            if self.settings.keys.is_empty() && k.is_file() {
                self.settings.keys = k.to_string_lossy().to_string();
            }
            self.auto_find_keys();
            NxNativeApp::save(self);
        }
    }

    fn auto_find_keys(&mut self) {
        if !self.settings.keys.is_empty() {
            return;
        }
        for f in &self.settings.files {
            if let Some(p) = Path::new(f).parent() {
                let k = p.join("prod.keys");
                if k.is_file() {
                    self.settings.keys = k.to_string_lossy().to_string();
                    break;
                }
            }
        }
    }

    fn pick_keys_dialog(&mut self) {
        if self.is_busy() {
            return;
        }
        let dir = if !self.settings.keys.is_empty() {
            Path::new(&self.settings.keys)
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| self.initial_dir())
        } else {
            self.initial_dir()
        };
        if let Some(f) = rfd::FileDialog::new()
            .set_title("Choose prod.keys")
            .set_directory(dir)
            .add_filter("Keys", &["keys"])
            .pick_file()
        {
            self.settings.keys = f.to_string_lossy().to_string();
            NxNativeApp::save(self);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        if self.is_busy() {
            return;
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        for df in dropped {
            if let Some(path) = df.path {
                if path.is_dir() {
                    if let Ok(entries) = std::fs::read_dir(&path) {
                        for e in entries.flatten() {
                            let p = e.path();
                            if is_game_file(&p) {
                                let s = p.to_string_lossy().to_string();
                                if !self.settings.files.contains(&s) {
                                    self.settings.files.push(s);
                                }
                            }
                        }
                    }
                    let k = path.join("prod.keys");
                    if self.settings.keys.is_empty() && k.is_file() {
                        self.settings.keys = k.to_string_lossy().to_string();
                    }
                } else if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("keys"))
                    .unwrap_or(false)
                {
                    self.settings.keys = path.to_string_lossy().to_string();
                } else if is_game_file(&path) {
                    let s = path.to_string_lossy().to_string();
                    if !self.settings.files.contains(&s) {
                        self.settings.files.push(s);
                    }
                }
            }
        }
        self.auto_find_keys();
        NxNativeApp::save(self);
    }

    fn start_build(&mut self, ctx: &egui::Context) {
        if self.is_busy() || self.settings.files.is_empty() || self.settings.keys.is_empty() {
            return;
        }
        if !Path::new(&self.settings.keys).is_file() {
            self.error_popup = Some("The selected prod.keys file no longer exists.".to_string());
            return;
        }
        self.repo = find_repo(Some(&self.settings.repo_override));
        if self.repo.is_none() {
            self.error_popup = Some(
                "Repository checkout not found. Set it in Settings or via NXW_REPO.".to_string(),
            );
            return;
        }
        if find_python(Some(&self.settings.python_override)).is_none() {
            self.error_popup = Some(
                "Python 3.12+ not found on PATH. Set it in Settings or via NXW_PYTHON.".to_string(),
            );
            return;
        }
        NxNativeApp::save(self);

        self.staging = true;
        self.cancelled = false;
        self.last_ok = None;
        self.out_ipa = None;
        self.warnings.clear();
        self.logs.clear();
        self.eta_text.clear();
        self.status_text.clear();
        self.stage_label = "Preparing game files…".to_string();
        self.progress_frac = 0.0;
        self.stage_cancel = Arc::new(AtomicBool::new(false));
        self.logs.push(LogLine {
            text: "Preparing game files…".to_string(),
            kind: LogKind::Dim,
        });

        let files = self.settings.files.clone();
        let cancel = self.stage_cancel.clone();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        thread::spawn(move || {
            match stage_folder(&files, &cancel, &tx) {
                Ok((folder, copied)) => {
                    let _ = tx.send(WorkerMsg::Staged { folder, copied });
                }
                Err(None) => {
                    let _ = tx.send(WorkerMsg::StageCancelled);
                }
                Err(Some(err)) => {
                    let _ = tx.send(WorkerMsg::StageError(err));
                }
            }
            ctx_c.request_repaint();
        });
    }

    fn cancel_active(&mut self) {
        if self.staging {
            self.stage_cancel.store(true, Ordering::Relaxed);
            self.status_text = "Cancelling…".to_string();
        } else if let Some(pid) = self.build_pid {
            self.cancelled = true;
            kill_process_tree(pid);
            self.logs.push(LogLine {
                text: "Cancelled.".to_string(),
                kind: LogKind::Error,
            });
        }
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::DoctorDone(checks) => {
                    self.checking_env = false;
                    self.env_checks = checks;
                    if self.required_issue_count() > 0 {
                        self.show_env_panel = true;
                    }
                }
                WorkerMsg::StageProgress { done, total, name } => {
                    if self.staging {
                        self.progress_frac = if total > 0 {
                            (done as f32 / total as f32).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        self.status_text = if name.is_empty() {
                            format!("{} of {}", human_bytes(done), human_bytes(total))
                        } else {
                            format!(
                                "{} of {}  ·  {}",
                                human_bytes(done),
                                human_bytes(total),
                                name
                            )
                        };
                    }
                }
                WorkerMsg::Staged { folder, copied } => {
                    self.staging = false;
                    let same_parent = self
                        .settings
                        .files
                        .first()
                        .and_then(|f| Path::new(f).parent())
                        .map(|p| {
                            std::fs::canonicalize(p).ok() == std::fs::canonicalize(&folder).ok()
                        })
                        .unwrap_or(false);
                    self.logs.push(LogLine {
                        text: format!(
                            "Game folder  {}{}",
                            folder.display(),
                            if same_parent {
                                ""
                            } else {
                                "  (hard links to your files)"
                            }
                        ),
                        kind: LogKind::Dim,
                    });
                    if !copied.is_empty() {
                        self.logs.push(LogLine {
                            text: format!(
                                "Copied (cross-drive): {}",
                                copied.join(", ")
                            ),
                            kind: LogKind::Dim,
                        });
                    }
                    if let (Some(repo), Some(py)) = (
                        self.repo.clone(),
                        find_python(Some(&self.settings.python_override)),
                    ) {
                        self.building = true;
                        self.build_started = Some(Instant::now());
                        self.stage_label = "Starting…".to_string();
                        self.progress_frac = 0.0;
                        self.status_text.clear();
                        spawn_build(
                            repo,
                            py,
                            folder,
                            self.settings.clone(),
                            self.tx.clone(),
                            ctx.clone(),
                        );
                    }
                }
                WorkerMsg::StageCancelled => {
                    self.staging = false;
                    self.stage_label = "Cancelled".to_string();
                    self.last_ok = Some(false);
                    self.logs.push(LogLine {
                        text: "Cancelled.".to_string(),
                        kind: LogKind::Error,
                    });
                }
                WorkerMsg::StageError(err) => {
                    self.staging = false;
                    self.error_popup = Some(err);
                    self.status_text.clear();
                }
                WorkerMsg::BuildStarted { pid } => {
                    self.build_pid = Some(pid);
                }
                WorkerMsg::BuildLog(line) => {
                    self.logs.push(line);
                }
                WorkerMsg::BuildEvent(ev) => {
                    self.handle_build_event(&ev);
                }
                WorkerMsg::BuildSpawnError(err) => {
                    self.building = false;
                    self.build_pid = None;
                    self.error_popup = Some(format!("Cannot start the build: {err}"));
                }
                WorkerMsg::BuildExit(code) => {
                    self.building = false;
                    self.build_pid = None;
                    let took = self
                        .build_started
                        .map(|t| t.elapsed().as_secs_f64())
                        .unwrap_or(0.0);
                    let rc = code.unwrap_or(-1);
                    if rc == 0 && self.out_ipa.is_some() {
                        self.last_ok = Some(true);
                        self.progress_frac = 1.0;
                        self.stage_label = "Build Complete".to_string();
                        self.eta_text.clear();
                        self.status_text = if self.warnings.is_empty() {
                            format!("Finished in {}", format_seconds(took))
                        } else {
                            format!(
                                "Finished in {}  ·  {} warning(s), see Build Output",
                                format_seconds(took),
                                self.warnings.len()
                            )
                        };
                        if let Some(ref ipa) = self.out_ipa {
                            self.logs.push(LogLine {
                                text: format!("IPA ready → {ipa}"),
                                kind: LogKind::Ok,
                            });
                        }
                    } else {
                        self.last_ok = Some(false);
                        self.stage_label = "Build Stopped".to_string();
                        self.eta_text.clear();
                        self.status_text = if let Some(w) = self.warnings.last() {
                            w.chars().take(140).collect()
                        } else if self.cancelled {
                            "Cancelled.".to_string()
                        } else if rc != 0 {
                            format!("Build stopped (exit code {rc}). See Build Output.")
                        } else {
                            "Finished, but the log named no IPA.".to_string()
                        };
                        if rc != 0 && !self.cancelled {
                            self.logs.push(LogLine {
                                text: format!(
                                    "The build stopped (exit code {rc}). Full logs are in <TitleID>_build\\logs."
                                ),
                                kind: LogKind::Error,
                            });
                            self.show_build_output = true;
                        }
                    }
                    self.cancelled = false;
                }
            }
        }
    }

    fn handle_build_event(&mut self, ev: &Value) {
        let kind = ev.get("ev").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "stage" => {
                self.stage_k = ev.get("k").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                self.stage_n = ev.get("n").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
                let name = ev.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let step = ev.get("step").and_then(|v| v.as_str()).unwrap_or("");
                let nice = stage_display_name(name);
                self.stage_label = if step.is_empty() {
                    format!("Stage {} of {}: {}", self.stage_k, self.stage_n, nice)
                } else {
                    format!(
                        "Stage {} of {}: {}  ·  {}",
                        self.stage_k, self.stage_n, nice, step
                    )
                };
                self.progress_frac = (self.stage_k.saturating_sub(1) as f32 / self.stage_n as f32).clamp(0.0, 1.0);
                self.status_text.clear();
            }
            "step" => {
                let k = ev.get("k").and_then(|v| v.as_u64()).unwrap_or(self.stage_k as u64) as usize;
                let name = ev.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let step = ev.get("step").and_then(|v| v.as_str()).unwrap_or("");
                let nice = stage_display_name(name);
                self.stage_label = if step.is_empty() {
                    format!("Stage {} of {}: {}", k, self.stage_n, nice)
                } else {
                    format!("Stage {} of {}: {}  ·  {}", k, self.stage_n, nice, step)
                };
            }
            "progress" => {
                let k = ev.get("k").and_then(|v| v.as_u64()).unwrap_or(1) as f32;
                if let Some(f) = ev.get("frac").and_then(|v| v.as_f64()) {
                    self.progress_frac = ((k - 1.0 + f as f32) / self.stage_n as f32).clamp(0.0, 1.0);
                }
                let mut parts = Vec::new();
                if let Some(done) = ev.get("done").and_then(|v| v.as_u64()) {
                    let total = ev.get("total").and_then(|v| v.as_u64());
                    let unit = ev.get("unit").and_then(|v| v.as_str()).unwrap_or("");
                    if unit == "B" {
                        if let Some(t) = total {
                            parts.push(format!("{} of {}", human_bytes(done), human_bytes(t)));
                        } else {
                            parts.push(human_bytes(done));
                        }
                    } else if let Some(t) = total {
                        parts.push(format!("{done} of {t} {unit}").trim().to_string());
                    } else {
                        parts.push(format!("{done} {unit}").trim().to_string());
                    }
                }
                if let Some(eta) = ev.get("eta").and_then(|v| v.as_f64()) {
                    self.eta_text = format!("ETA {}", format_seconds(eta));
                }
                if let Some(note) = ev.get("note").and_then(|v| v.as_str()) {
                    if !note.is_empty() {
                        parts.push(note.to_string());
                    }
                }
                self.status_text = parts.join("  ·  ");
            }
            "stage_end" => {
                let ok = ev.get("ok").and_then(|v| v.as_bool()).unwrap_or(true);
                let name = ev.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let elapsed = ev.get("elapsed").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let summary = ev.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                let k = ev.get("k").and_then(|v| v.as_u64()).unwrap_or(0) as f32;
                self.progress_frac = (k / self.stage_n as f32).clamp(0.0, 1.0);
                let text = if summary.is_empty() {
                    format!("{}  {}   {:.0} s", if ok { "✓" } else { "✗" }, name, elapsed)
                } else {
                    format!(
                        "{}  {}   {:.0} s · {}",
                        if ok { "✓" } else { "✗" },
                        name,
                        elapsed,
                        summary
                    )
                };
                self.logs.push(LogLine {
                    text,
                    kind: if ok { LogKind::Ok } else { LogKind::Error },
                });
            }
            "say" => {
                let msg = ev.get("msg").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(idx) = msg.find("done: ") {
                    let rest = &msg[idx + 6..];
                    if let Some(end) = rest.find(".ipa") {
                        self.out_ipa = Some(rest[..end + 4].to_string());
                    }
                }
                if let Some(idx) = msg.find("[RED]") {
                    self.warnings.push(msg[idx + 5..].trim().to_string());
                }
                self.logs.push(LogLine {
                    text: msg.to_string(),
                    kind: if msg.contains("[RED]") {
                        LogKind::Error
                    } else {
                        LogKind::Dim
                    },
                });
            }
            _ => {}
        }
    }

    fn draw_toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .exact_height(54.0)
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(Margin::symmetric(18, 8))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(ref tex) = self.logo_tex {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(32.0)));
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("nxnative").size(16.0).strong().color(TEXT));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Settings").clicked() {
                            self.show_settings_modal = true;
                        }
                        if ui.button("Refresh").clicked() && !self.checking_env {
                            self.recheck_env(ctx);
                        }

                        let issues = self.required_issue_count();
                        let (dot_col, label) = if self.checking_env {
                            (FAINT, "Checking…".to_string())
                        } else if issues == 0 {
                            (OK, "Environment Ready".to_string())
                        } else {
                            (
                                WARN,
                                format!("{} Env Issue{}", issues, if issues == 1 { "" } else { "s" }),
                            )
                        };
                        let pill_resp = ui.add(
                            egui::Button::new(
                                RichText::new(format!("●  {label}")).size(12.0).color(TEXT),
                            )
                            .fill(FIELD_HI)
                            .stroke(Stroke::new(1.0_f32, BORDER))
                            .corner_radius(CornerRadius::same(6)),
                        );
                        if pill_resp.clicked() {
                            self.show_env_panel = !self.show_env_panel;
                        }
                        let _ = dot_col; // colored dot via painter
                        let dot_pos = pill_resp.rect.left_center() + Vec2::new(13.0, 0.0);
                        ui.painter().circle_filled(dot_pos, 4.0, dot_col);
                    });
                });
            });
    }

    fn draw_env_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let issues = self.required_issue_count();
        card_frame(CARD, BORDER).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (badge_txt, badge_col) = if issues == 0 && !self.env_checks.is_empty() {
                    ("✓", OK)
                } else {
                    ("⚠", WARN)
                };
                ui.label(RichText::new(badge_txt).size(18.0).color(badge_col));
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Environment Check & Repair")
                            .size(14.0)
                            .strong()
                            .color(TEXT),
                    );
                    let sub = if self.checking_env {
                        "Checking toolchain, SDK, and Python packages…".to_string()
                    } else if issues == 0 {
                        "All required tools and Python packages are installed.".to_string()
                    } else {
                        format!(
                            "{issues} requirement{} need attention before building games.",
                            if issues == 1 { "" } else { "s" }
                        )
                    };
                    ui.label(RichText::new(sub).size(11.5).color(MUTED));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if issues == 0 && ui.button("✕").clicked() {
                        self.show_env_panel = false;
                    }
                    if ui
                        .add_enabled(!self.checking_env, egui::Button::new("Recheck"))
                        .clicked()
                    {
                        self.recheck_env(ctx);
                    }
                });
            });

            if !self.env_checks.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                for c in &self.env_checks {
                    ui.horizontal_top(|ui| {
                        let (sym, col) = if c.ok {
                            ("✓", OK)
                        } else if c.required {
                            ("✕", BAD)
                        } else {
                            ("⚠", WARN)
                        };
                        ui.label(RichText::new(sym).strong().color(col));
                        ui.vertical(|ui| {
                            let name = if !c.required && !c.ok {
                                format!("{} (optional)", c.name)
                            } else {
                                c.name.clone()
                            };
                            ui.label(RichText::new(name).size(12.5).strong().color(TEXT));
                            let sub = if c.ok {
                                c.detail.clone()
                            } else if !c.detail.is_empty() && !c.how.is_empty() {
                                format!("{} — {}", c.detail, c.how)
                            } else if !c.how.is_empty() {
                                c.how.clone()
                            } else {
                                c.detail.clone()
                            };
                            if !sub.is_empty() {
                                ui.label(
                                    RichText::new(sub)
                                        .size(11.0)
                                        .monospace()
                                        .color(MUTED),
                                );
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
            }
        });
        ui.add_space(14.0);
    }

    fn draw_build_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        card_frame(CARD, BORDER).show(ui, |ui| {
            // Card header + segmented control
            ui.horizontal(|ui| {
                ui.label(RichText::new("Build a Game").size(15.0).strong().color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::new()
                        .fill(FIELD)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(2))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let app_data = ui.add_enabled(
                                    !busy,
                                    egui::SelectableLabel::new(self.settings.split, "  App + Data  "),
                                );
                                if app_data.clicked() {
                                    self.settings.split = true;
                                    NxNativeApp::save(self);
                                }
                                let single = ui.add_enabled(
                                    !busy,
                                    egui::SelectableLabel::new(!self.settings.split, "  Single IPA  "),
                                );
                                if single.clicked() {
                                    self.settings.split = false;
                                    NxNativeApp::save(self);
                                }
                            });
                        });
                });
            });

            ui.add_space(12.0);

            // Game Input row
            ui.horizontal(|ui| {
                ui.add_sized([86.0, 24.0], egui::Label::new(RichText::new("Game Input").color(MUTED)));
                let summary = if self.settings.files.is_empty() {
                    "Drop NSP / XCI / NSZ / XCZ files or a folder here…".to_string()
                } else if self.settings.files.len() == 1 {
                    self.settings.files[0].clone()
                } else {
                    let parent = Path::new(&self.settings.files[0])
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    format!("{} file(s) in {parent}", self.settings.files.len())
                };
                let text_col = if self.settings.files.is_empty() { FAINT } else { TEXT };
                let field_w = (ui.available_width() - 150.0).max(120.0);
                egui::Frame::new()
                    .fill(FIELD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(field_w);
                        ui.add(egui::Label::new(RichText::new(summary).color(text_col)).truncate());
                    });
                if ui.add_enabled(!busy, egui::Button::new("Files…")).clicked() {
                    self.add_files_dialog();
                }
                if ui.add_enabled(!busy, egui::Button::new("Folder…")).clicked() {
                    self.add_folder_dialog();
                }
            });

            // Picked files list
            if !self.settings.files.is_empty() {
                ui.add_space(6.0);
                let mut remove_idx = None;
                for (i, f) in self.settings.files.iter().enumerate() {
                    let p = Path::new(f);
                    let badge = file_kind_badge(p);
                    let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or(f);
                    let size_txt = std::fs::metadata(p)
                        .map(|m| human_bytes(m.len()))
                        .unwrap_or_else(|_| "missing".to_string());
                    egui::Frame::new()
                        .fill(FIELD)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                egui::Frame::new()
                                    .fill(ACCENT_BG)
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(badge)
                                                .size(10.0)
                                                .strong()
                                                .monospace()
                                                .color(ACCENT),
                                        );
                                    });
                                ui.add(egui::Label::new(RichText::new(fname).size(12.0).color(TEXT)).truncate());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(RichText::new("✕").color(MUTED)).frame(false))
                                        .clicked()
                                    {
                                        remove_idx = Some(i);
                                    }
                                    ui.label(RichText::new(size_txt).size(11.0).monospace().color(MUTED));
                                });
                            });
                        });
                    ui.add_space(2.0);
                }
                if let Some(i) = remove_idx {
                    self.settings.files.remove(i);
                    NxNativeApp::save(self);
                }
            }

            ui.add_space(6.0);

            // prod.keys row
            ui.horizontal(|ui| {
                ui.add_sized([86.0, 24.0], egui::Label::new(RichText::new("prod.keys").color(MUTED)));
                let field_w = (ui.available_width() - 80.0).max(120.0);
                let has_keys = !self.settings.keys.is_empty();
                let txt = if has_keys {
                    self.settings.keys.clone()
                } else {
                    "Required for Switch 1 NSP / XCI".to_string()
                };
                egui::Frame::new()
                    .fill(FIELD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(field_w);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(RichText::new(txt).color(if has_keys { TEXT } else { FAINT }))
                                    .truncate(),
                            );
                            if has_keys {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new("✓").strong().color(OK));
                                });
                            }
                        });
                    });
                if ui.add_enabled(!busy, egui::Button::new("Choose…")).clicked() {
                    self.pick_keys_dialog();
                }
            });

            ui.add_space(12.0);

            // Action bar
            ui.horizontal(|ui| {
                let arrow = if self.show_more_options { "▴  Hide Options" } else { "▾  More Options" };
                if ui.button(RichText::new(arrow).color(MUTED)).clicked() {
                    self.show_more_options = !self.show_more_options;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_build = !busy && !self.settings.files.is_empty() && !self.settings.keys.is_empty();
                    let btn_label = if self.staging {
                        "Preparing…"
                    } else if self.building {
                        "Building…"
                    } else if self.last_ok == Some(true) {
                        "Build Again"
                    } else {
                        "Build IPA"
                    };
                    let build_btn = egui::Button::new(
                        RichText::new(btn_label)
                            .strong()
                            .color(if can_build { Color32::WHITE } else { FAINT }),
                    )
                    .fill(if can_build { ACCENT } else { FIELD_HI })
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(104.0, 30.0));
                    if ui.add_enabled(can_build, build_btn).clicked() {
                        self.start_build(ctx);
                    }
                    if busy {
                        let cancel_btn = egui::Button::new(RichText::new("Cancel Build").strong().color(Color32::WHITE))
                            .fill(BAD)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(104.0, 30.0));
                        if ui.add(cancel_btn).clicked() {
                            self.cancel_active();
                        }
                    }
                });
            });

            // Collapsible More Options
            if self.show_more_options {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                self.draw_more_options(ui);
            }

            // Inline progress / result / output
            if busy || self.last_ok.is_some() || self.show_build_output {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                self.draw_progress_section(ui);
            }
        });
    }

    fn draw_more_options(&mut self, ui: &mut egui::Ui) {
        let busy = self.is_busy();
        let mut changed = false;

        ui.horizontal(|ui| {
            ui.add_sized([86.0, 22.0], egui::Label::new(RichText::new("Output").size(12.0).color(MUTED)));
            changed |= ui.add_sized([(ui.available_width() - 140.0).max(100.0), 22.0], egui::TextEdit::singleline(&mut self.settings.out).hint_text("Default: beside the game files")).changed();
            if ui.add_enabled(!busy, egui::Button::new("Choose…")).clicked() {
                if let Some(f) = rfd::FileDialog::new().set_title("Save IPA as").add_filter("IPA", &["ipa"]).set_directory(self.initial_dir()).save_file() {
                    self.settings.out = f.to_string_lossy().to_string();
                    changed = true;
                }
            }
            if ui.add_enabled(!busy, egui::Button::new("Reset")).clicked() {
                self.settings.out.clear();
                changed = true;
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_sized([86.0, 22.0], egui::Label::new(RichText::new("Work Dir").size(12.0).color(MUTED)));
            changed |= ui.add_sized([(ui.available_width() - 80.0).max(100.0), 22.0], egui::TextEdit::singleline(&mut self.settings.work_dir).hint_text("Optional build cache folder (--work-dir)")).changed();
            if ui.add_enabled(!busy, egui::Button::new("Choose…")).clicked() {
                if let Some(d) = rfd::FileDialog::new().set_title("Choose Work Dir").set_directory(self.initial_dir()).pick_folder() {
                    self.settings.work_dir = d.to_string_lossy().to_string();
                    changed = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_sized([86.0, 22.0], egui::Label::new(RichText::new("DLC Folder").size(12.0).color(MUTED)));
            changed |= ui.add_sized([(ui.available_width() - 80.0).max(100.0), 22.0], egui::TextEdit::singleline(&mut self.settings.aoc_dir).hint_text("Optional DLC RomFS folder (--aoc-dir)")).changed();
            if ui.add_enabled(!busy, egui::Button::new("Choose…")).clicked() {
                if let Some(d) = rfd::FileDialog::new().set_title("Choose DLC Folder").set_directory(self.initial_dir()).pick_folder() {
                    self.settings.aoc_dir = d.to_string_lossy().to_string();
                    changed = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_sized([86.0, 22.0], egui::Label::new(RichText::new("Custom Icon").size(12.0).color(MUTED)));
            changed |= ui.add_sized([(ui.available_width() - 80.0).max(100.0), 22.0], egui::TextEdit::singleline(&mut self.settings.icon_path).hint_text("Optional PNG/JPEG (--icon)")).changed();
            if ui.add_enabled(!busy, egui::Button::new("Choose…")).clicked() {
                if let Some(f) = rfd::FileDialog::new().set_title("Choose Icon").add_filter("Images", &["png", "jpg", "jpeg"]).set_directory(self.initial_dir()).pick_file() {
                    self.settings.icon_path = f.to_string_lossy().to_string();
                    changed = true;
                }
            }
        });

        ui.add_space(8.0);
        ui.columns(4, |cols| {
            cols[0].label(RichText::new("App Name").size(11.0).color(FAINT));
            changed |= cols[0].add(egui::TextEdit::singleline(&mut self.settings.app_name).desired_width(f32::INFINITY)).changed();
            cols[1].label(RichText::new("Bundle ID").size(11.0).color(FAINT));
            changed |= cols[1].add(egui::TextEdit::singleline(&mut self.settings.bundle_id).desired_width(f32::INFINITY)).changed();
            cols[2].label(RichText::new("Version (-p v…)").size(11.0).color(FAINT));
            changed |= cols[2].add(egui::TextEdit::singleline(&mut self.settings.package_ver).desired_width(f32::INFINITY)).changed();
            cols[3].label(RichText::new("Language").size(11.0).color(FAINT));
            changed |= cols[3].add(egui::TextEdit::singleline(&mut self.settings.language).desired_width(f32::INFINITY)).changed();
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            changed |= ui.checkbox(&mut self.settings.iml, "Increased Memory Limit").changed();
            ui.add_space(12.0);
            changed |= ui.checkbox(&mut self.settings.motion, "Motion").changed();
            ui.add_space(12.0);
            changed |= ui.checkbox(&mut self.settings.show_fps, "Show FPS").changed();
        });

        if changed {
            NxNativeApp::save(self);
        }
    }

    fn draw_progress_section(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let label_col = match self.last_ok {
                Some(true) if !self.is_busy() => OK,
                Some(false) if !self.is_busy() => BAD,
                _ => TEXT,
            };
            ui.label(RichText::new(&self.stage_label).strong().color(label_col));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.is_busy() && !self.eta_text.is_empty() {
                    ui.label(RichText::new(&self.eta_text).size(11.5).monospace().color(MUTED));
                } else if self.last_ok == Some(true) {
                    if let Some(ref ipa) = self.out_ipa {
                        if ui.button("Reveal Output").clicked() {
                            reveal_in_explorer(Path::new(ipa));
                        }
                    }
                }
            });
        });

        if self.is_busy() {
            ui.add_space(6.0);
            let bar = egui::ProgressBar::new(self.progress_frac)
                .desired_height(7.0)
                .corner_radius(CornerRadius::same(4))
                .fill(ACCENT);
            ui.add(bar);
        }

        if !self.status_text.is_empty() {
            ui.add_space(4.0);
            let col = if self.last_ok == Some(false) && !self.is_busy() { BAD } else { MUTED };
            ui.label(RichText::new(&self.status_text).size(12.0).color(col));
        }

        if self.last_ok == Some(true) {
            if let Some(ref ipa) = self.out_ipa {
                ui.add_space(8.0);
                card_frame(RESULT_BG, RESULT_BORDER).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("✓").size(18.0).strong().color(OK));
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Your IPA is ready").strong().color(TEXT));
                            ui.label(RichText::new(ipa).size(11.0).monospace().color(MUTED));
                            let hint = if self.settings.split {
                                "Install the IPA with Sideloadly, then copy the data folder into the app's Documents."
                            } else {
                                "Sign and install it with Sideloadly or SideStore."
                            };
                            ui.label(RichText::new(hint).size(11.0).color(FAINT));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Show in Folder").clicked() {
                                reveal_in_explorer(Path::new(ipa));
                            }
                        });
                    });
                });
            }
        }

        ui.add_space(8.0);
        let arrow = if self.show_build_output { "▾" } else { "▸" };
        if ui
            .button(
                RichText::new(format!("{arrow}  Build Output ({} lines)", self.logs.len()))
                    .size(12.0)
                    .color(MUTED),
            )
            .clicked()
        {
            self.show_build_output = !self.show_build_output;
        }
        if self.show_build_output {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(FIELD)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("build_logs")
                        .max_height(210.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for line in &self.logs {
                                let col = match line.kind {
                                    LogKind::Normal => Color32::from_rgb(0xE5, 0xE5, 0xEA),
                                    LogKind::Dim => FAINT,
                                    LogKind::Ok => OK,
                                    LogKind::Error => BAD,
                                    LogKind::Accent => ACCENT,
                                    LogKind::Warn => WARN,
                                };
                                ui.label(RichText::new(&line.text).size(11.0).monospace().color(col));
                            }
                        });
                });
        }
    }

    fn draw_settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings_modal {
            return;
        }
        let mut open = true;
        let mut changed = false;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("Paths").strong().color(TEXT));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_sized([100.0, 22.0], egui::Label::new(RichText::new("Repository").color(MUTED)));
                    let hint = self
                        .repo
                        .as_ref()
                        .map(|r| r.display().to_string())
                        .unwrap_or_else(|| "Path to nxnative checkout".to_string());
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.settings.repo_override).hint_text(hint).desired_width(300.0)).changed();
                    if ui.button("Choose…").clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.settings.repo_override = d.to_string_lossy().to_string();
                            changed = true;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_sized([100.0, 22.0], egui::Label::new(RichText::new("Python 3").color(MUTED)));
                    let hint = find_python(None)
                        .map(|v| v.join(" "))
                        .unwrap_or_else(|| "Python 3.12+ path".to_string());
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.settings.python_override).hint_text(hint).desired_width(300.0)).changed();
                    if ui.button("Choose…").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file() {
                            self.settings.python_override = f.to_string_lossy().to_string();
                            changed = true;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_sized([100.0, 22.0], egui::Label::new(RichText::new("Default keys").color(MUTED)));
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.settings.keys).hint_text("Optional default prod.keys").desired_width(300.0)).changed();
                    if ui.button("Choose…").clicked() {
                        self.pick_keys_dialog();
                        changed = true;
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("About").strong().color(TEXT));
                ui.label(
                    RichText::new(format!("nxnative native Rust GUI  v{GUI_VERSION}"))
                        .size(12.0)
                        .color(MUTED),
                );
                ui.label(
                    RichText::new("Set NXW_REPO or NXW_PYTHON environment variables to override paths.")
                        .size(11.0)
                        .color(FAINT),
                );

                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Done").strong().color(Color32::WHITE))
                                .fill(ACCENT)
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.show_settings_modal = false;
                        NxNativeApp::save(self);
                        self.recheck_env(ctx);
                    }
                });
            });
        if changed {
            NxNativeApp::save(self);
        }
        if !open {
            self.show_settings_modal = false;
            self.recheck_env(ctx);
        }
    }
}

impl eframe::App for NxNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_messages(ctx);
        self.handle_dropped_files(ctx);

        self.draw_toolbar(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(20)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.show_env_panel || self.required_issue_count() > 0 {
                        self.draw_env_card(ui, ctx);
                    }

                    self.draw_build_card(ui, ctx);

                    ui.add_space(14.0);
                    card_frame(CARD, BORDER).show(ui, |ui| {
                        ui.label(RichText::new("Windows IPA Builder").size(12.5).strong().color(TEXT));
                        ui.label(
                            RichText::new(
                                "Native Rust executable driving win/build_ipa_windows.py. Mac .app library and live game launching require macOS.",
                            )
                            .size(11.5)
                            .color(MUTED),
                        );
                    });
                });
            });

        self.draw_settings_modal(ctx);

        if let Some(msg) = self.error_popup.clone() {
            let mut open = true;
            egui::Window::new("Notice")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(RichText::new(msg).color(TEXT));
                    ui.add_space(10.0);
                    if ui.button("OK").clicked() {
                        self.error_popup = None;
                    }
                });
            if !open {
                self.error_popup = None;
            }
        }

        // Visual drag-and-drop highlight overlay
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let rect = ctx.screen_rect().shrink(10.0);
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_overlay"),
            ));
            p.rect_filled(rect, CornerRadius::same(12), Color32::from_rgba_unmultiplied(0x0A, 0x84, 0xFF, 20));
            p.rect_stroke(
                rect,
                CornerRadius::same(12),
                Stroke::new(2.5_f32, ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.staging {
            self.stage_cancel.store(true, Ordering::Relaxed);
        }
        if let Some(pid) = self.build_pid {
            kill_process_tree(pid);
        }
        NxNativeApp::save(self);
    }
}

fn card_frame(fill: Color32, stroke: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
}

fn apply_visuals(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.window_fill = CARD;
    v.panel_fill = BG;
    v.extreme_bg_color = FIELD;
    v.widgets.inactive.bg_fill = FIELD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x3B, 0x3B, 0x44);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.bg_fill = ACCENT;
    v.selection.bg_fill = ACCENT_BG;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.override_text_color = Some(TEXT);
    ctx.set_visuals(v);
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("nxnative-builder {GUI_VERSION}");
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "nxnative for Windows (native Rust GUI): drop or choose game files and prod.keys, then Build IPA.\n\
             Drives win/build_ipa_windows.py under the PC's Python 3.12+ (NXW_REPO / NXW_PYTHON override paths)."
        );
        return Ok(());
    }

    let icon = image::load_from_memory(LOGO_PNG).ok().map(|img| {
        let rgba = img.into_rgba8();
        egui::IconData {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        }
    });

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("nxnative")
        .with_inner_size([900.0, 740.0])
        .with_min_inner_size([740.0, 560.0])
        .with_drag_and_drop(true);
    if let Some(ic) = icon {
        viewport = viewport.with_icon(Arc::new(ic));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "nxnative",
        options,
        Box::new(|cc| Ok(Box::new(NxNativeApp::new(cc)))),
    )
}
