//! Application state and non-drawing logic: worker messages, build control,
//! dialogs, caches. Drawing lives in `crate::pages`.
use crate::core::{
    clear_python_cache, file_kind_badge, find_python, find_python_cached, find_repo,
    format_seconds, human_bytes, is_game_file, kill_process_tree, load_settings, repair_action_for,
    save_settings, settings_path, spawn_build, spawn_doctor, spawn_repair, stage_folder,
    DoctorCheck, GuiSettings, LogKind, LogLine, RepairKind, WorkerMsg,
};
use crate::theme::{apply_visuals, load_system_fonts};
use crate::LOGO_PNG;
use eframe::egui::{self};
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

pub(crate) fn stage_display_name(name: &str) -> String {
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Build,
    Doctor,
    Settings,
}

pub(crate) const PHASES: [&str; 6] = ["Extract", "Rewrite", "Shaders", "Compile", "Pack", "Sign"];

/// Group the pipeline's many stage names into the concept's six phases.
/// Derived from the real stage events; Sign completes with the build
/// (ad-hoc signing happens inside link/pack, there is no separate stage).
pub(crate) fn phase_for_stage(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    if n.contains("shader") || n.contains("glslc") {
        Some(2)
    } else if n.contains("rewrite")
        || n.contains("nro capture")
        || n.contains("jit")
        || n.contains("heap")
        || n.contains("address regions")
    {
        Some(1)
    } else if n.contains("ipa pack") || n.starts_with("pack") {
        Some(4)
    } else if n.contains("app build")
        || n.contains("mac host")
        || n.contains("prepare xcode")
        || n.contains("pipeline")
        || n.contains("mac app")
    {
        Some(3)
    } else if n.contains("extract")
        || n.contains("unpack")
        || n.contains("decompress")
        || n.contains("survey")
        || n.contains("build id")
        || n.contains("check")
        || n.contains("stage external")
        || n.contains("prepare")
    {
        Some(0)
    } else {
        None
    }
}

pub(crate) fn cpu_policy() -> (usize, usize, bool) {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    if let Ok(raw) = env::var("NXW_CORES") {
        if let Ok(n) = raw.trim().parse::<usize>() {
            if n > 0 {
                return (cores, n, true);
            }
        }
    }
    (cores, cores.saturating_sub(1).max(1), false)
}

pub(crate) fn gpu_policy() -> String {
    match env::var("NXW_GPU")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "on" => "on (opt-in)".to_string(),
        "off" => "off".to_string(),
        _ => "only when needed".to_string(),
    }
}

pub(crate) struct NxNativeApp {
    pub(crate) repo: Option<PathBuf>,
    pub(crate) cfg_path: PathBuf,
    pub(crate) settings: GuiSettings,
    pub(crate) logo_tex: Option<egui::TextureHandle>,

    pub(crate) tx: Sender<WorkerMsg>,
    pub(crate) rx: Receiver<WorkerMsg>,

    pub(crate) env_checks: Vec<DoctorCheck>,
    pub(crate) checking_env: bool,
    pub(crate) repairing: bool,
    pub(crate) repair_cancel: Arc<AtomicBool>,
    pub(crate) repair_logs: Vec<LogLine>,
    pub(crate) repair_summary: Option<(bool, String)>,
    pub(crate) show_env_panel: bool,
    pub(crate) env_issues_only: bool,
    pub(crate) show_more_options: bool,
    pub(crate) show_build_output: bool,
    pub(crate) page: Page,
    pub(crate) phase_max: Option<usize>,

    pub(crate) staging: bool,
    pub(crate) stage_cancel: Arc<AtomicBool>,
    pub(crate) building: bool,
    pub(crate) build_pid: Option<u32>,
    pub(crate) cancelled: bool,
    pub(crate) build_started: Option<Instant>,

