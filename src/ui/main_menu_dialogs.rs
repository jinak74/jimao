pub(crate) mod options;

pub(crate) use options::OptionsDialogState;

use crate::ui::shell::modal::ShellBox;

pub(crate) type CsfLookup<'a> = dyn Fn(&str, &str) -> String + 'a;

fn message(csf: &CsfLookup<'_>, [body, ok, cancel, third]: [(&str, &str); 4]) -> ShellBox {
    let text = |(key, fallback): (&str, &str)| match key {
        "" => String::new(),
        key => csf(key, fallback),
    };
    ShellBox::message(text(body), text(ok), text(cancel), text(third))
}

const NONE: (&str, &str) = ("", "");
const OK: (&str, &str) = ("TXT_OK", "OK");
const CANCEL: (&str, &str) = ("GUI:Cancel", "Cancel");

pub(crate) fn map_select_failure(csf: &CsfLookup<'_>) -> ShellBox {
    let body = ("MSG:UnableMapSelect", "Unable to initiate Map Selection!");
    message(csf, [body, OK, NONE, NONE])
}

pub(crate) fn shell_menu(csf: &CsfLookup<'_>) -> ShellBox {
    let (options, exit) = (("GUI:Options", "Options"), ("GUI:ExitGame", "Exit Game"));
    message(csf, [NONE, options, CANCEL, exit]).template(crate::ui::shell::modal::FOOTER_TEMPLATE)
}

pub(crate) fn campaign_replay(csf: &CsfLookup<'_>) -> ShellBox {
    let body = ("TXT_TO_REPLAY", "Would you like to replay this mission?");
    message(csf, [body, ("TXT_YES", "Yes"), ("TXT_NO", "No"), NONE])
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn message_boxes_read_their_csf_keys_in_answer_order() {
        let lookup = |key: &str, _fallback: &str| key.to_string();
        let captions = |b: ShellBox| -> Vec<String> {
            let mut texts = vec![b.body];
            texts.extend(b.buttons.into_iter().map(|b| b.caption));
            texts
        };
        assert_eq!(
            captions(campaign_replay(&lookup)),
            ["TXT_TO_REPLAY", "TXT_YES", "TXT_NO"]
        );
        assert_eq!(
            captions(map_select_failure(&lookup)),
            ["MSG:UnableMapSelect", "TXT_OK"]
        );
        assert_eq!(
            captions(shell_menu(&lookup)),
            ["", "GUI:Options", "GUI:Cancel", "GUI:ExitGame"]
        );
    }
}
