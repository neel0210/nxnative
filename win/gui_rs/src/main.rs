#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;

use core::{
    file_kind_badge, find_python, find_repo, format_seconds, human_bytes, is_game_file,
    kill_process_tree, load_settings, open_url, repair_action_for, reveal_in_explorer,
    save_settings, settings_path, spawn_build, spawn_doctor, spawn_repair, stage_folder,
    DoctorCheck, GuiSettings, LogKind, LogLine, RepairKind, WorkerMsg, GUI_VERSION,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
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

// Jet-black palette (UI concept): true black window, near-black cards, logo pink/cyan accents
const BG: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
const CARD: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0A);
const FIELD: Color32 = Color32::from_rgb(0x05, 0x05, 0x05);
const FIELD_HI: Color32 = Color32::from_rgb(0x16, 0x16, 0x18);
const FIELD_HOVER: Color32 = Color32::from_rgb(0x20, 0x20, 0x24);
const BORDER: Color32 = Color32::from_rgb(0x22, 0x22, 0x26);
const BORDER_STRONG: Color32 = Color32::from_rgb(0x33, 0x33, 0x3B);
const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF7);
const MUTED: Color32 = Color32::from_rgb(0xA7, 0xA7, 0xB0);
const FAINT: Color32 = Color32::from_rgb(0x72, 0x72, 0x7C);
const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x2E, 0x63);
const ACCENT_HI: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x7E);
const ACCENT_BG: Color32 = Color32::from_rgb(0x2A, 0x0E, 0x18);
const CYAN: Color32 = Color32::from_rgb(0x22, 0xC3, 0xEE);
const OK: Color32 = Color32::from_rgb(0x2E, 0xD9, 0x6B);
const WARN: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
const WARN_BG: Color32 = Color32::from_rgb(0x1D, 0x15, 0x08);
const WARN_BORDER: Color32 = Color32::from_rgb(0x52, 0x3B, 0x18);
const BAD: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
const BAD_BG: Color32 = Color32::from_rgb(0x22, 0x0D, 0x0D);
const RESULT_BG: Color32 = Color32::from_rgb(0x0A, 0x1F, 0x12);
const RESULT_BORDER: Color32 = Color32::from_rgb(0x1E, 0x4D, 0x2E);

const LOGO_PNG: &[u8] = include_bytes!("../../../docs/images/logo.png");
const FONT_SEMI: &str = "semibold";

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_SEMI.into()))
}

fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fonts_dir =
        PathBuf::from(env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");

    let regular = ["segoeui.ttf", "SegUIVar.ttf"]
        .iter()
        .find_map(|f| fs::read(fonts_dir.join(f)).ok());
    let semi = ["seguisb.ttf", "segoeuib.ttf"]
        .iter()
        .find_map(|f| fs::read(fonts_dir.join(f)).ok());
    let mono = ["CascadiaMono.ttf", "consola.ttf"]
        .iter()
        .find_map(|f| fs::read(fonts_dir.join(f)).ok());

    if let Some(bytes) = regular {
        fonts
            .font_data
            .insert("sys_ui".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sys_ui".to_owned());
    }
    if let Some(bytes) = semi {
        fonts
            .font_data
            .insert("sys_semi".to_owned(), FontData::from_owned(bytes).into());
        fonts.families.insert(
            FontFamily::Name(FONT_SEMI.into()),
            vec!["sys_semi".to_owned()],
        );
    } else {
        let fallback = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(FontFamily::Name(FONT_SEMI.into()), fallback);
    }
    if let Some(bytes) = mono {
        fonts
            .font_data
            .insert("sys_mono".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "sys_mono".to_owned());
    }
    ctx.set_fonts(fonts);
}

fn apply_visuals(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.window_fill = CARD;
    v.panel_fill = BG;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = Color32::from_rgb(0x0D, 0x0D, 0x0F);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.bg_fill = FIELD_HI;
    v.widgets.inactive.weak_bg_fill = FIELD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.widgets.hovered.bg_fill = FIELD_HOVER;
    v.widgets.hovered.weak_bg_fill = FIELD_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x52, 0x52, 0x5E));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.corner_radius = CornerRadius::same(6);
    v.selection.bg_fill = ACCENT_BG;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.override_text_color = Some(TEXT);
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 2.0;
    ctx.set_style(style);
}

// ---- Crisp vector icon helpers (no Unicode tofu boxes) ----

fn draw_check(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let s = Stroke::new(1.9_f32, col);
    p.line_segment(
        [
            c + Vec2::new(-r * 0.55, r * 0.05),
            c + Vec2::new(-r * 0.12, r * 0.48),
        ],
        s,
    );
    p.line_segment(
        [
            c + Vec2::new(-r * 0.12, r * 0.48),
            c + Vec2::new(r * 0.62, -r * 0.42),
        ],
        s,
    );
}

fn draw_x(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    p.line_segment([c + Vec2::new(-r, -r), c + Vec2::new(r, r)], s);
    p.line_segment([c + Vec2::new(-r, r), c + Vec2::new(r, -r)], s);
}

fn draw_warn_tri(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pts = vec![
        c + Vec2::new(0.0, -r * 0.9),
        c + Vec2::new(r * 0.95, r * 0.75),
        c + Vec2::new(-r * 0.95, r * 0.75),
    ];
    p.add(egui::Shape::closed_line(pts, Stroke::new(1.5_f32, col)));
    p.line_segment(
        [c + Vec2::new(0.0, -r * 0.25), c + Vec2::new(0.0, r * 0.25)],
        Stroke::new(1.5_f32, col),
    );
    p.circle_filled(c + Vec2::new(0.0, r * 0.48), 1.0, col);
}

fn draw_chevron(p: &egui::Painter, c: Pos2, r: f32, down: bool, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    if down {
        p.line_segment(
            [c + Vec2::new(-r, -r * 0.35), c + Vec2::new(0.0, r * 0.45)],
            s,
        );
        p.line_segment(
            [c + Vec2::new(0.0, r * 0.45), c + Vec2::new(r, -r * 0.35)],
            s,
        );
    } else {
        p.line_segment(
            [c + Vec2::new(-r * 0.35, -r), c + Vec2::new(r * 0.45, 0.0)],
            s,
        );
        p.line_segment(
            [c + Vec2::new(r * 0.45, 0.0), c + Vec2::new(-r * 0.35, r)],
            s,
        );
    }
}

