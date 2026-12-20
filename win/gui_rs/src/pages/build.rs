//! Build page: game input, build button, options, progress.
use crate::app::NxNativeApp;
use crate::core::{file_kind_badge, human_bytes, reveal_in_explorer};
use crate::theme::*;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use std::path::Path;

impl NxNativeApp {
    pub(crate) fn draw_build_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.is_busy();
        self.refresh_file_cache();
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
                    let size_txt = self
                        .file_sizes
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| "missing".to_string());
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
                let total = self.file_total;
                let kinds = &self.file_kinds;
                let mods_count = self.mods_count;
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
                                kinds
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

    pub(crate) fn draw_more_options(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn draw_progress_section(&mut self, ui: &mut egui::Ui) {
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
}