    pub(crate) stage_k: usize,
    pub(crate) stage_n: usize,
    pub(crate) stage_label: String,
    pub(crate) progress_frac: f32,
    pub(crate) status_text: String,
    pub(crate) eta_text: String,
    pub(crate) out_ipa: Option<String>,
    pub(crate) warnings: Vec<String>,
    pub(crate) last_ok: Option<bool>,
    pub(crate) logs: Vec<LogLine>,
    pub(crate) error_popup: Option<String>,

    // Per-frame caches: everything below is computed on change, never per frame.
    pub(crate) cpu: (usize, usize, bool),
    pub(crate) gpu_policy_text: String,
    pub(crate) gpu_name: Option<String>,
    pub(crate) env_lower: Vec<String>,
    pub(crate) auto_repairs: Vec<(String, Vec<String>)>,
    pub(crate) file_cache_key: Vec<String>,
    pub(crate) file_sizes: Vec<String>,
    pub(crate) file_total: u64,
    pub(crate) file_kinds: String,
    pub(crate) mods_count: Option<usize>,
    pub(crate) save_dirty_since: Option<Instant>,
    pub(crate) chrome_applied: bool,
}

impl NxNativeApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        load_system_fonts(&cc.egui_ctx);
        apply_visuals(&cc.egui_ctx, crate::win_chrome::system_accent());

        let initial_repo = find_repo(None);
        let cfg_path = settings_path(initial_repo.as_deref());
        let mut settings = load_settings(&cfg_path);
        settings.files.retain(|f| Path::new(f).exists());
        if !settings.keys.is_empty() && !Path::new(&settings.keys).is_file() {
            settings.keys.clear();
        }
        let repo = find_repo(Some(&settings.repo_override)).or(initial_repo);

        let logo_tex = image::load_from_memory(LOGO_PNG).ok().map(|img| {
            // Displayed at 64pt. Exact 128px (2x) Lanczos resize: pixel-true
            // at 100-200% DPI; the old 160px thumbnail was a non-integer
            // ratio at every scale and shimmered/softened on downscale.
            let rgba = img
                .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
                .into_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx
                .load_texture("nxnative_logo", ci, egui::TextureOptions::LINEAR)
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
            repairing: false,
            repair_cancel: Arc::new(AtomicBool::new(false)),
            repair_logs: Vec::new(),
            repair_summary: None,
            show_env_panel: false,
            env_issues_only: true,
            show_more_options: false,
            show_build_output: false,
            page: Page::Build,
            phase_max: None,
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
            cpu: cpu_policy(),
            gpu_policy_text: gpu_policy(),
            gpu_name: None,
            env_lower: Vec::new(),
            auto_repairs: Vec::new(),
            file_cache_key: Vec::new(),
            file_sizes: Vec::new(),
            file_total: 0,
            file_kinds: String::new(),
            mods_count: None,
            save_dirty_since: None,
            chrome_applied: false,
        };
        app.push_intro();
        app.recheck_env(&cc.egui_ctx);
        app
    }

    pub(crate) fn push_intro(&mut self) {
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
            (
                "Signing",
                "ad-hoc; SideStore / Sideloadly re-signs on install",
            ),
        ] {
            self.logs.push(LogLine {
                text: format!("  {k:<11}{v}"),
                kind: LogKind::Dim,
            });
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.staging || self.building
    }

    pub(crate) fn save(&mut self) {
        if self.save_dirty_since.is_none() {
            self.save_dirty_since = Some(Instant::now());
        }
    }

    pub(crate) fn flush_save(&mut self) {
        if self.save_dirty_since.take().is_some() {
            save_settings(&self.cfg_path, &self.settings);
        }
    }

    pub(crate) fn required_issue_count(&self) -> usize {
        self.env_checks
            .iter()
            .filter(|c| c.required && !c.ok)
            .count()
    }

    pub(crate) fn recompute_auto_repairs(&mut self) {
        let py = find_python_cached(Some(&self.settings.python_override));
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for c in &self.env_checks {
            if let Some(RepairKind::Cmd {
                dedup_key,
                program,
                args,
                ..
            }) = repair_action_for(c, py.as_deref())
            {
                if seen.insert(dedup_key) {
                    out.push((program, args));
                }
            }
        }
        self.auto_repairs = out;
    }

    pub(crate) fn start_repair(
        &mut self,
        commands: Vec<(String, Vec<String>)>,
        ctx: &egui::Context,
    ) {
        if self.repairing || commands.is_empty() {
            return;
        }
        self.show_env_panel = true;
        self.repairing = true;
        self.repair_summary = None;
        self.repair_logs.clear();
        self.repair_cancel = Arc::new(AtomicBool::new(false));
        spawn_repair(
            commands,
            self.repair_cancel.clone(),
            self.tx.clone(),
            ctx.clone(),
        );
    }

    pub(crate) fn recheck_env(&mut self, ctx: &egui::Context) {
        self.checking_env = true;
        self.repo = find_repo(Some(&self.settings.repo_override));
        // Python probing spawns processes; keep it off the UI thread so
        // startup and Recheck never freeze the window.
        clear_python_cache();
        let repo = self.repo.clone();
        let py_override = self.settings.python_override.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let py = find_python(Some(&py_override));
            spawn_doctor(repo, py, tx, ctx);
        });
    }

    pub(crate) fn initial_dir(&self) -> PathBuf {
        if !self.settings.dir.is_empty() && Path::new(&self.settings.dir).is_dir() {
            PathBuf::from(&self.settings.dir)
        } else {
            env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
        }
    }

    pub(crate) fn add_files_dialog(&mut self) {
        if self.is_busy() {
            return;
        }
        if let Some(files) = rfd::FileDialog::new()
            .set_title("Choose game files")
            .set_directory(self.initial_dir())
            .add_filter("Switch games", &["nsp", "xci", "nsz", "xcz"])
            .pick_files()
        {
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
            self.save();
        }
    }

    pub(crate) fn add_folder_dialog(&mut self) {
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
            if let Ok(entries) = fs::read_dir(&dir) {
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
            self.save();
        }
    }

    pub(crate) fn auto_find_keys(&mut self) {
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

    pub(crate) fn pick_keys_dialog(&mut self) {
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
            self.save();
        }
    }

    pub(crate) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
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
                    if let Ok(entries) = fs::read_dir(&path) {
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
        self.save();
    }

    pub(crate) fn start_build(&mut self, ctx: &egui::Context) {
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
        if find_python_cached(Some(&self.settings.python_override)).is_none()
            && find_python(Some(&self.settings.python_override)).is_none()
        {
            self.error_popup = Some(
                "Python 3.12+ not found on PATH. Set it in Settings or via NXW_PYTHON.".to_string(),
            );
            return;
        }
        self.save();
        self.flush_save();

        self.staging = true;
        self.cancelled = false;
        self.last_ok = None;
        self.out_ipa = None;
        self.warnings.clear();
        self.logs.clear();
        self.eta_text.clear();
        self.status_text.clear();
        self.phase_max = Some(0);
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

    pub(crate) fn cancel_active(&mut self) {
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

    pub(crate) fn drain_messages(&mut self, ctx: &egui::Context) {
        // Cap per-frame work: a build-log burst must not stall a frame.
        // Leftover messages drain next frame via the repaint below.
        let mut drained = 0usize;
        while drained < 400 {
            let Ok(msg) = self.rx.try_recv() else { break };
            drained += 1;
            match msg {
                WorkerMsg::DoctorDone(checks) => {
                    self.checking_env = false;
                    self.env_lower = checks.iter().map(|c| c.name.to_ascii_lowercase()).collect();
                    self.gpu_name = checks
                        .iter()
                        .find(|c| c.name == "GPU policy")
                        .and_then(|c| {
                            c.detail
                                .split(", ")
                                .find(|p| p.contains("GeForce") || p.contains("NVIDIA"))
                                .map(|p| p.split('(').next().unwrap_or(p).trim().to_string())
                        });
                    self.env_checks = checks;
                    self.recompute_auto_repairs();
                }
                WorkerMsg::RepairLog(line) => {
                    self.repair_logs.push(line);
                }
                WorkerMsg::RepairDone { ok, summary } => {
                    self.repairing = false;
                    self.repair_summary = Some((ok, summary));
                    self.recheck_env(ctx);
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
                        .map(|p| fs::canonicalize(p).ok() == fs::canonicalize(&folder).ok())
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
                            text: format!("Copied (cross-drive): {}", copied.join(", ")),
                            kind: LogKind::Dim,
                        });
                    }
                    if let (Some(repo), Some(py)) = (
                        self.repo.clone(),
                        find_python_cached(Some(&self.settings.python_override)),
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
                                text: format!("IPA ready -> {ipa}"),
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
        if drained == 400 {
            ctx.request_repaint();
        }
        // Bound memory and per-frame layout cost; full logs live on disk.
        if self.logs.len() > 2000 {
            let excess = self.logs.len() - 2000;
            self.logs.drain(..excess);
        }
        if self.repair_logs.len() > 1000 {
            let excess = self.repair_logs.len() - 1000;
            self.repair_logs.drain(..excess);
        }
    }

    pub(crate) fn handle_build_event(&mut self, ev: &Value) {
        let kind = ev.get("ev").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "stage" => {
                self.stage_k = ev.get("k").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                self.stage_n = ev.get("n").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
                let name = ev.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(ph) = phase_for_stage(name) {
                    self.phase_max = Some(self.phase_max.map_or(ph, |m| m.max(ph)));
                }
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
                self.progress_frac =
                    (self.stage_k.saturating_sub(1) as f32 / self.stage_n as f32).clamp(0.0, 1.0);
                self.status_text.clear();
            }
            "step" => {
                let k = ev
                    .get("k")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(self.stage_k as u64) as usize;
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
                    self.progress_frac =
                        ((k - 1.0 + f as f32) / self.stage_n as f32).clamp(0.0, 1.0);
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
                    format!(
                        "{}  {}   {:.0} s",
                        if ok { "OK" } else { "FAIL" },
                        name,
                        elapsed
                    )
                } else {
                    format!(
                        "{}  {}   {:.0} s · {}",
                        if ok { "OK" } else { "FAIL" },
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

    pub(crate) fn refresh_file_cache(&mut self) {
        if self.file_cache_key == self.settings.files {
            return;
        }
        self.file_cache_key = self.settings.files.clone();
        self.file_sizes = self
            .settings
            .files
            .iter()
            .map(|f| {
                fs::metadata(f)
                    .map(|m| human_bytes(m.len()))
                    .unwrap_or_else(|_| "missing".to_string())
            })
            .collect();
        self.file_total = self
            .settings
            .files
            .iter()
            .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
            .sum();
        self.file_kinds = self
            .settings
            .files
            .iter()
            .map(|f| file_kind_badge(Path::new(f)))
            .collect::<Vec<_>>()
            .join(" + ");
        self.mods_count = self
            .settings
            .files
            .first()
            .and_then(|f| Path::new(f).parent().map(|d| d.join("mods")))
            .filter(|d| d.is_dir())
            .and_then(|d| fs::read_dir(d).ok().map(|e| e.count()));
    }

    /// Download & Setup All: every dependency in one flow (win/setup_all.py).
    /// winget/pip items install automatically; the two Apple downloads open in
    /// the browser for the user's own Apple ID sign-in (Apple allows no other
    /// route), then the script watches Downloads, extracts/configures, and
    /// rechecks. Progress streams into the repair log; re-running resumes.
    pub(crate) fn start_setup_all(&mut self, ctx: &egui::Context) {
        if self.repairing {
            return;
        }
        let py = find_python_cached(Some(&self.settings.python_override))
            .unwrap_or_else(|| vec!["python".to_string()]);
        let script = self
            .repo
            .as_ref()
            .map(|r| r.join("win").join("setup_all.py"))
            .unwrap_or_else(|| PathBuf::from("win/setup_all.py"));
        let mut args: Vec<String> = py[1..].to_vec();
        args.push(script.to_string_lossy().to_string());
        self.start_repair(vec![(py[0].clone(), args)], ctx);
    }
}
