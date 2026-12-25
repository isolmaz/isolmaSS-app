//! System-owned tray menu: Windows supplies its theme, focus, keyboard navigation and placement.
use super::TrayCommand;
use crate::capture::Rect;
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MENU_ITEM_FLAGS, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_NULL,
};
use windows::core::{PCWSTR, Result};

const CAPTURE: usize = 100;
const SETTINGS: usize = 101;
const OPEN_FOLDER: usize = 102;
const CHECK_UPDATES: usize = 103;
const RECENT_FIRST: usize = 104;
const CAPTURE_LAST_REGION: usize = 109;
const COPY_LAST_LINK: usize = 110;
const RETRY_UPLOAD: usize = 111;
const FOCUS_PIN: usize = 112;
const CLOSE_PINS: usize = 113;
const EXIT: usize = 200;

struct PopupMenu(HMENU);

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

/// "Capture last region" is grayed out until an export has left a region behind.
fn last_region_flags(region: Option<Rect>) -> MENU_ITEM_FLAGS {
    if region.is_some() {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    }
}

/// The upload commands that apply right now, the keyboard route to what the mouse-only
/// upload card offers: `link` is the link of this session's last upload, `failed` whether
/// a failed upload is still open.
fn upload_items(link: Option<&str>, failed: bool) -> Vec<(usize, &'static str)> {
    let mut items = Vec::new();
    if link.is_some() {
        items.push((COPY_LAST_LINK, crate::i18n::t("&Copy last link")));
    }
    if failed {
        items.push((RETRY_UPLOAD, crate::i18n::t("&Retry failed upload")));
    }
    items
}

/// The commands for the `shown` pins on the screen, which have no taskbar button: the keyboard
/// route to each of them, and a way to close them all.
fn pin_items(shown: usize) -> Vec<(usize, &'static str)> {
    let focus = match shown {
        0 => return Vec::new(),
        1 => crate::i18n::t("Go to the &pin"),
        _ => crate::i18n::t("Go to the next &pin"),
    };
    vec![
        (FOCUS_PIN, focus),
        (CLOSE_PINS, crate::i18n::t("Close &all pins")),
    ]
}

fn append(menu: HMENU, id: usize, text: &str, flags: MENU_ITEM_FLAGS) -> Result<()> {
    let label: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe { AppendMenuW(menu, flags, id, PCWSTR(label.as_ptr())) }
}

