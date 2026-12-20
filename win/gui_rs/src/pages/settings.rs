//! Settings page.
use crate::app::NxNativeApp;
use crate::core::{find_python_cached, GUI_VERSION};
use crate::theme::*;
use eframe::egui::{self, Margin, RichText};

impl NxNativeApp {
    pub(crate) fn draw_settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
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
                let hint = find_python_cached(None)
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