fn draw_plus_circle(p: &egui::Painter, c: Pos2, r: f32, fill: Color32, fg: Color32) {
    p.circle_filled(c, r, fill);
    let arm = r * 0.42;
    let s = Stroke::new(2.0_f32, fg);
    p.line_segment([c + Vec2::new(-arm, 0.0), c + Vec2::new(arm, 0.0)], s);
    p.line_segment([c + Vec2::new(0.0, -arm), c + Vec2::new(0.0, arm)], s);
}

fn draw_dashed_rect(p: &egui::Painter, rect: Rect, col: Color32, dash: f32, gap: f32) {
    let s = Stroke::new(1.2_f32, col);
    let step = dash + gap;
    // Top & bottom
    let mut x = rect.left() + 8.0;
    while x < rect.right() - 8.0 {
        let x2 = (x + dash).min(rect.right() - 8.0);
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x2, rect.top())], s);
        p.line_segment(
            [Pos2::new(x, rect.bottom()), Pos2::new(x2, rect.bottom())],
            s,
        );
        x += step;
    }
    // Left & right
    let mut y = rect.top() + 8.0;
    while y < rect.bottom() - 8.0 {
        let y2 = (y + dash).min(rect.bottom() - 8.0);
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.left(), y2)], s);
        p.line_segment([Pos2::new(rect.right(), y), Pos2::new(rect.right(), y2)], s);
        y += step;
    }
}

fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let hovered = enabled && resp.hovered();
    let fill = if !enabled {
        FIELD_HI
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0xD6, 0x1F, 0x4E)
    } else if hovered {
        ACCENT_HI
    } else {
        ACCENT
    };
    let fg = if enabled { Color32::WHITE } else { FAINT };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    if !enabled {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        semibold(13.0),
        fg,
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn secondary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(12.0).color(if enabled {
        TEXT
    } else {
        FAINT
    }))
    .fill(if enabled { FIELD_HI } else { FIELD })
    .stroke(Stroke::new(
        1.0_f32,
        if enabled { BORDER_STRONG } else { BORDER },
    ))
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(0.0, 28.0));
    ui.add_enabled(enabled, btn)
}

fn segmented_control(ui: &mut egui::Ui, split: &mut bool, enabled: bool) -> bool {
    let width = 198.0;
    let height = 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), FIELD);
    p.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );

    let half = (width - 4.0) / 2.0;
    let active_idx = if *split { 1.0 } else { 0.0 };
    let thumb = Rect::from_min_size(
        Pos2::new(rect.left() + 2.0 + active_idx * half, rect.top() + 2.0),
        Vec2::new(half, height - 4.0),
    );
    p.rect_filled(
        thumb,
        CornerRadius::same(5),
        Color32::from_rgb(0x2B, 0x2B, 0x31),
    );
    p.rect_stroke(
        thumb,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, Color32::from_rgb(0x3D, 0x3D, 0x47)),
        StrokeKind::Inside,
    );

    let left_c = Pos2::new(rect.left() + 2.0 + half * 0.5, rect.center().y);
    let right_c = Pos2::new(rect.left() + 2.0 + half * 1.5, rect.center().y);
    p.text(
        left_c,
        Align2::CENTER_CENTER,
        "Single IPA",
        if !*split {
            semibold(12.0)
        } else {
            FontId::proportional(12.0)
        },
        if !*split { TEXT } else { MUTED },
    );
    p.text(
        right_c,
        Align2::CENTER_CENTER,
        "App + Data",
        if *split {
            semibold(12.0)
        } else {
            FontId::proportional(12.0)
        },
        if *split { TEXT } else { MUTED },
    );

    if enabled && resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let new_split = pos.x > rect.center().x;
            if new_split != *split {
                *split = new_split;
                return true;
            }
        }
    }
    false
}

fn card_frame(fill: Color32, stroke: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18))
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Build,
    Doctor,
    Settings,
}

const PHASES: [&str; 6] = ["Extract", "Rewrite", "Shaders", "Compile", "Pack", "Sign"];

