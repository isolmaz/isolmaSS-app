//! The controls of the Cloudflare window and of the upload options: their IDs, what they are and the
//! texts that never change while the window is open.
use super::model::{LIMITS, limit_labels};
use crate::drawing::TextStyle;
use crate::ui::form::{HEADING, LABEL, SMALL, TITLE, list};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, BS_PUSHBUTTON, CBS_DROPDOWNLIST, CreateWindowExW, ES_AUTOHSCROLL, ES_NUMBER,
    ES_PASSWORD, ES_RIGHT, HMENU, LBS_WANTKEYBOARDINPUT, WINDOW_STYLE, WS_CHILD, WS_TABSTOP,
    WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

pub(super) const ID_CONNECT: i32 = 1001;
/// The list of the accounts or of the Workers to choose from.
pub(super) const ID_CHOICE: i32 = 1002;
pub(super) const ID_INSTALL: i32 = 1003;
pub(super) const ID_FORGET: i32 = 1004;
pub(super) const ID_REFRESH: i32 = 1005;
/// The line under the list of images.
pub(super) const ID_STATUS: i32 = 1006;
pub(super) const ID_LIMIT_FIRST: i32 = 1020;
pub(super) const ID_STOP_AT_LIMIT: i32 = 1027;
pub(super) const ID_SAVE_LIMITS: i32 = 1028;
pub(super) const ID_IMAGES: i32 = 1029;
pub(super) const ID_DELETE: i32 = 1030;
pub(super) const ID_CANCEL: i32 = 1031;
pub(super) const ID_PASSWORD: i32 = 1032;
pub(super) const ID_SAVE_PASSWORD: i32 = 1033;
pub(super) const ID_OPEN_IMAGE: i32 = 1034;
pub(super) const ID_COPY_IMAGE: i32 = 1035;
pub(super) const ID_UPDATE_WORKER: i32 = 1036;
pub(super) const ID_RECONNECT: i32 = 1039;
pub(super) const ID_REPAIR: i32 = 1041;
pub(super) const ID_DELETE_WORKER: i32 = 1042;
pub(super) const ID_EXPIRY: i32 = 1043;
pub(super) const ID_UPLOAD: i32 = 1044;
pub(super) const ID_SHOW_PASSWORD: i32 = 1045;
pub(super) const ID_RETRY: i32 = 1046;
pub(super) const ID_SHOW_IMAGES: i32 = 1047;
pub(super) const ID_BACK: i32 = 1048;
pub(super) const ID_DONE: i32 = 1049;
pub(super) const ID_PROGRESS: i32 = 1050;
pub(super) const ID_PASSWORD_LABEL: i32 = 1104;
pub(super) const ID_IMAGES_LABEL: i32 = 1107;
pub(super) const ID_COST_NOTE: i32 = 1108;
pub(super) const ID_IMAGES_EMPTY: i32 = 1109;
pub(super) const ID_PASSWORD_NOTE: i32 = 1115;
pub(super) const ID_EXPIRY_LABEL: i32 = 1116;
pub(super) const ID_EXPIRY_NOTE: i32 = 1117;
pub(super) const ID_TITLE: i32 = 1120;
pub(super) const ID_TEXT: i32 = 1121;
pub(super) const ID_ADDRESS: i32 = 1122;
pub(super) const ID_ALERT: i32 = 1123;
pub(super) const ID_NOTE: i32 = 1124;
const ID_GUIDE_SIGN_IN: i32 = 1125;
const ID_GUIDE_ALLOW: i32 = 1126;
const ID_GUIDE_RETURN: i32 = 1127;
pub(super) const ID_HEAD_IMAGES: i32 = 1130;
pub(super) const ID_HEAD_LIMITS: i32 = 1131;
pub(super) const ID_HEAD_CONNECTION: i32 = 1132;
pub(super) const ID_LABEL_STORED: i32 = 1133;
pub(super) const ID_STORED: i32 = 1134;
pub(super) const ID_LABEL_MONTH: i32 = 1135;
pub(super) const ID_MONTH: i32 = 1136;
/// What came of saving the limits.
pub(super) const ID_LIMITS_STATUS: i32 = 1137;
pub(super) const ID_LABEL_FORGET: i32 = 1138;
pub(super) const ID_LABEL_DELETE: i32 = 1139;
pub(super) const ID_LIMIT_LABEL_FIRST: i32 = 1200;
/// What is used of a limit, beside its field. Only what is counted has this control.
pub(super) const ID_USAGE_FIRST: i32 = 1210;

