pub(crate) const AVAILABLE: bool = cfg!(target_os = "android");

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum ImportStep {

    #[default]
    Closed,

    ChooseFolder,

    Copying { done: u64, total: Option<u64> },

    Cancelling,

    Done,

    Failed(String),
}

#[derive(Debug, Default)]
pub(crate) struct AssetImport {
    step: ImportStep,

    imported: Option<String>,
}

impl AssetImport {
    pub(crate) fn step(&self) -> &ImportStep {
        &self.step
    }

    pub(crate) fn is_open(&self) -> bool {
        self.step != ImportStep::Closed
    }

    pub(crate) fn open(&mut self) {
        if self.step == ImportStep::Closed {
            self.step = ImportStep::ChooseFolder;
        }
    }

    pub(crate) fn close(&mut self) {
        self.step = ImportStep::Closed;
    }

    pub(crate) fn start_copy(&mut self, total: Option<u64>) {
        self.step = ImportStep::Copying { done: 0, total };
    }

    pub(crate) fn cancel_copy(&mut self) {
        self.step = ImportStep::Cancelling;
    }

    pub(crate) fn advance_copy(&mut self, done: u64) {
        if let ImportStep::Copying { total, .. } = self.step {
            self.step = ImportStep::Copying { done, total };
        }
    }

    pub(crate) fn finish_copy(&mut self, path: impl Into<String>) {
        self.imported = Some(path.into());
        self.step = ImportStep::Done;
    }

    pub(crate) fn fail(&mut self, why: impl Into<String>) {
        self.step = ImportStep::Failed(why.into());
    }

    pub(crate) fn title(&self) -> String {
        crate::i18n::tr("JIM:ImportGameFiles")
    }

    pub(crate) fn body(&self, game_files: &str, config: &str) -> String {
        use crate::i18n::{tr, tr_fill};
        const MB: u64 = 1024 * 1024;
        let mut text = tr("JIM:ImportExplain");
        text.push_str("\n\n");
        let step = match &self.step {
            ImportStep::Closed | ImportStep::ChooseFolder => None,
            ImportStep::Copying {
                done,
                total: Some(total),
            } => Some(tr_fill(
                "JIM:ImportCopyingOf",
                &[("done", &(done / MB)), ("total", &(total / MB))],
            )),
            ImportStep::Copying { done, total: None } => {
                Some(tr_fill("JIM:ImportCopying", &[("done", &(done / MB))]))
            }
            ImportStep::Done => Some(tr("JIM:ImportCopied")),
            ImportStep::Cancelling => Some(tr("JIM:ImportCancelling")),
            ImportStep::Failed(why) => Some(tr_fill("JIM:ImportFailed", &[("reason", why)])),
        };
        if let Some(step) = step {
            text.push_str(&step);
            text.push_str("\n\n");
        }

        let shown = self.imported.as_deref().unwrap_or(game_files);
        text.push_str(&tr_fill("JIM:ImportGameFilesAt", &[("path", &shown)]));
        if !config.is_empty() {
            text.push('\n');
            text.push_str(&tr_fill("JIM:ImportConfigAt", &[("path", &config)]));
        }
        text
    }

    pub(crate) fn press_right(&mut self) -> ButtonPress {
        match self.step {
            ImportStep::ChooseFolder | ImportStep::Failed(_) => self.close(),
            ImportStep::Copying { .. } => {
                self.cancel_copy();
                return ButtonPress::CancelCopy;
            }
            _ => {}
        }
        ButtonPress::Ignored
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonPress {
    CancelCopy,

    Ignored,
}

pub(crate) fn choose_folder() -> bool {
    if !crate::util::folder_picker::request() {
        log::info!("asset import: this build has no folder picker wired yet");
        return false;
    }
    true
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn opening_moves_from_the_plain_card_to_the_explanation() {
        let mut dialog = AssetImport::default();
        assert!(!dialog.is_open());
        dialog.open();
        assert!(dialog.is_open());
        assert_eq!(dialog.step(), &ImportStep::ChooseFolder);
    }

    #[test]
    fn cancelling_returns_to_the_plain_card() {
        let mut dialog = AssetImport::default();
        dialog.open();
        dialog.press_right();
        assert!(!dialog.is_open());
    }

    #[test]
    fn a_copy_without_a_known_size_still_reports_progress_lines() {
        let mut dialog = AssetImport::default();
        dialog.open();
        dialog.start_copy(None);
        dialog.advance_copy(8 * 1024 * 1024);
        assert!(dialog.body("", "").contains("Copying: 8 MB."));
    }

    #[test]
    fn a_failure_reports_its_reason() {
        let mut dialog = AssetImport::default();
        dialog.open();
        dialog.start_copy(Some(10));
        dialog.fail("not enough space");
        assert!(dialog.body("", "").contains("Failed: not enough space"));
    }

    #[test]
    fn cancelling_cannot_start_another_copy_before_the_worker_finishes() {
        let mut dialog = AssetImport::default();
        dialog.start_copy(None);
        assert_eq!(dialog.press_right(), ButtonPress::CancelCopy);
        dialog.open();
        dialog.advance_copy(16);
        assert_eq!(dialog.step(), &ImportStep::Cancelling);
        dialog.close();
        dialog.open();
        assert_eq!(dialog.step(), &ImportStep::ChooseFolder);
    }
}