/// Group the pipeline's many stage names into the concept's six phases.
/// Derived from the real stage events; Sign completes with the build
/// (ad-hoc signing happens inside link/pack, there is no separate stage).
fn phase_for_stage(name: &str) -> Option<usize> {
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

fn cpu_policy() -> (usize, usize, bool) {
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

fn gpu_policy() -> String {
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

struct NxNativeApp {
    repo: Option<PathBuf>,
    cfg_path: PathBuf,
    settings: GuiSettings,
    logo_tex: Option<egui::TextureHandle>,

    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,

    env_checks: Vec<DoctorCheck>,
    checking_env: bool,
    repairing: bool,
    repair_cancel: Arc<AtomicBool>,
    repair_logs: Vec<LogLine>,
    repair_summary: Option<(bool, String)>,
    show_env_panel: bool,
    env_issues_only: bool,
    show_more_options: bool,
    show_build_output: bool,
    page: Page,
    phase_max: Option<usize>,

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
        load_system_fonts(&cc.egui_ctx);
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

    fn is_busy(&self) -> bool {
        self.staging || self.building
    }

    fn save(&self) {
        save_settings(&self.cfg_path, &self.settings);
    }

    fn required_issue_count(&self) -> usize {
        self.env_checks
            .iter()
            .filter(|c| c.required && !c.ok)
            .count()
    }

    fn collect_auto_repairs(&self) -> Vec<(String, Vec<String>)> {
        let py = find_python(Some(&self.settings.python_override));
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
        out
    }

    fn start_repair(&mut self, commands: Vec<(String, Vec<String>)>, ctx: &egui::Context) {
        if self.repairing || commands.is_empty() {
            return;
        }
        self.show_env_panel = true;
        self.repairing = true;
        self.repair_summary = None;
        self.repair_logs.clear();
        self.repair_cancel = Arc::new(AtomicBool::new(false));
        spawn_repair(commands, self.repair_cancel.clone(), self.tx.clone(), ctx.clone());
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
            self.save();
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
        self.save();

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
    }

    fn handle_build_event(&mut self, ev: &Value) {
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

    fn toolchain_row(&self, ui: &mut egui::Ui, label: &str, needle: &str) {
        let check = self
            .env_checks
            .iter()
            .find(|c| c.name.to_ascii_lowercase().contains(needle));
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            match check {
                Some(c) if c.ok => draw_check(ui.painter(), ir.center(), 5.5, OK),
                Some(_) => draw_x(ui.painter(), ir.center(), 4.0, BAD),
                None => {
                    ui.painter().circle_filled(ir.center(), 2.5, FAINT);
                }
            }
            ui.label(RichText::new(label).size(12.5).color(TEXT));
        });
        ui.add_space(3.0);
    }

    fn draw_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .exact_width(248.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::same(20))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(ref tex) = self.logo_tex {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(64.0)));
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("NXNative").font(semibold(19.0)).color(TEXT));
                    ui.label(RichText::new("Windows Builder").size(11.5).color(MUTED));
                });
                ui.add_space(22.0);
                for (page, label, dot) in [
                    (Page::Build, "Build", ACCENT),
                    (Page::Doctor, "Doctor", CYAN),
                    (Page::Settings, "Settings", MUTED),
                ] {
                    let active = self.page == page;
                    let (rect, resp) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                    if active {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(9), ACCENT_BG);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(9),
                            Stroke::new(1.0_f32, Color32::from_rgb(0x5C, 0x1E, 0x33)),
                            StrokeKind::Inside,
                        );
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(9), FIELD_HI);
                    }
                    ui.painter()
                        .circle_filled(rect.left_center() + Vec2::new(16.0, 0.0), 4.0, dot);
                    ui.painter().text(
                        rect.left_center() + Vec2::new(30.0, 0.0),
                        Align2::LEFT_CENTER,
                        label,
                        if active {
                            semibold(13.5)
                        } else {
                            FontId::proportional(13.5)
                        },
                        if active { TEXT } else { MUTED },
                    );
                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.page = page;
                        if page == Page::Doctor {
                            self.show_env_panel = true;
                        }
                    }
                    ui.add_space(4.0);
                }
                ui.add_space(16.0);
                card_frame(CARD, BORDER).show(ui, |ui| {
                    ui.label(RichText::new("TOOLCHAIN").size(10.0).strong().color(FAINT));
                    ui.add_space(8.0);
                    if self.checking_env && self.env_checks.is_empty() {
                        ui.label(RichText::new("Checking…").size(12.0).color(MUTED));
                    } else {
                        self.toolchain_row(ui, "LLVM / clang", "llvm clang");
                        self.toolchain_row(ui, "Metal Tools", "metal compiler (iphoneos)");
                        self.toolchain_row(ui, "iPhoneOS SDK", "iphoneos sdk");
                        self.toolchain_row(ui, "Python 3.12+", "python 3.12");
                    }
                });
                let h = ui.available_height();
                if h > 30.0 {
                    ui.add_space(h - 22.0);
                }
                ui.label(
                    RichText::new(format!("v{GUI_VERSION}  ·  windows"))
                        .size(11.0)
                        .monospace()
                        .color(FAINT),
                );
            });
    }

    fn draw_status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(30.0)
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(16, 5))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (cores, jobs, _ovr) = cpu_policy();
                    let (dot, state) = if self.building {
                        (WARN, "Building")
                    } else if self.staging {
                        (WARN, "Preparing")
                    } else if self.checking_env {
                        (FAINT, "Checking")
                    } else if self.last_ok == Some(true) {
                        (OK, "Done")
                    } else if self.last_ok == Some(false) {
                        (BAD, "Stopped")
                    } else {
                        (OK, "Ready")
                    };
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    ui.painter().circle_filled(ir.center(), 4.0, dot);
                    ui.label(RichText::new(state).font(semibold(11.5)).color(TEXT));
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(format!("CPU {jobs}/{cores} cores · below-normal priority"))
                            .size(11.0)
                            .color(MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("GPU {} · v{GUI_VERSION}", gpu_policy()))
                                .size(11.0)
                                .color(MUTED),
                        );
                    });
                });
            });
    }

    fn draw_phase_checklist(&mut self, ui: &mut egui::Ui) {
        card_frame(CARD, BORDER).show(ui, |ui| {
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::hover());
            let done_all = self.last_ok == Some(true) && !self.is_busy();
            let current = if done_all {
                PHASES.len()
            } else {
                self.phase_max.unwrap_or(usize::MAX)
            };
            let step = width / PHASES.len() as f32;
            let cy = rect.top() + 16.0;
            for i in 0..PHASES.len() - 1 {
                let x1 = rect.left() + step * (i as f32 + 0.5);
                let x2 = rect.left() + step * (i as f32 + 1.5);
                let col = if done_all || i < current {
                    OK
                } else {
                    BORDER_STRONG
                };
                ui.painter().line_segment(
                    [Pos2::new(x1, cy), Pos2::new(x2, cy)],
                    Stroke::new(2.0_f32, col),
                );
            }
            for (i, name) in PHASES.iter().enumerate() {
                let c = Pos2::new(rect.left() + step * (i as f32 + 0.5), cy);
                if done_all || i < current {
                    ui.painter().circle_filled(c, 13.0, OK);
                    draw_check(ui.painter(), c, 7.0, Color32::BLACK);
                } else if i == current && self.is_busy() {
                    ui.painter().circle_filled(c, 13.0, ACCENT);
                    ui.painter().circle_filled(c, 4.5, Color32::WHITE);
                } else {
                    ui.painter()
                        .circle_stroke(c, 12.0, Stroke::new(1.5_f32, BORDER_STRONG));
                }
                ui.painter().text(
                    Pos2::new(c.x, rect.top() + 40.0),
                    Align2::CENTER_CENTER,
                    *name,
                    if i == current && self.is_busy() {
                        semibold(11.5)
                    } else {
                        FontId::proportional(11.5)
                    },
                    if done_all || i <= current {
                        TEXT
                    } else {
                        FAINT
                    },
                );
            }
        });
    }

    fn draw_policy_cards(&mut self, ui: &mut egui::Ui) {
        let (cores, jobs, overridden) = cpu_policy();
        let gpu_detail = self
            .env_checks
            .iter()
            .find(|c| c.name == "GPU policy")
            .map(|c| c.detail.clone())
            .unwrap_or_default();
        let gpu_name = gpu_detail
            .split(", ")
            .find(|part| part.contains("GeForce") || part.contains("NVIDIA"))
            .map(|part| part.split('(').next().unwrap_or(part).trim().to_string());
        let output = if !self.settings.out.trim().is_empty() {
            self.settings.out.trim().to_string()
        } else if let Some(ipa) = &self.out_ipa {
            ipa.clone()
        } else {
            "Next to game files".to_string()
        };
        ui.columns(3, |cols| {
            let cards: [(Color32, &str, String, String); 3] = [
                (
                    CYAN,
                    "CPU CORES",
                    if overridden {
                        format!("{jobs} jobs (NXW_CORES)")
                    } else {
                        format!("All − 1  ·  {jobs} of {cores}")
                    },
                    "One core stays free for Windows".to_string(),
                ),
                (
                    OK,
                    "GPU",
                    format!("Only when needed"),
                    match &gpu_name {
                        Some(name) => format!("{name} idle · shader compile is CPU-only"),
                        None => "Shader compile is CPU-only; no step opens a GPU".to_string(),
                    },
                ),
                (
                    ACCENT,
                    "OUTPUT",
                    output,
                    if self.settings.split {
                        "App + Data folder".to_string()
                    } else {
                        "Single IPA · reveal in Explorer when done".to_string()
                    },
                ),
            ];
            for (col, (bar, title, value, sub)) in cols.iter_mut().zip(cards) {
                card_frame(CARD, BORDER).show(col, |ui| {
                    let top = ui.cursor().min;
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            Pos2::new(top.x - 18.0, top.y - 6.0),
                            Vec2::new(3.0, 58.0),
                        ),
                        CornerRadius::same(2),
                        bar,
                    );
                    ui.label(RichText::new(title).size(10.0).strong().color(FAINT));
                    ui.add(
                        egui::Label::new(RichText::new(value).font(semibold(13.5)).color(TEXT))
                            .truncate(),
                    );
                    ui.add(egui::Label::new(RichText::new(sub).size(11.0).color(MUTED)).truncate());
                });
            }
        });
    }

    fn draw_log_strip(&mut self, ui: &mut egui::Ui) {
        card_frame(CARD, BORDER).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("BUILD LOG").size(10.0).strong().color(FAINT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.show_build_output {
                        "Hide full log"
                    } else {
                        "Show full log"
                    };
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(96.0, 18.0), Sense::click());
                    ui.painter().text(
                        rect.right_center(),
                        Align2::RIGHT_CENTER,
                        label,
                        FontId::proportional(11.5),
                        CYAN,
                    );
                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.show_build_output = !self.show_build_output;
                    }
                });
            });
            ui.add_space(6.0);
            let lines: Vec<&LogLine> = if self.show_build_output {
                self.logs.iter().collect()
            } else {
                self.logs
                    .iter()
                    .rev()
                    .take(3)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect()
            };
            egui::ScrollArea::vertical()
                .id_salt("log_strip")
                .max_height(if self.show_build_output { 260.0 } else { 66.0 })
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if lines.is_empty() {
                        ui.label(
                            RichText::new("No log yet.")
                                .size(11.0)
                                .monospace()
                                .color(FAINT),
                        );
                    }
                    for line in lines {
                        let col = match line.kind {
                            LogKind::Normal => Color32::from_rgb(0xE6, 0xE6, 0xEA),
                            LogKind::Dim => FAINT,
                            LogKind::Ok => OK,
                            LogKind::Error => BAD,
                            LogKind::Accent => CYAN,
                            LogKind::Warn => WARN,
                        };
                        ui.label(RichText::new(&line.text).size(11.0).monospace().color(col));
                    }
                });
        });
    }

    fn draw_env_banner_or_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let issues = self.required_issue_count();
        if issues == 0 && !self.show_env_panel && !self.repairing {
            return;
        }
        let auto_repairs = self.collect_auto_repairs();

        if !self.show_env_panel && !self.repairing {
            // Compact slim banner — keeps Build a Game front and center
            egui::Frame::new()
                .fill(WARN_BG)
                .stroke(Stroke::new(1.0_f32, WARN_BORDER))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        draw_warn_tri(ui.painter(), ir.center(), 6.5, WARN);
                        ui.label(
                            RichText::new(format!(
                                "{issues} required tool{} missing before building games.",
                                if issues == 1 { "" } else { "s" }
                            ))
                            .font(semibold(12.5))
                            .color(TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !auto_repairs.is_empty()
                                && primary_button(ui, "Install All", true, 96.0).clicked()
                            {
                                self.start_repair(auto_repairs.clone(), ctx);
                            }
                            if secondary_button(ui, "View details", true).clicked() {
                                self.show_env_panel = true;
                            }
                            if secondary_button(ui, "Recheck", !self.checking_env).clicked() {
                                self.recheck_env(ctx);
                            }
                        });
                    });
                });
            ui.add_space(14.0);
            return;
        }

        // Expanded Environment Check & Repair panel
        let py_now = find_python(Some(&self.settings.python_override));
        let mut pending_single: Option<(String, Vec<String>)> = None;

        card_frame(CARD, BORDER).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                if issues == 0 && !self.env_checks.is_empty() {
                    draw_check(ui.painter(), ir.center(), 7.5, OK);
                } else {
                    draw_warn_tri(ui.painter(), ir.center(), 7.0, WARN);
                }
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Environment Check & Repair")
                            .font(semibold(14.0))
                            .color(TEXT),
                    );
                    let sub = if self.repairing {
                        "Installing missing dependencies…".to_string()
                    } else if self.checking_env {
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
                    if self.repairing {
                        if secondary_button(ui, "Cancel", true).clicked() {
                            self.repair_cancel.store(true, Ordering::Relaxed);
                        }
                    } else {
                        let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                        if xresp.hovered() {
                            ui.painter().rect_filled(xr, CornerRadius::same(6), FIELD_HOVER);
                        }
                        draw_x(ui.painter(), xr.center(), 4.5, MUTED);
                        if xresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.show_env_panel = false;
                        }
                        if secondary_button(ui, "Recheck", !self.checking_env).clicked() {
                            self.recheck_env(ctx);
                        }
                        let filter_txt = if self.env_issues_only {
                            "Show all"
                        } else {
                            "Issues only"
                        };
                        if secondary_button(ui, filter_txt, true).clicked() {
                            self.env_issues_only = !self.env_issues_only;
                        }
                        if !auto_repairs.is_empty() {
                            let label = format!("Install All ({})", auto_repairs.len());
                            if primary_button(ui, &label, true, 114.0).clicked() {
                                self.start_repair(auto_repairs.clone(), ctx);
                            }
                        }
                    }
                });
            });

            ui.add_space(10.0);
            egui::Frame::new()
                .fill(FIELD)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("env_list")
                        .max_height(230.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut shown = 0usize;
                            for c in &self.env_checks {
                                if self.env_issues_only && c.ok {
                                    continue;
                                }
                                if shown > 0 {
                                    ui.add_space(2.0);
                                    ui.separator();
                                    ui.add_space(2.0);
                                }
                                shown += 1;
                                ui.horizontal_top(|ui| {
                                    let (ir, _) = ui
                                        .allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                                    if c.ok {
                                        draw_check(ui.painter(), ir.center(), 5.5, OK);
                                    } else if c.required {
                                        ui.painter().circle_filled(ir.center(), 7.0, BAD_BG);
                                        draw_x(ui.painter(), ir.center(), 3.2, BAD);
                                    } else {
                                        draw_warn_tri(ui.painter(), ir.center(), 5.5, WARN);
                                    }
                                    ui.vertical(|ui| {
                                        let name = if !c.required && !c.ok {
                                            format!("{} (optional)", c.name)
                                        } else {
                                            c.name.clone()
                                        };
                                        ui.label(
                                            RichText::new(name).font(semibold(12.0)).color(TEXT),
                                        );
                                        let detail = if c.ok {
                                            c.detail.clone()
                                        } else if !c.detail.is_empty() && !c.how.is_empty() {
                                            format!("{}  —  {}", c.detail, c.how)
                                        } else if !c.how.is_empty() {
                                            c.how.clone()
                                        } else {
                                            c.detail.clone()
                                        };
                                        if !detail.is_empty() {
                                            ui.label(
                                                RichText::new(detail)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(MUTED),
                                            );
                                        }
                                    });
                                    if !c.ok {
                                        if let Some(action) = repair_action_for(c, py_now.as_deref()) {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                match action {
                                                    RepairKind::Cmd { label, program, args, .. } => {
                                                        if secondary_button(ui, &label, !self.repairing).clicked() {
                                                            pending_single = Some((program, args));
                                                        }
                                                    }
                                                    RepairKind::OpenUrl { label, url } => {
                                                        if secondary_button(ui, &label, true).clicked() {
                                                            open_url(&url);
                                                        }
                                                    }
                                                }
                                            });
                                        }
                                    }
                                });
                            }
                            if shown == 0 {
                                ui.label(RichText::new("No issues found.").size(12.0).color(OK));
                            }
                        });
                });

            if self.repairing || !self.repair_logs.is_empty() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if self.repairing {
                        ui.label(RichText::new("Running installer…").font(semibold(12.0)).color(ACCENT));
                    } else if let Some((ok, ref summary)) = self.repair_summary {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        if ok {
                            draw_check(ui.painter(), ir.center(), 5.5, OK);
                        } else {
                            draw_x(ui.painter(), ir.center(), 4.0, BAD);
                        }
                        ui.label(RichText::new(summary).font(semibold(12.0)).color(if ok { OK } else { BAD }));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.repairing && secondary_button(ui, "Clear Log", true).clicked() {
                            self.repair_logs.clear();
                            self.repair_summary = None;
                        }
                    });
                });
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(FIELD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("repair_logs")
                            .max_height(150.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for line in &self.repair_logs {
                                    let col = match line.kind {
                                        LogKind::Normal => Color32::from_rgb(0xE0, 0xE0, 0xE8),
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
        });

        if let Some(cmd) = pending_single {
            self.start_repair(vec![cmd], ctx);
        }
        ui.add_space(14.0);
    }

    fn chip(ui: &mut egui::Ui, label: &str, col: Color32) {
        egui::Frame::new()
            .fill(FIELD)
            .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.label(RichText::new(label).size(11.0).strong().color(col));
            });
    }

    fn draw_build_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        card_frame(CARD, BORDER).show(ui, |ui| {
            // Header + Segmented Control
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Build IPA").font(semibold(26.0)).color(TEXT));
                    ui.label(
                        RichText::new("Your game, built on this PC. No Mac required.")
                            .size(12.5)
                            .color(MUTED),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if segmented_control(ui, &mut self.settings.split, !busy) {
                        self.save();
                    }
                });
            });

            ui.add_space(14.0);

            // Drop zone when no files picked, else file list
            if self.settings.files.is_empty() {
                let drop_h = 118.0;
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), drop_h), Sense::click());
                let hov = resp.hovered() && !busy;
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(10),
                    if hov {
                        Color32::from_rgb(0x14, 0x0A, 0x10)
                    } else {
                        FIELD
                    },
                );
                draw_dashed_rect(
                    ui.painter(),
                    rect,
                    if hov { ACCENT } else { BORDER_STRONG },
                    6.0,
                    5.0,
                );
                let c = rect.center();
                draw_plus_circle(
                    ui.painter(),
                    c + Vec2::new(0.0, -20.0),
                    17.0,
                    ACCENT_BG,
                    ACCENT,
                );
                ui.painter().text(
                    c + Vec2::new(0.0, 12.0),
                    Align2::CENTER_CENTER,
                    "Drop NSP / XCI / NSZ / XCZ files or a game folder",
                    semibold(13.0),
                    TEXT,
                );
                ui.painter().text(
                    c + Vec2::new(0.0, 32.0),
                    Align2::CENTER_CENTER,
                    "Click to choose files, or use the buttons below",
                    FontId::proportional(11.5),
                    FAINT,
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.add_files_dialog();
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, "Choose Files…", !busy).clicked() {
                        self.add_files_dialog();
                    }
                    if secondary_button(ui, "Choose Folder…", !busy).clicked() {
                        self.add_folder_dialog();
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Game Input")
                            .font(semibold(12.0))
                            .color(MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, "Folder…", !busy).clicked() {
                            self.add_folder_dialog();
                        }
                        if secondary_button(ui, "Add Files…", !busy).clicked() {
                            self.add_files_dialog();
                        }
                    });
                });
                ui.add_space(4.0);
                let mut remove_idx = None;
                for (i, f) in self.settings.files.iter().enumerate() {
                    let p = Path::new(f);
                    let badge = file_kind_badge(p);
                    let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or(f);
                    let size_txt = fs::metadata(p)
                        .map(|m| human_bytes(m.len()))
                        .unwrap_or_else(|_| "missing".to_string());
                    egui::Frame::new()
                        .fill(FIELD)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 7))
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
                                ui.add(
                                    egui::Label::new(RichText::new(fname).size(12.5).color(TEXT))
                                        .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let (xr, xresp) = ui
                                            .allocate_exact_size(Vec2::splat(20.0), Sense::click());
                                        let xcol =
                                            if xresp.hovered() && !busy { BAD } else { FAINT };
                                        draw_x(ui.painter(), xr.center(), 4.0, xcol);
                                        if !busy
                                            && xresp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                        {
                                            remove_idx = Some(i);
                                        }
                                        ui.label(
                                            RichText::new(size_txt)
                                                .size(11.0)
                                                .monospace()
                                                .color(MUTED),
                                        );
                                    },
                                );
                            });
                        });
                }
                if let Some(i) = remove_idx {
                    self.settings.files.remove(i);
                    self.save();
                }
            }

            if !self.settings.files.is_empty() {
                ui.add_space(10.0);
                let total: u64 = self
                    .settings
                    .files
                    .iter()
                    .filter_map(|f| fs::metadata(f).ok().map(|m| m.len()))
                    .sum();
                let kinds: Vec<String> = self
                    .settings
                    .files
                    .iter()
                    .map(|f| file_kind_badge(Path::new(f)))
                    .collect();
                let mods_count = self
                    .settings
                    .files
                    .first()
                    .and_then(|f| Path::new(f).parent().map(|d| d.join("mods")))
                    .filter(|d| d.is_dir())
                    .and_then(|d| fs::read_dir(d).ok().map(|e| e.count()));
                ui.horizontal(|ui| {
                    // Gradient game tile (logo cyan -> pink, vertical bands)
                    let (tile, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                    for i in 0..14 {
                        let t = i as f32 / 13.0;
                        let col = Color32::from_rgb(
                            (0x22 as f32 + (0xFF as f32 - 0x22 as f32) * t) as u8,
                            (0xC3 as f32 + (0x2E as f32 - 0xC3 as f32) * t) as u8,
                            (0xEE as f32 + (0x63 as f32 - 0xEE as f32) * t) as u8,
                        );
                        let y = tile.top() + tile.height() * i as f32 / 14.0;
                        ui.painter().rect_filled(
                            Rect::from_min_size(
                                Pos2::new(tile.left(), y),
                                Vec2::new(tile.width(), tile.height() / 14.0 + 1.0),
                            ),
                            CornerRadius::ZERO,
                            col,
                        );
                    }
                    ui.painter().rect_stroke(
                        tile,
                        CornerRadius::same(12),
                        Stroke::new(1.0_f32, BORDER_STRONG),
                        StrokeKind::Inside,
                    );
                    let c = tile.center();
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![
                            c + Vec2::new(-8.0, -11.0),
                            c + Vec2::new(-8.0, 11.0),
                            c + Vec2::new(11.0, 0.0),
                        ],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  ·  {} file{} ({})",
                                human_bytes(total),
                                self.settings.files.len(),
                                if self.settings.files.len() == 1 {
                                    ""
                                } else {
                                    "s"
                                },
                                kinds.join(" + ")
                            ))
                            .size(12.0)
                            .color(MUTED),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if self.settings.keys.is_empty() {
                                Self::chip(ui, "prod.keys missing", BAD);
                            } else {
                                Self::chip(ui, "prod.keys OK", OK);
                            }
                            match mods_count {
                                Some(n) => Self::chip(ui, &format!("Mods: {n} present"), CYAN),
                                None => Self::chip(ui, "Mods: none", MUTED),
                            }
                            Self::chip(
                                ui,
                                if self.settings.split {
                                    "Split data: on"
                                } else {
                                    "Split data: off"
                                },
                                MUTED,
                            );
                        });
                    });
                });
            }

            ui.add_space(12.0);

            // prod.keys row
            ui.horizontal(|ui| {
                ui.add_sized(
                    [78.0, 28.0],
                    egui::Label::new(RichText::new("prod.keys").font(semibold(12.0)).color(MUTED)),
                );
                let field_w = (ui.available_width() - 88.0).max(120.0);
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
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(field_w);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(txt).size(12.0).color(if has_keys {
                                        TEXT
                                    } else {
                                        FAINT
                                    }),
                                )
                                .truncate(),
                            );
                            if has_keys {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let (cr, _) = ui
                                            .allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                        draw_check(ui.painter(), cr.center(), 6.0, OK);
                                    },
                                );
                            }
                        });
                    });
                if secondary_button(ui, "Choose…", !busy).clicked() {
                    self.pick_keys_dialog();
                }
            });

            ui.add_space(16.0);

            // Action bar
            ui.horizontal(|ui| {
                let (mr, mresp) = ui.allocate_exact_size(Vec2::new(112.0, 28.0), Sense::click());
                let mc = if mresp.hovered() { TEXT } else { MUTED };
                draw_chevron(
                    ui.painter(),
                    Pos2::new(mr.left() + 8.0, mr.center().y),
                    4.2,
                    self.show_more_options,
                    mc,
                );
                ui.painter().text(
                    Pos2::new(mr.left() + 20.0, mr.center().y),
                    Align2::LEFT_CENTER,
                    if self.show_more_options {
                        "Hide Options"
                    } else {
                        "More Options"
                    },
                    FontId::proportional(12.5),
                    mc,
                );
                if mresp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.show_more_options = !self.show_more_options;
                }
            });

            ui.add_space(12.0);
            // Build button is the progress bar (concept)
            {
                let can_build =
                    !busy && !self.settings.files.is_empty() && !self.settings.keys.is_empty();
                let width = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 56.0), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(12),
                    Color32::from_rgb(0x26, 0x26, 0x2C),
                );
                let frac = if busy {
                    self.progress_frac.clamp(0.02, 1.0)
                } else if can_build || self.last_ok == Some(true) {
                    1.0
                } else {
                    0.0
                };
                if frac > 0.0 {
                    let fill_rect = Rect::from_min_size(
                        rect.min,
                        Vec2::new(rect.width() * frac, rect.height()),
                    );
                    // pink -> coral bands
                    let bands = 24;
                    for i in 0..bands {
                        let t = i as f32 / (bands - 1) as f32;
                        let col = Color32::from_rgb(
                            0xFF,
                            (0x2E as f32 + (0x5A as f32 - 0x2E as f32) * t) as u8,
                            (0x63 as f32 + (0x4D as f32 - 0x63 as f32) * t) as u8,
                        );
                        let x = fill_rect.left() + fill_rect.width() * i as f32 / bands as f32;
                        ui.painter().rect_filled(
                            Rect::from_min_size(
                                Pos2::new(x, fill_rect.top()),
                                Vec2::new(
                                    fill_rect.width() / bands as f32 + 1.0,
                                    fill_rect.height(),
                                ),
                            ),
                            CornerRadius::ZERO,
                            col,
                        );
                    }
                }
                let label = if self.staging {
                    format!("Preparing…  {}", self.status_text)
                } else if self.building {
                    format!("Building…  {}", self.stage_label)
                } else if self.last_ok == Some(true) {
                    "Build Again".to_string()
                } else if self.settings.files.is_empty() {
                    "Choose game files to build".to_string()
                } else if self.settings.keys.is_empty() {
                    "Choose prod.keys to build".to_string()
                } else {
                    "Build IPA".to_string()
                };
                ui.painter().text(
                    rect.left_center() + Vec2::new(20.0, 0.0),
                    Align2::LEFT_CENTER,
                    label,
                    semibold(15.0),
                    if can_build || busy {
                        Color32::WHITE
                    } else {
                        MUTED
                    },
                );
                if busy {
                    ui.painter().text(
                        rect.right_center() + Vec2::new(-20.0, 0.0),
                        Align2::RIGHT_CENTER,
                        format!("{}%", (self.progress_frac * 100.0).round() as i32),
                        semibold(15.0),
                        Color32::WHITE,
                    );
                }
                if can_build
                    && resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    self.start_build(ctx);
                }
                if busy {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if !self.eta_text.is_empty() {
                            ui.label(RichText::new(&self.eta_text).size(11.5).color(MUTED));
                            ui.label(RichText::new("·").size(11.5).color(FAINT));
                        }
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(52.0, 18.0), Sense::click());
                        ui.painter().text(
                            rect.left_center(),
                            Align2::LEFT_CENTER,
                            "Cancel",
                            FontId::proportional(11.5),
                            MUTED,
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.cancel_active();
                        }
                    });
                }
            }

            // Collapsible More Options
            if self.show_more_options {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
                self.draw_more_options(ui);
            }

            // Inline progress / result / output
            if busy || self.last_ok.is_some() || self.show_build_output {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
                self.draw_progress_section(ui);
            }
        });
    }

    fn draw_more_options(&mut self, ui: &mut egui::Ui) {
        let busy = self.is_busy();
        let mut changed = false;

        let mut path_row = |ui: &mut egui::Ui,
                            label: &str,
                            val: &mut String,
                            hint: &str,
                            reset: bool,
                            pick: &dyn Fn() -> Option<String>| {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [82.0, 26.0],
                    egui::Label::new(RichText::new(label).size(12.0).color(MUTED)),
                );
                let extra = if reset { 148.0 } else { 88.0 };
                changed |= ui
                    .add_sized(
                        [(ui.available_width() - extra).max(100.0), 26.0],
                        egui::TextEdit::singleline(val)
                            .hint_text(hint)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .changed();
                if secondary_button(ui, "Choose…", !busy).clicked() {
                    if let Some(p) = pick() {
                        *val = p;
                        changed = true;
                    }
                }
                if reset && secondary_button(ui, "Reset", !busy).clicked() {
                    val.clear();
                    changed = true;
                }
            });
            ui.add_space(4.0);
        };

        let init = self.initial_dir();
        path_row(
            ui,
            "Output",
            &mut self.settings.out,
            "Default: beside the game files",
            true,
            &|| {
                rfd::FileDialog::new()
                    .set_title("Save IPA as")
                    .add_filter("IPA", &["ipa"])
                    .set_directory(&init)
                    .save_file()
                    .map(|p| p.to_string_lossy().to_string())
            },
        );
        path_row(
            ui,
            "Work Dir",
            &mut self.settings.work_dir,
            "Optional build cache folder (--work-dir)",
            false,
            &|| {
                rfd::FileDialog::new()
                    .set_title("Choose Work Dir")
                    .set_directory(&init)
                    .pick_folder()
                    .map(|p| p.to_string_lossy().to_string())
            },
        );
        path_row(
            ui,
            "DLC Folder",
            &mut self.settings.aoc_dir,
            "Optional DLC RomFS folder (--aoc-dir)",
            false,
            &|| {
                rfd::FileDialog::new()
                    .set_title("Choose DLC Folder")
                    .set_directory(&init)
                    .pick_folder()
                    .map(|p| p.to_string_lossy().to_string())
            },
        );
        path_row(
            ui,
            "Custom Icon",
            &mut self.settings.icon_path,
            "Optional PNG/JPEG (--icon)",
            false,
            &|| {
                rfd::FileDialog::new()
                    .set_title("Choose Icon")
                    .add_filter("Images", &["png", "jpg", "jpeg"])
                    .set_directory(&init)
                    .pick_file()
                    .map(|p| p.to_string_lossy().to_string())
            },
        );

        ui.add_space(4.0);
        ui.columns(4, |cols| {
            for (col, (lbl, val)) in cols.iter_mut().zip([
                ("App Name", &mut self.settings.app_name),
                ("Bundle ID", &mut self.settings.bundle_id),
                ("Version (-p v…)", &mut self.settings.package_ver),
                ("Language", &mut self.settings.language),
            ]) {
                col.label(RichText::new(lbl).size(11.0).color(FAINT));
                changed |= col
                    .add(
                        egui::TextEdit::singleline(val)
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .changed();
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            changed |= ui
                .checkbox(&mut self.settings.iml, "Increased Memory Limit")
                .changed();
            ui.add_space(14.0);
            changed |= ui.checkbox(&mut self.settings.motion, "Motion").changed();
            ui.add_space(14.0);
            changed |= ui
                .checkbox(&mut self.settings.show_fps, "Show FPS")
                .changed();
        });

        if changed {
            self.save();
        }
    }

    fn draw_progress_section(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let label_col = match self.last_ok {
                Some(true) if !self.is_busy() => OK,
                Some(false) if !self.is_busy() => BAD,
                _ => TEXT,
            };
            ui.label(
                RichText::new(&self.stage_label)
                    .font(semibold(13.0))
                    .color(label_col),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.is_busy() && !self.eta_text.is_empty() {
                    ui.label(
                        RichText::new(&self.eta_text)
                            .size(11.5)
                            .monospace()
                            .color(MUTED),
                    );
                } else if self.last_ok == Some(true) {
                    if let Some(ref ipa) = self.out_ipa {
                        if secondary_button(ui, "Reveal Output", true).clicked() {
                            reveal_in_explorer(Path::new(ipa));
                        }
                    }
                }
            });
        });

        if self.is_busy() {
            ui.add_space(6.0);
            let bar = egui::ProgressBar::new(self.progress_frac)
                .desired_height(6.0)
                .corner_radius(CornerRadius::same(3))
                .fill(ACCENT);
            ui.add(bar);
        }

        if !self.status_text.is_empty() {
            ui.add_space(4.0);
            let col = if self.last_ok == Some(false) && !self.is_busy() {
                BAD
            } else {
                MUTED
            };
            ui.label(RichText::new(&self.status_text).size(12.0).color(col));
        }

        if self.last_ok == Some(true) {
            if let Some(ref ipa) = self.out_ipa {
                ui.add_space(8.0);
                card_frame(RESULT_BG, RESULT_BORDER).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (cr, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        draw_check(ui.painter(), cr.center(), 8.0, OK);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Your IPA is ready").font(semibold(13.0)).color(TEXT));
                            ui.label(RichText::new(ipa).size(11.0).monospace().color(MUTED));
                            let hint = if self.settings.split {
                                "Install the IPA with Sideloadly, then copy the data folder into the app's Documents."
                            } else {
                                "Sign and install it with Sideloadly or SideStore."
                            };
                            ui.label(RichText::new(hint).size(11.0).color(FAINT));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, "Show in Folder", true).clicked() {
                                reveal_in_explorer(Path::new(ipa));
                            }
                        });
                    });
                });
            }
        }
    }

    fn draw_settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut changed = false;
        ui.label(RichText::new("Settings").font(semibold(24.0)).color(TEXT));
        ui.label(
            RichText::new("Paths the builder uses. Changes save automatically.")
                .size(12.5)
                .color(MUTED),
        );
        ui.add_space(16.0);
        card_frame(CARD, BORDER).show(ui, |ui| {
            ui.label(RichText::new("Paths").font(semibold(13.0)).color(TEXT));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [96.0, 26.0],
                    egui::Label::new(RichText::new("Repository").color(MUTED)),
                );
                let hint = self
                    .repo
                    .as_ref()
                    .map(|r| r.display().to_string())
                    .unwrap_or_else(|| "Path to nxnative checkout".to_string());
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.repo_override)
                            .hint_text(hint)
                            .desired_width(360.0)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .changed();
                if secondary_button(ui, "Choose…", true).clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.settings.repo_override = d.to_string_lossy().to_string();
                        changed = true;
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [96.0, 26.0],
                    egui::Label::new(RichText::new("Python 3").color(MUTED)),
                );
                let hint = find_python(None)
                    .map(|v| v.join(" "))
                    .unwrap_or_else(|| "Python 3.12+ path".to_string());
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.python_override)
                            .hint_text(hint)
                            .desired_width(360.0)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .changed();
                if secondary_button(ui, "Choose…", true).clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .add_filter("Executable", &["exe"])
                        .pick_file()
                    {
                        self.settings.python_override = f.to_string_lossy().to_string();
                        changed = true;
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [96.0, 26.0],
                    egui::Label::new(RichText::new("Default keys").color(MUTED)),
                );
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.keys)
                            .hint_text("Optional default prod.keys")
                            .desired_width(360.0)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .changed();
                if secondary_button(ui, "Choose…", true).clicked() {
                    self.pick_keys_dialog();
                    changed = true;
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("About").font(semibold(13.0)).color(TEXT));
            ui.label(
                RichText::new(format!("nxnative native Rust GUI  v{GUI_VERSION}"))
                    .size(12.0)
                    .color(MUTED),
            );
            ui.label(
                RichText::new(
                    "Set NXW_REPO or NXW_PYTHON environment variables to override paths.",
                )
                .size(11.0)
                .color(FAINT),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if primary_button(ui, "Save & Recheck", true, 150.0).clicked() {
                    self.save();
                    self.recheck_env(ctx);
                }
            });
        });
        if changed {
            self.save();
        }
    }
}

