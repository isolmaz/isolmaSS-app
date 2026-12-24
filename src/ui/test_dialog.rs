//! Test support: a dialog window that is never shown, with native child controls.
use std::cell::RefCell;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_STYLE, WM_COMMAND,
    WNDCLASSW, WS_CAPTION, WS_CHILD, WS_POPUP, WS_SYSMENU, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("isolmaSS_TestDialog");

thread_local! { static COMMANDS: RefCell<Vec<(HWND, u32)>> = const { RefCell::new(Vec::new()) }; }

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COMMAND {
        let command = (HWND(lparam.0 as *mut _), (wparam.0 >> 16) as u32);
        COMMANDS.with(|commands| commands.borrow_mut().push(command));
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A hidden top-level window with a caption, destroyed with its controls on drop.
pub(crate) struct TestDialog {
    pub window: HWND,
}

impl TestDialog {
    pub fn new() -> Self {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // Later tests register the class again and get the "already exists" answer.
        let _ = unsafe { RegisterClassW(&class) };
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        Self {
            window: create(HWND::default(), CLASS, "", style, (0, 0, 400, 300)),
        }
    }

    /// A child control that would show with its window, at `(x, y, width, height)`.
    pub fn control(
        &self,
        class: PCWSTR,
        style: WINDOW_STYLE,
        bounds: (i32, i32, i32, i32),
    ) -> HWND {
        create(
            self.window,
            class,
            "",
            WS_CHILD | WS_VISIBLE | style,
            bounds,
        )
    }

    pub fn button(&self, text: &str, style: WINDOW_STYLE) -> HWND {
        let style = WS_CHILD | WS_VISIBLE | style;
        create(self.window, w!("BUTTON"), text, style, (0, 0, 80, 24))
    }

    /// The controls and notification codes the window was told about since the last call.
    pub fn take_commands(&self) -> Vec<(HWND, u32)> {
        COMMANDS.with(RefCell::take)
    }
}

impl Drop for TestDialog {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

fn create(
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    (x, y, width, height): (i32, i32, i32, i32),
) -> HWND {
    unsafe {
        CreateWindowExW(
            Default::default(),
            class,
            &HSTRING::from(text),
            style,
            x,
            y,
            width,
            height,
            parent,
            None,
            HINSTANCE::default(),
            None,
        )
    }
    .expect("test window")
}