const LIMIT_COUNT: i32 = LIMITS.len() as i32;

/// What to do for the setup, step by step.
pub(super) const GUIDES: [i32; 3] = [ID_GUIDE_SIGN_IN, ID_GUIDE_ALLOW, ID_GUIDE_RETURN];

/// The controls of the Cloudflare window in the order in which they are created and Tab goes. The
/// name of a field or a list for a screen reader is the visible label right before it.
pub(super) const ALL_CONTROLS: &[i32] = &[
    ID_TITLE,
    ID_ADDRESS,
    ID_TEXT,
    ID_GUIDE_SIGN_IN,
    ID_GUIDE_ALLOW,
    ID_GUIDE_RETURN,
    ID_PROGRESS,
    ID_CHOICE,
    ID_ALERT,
    ID_NOTE,
    ID_CONNECT,
    ID_INSTALL,
    ID_RECONNECT,
    ID_CANCEL,
    ID_DONE,
    ID_RETRY,
    ID_REPAIR,
    ID_UPDATE_WORKER,
    ID_HEAD_IMAGES,
    ID_LABEL_STORED,
    ID_STORED,
    ID_SHOW_IMAGES,
    ID_LABEL_MONTH,
    ID_MONTH,
    ID_REFRESH,
    ID_HEAD_LIMITS,
    ID_USAGE_FIRST,
    ID_LIMIT_LABEL_FIRST,
    ID_LIMIT_FIRST,
    ID_LIMIT_LABEL_FIRST + 1,
    ID_LIMIT_FIRST + 1,
    ID_USAGE_FIRST + 2,
    ID_LIMIT_LABEL_FIRST + 2,
    ID_LIMIT_FIRST + 2,
    ID_USAGE_FIRST + 3,
    ID_LIMIT_LABEL_FIRST + 3,
    ID_LIMIT_FIRST + 3,
    ID_USAGE_FIRST + 4,
    ID_LIMIT_LABEL_FIRST + 4,
    ID_LIMIT_FIRST + 4,
    ID_LIMIT_LABEL_FIRST + 5,
    ID_LIMIT_FIRST + 5,
    ID_LIMIT_LABEL_FIRST + 6,
    ID_LIMIT_FIRST + 6,
    ID_LIMITS_STATUS,
    ID_SAVE_LIMITS,
    ID_STOP_AT_LIMIT,
    ID_COST_NOTE,
    ID_PASSWORD_LABEL,
    ID_PASSWORD,
    ID_SAVE_PASSWORD,
    ID_PASSWORD_NOTE,
    ID_HEAD_CONNECTION,
    ID_LABEL_FORGET,
    ID_FORGET,
    ID_LABEL_DELETE,
    ID_DELETE_WORKER,
    ID_IMAGES_LABEL,
    ID_IMAGES,
    ID_IMAGES_EMPTY,
    ID_STATUS,
    ID_COPY_IMAGE,
    ID_OPEN_IMAGE,
    ID_DELETE,
    ID_BACK,
];

/// What a control is, and how it is drawn if it is a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The one button for what the view is there for.
    Main,
    Button,
    Link,
    Back,
    Switch,
    Progress,
    Text,
    Field,
    List,
    Combo,
}

pub(super) fn kind(id: i32) -> Kind {
    match id {
        ID_CONNECT | ID_INSTALL | ID_RECONNECT | ID_DONE | ID_RETRY | ID_REPAIR
        | ID_UPDATE_WORKER | ID_UPLOAD => Kind::Main,
        ID_CANCEL | ID_SAVE_LIMITS | ID_SAVE_PASSWORD | ID_COPY_IMAGE | ID_OPEN_IMAGE
        | ID_DELETE => Kind::Button,
        ID_SHOW_IMAGES | ID_REFRESH | ID_FORGET | ID_DELETE_WORKER | ID_SHOW_PASSWORD => Kind::Link,
        ID_BACK => Kind::Back,
        ID_STOP_AT_LIMIT => Kind::Switch,
        ID_PROGRESS => Kind::Progress,
        ID_CHOICE | ID_IMAGES => Kind::List,
        ID_EXPIRY => Kind::Combo,
        ID_PASSWORD => Kind::Field,
        _ if is_limit(id) => Kind::Field,
        _ => Kind::Text,
    }
}

