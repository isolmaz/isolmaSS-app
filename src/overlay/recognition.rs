//! Text recognition in the editor: Copy text (Ctrl+Shift+C) puts the text of the selection on
//! the clipboard, Redact emails and phone numbers (Ctrl+Shift+R) covers them. The selection is
//! read from the scene the export renders, so annotations, redactions included, are part of
//! what is recognized and nothing hidden leaks. The engine runs on a worker thread; its
//! result returns to the editor window as a message. Until a redaction has its result, the
//! selection cannot be exported.
use super::*;
use crate::ocr::{Engine, OcrImage, Recognized, Resolution};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Ids of recognition jobs. They never repeat, so a result for an editor that was closed,
/// whose window handle Windows may have reused, is told from one this editor waits for.
static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

/// Where the worker leaves its result. The worker lets go of its share when it ends.
type Outcome = Arc<Mutex<Option<Recognized>>>;

/// A recognition running on a worker thread.
pub(super) struct RecognitionJob {
    pub(super) id: u64,
    pub(super) intent: Intent,
    /// The selection, in capture pixels, whose pixels were read.
    pub(super) area: Rect,
    pub(super) outcome: Outcome,
}

impl RecognitionJob {
    /// What the result of the worker asks the editor to do; `None` when it left none.
    fn resolution(&self) -> Option<Resolution> {
        let recognized = self.outcome.lock().ok().and_then(|mut slot| slot.take())?;
        Some(crate::ocr::resolve(self.intent, recognized, self.area))
    }
}

pub(super) struct RecognitionState {
    pub(super) job: Option<RecognitionJob>,
    pub(super) engine: Arc<dyn Engine>,
}

impl RecognitionState {
    /// Recognition by the Windows OCR engine.
    pub(super) fn system() -> Self {
        Self {
            job: None,
            engine: Arc::new(crate::ocr::SystemEngine),
        }
    }

    /// What the running job is doing, shown as a notice for as long as it runs.
    pub(super) fn busy(&self) -> Option<&'static str> {
        self.job.as_ref().map(|job| match job.intent {
            Intent::CopyText => crate::i18n::t("Reading the text…"),
            Intent::RedactSensitive => crate::i18n::t("Looking for emails and phone numbers…"),
        })
    }
}

/// Adds one opaque redaction per rectangle to a session as a single undo step. The rectangles
/// are capture pixels: wherever its region has moved since they were read, they cover what was
/// recognized there.
fn add_redactions(
    objects: &mut Vec<AnnotationObject>,
    history: &mut HistoryManager,
    next_id: &mut usize,
    rects: Vec<Rect>,
) {
    let added: Vec<AnnotationObject> = rects
        .into_iter()
        .map(|rect| {
            let object = AnnotationObject::new(*next_id, AnnotationKind::Redact { rect });
            *next_id += 1;
            object
        })
        .collect();
    history.record(EditCommand::AddMany(added.clone()));
    objects.extend(added);
}

impl OverlayState {
    /// Reads the selection as the export renders it and recognizes its text in the
    /// background; the result returns as `WM_EDITOR_RECOGNIZED`. Nothing happens without a
    /// finished selection (not one still being drawn, moved or resized), and while an earlier
    /// recognition is still running a notice says so.
    pub(super) fn start_recognition(&mut self, hwnd: HWND, intent: Intent) {
        if self.recognition.job.is_some() {
            let busy =
                crate::i18n::t("Text recognition is still running. Try again when it finishes.");
            self.show_notice(hwnd, busy.to_owned());
            return;
        }
        let Some(selection) = self.committed_selection.filter(|_| {
            self.mode == OverlayMode::SelectionActive && self.dragging_selection.is_none()
        }) else {
            return;
        };
        self.commit_text(hwnd);
        self.composite_scene_with(CompositionPolicy::EXPORT);
        let (width, height) = (self.capture.width, self.capture.height);
        let frame = unsafe {
            std::slice::from_raw_parts(self.bits_ptr, width as usize * height as usize * 4)
        };
        let image = OcrImage::from_selection(frame, width, height, selection);
        self.composite_scene();
        let Some(image) = image else {
            return;
        };

        let id = NEXT_JOB.fetch_add(1, Ordering::Relaxed);
        let area = image.area();
        let outcome = Outcome::default();
        let engine = Arc::clone(&self.recognition.engine);
        let worker_outcome = Arc::clone(&outcome);
        let window = hwnd.0 as usize;
        let spawned = std::thread::Builder::new()
            .name("isolmass-ocr".into())
            .spawn(move || {
                let recognized = crate::ocr::recognize(engine.as_ref(), &image);
                if let Ok(mut slot) = worker_outcome.lock() {
                    *slot = Some(recognized);
                }
                // The editor may be closed by now; then there is nobody to tell.
                unsafe {
                    let _ = PostMessageW(
                        HWND(window as *mut _),
                        WM_EDITOR_RECOGNIZED,
                        WPARAM(0),
                        LPARAM(id as isize),
                    );
                }
            })
            .map(drop);
        let job = RecognitionJob {
            id,
            intent,
            area,
            outcome,
        };
        self.adopt_recognition(hwnd, job, spawned);
    }

