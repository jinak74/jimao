#[derive(Debug, Clone, Default)]
pub struct NewEdit {
    pub units: Vec<u16>,
    pub caret: usize,
    pub first_visible_unit: usize,
    pub focused: bool,

    pub password: bool,
}

impl NewEdit {

    pub fn set_units_limited(&mut self, units: impl IntoIterator<Item = u16>, limit: usize) {
        self.units = units
            .into_iter()
            .take(if limit == 0 { usize::MAX } else { limit })
            .collect();
        self.caret = self.units.len();
        self.first_visible_unit = 0;
    }

    pub(crate) fn insert_unit_filtered(
        &mut self,
        unit: u16,
        limit: usize,
        byte_only: bool,
        rejected: &[u16],
    ) -> bool {
        if unit <= 0x1f
            || (byte_only && unit >= 0x100)
            || rejected.contains(&unit)
            || (limit != 0 && self.units.len() >= limit)
        {
            return false;
        }
        self.units.insert(self.caret, unit);
        self.caret += 1;
        true
    }

    pub fn append_enter_line_end(&mut self) {
        self.units.extend([13, 10]);
    }

    pub fn wide_text(&self, capacity: usize) -> Vec<u16> {
        self.units
            .iter()
            .copied()
            .take(capacity.saturating_sub(1))
            .take_while(|unit| *unit != 0)
            .collect()
    }

    pub fn narrow_text(&self, capacity: usize) -> String {
        self.units
            .iter()
            .take(capacity.saturating_sub(1))
            .map(|unit| *unit as u8)
            .take_while(|byte| *byte != 0)
            .map(char::from)
            .collect()
    }

    pub fn backspace(&mut self) {
        if self.caret == 0 {
            return;
        }
        let pair = self.caret >= 2
            && (0xDC00..0xE000).contains(&self.units[self.caret - 1])
            && (0xD800..0xDC00).contains(&self.units[self.caret - 2]);
        let start = self.caret - if pair { 2 } else { 1 };
        self.units.drain(start..self.caret);
        self.caret = start;
    }

    pub fn delete(&mut self) {
        if self.caret < self.units.len() {
            self.units.remove(self.caret);
        }
    }

    pub fn left(&mut self) {
        self.caret = self.caret.saturating_sub(1);
    }
    pub fn right(&mut self) {
        self.caret = (self.caret + 1).min(self.units.len());
    }
    pub fn home(&mut self) {
        self.caret = 0;
    }
    pub fn end(&mut self) {
        self.caret = self.units.len();
    }

    pub fn display_text(&self) -> String {
        String::from_utf16_lossy(&self.units)
    }

    pub fn painted_range(&self, start: usize, end: usize) -> String {
        let end = end.min(self.units.len());
        let start = start.min(end);
        if self.password {
            "*".repeat(end - start)
        } else {
            String::from_utf16_lossy(&self.units[start..end])
        }
    }

    pub fn painted_text(&self) -> String {
        self.painted_range(self.first_visible_unit, self.units.len())
    }

    pub fn with_composition(
        &self,
        composition: &[u16],
        cursor: usize,
        available: u32,
        measure: impl Fn(&str) -> u32,
    ) -> (Self, std::ops::Range<usize>) {
        let caret = self.caret.min(self.units.len());
        let mut view = self.clone();
        view.units.splice(caret..caret, composition.iter().copied());
        view.caret = caret + cursor.min(composition.len());
        view.scroll_to_caret(available, measure);
        (view, caret..caret + composition.len())
    }

    pub(crate) fn scroll_to_caret(&mut self, available: u32, measure: impl Fn(&str) -> u32) {
        self.first_visible_unit = self.first_visible_unit.min(self.caret);
        while self.first_visible_unit < self.caret {
            let prefix = self.painted_range(self.first_visible_unit, self.caret);
            if measure(&prefix) <= available {
                break;
            }
            self.first_visible_unit += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_composition_splices_at_the_caret_and_scrolls_to_its_cursor() {
        let mut edit = NewEdit::default();
        for unit in "abcd".encode_utf16() {
            edit.insert_unit_filtered(unit, 0, false, &[]);
        }
        edit.left();
        edit.left();
        let composition: Vec<u16> = "xyz".encode_utf16().collect();

        let (view, units) = edit.with_composition(&composition, 2, 30, |text| {
            text.encode_utf16().count() as u32 * 10
        });
        assert_eq!(view.display_text(), "abxyzcd");
        assert_eq!(units, 2..5);
        assert_eq!(view.caret, 4, "the caret sits at the composition cursor");
        assert_eq!(view.first_visible_unit, 1, "scrolled to keep it in view");
        assert_eq!(edit.display_text(), "abcd", "the edit keeps its own text");
    }

    #[test]
    fn backspace_takes_a_surrogate_pair_whole_and_one_bmp_unit_otherwise() {
        let mut edit = NewEdit::default();
        for unit in "a\u{1F600}b지".encode_utf16() {
            edit.insert_unit_filtered(unit, 0, false, &[]);
        }
        edit.backspace();
        edit.backspace();
        assert_eq!((edit.display_text().as_str(), edit.caret), ("a\u{1F600}", 3));
        edit.backspace();
        assert_eq!((edit.display_text().as_str(), edit.caret), ("a", 1));

        edit.units = vec![0x61, 0xDC00];
        edit.caret = 2;
        edit.backspace();
        assert_eq!(edit.units, [0x61]);
    }
}