/// Whether `id` is the field of a limit.
pub(super) fn is_limit(id: i32) -> bool {
    (ID_LIMIT_FIRST..ID_LIMIT_FIRST + LIMIT_COUNT).contains(&id)
}

/// Whether the window draws the control itself, with room for a focus ring around what it shows.
pub(super) fn has_ring_room(id: i32) -> bool {
    matches!(
        kind(id),
        Kind::Main | Kind::Button | Kind::Link | Kind::Back | Kind::Switch
    )
}

/// The type of the text in a control.
pub(super) fn text_style(id: i32) -> TextStyle {
    match id {
        ID_TITLE | ID_IMAGES_LABEL => TITLE,
        ID_HEAD_IMAGES | ID_HEAD_LIMITS | ID_HEAD_CONNECTION | ID_PASSWORD_LABEL
        | ID_EXPIRY_LABEL => HEADING,
        ID_ADDRESS | ID_ALERT | ID_NOTE | ID_LIMITS_STATUS | ID_COST_NOTE | ID_PASSWORD_NOTE
        | ID_EXPIRY_NOTE | ID_STATUS => SMALL,
        _ => LABEL,
    }
}

/// The text of a control that has the same one as long as the window is open.
pub(super) fn fixed_text(id: i32) -> &'static str {
    match id {
        ID_CONNECT => crate::i18n::t("Continue with Cloudflare"),
        ID_INSTALL => crate::i18n::t("Continue with this account"),
        ID_CANCEL => crate::i18n::t("Cancel"),
        ID_DONE => crate::i18n::t("OK"),
        ID_RETRY => crate::i18n::t("Try again"),
        ID_REPAIR => crate::i18n::t("Repair connection"),
        ID_UPDATE_WORKER => crate::i18n::t("Update Worker"),
        ID_GUIDE_SIGN_IN => {
            crate::i18n::t("Sign in to Cloudflare on the page that opens in the browser.")
        }
        ID_GUIDE_ALLOW => crate::i18n::t(
            "Allow the account that should host your Worker. If you have several accounts, allow only that one.",
        ),
        ID_GUIDE_RETURN => crate::i18n::t("Come back to this window; setup finishes here."),
        ID_HEAD_IMAGES | ID_IMAGES_LABEL => crate::i18n::t("Images"),
        ID_LABEL_STORED => crate::i18n::t("Stored"),
        ID_SHOW_IMAGES => crate::i18n::t("Show the stored images"),
        ID_LABEL_MONTH => crate::i18n::t("This month"),
        ID_REFRESH => crate::i18n::t("Refresh"),
        ID_HEAD_LIMITS => crate::i18n::t("Limits"),
        ID_SAVE_LIMITS => crate::i18n::t("Save limits"),
        ID_STOP_AT_LIMIT => crate::i18n::t("Stop new uploads near a limit"),
        ID_COST_NOTE => crate::i18n::t(
            "Viewing is never blocked; limits count this Worker only and do not guarantee the bill.",
        ),
        ID_PASSWORD_LABEL => crate::i18n::t("Password for new uploads"),
        ID_SAVE_PASSWORD => crate::i18n::t("Save password"),
        ID_PASSWORD_NOTE => crate::i18n::t(
            "At least 12 characters. If you leave it empty, new uploads have no password.",
        ),
        ID_HEAD_CONNECTION => crate::i18n::t("Connection"),
        ID_LABEL_FORGET => crate::i18n::t("This computer"),
        ID_FORGET => crate::i18n::t("Disconnect"),
        ID_LABEL_DELETE => crate::i18n::t("The Worker and all its images"),
        ID_DELETE_WORKER => crate::i18n::t("Delete Worker"),
        ID_IMAGES_EMPTY => {
            crate::i18n::t("No uploads yet. Use Upload in the editor to share a screenshot.")
        }
        ID_COPY_IMAGE => crate::i18n::t("Copy link"),
        ID_OPEN_IMAGE => crate::i18n::t("Open"),
        ID_DELETE => crate::i18n::t("Delete"),
        ID_BACK => crate::i18n::t("Back"),
        _ if (ID_LIMIT_LABEL_FIRST..ID_LIMIT_LABEL_FIRST + LIMIT_COUNT).contains(&id) => {
            limit_labels()[(id - ID_LIMIT_LABEL_FIRST) as usize]
        }
        _ => "",
    }
}

