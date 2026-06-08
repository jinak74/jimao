use winit::event::Ime;

const PROCESS_KEY_CODE: u32 = 229;

pub(crate) fn input_method_owns_key(is_composing: bool, key_code: u32, key: &str) -> bool {
    is_composing || key_code == PROCESS_KEY_CODE || key == "Process"
}

#[derive(Debug, Default)]
pub(crate) struct Composition {
    open: bool,
}

impl Composition {
    pub(crate) fn start(&mut self) {
        self.open = true;
    }

    pub(crate) fn input(&mut self, value: &str, caret: Option<u32>) -> Option<(Ime, bool)> {
        if self.open {
            let byte = caret.map(|caret| byte_offset(value, caret));
            return Some((
                Ime::Preedit(value.to_owned(), byte.map(|at| (at, at))),
                false,
            ));
        }
        (!value.is_empty()).then(|| (Ime::Commit(value.to_owned()), true))
    }

    pub(crate) fn end(&mut self, data: &str) -> Ime {
        self.open = false;
        if data.is_empty() {
            Ime::Preedit(String::new(), None)
        } else {
            Ime::Commit(data.to_owned())
        }
    }
}

fn byte_offset(text: &str, utf16: u32) -> usize {
    let mut units = 0;
    for (byte, character) in text.char_indices() {
        if units >= utf16 as usize {
            return byte;
        }
        units += character.len_utf16();
    }
    text.len()
}

#[cfg(all(test, tests_root))]
mod tests {
    use super::*;

    #[test]
    fn key_that_opens_a_composition_stays_with_the_input_method() {
        assert!(input_method_owns_key(false, 229, "n"));
        assert!(input_method_owns_key(false, 0, "Process"));
        assert!(input_method_owns_key(true, 13, "Enter"));
        assert!(!input_method_owns_key(false, 13, "Enter"));
    }

    #[test]
    fn firefox_input_after_compositionend_does_not_commit_twice() {
        let mut composition = Composition::default();
        composition.start();
        assert_eq!(composition.end("안녕"), Ime::Commit("안녕".to_owned()));

        assert_eq!(composition.input("", Some(0)), None);
    }

    #[test]
    fn composition_caret_converts_from_utf16_units_to_bytes() {
        let mut composition = Composition::default();
        composition.start();
        assert_eq!(
            composition.input("안a😀b", Some(4)),
            Some((Ime::Preedit("안a😀b".to_owned(), Some((8, 8))), false))
        );
        assert_eq!(composition.end(""), Ime::Preedit(String::new(), None));
    }
}
