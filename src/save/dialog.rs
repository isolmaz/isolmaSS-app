//! The Save As dialog: a modal shell dialog that only a person at a desktop can answer.
use super::{Destination, generate_screenshot_filename_for};
use crate::settings::SaveFormat;
use std::path::PathBuf;
use windows::core::PCWSTR;

/// The file types on offer, in the order of the dialog's list.
const TYPES: [(SaveFormat, &str, PCWSTR); 2] = [
    (SaveFormat::Png, "PNG", windows::core::w!("*.png")),
    (SaveFormat::Jpeg, "JPEG", windows::core::w!("*.jpg;*.jpeg")),
];

/// Asks where to save, with `format` as the file type to start from. Returns the file and the
/// format to write, `None` when the user cancels.
pub fn choose_output_path(
    owner: windows::Win32::Foundation::HWND,
    format: SaveFormat,
) -> windows::core::Result<Option<(Destination, SaveFormat)>> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FileSaveDialog, IFileSaveDialog,
        SIGDN_FILESYSPATH,
    };
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)? };
    let name: Vec<u16> = generate_screenshot_filename_for(format)
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let extension: Vec<u16> = format.extension().encode_utf16().chain(Some(0)).collect();
    let names = TYPES
        .map(|(_, name, _)| windows::core::HSTRING::from(crate::i18n::tf("{} image", &[&name])));
    let types = [0, 1].map(|index: usize| COMDLG_FILTERSPEC {
        pszName: PCWSTR(names[index].as_ptr()),
        pszSpec: TYPES[index].2,
    });
    // The dialog counts from one.
    let first = TYPES
        .iter()
        .position(|&(offered, ..)| offered == format)
        .map_or(1, |index| index as u32 + 1);
    unsafe {
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT)?;
        dialog.SetTitle(&windows::core::HSTRING::from(crate::i18n::t(
            "Save screenshot",
        )))?;
        dialog.SetFileName(PCWSTR(name.as_ptr()))?;
        dialog.SetDefaultExtension(PCWSTR(extension.as_ptr()))?;
        dialog.SetFileTypes(&types)?;
        dialog.SetFileTypeIndex(first)?;
    }
    if let Err(error) = unsafe { dialog.Show(owner) } {
        if error.code() == windows::core::HRESULT::from_win32(1223) {
            return Ok(None);
        }
        return Err(error);
    }
    let raw = unsafe { dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)? };
    let path = unsafe { raw.to_string() };
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    let selected = unsafe { dialog.GetFileTypeIndex()? } as usize;
    let selected = TYPES
        .get(selected.wrapping_sub(1))
        .map_or(format, |&(offered, ..)| offered);
    Ok(Some(Destination::resolve(PathBuf::from(path?), selected)))
}