/// The class and the style of the native control.
fn native(id: i32) -> (PCWSTR, u32) {
    // The SS_* styles of a STATIC control.
    const CENTER: u32 = 0x0001;
    const RIGHT: u32 = 0x0002;
    const NO_PREFIX: u32 = 0x0080;
    // One line in the middle of its height, as what is drawn beside it.
    const CENTER_VERTICALLY: u32 = 0x0200;
    // Breaks a word that is wider than the control, such as an address.
    const EDIT_CONTROL: u32 = 0x2000;
    const END_ELLIPSIS: u32 = 0x4000;
    let tab = WS_TABSTOP.0;
    let push = BS_PUSHBUTTON as u32;
    match kind(id) {
        Kind::Main | Kind::Button | Kind::Link | Kind::Back => (w!("BUTTON"), tab | push),
        Kind::Progress => (w!("BUTTON"), push),
        Kind::Switch => (w!("BUTTON"), tab | BS_AUTOCHECKBOX as u32),
        Kind::List if id == ID_IMAGES => {
            let keys = LBS_WANTKEYBOARDINPUT as u32;
            (w!("LISTBOX"), tab | list::STYLE | keys)
        }
        Kind::List => (w!("LISTBOX"), tab | list::STYLE),
        Kind::Field => {
            let content = if id == ID_PASSWORD {
                ES_PASSWORD
            } else {
                ES_NUMBER | ES_RIGHT
            };
            (w!("EDIT"), tab | (ES_AUTOHSCROLL | content) as u32)
        }
        Kind::Combo => {
            let style = WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32;
            (w!("COMBOBOX"), tab | style)
        }
        Kind::Text => {
            let style = match id {
                ID_TITLE => CENTER | CENTER_VERTICALLY,
                ID_ADDRESS => CENTER | END_ELLIPSIS,
                ID_TEXT | ID_ALERT | ID_NOTE | ID_IMAGES_EMPTY => CENTER | EDIT_CONTROL,
                ID_LIMITS_STATUS | ID_COST_NOTE | ID_PASSWORD_NOTE | ID_EXPIRY_NOTE | ID_STATUS
                | ID_GUIDE_SIGN_IN | ID_GUIDE_ALLOW | ID_GUIDE_RETURN => EDIT_CONTROL,
                ID_STORED | ID_MONTH => RIGHT | CENTER_VERTICALLY,
                _ if id >= ID_USAGE_FIRST => RIGHT | CENTER_VERTICALLY,
                _ => CENTER_VERTICALLY,
            };
            (w!("STATIC"), style | NO_PREFIX)
        }
    }
}

