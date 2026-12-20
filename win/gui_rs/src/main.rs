#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;

use core::{
    file_kind_badge, find_python, find_repo, format_seconds, human_bytes, is_game_file,
    kill_process_tree, load_settings, reveal_in_explorer, save_settings, settings_path,
    spawn_build, spawn_doctor, stage_folder, DoctorCheck, GuiSettings, LogKind, LogLine,
    WorkerMsg, GUI_VERSION,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

// Native dark slate palette (inspired by NxNative.app macOS + Windows 11 Fluent 2)
const BG: Color32 = Color32::from_rgb(0x14, 0x14, 0x17);
const TOPBAR: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1E);
const CARD: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x23);
const FIELD: Color32 = Color32::from_rgb(0x13, 0x13, 0x16);
const FIELD_HI: Color32 = Color32::from_rgb(0x28, 0x28, 0x2F);
const FIELD_HOVER: Color32 = Color32::from_rgb(0x32, 0x32, 0x3B);
const BORDER: Color32 = Color32::from_rgb(0x2E, 0x2E, 0x35);
const BORDER_STRONG: Color32 = Color32::from_rgb(0x3F, 0x3F, 0x48);
const TEXT: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF7);
const MUTED: Color32 = Color32::from_rgb(0x98, 0x98, 0xA2);
const FAINT: Color32 = Color32::from_rgb(0x6C, 0x6C, 0x76);
const ACCENT: Color32 = Color32::from_rgb(0x0A, 0x84, 0xFF);
const ACCENT_HI: Color32 = Color32::from_rgb(0x2B, 0x96, 0xFF);
const ACCENT_BG: Color32 = Color32::from_rgb(0x13, 0x29, 0x42);
const OK: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
const WARN: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
const WARN_BG: Color32 = Color32::from_rgb(0x28, 0x20, 0x14);
const WARN_BORDER: Color32 = Color32::from_rgb(0x52, 0x3B, 0x18);
const BAD: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
const BAD_BG: Color32 = Color32::from_rgb(0x2B, 0x17, 0x17);
const RESULT_BG: Color32 = Color32::from_rgb(0x15, 0x26, 0x1C);
const RESULT_BORDER: Color32 = Color32::from_rgb(0x26, 0x54, 0x38);

const LOGO_PNG: &[u8] = include_bytes!("../../../docs/images/logo.png");
const FONT_SEMI: &str = "semibold";

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_SEMI.into()))
}

fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fonts_dir = PathBuf::from(env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()))
        .join("Fonts");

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
        fonts
            .families
            .insert(FontFamily::Name(FONT_SEMI.into()), vec!["sys_semi".to_owned()]);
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
    v.faint_bg_color = Color32::from_rgb(0x1B, 0x1B, 0x20);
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
    p.line_segment([c + Vec2::new(-r * 0.55, r * 0.05), c + Vec2::new(-r * 0.12, r * 0.48)], s);
    p.line_segment([c + Vec2::new(-r * 0.12, r * 0.48), c + Vec2::new(r * 0.62, -r * 0.42)], s);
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
    p.line_segment([c + Vec2::new(0.0, -r * 0.25), c + Vec2::new(0.0, r * 0.25)], Stroke::new(1.5_f32, col));
    p.circle_filled(c + Vec2::new(0.0, r * 0.48), 1.0, col);
}

