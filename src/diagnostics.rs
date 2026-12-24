//! Local, bounded operational diagnostics. Never record pixels, typed text or keys.
//! Addresses are taken out of every message; the caller leaves out what else is private.
use std::io::Write;
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
mod private;

static WRITER: Mutex<()> = Mutex::new(());

pub fn record(category: &str, message: &str) {
    if cfg!(test) {
        return;
    }
    let Ok(_lock) = WRITER.lock() else {
        return;
    };
    if let Some(root) = log_folder() {
        // Dialog titles double as categories; the log stays English in every language.
        append(&root, crate::i18n::english_of(category), message);
    }
}

/// Logs where a panic happened, then lets the standard hook report it on a console. The release
/// build ends right after the hook, so nothing else can leave a trace.
pub fn install_panic_hook() {
    let standard = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !cfg!(test)
            && let Some(root) = log_folder()
        {
            record_panic(&root, std::thread::current().name(), info.location());
        }
        standard(info);
    }));
}

/// Writes the thread and source location of a panic. The panic message is left out because
/// string errors quote the text they fail on, which can be the user's.
fn record_panic(root: &Path, thread: Option<&str>, location: Option<&Location<'_>>) {
    // The panicking thread itself can hold the writer; waiting for it would never end. A line
    // written without the lock is still whole, because it is appended in one call.
    let _lock = WRITER.try_lock();
    let place = location.map_or_else(|| "an unknown place".to_string(), Location::to_string);
    let thread = thread.unwrap_or("unnamed");
    append(root, "panic", &format!("thread '{thread}' at {place}"));
}

fn log_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("isolmaSS").join("logs"))
}

fn append(root: &Path, category: &str, message: &str) {
    // Serialize rotation and appends across isolmaSS processes (best-effort;
    // logging proceeds even if the lock cannot be taken).
    let _process_lock = CrossProcessLogLock::acquire();
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        let path = root.join("diagnostic.log");
        if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() >= 1_048_576) {
            let previous = root.join("diagnostic.previous.log");
            let _ = std::fs::remove_file(&previous);
            // Rotation is best-effort: on failure (e.g. the file is held by
            // another process) keep appending instead of dropping this record.
            let _ = std::fs::rename(&path, previous);
        }
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let message: String = private::masked(message)
            .chars()
            .take(2048)
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let line = format!(
            "{timestamp} [{}] [{category}] {message}\n",
            env!("CARGO_PKG_VERSION")
        );
        file.write_all(line.as_bytes())
    })();
    if let Err(error) = result {
        std::eprintln!("Diagnostic log unavailable: {error}");
    }
}

/// Best-effort cross-process lock so concurrent isolmaSS processes do not
/// interleave rotation and appends. If the lock cannot be taken, logging
/// still proceeds so no record is dropped.
struct CrossProcessLogLock(Option<windows::Win32::Foundation::HANDLE>);

impl CrossProcessLogLock {
    fn acquire() -> Self {
        use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        use windows::core::w;
        let Ok(handle) =
            (unsafe { CreateMutexW(None, false, w!("Local\\isolmaSS.DiagnosticsLog")) })
        else {
            return Self(None);
        };
        if matches!(
            unsafe { WaitForSingleObject(handle, 250) },
            WAIT_OBJECT_0 | WAIT_ABANDONED
        ) {
            Self(Some(handle))
        } else {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
            Self(None)
        }
    }
}

impl Drop for CrossProcessLogLock {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            unsafe {
                let _ = windows::Win32::System::Threading::ReleaseMutex(handle);
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::{TempDir, lock};
    use std::time::Duration;

    #[test]
    fn a_panic_is_logged_without_waiting_for_a_writer_that_is_stuck() {
        let folder = TempDir::new("panic_log");
        let root = folder.path().to_owned();
        let place = Location::caller();
        let held = lock(&WRITER);
        let (done, finished) = std::sync::mpsc::channel();
        let crash = std::thread::spawn(move || {
            record_panic(&root, Some("recent-captures"), Some(place));
            record_panic(&root, None, None);
            let _ = done.send(());
        });
        finished
            .recv_timeout(Duration::from_secs(10))
            .expect("the log lock is held, yet the panic is recorded");
        drop(held);
        crash.join().expect("the writer finished");

        let log = std::fs::read_to_string(folder.path().join("diagnostic.log")).expect("log");
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 2, "{log}");
        let version = format!("[{}] [panic]", env!("CARGO_PKG_VERSION"));
        assert!(lines.iter().all(|line| line.contains(&version)), "{log}");
        assert!(lines[0].contains("'recent-captures'"), "{log}");
        assert!(
            lines[0].ends_with(&format!(
                "{}:{}:{}",
                place.file(),
                place.line(),
                place.column()
            )),
            "{log}"
        );
        assert!(lines[1].contains("'unnamed'"), "{log}");
    }
}
