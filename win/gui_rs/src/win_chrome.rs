//! Windows 11 native chrome: dark title bar, Mica backdrop, system accent.
//! All best-effort FFI against dwmapi/advapi32 — no extra crates, no GPU
//! probing. Mica is composited by DWM (already running for the desktop);
//! the app itself still renders with Glow and idles at zero repaints.
//! Every call ignores failure, so older Windows builds just get the
//! jet-black opaque window.

use eframe::egui::Color32;

#[cfg(windows)]
mod imp {
    use super::Color32;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const c_void, size: u32) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const Margins) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            ty: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMSBT_MAINWINDOW: i32 = 2; // Mica

    fn set_attr(hwnd: isize, attr: u32, value: i32) {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attr,
                &value as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    pub fn apply_native_chrome(frame: &eframe::Frame) {
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(win) = handle.as_raw() else {
            return;
        };
        let hwnd = win.hwnd.get();
        // Dark native title bar, pure black caption to match the jet-black UI.
        set_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        set_attr(hwnd, DWMWA_CAPTION_COLOR, 0x0000_0000); // COLORREF black
        set_attr(hwnd, DWMWA_TEXT_COLOR, 0x00FF_FFFF); // COLORREF white
        set_attr(hwnd, DWMWA_BORDER_COLOR, 0x0000_0000);
        // Mica backdrop (Windows 11 22H2+; silently ignored before that).
        set_attr(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW);
        let margins = Margins {
            left: -1,
            right: -1,
            top: -1,
            bottom: -1,
        };
        unsafe {
            DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
    }

    /// Windows accent colour (HKCU\...\DWM AccentColor, stored ABGR).
    /// Read once at startup; used for selection/focus only — the pink
    /// brand accent stays primary.
    pub fn system_accent() -> Option<Color32> {
        const HKEY_CURRENT_USER: isize = -2147483647;
        const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\DWM\0"
            .encode_utf16()
            .collect();
        let value: Vec<u16> = "AccentColor\0".encode_utf16().collect();
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            )
        };
        if rc != 0 {
            return None;
        }
        let r = (data & 0xFF) as u8;
        let g = ((data >> 8) & 0xFF) as u8;
        let b = ((data >> 16) & 0xFF) as u8;
        Some(Color32::from_rgb(r, g, b))
    }
}

#[cfg(windows)]
pub use imp::{apply_native_chrome, system_accent};

#[cfg(not(windows))]
pub fn apply_native_chrome(_frame: &eframe::Frame) {}

#[cfg(not(windows))]
pub fn system_accent() -> Option<Color32> {
    None
}