    /// Takes over a started worker, or reports why none could start.
    pub(super) fn adopt_recognition(
        &mut self,
        hwnd: HWND,
        job: RecognitionJob,
        spawned: std::io::Result<()>,
    ) {
        match spawned {
            Ok(()) => {
                self.recognition.job = Some(job);
                // An older notice makes room for what the job is doing.
                self.notice = None;
                self.redraw_chrome(hwnd);
            }
            Err(error) => Self::show_action_error(
                hwnd,
                crate::i18n::t("Text recognition failed"),
                &error.to_string(),
            ),
        }
    }

    /// Whether an automatic redaction of this session is still running.
    pub(super) fn is_redacting(&self) -> bool {
        self.recognition
            .job
            .as_ref()
            .is_some_and(|job| job.intent == Intent::RedactSensitive)
    }

    /// Whether Copy, Save, Save as, Upload and Pin have to be refused. An editor that has handed
    /// its image over and is closing does not hand it over again. While an automatic redaction
    /// is still running, the image would leave without its boxes; a notice says so.
    /// A worker that has ended cannot refuse them forever, even if its message was lost: its
    /// result is applied here, and once the user has seen it the next export goes through.
    pub(super) fn export_blocked(&mut self, hwnd: HWND) -> bool {
        if self.closing {
            return true;
        }
        if !self.is_redacting() {
            return false;
        }
        let ended = self
            .recognition
            .job
            .as_mut()
            .and_then(|job| Arc::get_mut(&mut job.outcome).is_some().then_some(job.id));
        if let Some(id) = ended {
            self.finish_recognition(hwnd, id);
        } else {
            let wait = crate::i18n::t(
                "Not exported: the redaction is still running. Try again when it finishes.",
            );
            self.show_notice(hwnd, wait.to_owned());
        }
        true
    }

    /// Applies the result of job `id`, to the session it was started in when that one has been
    /// discarded since. A result for any other job, such as one started in an editor that has
    /// closed, is dropped.
    pub(super) fn finish_recognition(&mut self, hwnd: HWND, id: u64) {
        if let Some(job) = self.recognition.job.take_if(|job| job.id == id) {
            // The notice about the running job goes.
            self.redraw_chrome(hwnd);
            if let Some(resolution) = job.resolution() {
                self.apply_resolution(hwnd, &job, resolution);
            }
            return;
        }
        let waiting = self.discarded_sessions.iter_mut().find_map(|session| {
            let job = session.redaction.take_if(|job| job.id == id)?;
            Some((session, job.resolution()?))
        });
        match waiting {
            Some((session, Resolution::Redact { rects, .. })) => add_redactions(
                &mut session.objects,
                &mut session.history,
                &mut self.next_id,
                rects,
            ),
            Some((_, Resolution::Error { title, message })) => {
                Self::show_action_error(hwnd, title, &message)
            }
            _ => {}
        }
    }

    fn apply_resolution(&mut self, hwnd: HWND, job: &RecognitionJob, resolution: Resolution) {
        // A region that was moved or enlarged meanwhile shows pixels nobody looked at.
        let unread = job.intent == Intent::RedactSensitive
            && self
                .committed_selection
                .is_some_and(|region| intersect_rects(region, job.area) != region);
        let notice = |message: String| {
            if unread {
                crate::i18n::t("The selection changed meanwhile. Run the redaction again.")
                    .to_owned()
            } else {
                message
            }
        };
        match resolution {
            Resolution::Copy { text, message } => self.copy_recognized_text(hwnd, &text, message),
            Resolution::Redact { rects, message } => {
                add_redactions(
                    &mut self.objects,
                    &mut self.history,
                    &mut self.next_id,
                    rects,
                );
                self.selected_id = None;
                self.redraw(hwnd);
                self.show_notice(hwnd, notice(message));
            }
            Resolution::Notice(message) => self.show_notice(hwnd, notice(message)),
            Resolution::Error { title, message } => Self::show_action_error(hwnd, title, &message),
        }
    }

    /// Puts `text` on the clipboard and, like Copy, closes the editor when asked to. An
    /// editor that stays open confirms in a notice; one that closes has no room for it, so
    /// the confirmation goes to the notification area.
    fn copy_recognized_text(&mut self, hwnd: HWND, text: &str, message: &str) {
        match crate::clipboard::copy_text_to_clipboard(Some(hwnd), text) {
            Ok(()) => {
                self.committed_result = true;
                if self.settings.close_after_action {
                    crate::tray::show_notification(Intent::CopyText.title(), message);
                    let _ = unsafe { DestroyWindow(hwnd) };
                } else {
                    self.show_notice(hwnd, message.to_owned());
                }
            }
            Err(error) => {
                Self::show_action_error(hwnd, crate::i18n::t("Copy failed"), &error.to_string())
            }
        }
    }
}
