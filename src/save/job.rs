//! Saves off the UI thread. A full disk cache or a slow network folder holds up only the save
//! itself; saves run one after another, in the order they were asked for.
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

type Outcome = Result<PathBuf, String>;

/// The thread of the save asked for last. The next save waits for it.
static LAST: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// A running save. Dropping it waits for the save to end, so that nothing cuts it short.
pub struct SaveJob {
    outcome: Receiver<Outcome>,
}

impl SaveJob {
    /// Runs `save` on a thread of its own and posts `message` to `window` when it is done.
    pub fn start(
        window: HWND,
        message: u32,
        save: impl FnOnce() -> Outcome + Send + 'static,
    ) -> Result<Self, String> {
        let (sender, outcome) = channel();
        let window = window.0 as isize;
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = last.take();
        let thread = std::thread::Builder::new()
            .name("save".to_string())
            .spawn(move || {
                // How the previous save ended is that job's business.
                let _ = previous.map(JoinHandle::join);
                let _ = sender.send(save());
                let _ =
                    unsafe { PostMessageW(HWND(window as *mut _), message, WPARAM(0), LPARAM(0)) };
            })
            .map_err(super::describe)?;
        *last = Some(thread);
        Ok(Self { outcome })
    }

    /// The saved file, or why there is none. Waits for the save if it is still running.
    pub fn finish(&self) -> Outcome {
        self.outcome
            .recv()
            .unwrap_or_else(|error| Err(error.to_string()))
    }

    /// Like [`Self::finish`], but `None` if the save is still running at `deadline`.
    pub fn finish_by(&self, deadline: Instant) -> Option<Outcome> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.outcome.recv_timeout(left) {
            Ok(outcome) => Some(outcome),
            Err(RecvTimeoutError::Timeout) => None,
            Err(error) => Some(Err(error.to_string())),
        }
    }
}

impl Drop for SaveJob {
    fn drop(&mut self) {
        let _ = self.outcome.recv();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_APP};

    const DONE: u32 = WM_APP + 77;

    /// Waits until a job of this thread reports its end.
    fn wait_for_report() {
        let mut message = MSG::default();
        let found = unsafe { GetMessageW(&mut message, None, DONE, DONE) };
        assert!(found.0 > 0);
    }

    /// A hidden window that keeps what is posted to it in this thread's queue.
    struct Window(HWND);

    impl Window {
        fn new() -> Self {
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, HWND_MESSAGE, WINDOW_STYLE,
            };
            Self(
                unsafe {
                    CreateWindowExW(
                        Default::default(),
                        windows::core::w!("STATIC"),
                        windows::core::w!(""),
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        None,
                        None,
                        None,
                    )
                }
                .expect("message-only window"),
            )
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn a_save_runs_in_the_background_and_reports_to_its_window() {
        let window = Window::new();
        let (release, held) = channel::<()>();
        let job = SaveJob::start(window.0, DONE, move || {
            held.recv().expect("released");
            Ok(PathBuf::from("shot.png"))
        })
        .expect("a save thread");
        // `start` came back although the save cannot finish yet.
        release.send(()).expect("the save is waiting");
        wait_for_report();
        assert_eq!(job.finish(), Ok(PathBuf::from("shot.png")));

        let failed =
            SaveJob::start(window.0, DONE, || Err("disk full".to_string())).expect("a save thread");
        wait_for_report();
        assert_eq!(failed.finish(), Err("disk full".to_string()));
    }

    #[test]
    fn saves_end_in_the_order_they_were_asked_for() {
        let window = Window::new();
        let order = Arc::new(Mutex::new(Vec::new()));
        let save = |number: u64| {
            let order = Arc::clone(&order);
            SaveJob::start(window.0, DONE, move || {
                // The earlier a save was asked for, the longer it takes.
                std::thread::sleep(Duration::from_millis(60 - number * 20));
                order.lock().unwrap().push(number);
                Ok(PathBuf::new())
            })
            .expect("a save thread")
        };
        let jobs = [save(1), save(2), save(3)];
        drop(jobs);
        assert_eq!(*order.lock().unwrap(), [1, 2, 3]);
    }

    #[test]
    fn dropping_a_job_waits_for_the_save() {
        let window = Window::new();
        let written = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&written);
        let job = SaveJob::start(window.0, DONE, move || {
            std::thread::sleep(Duration::from_millis(50));
            done.store(true, Ordering::SeqCst);
            Ok(PathBuf::new())
        })
        .expect("a save thread");
        drop(job);
        assert!(written.load(Ordering::SeqCst));
    }

    #[test]
    fn a_save_that_dies_is_a_failure_and_does_not_stop_the_next() {
        let window = Window::new();
        let dead = SaveJob::start(window.0, DONE, || panic!("deliberate test panic"))
            .expect("a save thread");
        assert!(dead.finish().is_err());
        let next = SaveJob::start(window.0, DONE, || Ok(PathBuf::from("next.png")))
            .expect("a save thread");
        assert_eq!(next.finish(), Ok(PathBuf::from("next.png")));
    }
}
