//! Window chrome: sidebar, status bar, checklist, policy cards, log strip.
use crate::app::{NxNativeApp, Page, PHASES};
use crate::core::{LogKind, LogLine, GUI_VERSION};
use crate::theme::*;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

impl NxNativeApp {
    pub(crate) fn toolchain_row(&self, ui: &mut egui::Ui, label: &str, needle: &str) {
        let check = self
            .env_lower
            .iter()
            .position(|n| n.contains(needle))
            .map(|i| &self.env_checks[i]);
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

    pub(crate) fn draw_sidebar(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn draw_status_bar(&mut self, ctx: &egui::Context) {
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
                    let (cores, jobs, _ovr) = self.cpu;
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
                            RichText::new(format!("GPU {} · v{GUI_VERSION}", self.gpu_policy_text))
                                .size(11.0)
                                .color(MUTED),
                        );
                    });
                });
            });
    }

    pub(crate) fn draw_phase_checklist(&mut self, ui: &mut egui::Ui) {
        card_frame(CARD, BORDER).show(ui, |ui| {
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::hover());
            let done_all = self.last_ok == Some(true) && !self.is_busy();
            // Before any build (phase_max None) nothing is complete: the
            // checklist must not show green checks for work not done.
            let started = self.phase_max.is_some();
            let current = if done_all {
                PHASES.len()
            } else {
                self.phase_max.unwrap_or(0)
            };
            let step = width / PHASES.len() as f32;
            let cy = rect.top() + 16.0;
            for i in 0..PHASES.len() - 1 {
                let x1 = rect.left() + step * (i as f32 + 0.5);
                let x2 = rect.left() + step * (i as f32 + 1.5);
                let col = if done_all || (started && i < current) {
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
                if done_all || (started && i < current) {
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
                    if done_all || (started && i <= current) {
                        TEXT
                    } else {
                        FAINT
                    },
                );
            }
        });
    }

    pub(crate) fn draw_policy_cards(&mut self, ui: &mut egui::Ui) {
        let (cores, jobs, overridden) = self.cpu;
        let gpu_name = &self.gpu_name;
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
                    match gpu_name {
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

    pub(crate) fn draw_log_strip(&mut self, ui: &mut egui::Ui) {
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
            // Full-log view renders only the tail: laying out thousands of
            // labels every frame is what made scrolling crawl.
            let tail_start = self.logs.len().saturating_sub(400);
            let lines: Vec<&LogLine> = if self.show_build_output {
                self.logs[tail_start..].iter().collect()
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
                    if self.show_build_output && tail_start > 0 {
                        ui.label(
                            RichText::new(format!(
                                "… {tail_start} earlier lines (full log in the build folder)"
                            ))
                            .size(11.0)
                            .monospace()
                            .color(FAINT),
                        );
                    }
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

    pub(crate) fn chip(ui: &mut egui::Ui, label: &str, col: Color32) {
        egui::Frame::new()
            .fill(FIELD)
            .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.label(RichText::new(label).size(11.0).strong().color(col));
            });
    }
}