impl eframe::App for NxNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_messages(ctx);
        self.handle_dropped_files(ctx);

        self.draw_sidebar(ctx);
        self.draw_status_bar(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(26)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.page {
                    Page::Build => {
                        self.draw_env_banner_or_panel(ui, ctx);
                        self.draw_build_card(ui, ctx);
                        ui.add_space(14.0);
                        self.draw_phase_checklist(ui);
                        ui.add_space(14.0);
                        self.draw_policy_cards(ui);
                        ui.add_space(14.0);
                        self.draw_log_strip(ui);
                    }
                    Page::Doctor => {
                        ui.label(RichText::new("Doctor").font(semibold(24.0)).color(TEXT));
                        ui.label(
                            RichText::new("Toolchain, SDK, and Python packages a build needs.")
                                .size(12.5)
                                .color(MUTED),
                        );
                        ui.add_space(16.0);
                        self.show_env_panel = true;
                        self.draw_env_banner_or_panel(ui, ctx);
                    }
                    Page::Settings => {
                        self.draw_settings_page(ui, ctx);
                    }
                });
            });

        if let Some(msg) = self.error_popup.clone() {
            let mut open = true;
            egui::Window::new("Notice")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(RichText::new(msg).color(TEXT));
                    ui.add_space(10.0);
                    if primary_button(ui, "OK", true, 76.0).clicked() {
                        self.error_popup = None;
                    }
                });
            if !open {
                self.error_popup = None;
            }
        }

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let rect = ctx.screen_rect().shrink(10.0);
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_overlay"),
            ));
            p.rect_filled(
                rect,
                CornerRadius::same(12),
                Color32::from_rgba_unmultiplied(0xFF, 0x2E, 0x63, 22),
            );
            p.rect_stroke(
                rect,
                CornerRadius::same(12),
                Stroke::new(2.0_f32, ACCENT),
                StrokeKind::Inside,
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
        .with_title("NXNative Builder")
        .with_inner_size([1240.0, 820.0])
        .with_min_inner_size([980.0, 640.0])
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_map_real_stage_names() {
        assert_eq!(phase_for_stage("extract base"), Some(0));
        assert_eq!(phase_for_stage("decompress NSZ"), Some(0));
        assert_eq!(phase_for_stage("rewrite"), Some(1));
        assert_eq!(phase_for_stage("iOS shaders"), Some(2));
        assert_eq!(phase_for_stage("shader split"), Some(2));
        assert_eq!(phase_for_stage("app build"), Some(3));
        assert_eq!(phase_for_stage("IPA pack"), Some(4));
        assert_eq!(phase_for_stage("something else"), None);
    }

    #[test]
    fn gpu_policy_defaults_to_only_when_needed() {
        // No NXW_GPU in the test environment is assumed; a typo must never read as "on".
        assert_ne!(gpu_policy(), "on (opt-in)");
    }
}
