//! Doctor page: environment check, Install All, repair log.
use crate::app::NxNativeApp;
use crate::core::{find_python_cached, open_url, repair_action_for, LogKind, RepairKind};
use crate::theme::*;
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use std::sync::atomic::Ordering;

impl NxNativeApp {
    pub(crate) fn draw_env_banner_or_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let issues = self.required_issue_count();
        if issues == 0 && !self.show_env_panel && !self.repairing {
            return;
        }
        let auto_repairs_len = self.auto_repairs.len();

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
                            if primary_button(ui, "Download & Setup All", true, 168.0).clicked() {
                                self.start_setup_all(ctx);
                            }
                            if auto_repairs_len > 0
                                && secondary_button(ui, "Install All", true).clicked()
                            {
                                let cmds = self.auto_repairs.clone();
                                self.start_repair(cmds, ctx);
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
        let py_now = find_python_cached(Some(&self.settings.python_override));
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
                            ui.painter()
                                .rect_filled(xr, CornerRadius::same(6), FIELD_HOVER);
                        }
                        draw_x(ui.painter(), xr.center(), 4.5, MUTED);
                        if xresp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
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
                        if primary_button(ui, "Download & Setup All", true, 168.0).clicked() {
                            self.start_setup_all(ctx);
                        }
                        if auto_repairs_len > 0 {
                            let label = format!("Install All ({auto_repairs_len})");
                            if secondary_button(ui, &label, true).clicked() {
                                let cmds = self.auto_repairs.clone();
                                self.start_repair(cmds, ctx);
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
                                        if let Some(action) =
                                            repair_action_for(c, py_now.as_deref())
                                        {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| match action {
                                                    RepairKind::Cmd {
                                                        label,
                                                        program,
                                                        args,
                                                        ..
                                                    } => {
                                                        if secondary_button(
                                                            ui,
                                                            &label,
                                                            !self.repairing,
                                                        )
                                                        .clicked()
                                                        {
                                                            pending_single = Some((program, args));
                                                        }
                                                    }
                                                    RepairKind::OpenUrl { label, url } => {
                                                        if secondary_button(ui, &label, true)
                                                            .clicked()
                                                        {
                                                            open_url(&url);
                                                        }
                                                    }
                                                },
                                            );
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
                        ui.label(
                            RichText::new("Running installer…")
                                .font(semibold(12.0))
                                .color(ACCENT),
                        );
                    } else if let Some((ok, ref summary)) = self.repair_summary {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        if ok {
                            draw_check(ui.painter(), ir.center(), 5.5, OK);
                        } else {
                            draw_x(ui.painter(), ir.center(), 4.0, BAD);
                        }
                        ui.label(RichText::new(summary).font(semibold(12.0)).color(if ok {
                            OK
                        } else {
                            BAD
                        }));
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
                                for line in
                                    &self.repair_logs[self.repair_logs.len().saturating_sub(300)..]
                                {
                                    let col = match line.kind {
                                        LogKind::Normal => Color32::from_rgb(0xE0, 0xE0, 0xE8),
                                        LogKind::Dim => FAINT,
                                        LogKind::Ok => OK,
                                        LogKind::Error => BAD,
                                        LogKind::Accent => ACCENT,
                                        LogKind::Warn => WARN,
                                    };
                                    ui.label(
                                        RichText::new(&line.text).size(11.0).monospace().color(col),
                                    );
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
}
