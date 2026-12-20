#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! NXNative Windows builder: native Rust GUI driving the Python pipeline.
//! Layout: `theme` (Fluent jet-black styling + widgets), `app` (state and
//! logic), `pages` (drawing), `core` (pipeline/worker plumbing),
//! `win_chrome` (Windows 11 title bar / Mica / system accent).

mod app;
mod core;
mod pages;
mod theme;
mod win_chrome;

use app::{NxNativeApp, Page};
use core::{kill_process_tree, GUI_VERSION};
use eframe::egui::{self, Align2, Margin, RichText, Vec2};
use eframe::egui::{Color32, CornerRadius, Stroke, StrokeKind};
use std::env;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use theme::{primary_button, semibold, ACCENT, BG, MUTED, TEXT};

pub(crate) const LOGO_PNG: &[u8] = include_bytes!("../../../docs/images/logo.png");

impl eframe::App for NxNativeApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Transparent on Windows so the Mica backdrop tints the jet-black
        // panels; opaque black everywhere else.
        if cfg!(windows) {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.chrome_applied {
            self.chrome_applied = true;
            crate::win_chrome::apply_native_chrome(frame);
        }
        if let Some(since) = self.save_dirty_since {
            if since.elapsed() >= std::time::Duration::from_millis(400) {
                self.flush_save();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(400));
            }
        }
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
                                .size(13.0)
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
        self.flush_save();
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
        // 256px exact Lanczos resize: Windows picks the taskbar/title-bar
        // size it needs; a 64px thumbnail upscales blurry at 150-200% DPI.
        let rgba = img
            .resize_exact(256, 256, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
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
        .with_drag_and_drop(true)
        .with_decorations(true) // native Windows chrome, darkened via DWM
        .with_transparent(cfg!(windows)); // Mica backdrop
    if let Some(ic) = icon {
        viewport = viewport.with_icon(Arc::new(ic));
    }

    let options = eframe::NativeOptions {
        viewport,
        // Glow/OpenGL: instant startup, no wgpu adapter enumeration waking
        // the discrete GPU. Vsync on so idle frames never spin.
        renderer: eframe::Renderer::Glow,
        vsync: true, // frame pacing locked to display: smooth, no tearing/spin
        // No MSAA: requesting samples makes Glow fail to start outright on
        // drivers/VMs without a matching GL config (verified under Xvfb).
        // Crispness comes from integer font sizes, exact-size textures and
        // hairline contrast instead — zero startup risk.
        multisampling: 0,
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
    use crate::app::{gpu_policy, phase_for_stage};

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
    fn python_probe_is_cached_for_frame_paths() {
        // Override path: no process spawn, and cached result is stable.
        crate::core::clear_python_cache();
        let a = crate::core::find_python_cached(Some("C:\\Python312\\python.exe"));
        let b = crate::core::find_python_cached(Some("C:\\Python312\\python.exe"));
        assert_eq!(a, b);
        assert_eq!(a.unwrap(), vec!["C:\\Python312\\python.exe".to_string()]);
        crate::core::clear_python_cache();
    }

    #[test]
    fn gpu_policy_defaults_to_only_when_needed() {
        // No NXW_GPU in the test environment is assumed; a typo must never read as "on".
        assert_ne!(gpu_policy(), "on (opt-in)");
    }
}
