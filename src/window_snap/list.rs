//! Lists the windows on the desktop, which only a real one can exercise. Which of them count
//! as snap targets is decided in the parent module.
use super::{WindowInfo, find_window_in_list, is_invisible_to_input, is_snap_target};
use crate::capture::Rect;
use std::ffi::c_void;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetWindowLongW,
    GetWindowRect, GetWindowTextLengthW, IsIconic, IsWindowVisible,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA,
};

/// Enumerates all visible, uncloaked top-level application windows in top-to-bottom Z-order.
pub fn get_visible_windows() -> Vec<WindowInfo> {
    let mut windows: Vec<WindowInfo> = Vec::new();

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let windows = unsafe { &mut *(lparam.0 as *mut Vec<WindowInfo>) };

        // 1. Must be visible
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }

        // 2. Must not be minimized (iconic)
        if unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }

        // 3. Must not be cloaked by DWM (e.g. background UWP apps or other virtual desktops)
        let mut cloaked: u32 = 0;
        let dwm_res = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if dwm_res.is_ok() && cloaked != 0 {
            return BOOL(1);
        }

        // 4. Exclude click-through overlays and invisible layered windows
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let constant_alpha = || {
            let mut alpha = 0u8;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            let queried = unsafe {
                GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags))
            };
            (queried.is_ok() && flags.0 & LWA_ALPHA.0 != 0).then_some(alpha)
        };
        if is_invisible_to_input(ex_style, constant_alpha) {
            return BOOL(1);
        }

        // 5. Get window class name
        let mut class_buf = [0u16; 256];
        let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
        let class_name = String::from_utf16_lossy(&class_buf[..class_len.max(0) as usize]);

        // 6. Exclude helper windows. Only whether there is a title is asked, never its text.
        let has_title = || unsafe { GetWindowTextLengthW(hwnd) } > 0;
        if !is_snap_target(&class_name, ex_style, has_title) {
            return BOOL(1);
        }

        // 7. Get true visible bounds via DWMWA_EXTENDED_FRAME_BOUNDS
        let mut frame_rect = RECT::default();
        let bounds_res = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut frame_rect as *mut _ as *mut c_void,
                std::mem::size_of::<RECT>() as u32,
            )
        };
        if bounds_res.is_err() {
            let _ = unsafe { GetWindowRect(hwnd, &mut frame_rect) };
        }
        let bounds = Rect::new(
            frame_rect.left,
            frame_rect.top,
            frame_rect.right,
            frame_rect.bottom,
        );

        // Ignore zero-area or inverted windows
        if bounds.is_empty() {
            return BOOL(1);
        }

        windows.push(WindowInfo {
            hwnd,
            class_name,
            bounds,
        });

        BOOL(1)
    }

    if let Err(error) = unsafe {
        EnumWindows(
            Some(enum_proc),
            LPARAM(&mut windows as *mut Vec<WindowInfo> as isize),
        )
    } {
        crate::diagnostics::record("window enumeration", &error.to_string());
    }

    windows
}

/// Finds the topmost visible window under the given screen coordinate `(x, y)`.
pub fn find_window_at_point(screen_point: (i32, i32)) -> Option<WindowInfo> {
    let windows = get_visible_windows();
    find_window_in_list(&windows, screen_point).cloned()
}
