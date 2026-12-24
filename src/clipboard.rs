use crate::capture::Rect;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GHND, GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Error, Result, w};

mod dib;
use dib::Dib;

pub const CF_DIB_FORMAT: u32 = 8; // Standard Windows CF_DIB format

const CF_UNICODETEXT_FORMAT: u32 = 13;

/// Reads pasteable text; an empty string means the clipboard holds no text
/// (an image, or nothing), which is not an error.
pub fn read_text(owner: HWND) -> Result<String> {
    use windows::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable};
    use windows::Win32::System::Memory::GlobalSize;
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT_FORMAT) }.is_err() {
        return Ok(String::new());
    }
    let _clipboard = open(owner)?;
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT_FORMAT)? };
    let memory = HGLOBAL(handle.0);
    let full_size = unsafe { GlobalSize(memory) };
    if full_size == 0 {
        return Err(Error::new(
            windows::core::HRESULT::from_win32(windows::Win32::Foundation::ERROR_INVALID_HANDLE.0),
            crate::i18n::t("Clipboard text memory is unavailable."),
        ));
    }
    let size = full_size.min(32_768);
    let pointer = unsafe { GlobalLock(memory) };
    if pointer.is_null() {
        return Err(Error::from_win32());
    }
    let units = unsafe { std::slice::from_raw_parts(pointer.cast::<u16>(), size / 2) };
    let length = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    // Oversized input stays bounded, but a cut is never silent: report only
    // when the terminator really lies past the bound.
    let truncated = size < full_size && length == units.len();
    let text = String::from_utf16_lossy(&units[..length]);
    unsafe {
        let _ = GlobalUnlock(memory);
    }
    if truncated {
        crate::diagnostics::record(
            "clipboard",
            crate::i18n::t("Clipboard text exceeded 32768 bytes and was truncated."),
        );
    }
    Ok(text)
}

pub(crate) struct ClipboardGuard;

/// Opens the clipboard for `owner`. Clipboard managers and Remote Desktop hold it for a
/// few milliseconds after every change, so a refusal is retried for about 0.2 s.
fn open(owner: HWND) -> Result<ClipboardGuard> {
    let mut attempts = 1;
    loop {
        match unsafe { OpenClipboard(owner) } {
            Ok(()) => return Ok(ClipboardGuard),
            Err(error) if attempts == 10 => return Err(error),
            Err(_) => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
    }
}

struct GlobalMemory(HGLOBAL);

impl Drop for GlobalMemory {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = GlobalFree(self.0);
            }
        }
    }
}

struct ClipboardOwner(HWND);

impl Drop for ClipboardOwner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Puts the part of a top-down 32-bit BGRA image inside `selection` on the clipboard.
pub fn copy_image(
    owner: Option<HWND>,
    pixels: &[u8],
    width: i32,
    height: i32,
    selection: &Rect,
) -> std::result::Result<(), String> {
    let dib = Dib::new(pixels, width, height, selection).ok_or_else(|| {
        crate::i18n::t("The screenshot selection is empty or invalid.").to_string()
    })?;
    copy_dib_to_clipboard(owner, &dib)
        .map_err(|error| crate::i18n::tf("Windows rejected the clipboard image: {}", &[&error]))
}

fn copy_dib_to_clipboard(hwnd: Option<HWND>, dib: &Dib<'_>) -> Result<()> {
    // A NULL owner cannot become the clipboard owner after EmptyClipboard.
    let temporary_owner = if hwnd.is_none_or(|owner| owner.is_invalid()) {
        Some(ClipboardOwner(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("isolmaSS Clipboard"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )?
        }))
    } else {
        None
    };
    let owner = temporary_owner
        .as_ref()
        .map(|window| window.0)
        .or(hwnd)
        .unwrap_or_default();

    // Keep ownership on every failure path until SetClipboardData succeeds.
    let hmem = unsafe { GlobalAlloc(GHND, dib.byte_len())? };
    let mut allocation = GlobalMemory(hmem);
    if hmem.is_invalid() {
        return Err(Error::from_win32());
    }

    // The image is written into the memory that Windows takes over.
    let ptr = unsafe { GlobalLock(hmem) };
    if ptr.is_null() {
        return Err(Error::from_win32());
    }

    dib.write_to(unsafe { std::slice::from_raw_parts_mut(ptr.cast::<u8>(), dib.byte_len()) });
    unsafe {
        let _ = GlobalUnlock(hmem);
    }

    let _clip_guard = open(owner)?;

    unsafe {
        EmptyClipboard()?;
        SetClipboardData(CF_DIB_FORMAT, HANDLE(hmem.0))?;
        allocation.0 = HGLOBAL::default();
    }

    // On success, Windows takes ownership of hmem.
    Ok(())
}

/// Copies a completed share URL as Unicode text. The clipboard is touched only
/// after the upload has succeeded and the complete text is in movable memory.
pub fn copy_text_to_clipboard(hwnd: Option<HWND>, text: &str) -> Result<()> {
    if text.is_empty() || text.contains('\0') {
        return Err(Error::new(
            windows::core::HRESULT::from_win32(windows::Win32::Foundation::ERROR_INVALID_DATA.0),
            crate::i18n::t("Clipboard text is empty or contains NUL."),
        ));
    }
    let encoded: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let size = encoded
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or_else(Error::from_win32)?;
    let temporary_owner = if hwnd.is_none_or(|owner| owner.is_invalid()) {
        Some(ClipboardOwner(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("isolmaSS Clipboard"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )?
        }))
    } else {
        None
    };
    let owner = temporary_owner
        .as_ref()
        .map(|window| window.0)
        .or(hwnd)
        .unwrap_or_default();
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, size)? };
    let mut allocation = GlobalMemory(memory);
    let pointer = unsafe { GlobalLock(memory) };
    if pointer.is_null() {
        return Err(Error::from_win32());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(encoded.as_ptr(), pointer.cast::<u16>(), encoded.len());
        let _ = GlobalUnlock(memory);
    }
    let _clipboard = open(owner)?;
    unsafe {
        EmptyClipboard()?;
        SetClipboardData(CF_UNICODETEXT_FORMAT, HANDLE(memory.0))?;
    }
    allocation.0 = HGLOBAL::default(); // Windows now owns the allocation.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipboard_held_briefly_by_another_program_is_waited_for() {
        let (held_tx, held) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            unsafe { OpenClipboard(None) }.expect("the test holds the clipboard");
            held_tx.send(()).expect("the test is waiting");
            std::thread::sleep(std::time::Duration::from_millis(60));
            unsafe {
                let _ = CloseClipboard();
            }
        });
        held.recv().expect("the holder opened the clipboard");
        copy_text_to_clipboard(None, "copied after the wait").expect("copied once it is free");
        holder.join().expect("the holder finished");
        assert_eq!(
            read_text(HWND::default()).expect("readable"),
            "copied after the wait"
        );
    }
}
