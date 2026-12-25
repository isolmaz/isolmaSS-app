//! What the "Start with Windows" entry in the Run key says and when it has to be written. The
//! registry calls live in `startup.rs`.
use std::path::{Path, PathBuf};

/// The text of a registry string value.
fn command(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The program a Run command starts: its quoted first part, or all of an unquoted command.
fn program(command: &str) -> PathBuf {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default(),
        None => command,
    };
    PathBuf::from(program)
}

fn is_program(path: &Path) -> bool {
    path.is_absolute() && path.is_file()
}

/// Whether the stored entry (`None` when there is none) has to change for the setting. An entry
/// that starts an existing program stays, whichever copy wrote it: a portable copy shares the
/// settings of an installed one and must not take over its autostart.
pub(super) fn needs_update(enabled: bool, data: Option<&[u8]>) -> bool {
    match data {
        Some(data) if enabled => !is_program(&program(&command(data))),
        Some(_) => true,
        None => enabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::TempDir;

    fn value(command: &str) -> Vec<u8> {
        command
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    #[test]
    fn another_copy_keeps_its_autostart_until_it_is_gone() {
        let folder = TempDir::new("autostart");
        let installed = folder.path().join("Installed copy").join("isolmass.exe");
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(&installed, b"MZ").unwrap();
        let entries = [
            format!("\"{}\"", installed.display()),
            format!("\"{}\" --quiet", installed.display()),
            format!(" {} ", installed.display()),
        ];

        for entry in &entries {
            assert!(!needs_update(true, Some(&value(entry))), "{entry} stays");
        }
        std::fs::remove_file(&installed).unwrap();
        for entry in &entries {
            assert!(needs_update(true, Some(&value(entry))), "{entry} is dead");
        }
    }

    #[test]
    fn a_missing_or_unusable_entry_is_written_when_the_setting_is_on() {
        assert!(needs_update(true, None));
        for broken in ["", "\"", "isolmass.exe", "\"C:\\\""] {
            assert!(needs_update(true, Some(&value(broken))), "{broken:?}");
        }
        assert!(needs_update(true, Some(&[0x43])), "half a character");
    }

    #[test]
    fn switching_the_setting_off_removes_whatever_is_there() {
        assert!(needs_update(false, Some(&value("anything"))));
        assert!(!needs_update(false, None));
    }
}