pub(super) fn show(
    owner: HWND,
    point: POINT,
    recent: Vec<PathBuf>,
    hotkey: &str,
) -> Result<Option<TrayCommand>> {
    let _suspension = crate::hotkey::OverlayInputSuspension::new();
    let menu = PopupMenu(unsafe { CreatePopupMenu()? });
    let capture = if hotkey.is_empty() {
        crate::i18n::t("&Take screenshot").to_owned()
    } else {
        format!("{}\t{hotkey}", crate::i18n::t("&Take screenshot"))
    };
    append(menu.0, CAPTURE, &capture, MF_STRING)?;
    // Left-clicking the icon captures, so the menu marks that item as default (bold).
    unsafe { SetMenuDefaultItem(menu.0, CAPTURE as u32, 0)? };
    append(
        menu.0,
        CAPTURE_LAST_REGION,
        crate::i18n::t("Capture &last region"),
        last_region_flags(crate::capture::last_region()),
    )?;
    let last_link = crate::upload::last_link();
    for (id, label) in upload_items(last_link.as_deref(), crate::toast::has_failed_upload()) {
        append(menu.0, id, label, MF_STRING)?;
    }
    for (id, label) in pin_items(crate::pin::shown_count()) {
        append(menu.0, id, label, MF_STRING)?;
    }
    append(menu.0, SETTINGS, crate::i18n::t("&Settings"), MF_STRING)?;
    append(
        menu.0,
        OPEN_FOLDER,
        crate::i18n::t("Screenshots &folder"),
        MF_STRING,
    )?;
    let (check_label, check_flags) = if crate::updater::is_checking() {
        (
            crate::i18n::t("Checking for &updates…"),
            MF_STRING | MF_GRAYED,
        )
    } else {
        (crate::i18n::t("Check for &updates"), MF_STRING)
    };
    append(menu.0, CHECK_UPDATES, check_label, check_flags)?;
    unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null())? };
    append(
        menu.0,
        0,
        crate::i18n::t("Recent screenshots"),
        MF_STRING | MF_GRAYED,
    )?;
    if recent.is_empty() {
        append(
            menu.0,
            0,
            crate::i18n::t("No screenshots yet"),
            MF_STRING | MF_GRAYED,
        )?;
    } else {
        for (index, path) in recent.iter().take(5).enumerate() {
            let label = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .replace('&', "&&");
            append(menu.0, RECENT_FIRST + index, &label, MF_STRING)?;
        }
    }
    unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null())? };
    append(menu.0, EXIT, crate::i18n::t("&Quit isolmaSS"), MF_STRING)?;

    unsafe {
        let _ = SetForegroundWindow(owner);
    }
    // 0 means the menu was dismissed. The last-error value is not a failure signal here: the
    // modal menu loop runs system code that can leave an unrelated code behind (for example
    // ERROR_MOD_NOT_FOUND), which used to surface as a false "Could not open the tray menu".
    let selected = unsafe {
        TrackPopupMenuEx(
            menu.0,
            (TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            point.x,
            point.y,
            owner,
            None,
        )
    }
    .0 as usize;
    // The Win32 tray-menu contract needs one message after dismissing the popup.
    unsafe { PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0))? };
    Ok(match selected {
        CAPTURE => Some(TrayCommand::Capture(Instant::now())),
        CAPTURE_LAST_REGION => Some(TrayCommand::CaptureLastRegion(Instant::now())),
        // Done here rather than queued: the main loop runs commands only after an open
        // window has closed, and a link must not reach the clipboard that late.
        COPY_LAST_LINK => {
            crate::toast::copy_last_link(owner);
            None
        }
        RETRY_UPLOAD => {
            crate::toast::retry_failed_upload();
            None
        }
        FOCUS_PIN => {
            crate::pin::focus_next();
            None
        }
        CLOSE_PINS => {
            crate::pin::close_shown();
            None
        }
        SETTINGS => Some(TrayCommand::Settings),
        OPEN_FOLDER => Some(TrayCommand::OpenFolder),
        CHECK_UPDATES => Some(TrayCommand::CheckUpdates),
        EXIT => Some(TrayCommand::Exit),
        RECENT_FIRST..=108 => recent
            .get(selected - RECENT_FIRST)
            .cloned()
            .map(TrayCommand::OpenRecent),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_last_region_is_grayed_out_until_a_region_exists() {
        assert_eq!(last_region_flags(None), MF_STRING | MF_GRAYED);
        assert_eq!(last_region_flags(Some(Rect::new(0, 0, 10, 10))), MF_STRING);
    }

    #[test]
    fn upload_items_appear_only_when_they_apply() {
        let ids = |link, failed| -> Vec<usize> {
            upload_items(link, failed)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        };
        let link = Some("https://share.example.workers.dev/i/1");
        assert!(ids(None, false).is_empty(), "nothing was uploaded yet");
        assert_eq!(ids(link, false), [COPY_LAST_LINK]);
        assert_eq!(ids(None, true), [RETRY_UPLOAD]);
        assert_eq!(ids(link, true), [COPY_LAST_LINK, RETRY_UPLOAD]);
    }

    #[test]
    fn pin_items_appear_only_while_there_are_pins() {
        let ids = |shown| pin_items(shown).into_iter().map(|(id, _)| id);
        assert!(pin_items(0).is_empty());
        for shown in [1, 2, 7] {
            assert!(ids(shown).eq([FOCUS_PIN, CLOSE_PINS]), "{shown} pins");
        }
        // With several the command says that it goes on to another one.
        assert_ne!(pin_items(1)[0].1, pin_items(2)[0].1);
        assert_eq!(pin_items(2)[0].1, pin_items(7)[0].1);
    }
}