fn draw_chevron(p: &egui::Painter, c: Pos2, r: f32, down: bool, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    if down {
        p.line_segment([c + Vec2::new(-r, -r * 0.35), c + Vec2::new(0.0, r * 0.45)], s);
        p.line_segment([c + Vec2::new(0.0, r * 0.45), c + Vec2::new(r, -r * 0.35)], s);
    } else {
        p.line_segment([c + Vec2::new(-r * 0.35, -r), c + Vec2::new(r * 0.45, 0.0)], s);
        p.line_segment([c + Vec2::new(r * 0.45, 0.0), c + Vec2::new(-r * 0.35, r)], s);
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
        p.line_segment([Pos2::new(x, rect.bottom()), Pos2::new(x2, rect.bottom())], s);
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
        Color32::from_rgb(0x00, 0x6E, 0xDC)
    } else if hovered {
        ACCENT_HI
    } else {
        ACCENT
    };
    let fg = if enabled { Color32::WHITE } else { FAINT };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    if !enabled {
        ui.painter().rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, semibold(13.0), fg);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(98.0, 32.0), Sense::click());
    let fill = if resp.hovered() {
        Color32::from_rgb(0xFF, 0x5E, 0x54)
    } else {
        BAD
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, semibold(12.5), Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn secondary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(12.0).color(if enabled { TEXT } else { FAINT }))
        .fill(if enabled { FIELD_HI } else { FIELD })
        .stroke(Stroke::new(1.0_f32, if enabled { BORDER_STRONG } else { BORDER }))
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
    p.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);

    let half = (width - 4.0) / 2.0;
    let active_idx = if *split { 1.0 } else { 0.0 };
    let thumb = Rect::from_min_size(
        Pos2::new(rect.left() + 2.0 + active_idx * half, rect.top() + 2.0),
        Vec2::new(half, height - 4.0),
    );
    p.rect_filled(thumb, CornerRadius::same(5), Color32::from_rgb(0x36, 0x36, 0x40));
    p.rect_stroke(thumb, CornerRadius::same(5), Stroke::new(1.0_f32, Color32::from_rgb(0x4A, 0x4A, 0x56)), StrokeKind::Inside);

    let left_c = Pos2::new(rect.left() + 2.0 + half * 0.5, rect.center().y);
    let right_c = Pos2::new(rect.left() + 2.0 + half * 1.5, rect.center().y);
    p.text(
        left_c,
        Align2::CENTER_CENTER,
        "Single IPA",
        if !*split { semibold(12.0) } else { FontId::proportional(12.0) },
        if !*split { TEXT } else { MUTED },
    );
    p.text(
        right_c,
        Align2::CENTER_CENTER,
        "App + Data",
        if *split { semibold(12.0) } else { FontId::proportional(12.0) },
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
    env_issues_only: bool,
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
            env_issues_only: true,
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
                    format!("{}  {}   {:.0} s", if ok { "OK" } else { "FAIL" }, name, elapsed)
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

    fn draw_toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .exact_height(54.0)
            .frame(
                egui::Frame::new()
                    .fill(TOPBAR)
                    .inner_margin(Margin::symmetric(20, 8))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(ref tex) = self.logo_tex {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(30.0)));
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("nxnative").font(semibold(16.0)).color(TEXT));
                    ui.label(RichText::new("Windows").size(12.0).color(FAINT));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, "Settings", true).clicked() {
                            self.show_settings_modal = true;
                        }
                        if secondary_button(ui, "Refresh", !self.checking_env).clicked() {
                            self.recheck_env(ctx);
                        }

                        // Status pill with crisp vector dot
                        let issues = self.required_issue_count();
                        let (dot_col, label) = if self.checking_env {
                            (FAINT, "Checking…".to_string())
                        } else if issues == 0 {
                            (OK, "Environment Ready".to_string())
                        } else {
                            (
                                WARN,
                                format!(
                                    "{issues} Env Issue{}",
                                    if issues == 1 { "" } else { "s" }
                                ),
                            )
                        };
                        let pill_w = (label.len() as f32 * 6.8) + 38.0;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 28.0), Sense::click());
                        let fill = if resp.hovered() { FIELD_HOVER } else { FIELD_HI };
                        ui.painter().rect_filled(rect, CornerRadius::same(14), fill);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(14),
                            Stroke::new(1.0_f32, if issues > 0 && !self.checking_env { WARN_BORDER } else { BORDER_STRONG }),
                            StrokeKind::Inside,
                        );
                        ui.painter().circle_filled(rect.left_center() + Vec2::new(13.0, 0.0), 4.0, dot_col);
                        ui.painter().text(
                            rect.left_center() + Vec2::new(24.0, 0.0),
                            Align2::LEFT_CENTER,
                            &label,
                            FontId::proportional(12.0),
                            TEXT,
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.show_env_panel = !self.show_env_panel;
                        }
                    });
                });
            });
    }

    fn draw_env_banner_or_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let issues = self.required_issue_count();
        if issues == 0 && !self.show_env_panel {
            return;
        }

        if !self.show_env_panel {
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

        // Expanded Environment Check panel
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
                        RichText::new("Environment Check")
                            .font(semibold(14.0))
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
                        .max_height(240.0)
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
                                    let (ir, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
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
                                        ui.label(RichText::new(name).font(semibold(12.0)).color(TEXT));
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
                                });
                            }
                            if shown == 0 {
                                ui.label(
                                    RichText::new("No issues found.")
                                        .size(12.0)
                                        .color(OK),
                                );
                            }
                        });
                });
        });
        ui.add_space(14.0);
    }

    fn draw_build_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        card_frame(CARD, BORDER).show(ui, |ui| {
            // Header + Segmented Control
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Build a Game")
                        .font(semibold(15.5))
                        .color(TEXT),
                );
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
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), drop_h),
                    Sense::click(),
                );
                let hov = resp.hovered() && !busy;
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(10),
                    if hov { Color32::from_rgb(0x19, 0x20, 0x2A) } else { FIELD },
                );
                draw_dashed_rect(
                    ui.painter(),
                    rect,
                    if hov { ACCENT } else { BORDER_STRONG },
                    6.0,
                    5.0,
                );
                let c = rect.center();
                draw_plus_circle(ui.painter(), c + Vec2::new(0.0, -20.0), 17.0, ACCENT_BG, ACCENT);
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
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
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
                    ui.label(RichText::new("Game Input").font(semibold(12.0)).color(MUTED));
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
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                                    let xcol = if xresp.hovered() && !busy { BAD } else { FAINT };
                                    draw_x(ui.painter(), xr.center(), 4.0, xcol);
                                    if !busy && xresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        remove_idx = Some(i);
                                    }
                                    ui.label(
                                        RichText::new(size_txt)
                                            .size(11.0)
                                            .monospace()
                                            .color(MUTED),
                                    );
                                });
                            });
                        });
                }
                if let Some(i) = remove_idx {
                    self.settings.files.remove(i);
                    self.save();
                }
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
                                    RichText::new(txt)
                                        .size(12.0)
                                        .color(if has_keys { TEXT } else { FAINT }),
                                )
                                .truncate(),
                            );
                            if has_keys {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (cr, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                    draw_check(ui.painter(), cr.center(), 6.0, OK);
                                });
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
                draw_chevron(ui.painter(), Pos2::new(mr.left() + 8.0, mr.center().y), 4.2, self.show_more_options, mc);
                ui.painter().text(
                    Pos2::new(mr.left() + 20.0, mr.center().y),
                    Align2::LEFT_CENTER,
                    if self.show_more_options { "Hide Options" } else { "More Options" },
                    FontId::proportional(12.5),
                    mc,
                );
                if mresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.show_more_options = !self.show_more_options;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_build =
                        !busy && !self.settings.files.is_empty() && !self.settings.keys.is_empty();
                    let btn_label = if self.staging {
                        "Preparing…"
                    } else if self.building {
                        "Building…"
                    } else if self.last_ok == Some(true) {
                        "Build Again"
                    } else {
                        "Build IPA"
                    };
                    if primary_button(ui, btn_label, can_build, 122.0).clicked() {
                        self.start_build(ctx);
                    }
                    if busy && danger_button(ui, "Cancel Build").clicked() {
                        self.cancel_active();
                    }
                });
            });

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

        let mut path_row = |ui: &mut egui::Ui, label: &str, val: &mut String, hint: &str, reset: bool, pick: &dyn Fn() -> Option<String>| {
            ui.horizontal(|ui| {
                ui.add_sized([82.0, 26.0], egui::Label::new(RichText::new(label).size(12.0).color(MUTED)));
                let extra = if reset { 148.0 } else { 88.0 };
                changed |= ui
                    .add_sized(
                        [(ui.available_width() - extra).max(100.0), 26.0],
                        egui::TextEdit::singleline(val).hint_text(hint).margin(Margin::symmetric(8, 5)),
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
        path_row(ui, "Output", &mut self.settings.out, "Default: beside the game files", true, &|| {
            rfd::FileDialog::new()
                .set_title("Save IPA as")
                .add_filter("IPA", &["ipa"])
                .set_directory(&init)
                .save_file()
                .map(|p| p.to_string_lossy().to_string())
        });
        path_row(ui, "Work Dir", &mut self.settings.work_dir, "Optional build cache folder (--work-dir)", false, &|| {
            rfd::FileDialog::new()
                .set_title("Choose Work Dir")
                .set_directory(&init)
                .pick_folder()
                .map(|p| p.to_string_lossy().to_string())
        });
        path_row(ui, "DLC Folder", &mut self.settings.aoc_dir, "Optional DLC RomFS folder (--aoc-dir)", false, &|| {
            rfd::FileDialog::new()
                .set_title("Choose DLC Folder")
                .set_directory(&init)
                .pick_folder()
                .map(|p| p.to_string_lossy().to_string())
        });
        path_row(ui, "Custom Icon", &mut self.settings.icon_path, "Optional PNG/JPEG (--icon)", false, &|| {
            rfd::FileDialog::new()
                .set_title("Choose Icon")
                .add_filter("Images", &["png", "jpg", "jpeg"])
                .set_directory(&init)
                .pick_file()
                .map(|p| p.to_string_lossy().to_string())
        });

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
            changed |= ui.checkbox(&mut self.settings.iml, "Increased Memory Limit").changed();
            ui.add_space(14.0);
            changed |= ui.checkbox(&mut self.settings.motion, "Motion").changed();
            ui.add_space(14.0);
            changed |= ui.checkbox(&mut self.settings.show_fps, "Show FPS").changed();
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
            ui.label(RichText::new(&self.stage_label).font(semibold(13.0)).color(label_col));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.is_busy() && !self.eta_text.is_empty() {
                    ui.label(RichText::new(&self.eta_text).size(11.5).monospace().color(MUTED));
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
            let col = if self.last_ok == Some(false) && !self.is_busy() { BAD } else { MUTED };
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

        ui.add_space(8.0);
        let (dr, dresp) = ui.allocate_exact_size(Vec2::new(190.0, 24.0), Sense::click());
        let dc = if dresp.hovered() { TEXT } else { MUTED };
        draw_chevron(ui.painter(), Pos2::new(dr.left() + 7.0, dr.center().y), 4.0, self.show_build_output, dc);
        ui.painter().text(
            Pos2::new(dr.left() + 18.0, dr.center().y),
            Align2::LEFT_CENTER,
            format!("Build Output ({} lines)", self.logs.len()),
            FontId::proportional(12.0),
            dc,
        );
        if dresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.show_build_output = !self.show_build_output;
        }
        if self.show_build_output {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(FIELD)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("build_logs")
                        .max_height(210.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for line in &self.logs {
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
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("Paths").font(semibold(13.0)).color(TEXT));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_sized([96.0, 26.0], egui::Label::new(RichText::new("Repository").color(MUTED)));
                    let hint = self
                        .repo
                        .as_ref()
                        .map(|r| r.display().to_string())
                        .unwrap_or_else(|| "Path to nxnative checkout".to_string());
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.repo_override)
                                .hint_text(hint)
                                .desired_width(310.0)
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
                    ui.add_sized([96.0, 26.0], egui::Label::new(RichText::new("Python 3").color(MUTED)));
                    let hint = find_python(None)
                        .map(|v| v.join(" "))
                        .unwrap_or_else(|| "Python 3.12+ path".to_string());
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.python_override)
                                .hint_text(hint)
                                .desired_width(310.0)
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
                    ui.add_sized([96.0, 26.0], egui::Label::new(RichText::new("Default keys").color(MUTED)));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.keys)
                                .hint_text("Optional default prod.keys")
                                .desired_width(310.0)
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
                    RichText::new("Set NXW_REPO or NXW_PYTHON environment variables to override paths.")
                        .size(11.0)
                        .color(FAINT),
                );

                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "Done", true, 82.0).clicked() {
                        self.show_settings_modal = false;
                        self.save();
                        self.recheck_env(ctx);
                    }
                });
            });
        if changed {
            self.save();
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
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(22)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.draw_env_banner_or_panel(ui, ctx);
                    self.draw_build_card(ui, ctx);
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(
                            "Builds unsigned iOS IPAs via win/build_ipa_windows.py. Mac .app library requires macOS.",
                        )
                        .size(11.5)
                        .color(FAINT),
                    );
                });
            });

        self.draw_settings_modal(ctx);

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
                Color32::from_rgba_unmultiplied(0x0A, 0x84, 0xFF, 22),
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
        .with_title("nxnative")
        .with_inner_size([860.0, 680.0])
        .with_min_inner_size([720.0, 520.0])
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