/// Creates the control `id` after the ones before it. The layout shows it.
pub(super) fn create(parent: HWND, id: i32, text: &str) -> Result<HWND> {
    let (class, style) = native(id);
    unsafe {
        CreateWindowExW(
            Default::default(),
            class,
            &HSTRING::from(text),
            WS_CHILD | WINDOW_STYLE(style),
            0,
            0,
            0,
            0,
            parent,
            HMENU(id as *mut _),
            HINSTANCE::default(),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{LanguagePreference, TEST_LANGUAGE_LOCK, set_preference};
    use crate::settings::test_env::lock;
    use crate::ui::is_class;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetDlgCtrlID, GetWindowLongW};

    const UPLOAD_OPTIONS: [i32; 6] = [
        ID_SHOW_PASSWORD,
        ID_PASSWORD_NOTE,
        ID_EXPIRY_LABEL,
        ID_EXPIRY,
        ID_EXPIRY_NOTE,
        ID_UPLOAD,
    ];

    #[test]
    fn every_control_is_created_as_what_it_is() {
        let dialog = TestDialog::new();
        for &id in ALL_CONTROLS.iter().chain(&UPLOAD_OPTIONS) {
            let child = create(dialog.window, id, "").expect("the control is created");
            assert_eq!(unsafe { GetDlgCtrlID(child) }, id);
            let (class, stops) = match kind(id) {
                Kind::Text => ("Static", false),
                Kind::Progress => ("Button", false),
                Kind::Field => ("Edit", true),
                Kind::List => ("ListBox", true),
                Kind::Combo => ("ComboBox", true),
                Kind::Main | Kind::Button | Kind::Link | Kind::Back | Kind::Switch => {
                    ("Button", true)
                }
            };
            assert!(is_class(child, class), "{id}");
            let style = unsafe { GetWindowLongW(child, GWL_STYLE) } as u32;
            assert_eq!(style & WS_TABSTOP.0 != 0, stops, "{id}");
        }
    }

    #[test]
    fn every_control_has_one_id_and_every_field_comes_right_after_its_label() {
        let mut ids = ALL_CONTROLS.to_vec();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ALL_CONTROLS.len());
        let before = |id: i32| {
            let index = ALL_CONTROLS.iter().position(|&other| other == id);
            ALL_CONTROLS[index.expect("a control of the window") - 1]
        };
        for index in 0..LIMIT_COUNT {
            let label = ID_LIMIT_LABEL_FIRST + index;
            assert_eq!(before(ID_LIMIT_FIRST + index), label);
        }
        assert_eq!(before(ID_PASSWORD), ID_PASSWORD_LABEL);
        assert_eq!(before(ID_IMAGES), ID_IMAGES_LABEL);
    }

    #[test]
    fn every_button_has_a_name_in_every_language() {
        // The text of the Reconnect button follows the selected row.
        let named = ALL_CONTROLS.iter().filter(|&&id| {
            !matches!(
                kind(id),
                Kind::Text | Kind::Field | Kind::List | Kind::Progress
            ) && id != ID_RECONNECT
        });
        let texts = |language| {
            set_preference(language);
            named.clone().map(|&id| fixed_text(id)).collect::<Vec<_>>()
        };
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        let english = texts(LanguagePreference::English);
        let turkish = texts(LanguagePreference::Turkish);
        set_preference(LanguagePreference::System);
        for (english, turkish) in english.into_iter().zip(turkish) {
            assert!(!english.is_empty());
            assert_ne!(english, turkish);
        }
    }

    #[test]
    fn only_what_depends_on_the_state_has_no_fixed_text() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let silent: Vec<i32> = ALL_CONTROLS
            .iter()
            .copied()
            .filter(|&id| fixed_text(id).is_empty())
            .collect();
        let texts = [ID_LIMIT_LABEL_FIRST + 1, ID_IMAGES_LABEL, ID_LABEL_FORGET].map(fixed_text);
        set_preference(LanguagePreference::System);
        assert_eq!(texts, ["Retention (days)", "Images", "This computer"]);
        // What these say depends on the state of the window.
        let mut expected = vec![
            ID_TITLE,
            ID_ADDRESS,
            ID_TEXT,
            ID_PROGRESS,
            ID_CHOICE,
            ID_ALERT,
            ID_NOTE,
            ID_RECONNECT,
            ID_STORED,
            ID_MONTH,
        ];
        for (index, limit) in (0..).zip(&LIMITS) {
            if ["retention_days", "max_image_bytes", "warning_percent"].contains(&limit.field) {
                expected.push(ID_LIMIT_FIRST + index);
            } else {
                expected.extend([ID_USAGE_FIRST + index, ID_LIMIT_FIRST + index]);
            }
        }
        expected.extend([ID_LIMITS_STATUS, ID_PASSWORD, ID_IMAGES, ID_STATUS]);
        assert_eq!(silent, expected);
    }
}
