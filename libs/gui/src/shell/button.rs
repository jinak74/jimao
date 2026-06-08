pub fn owner_button_frame(pressed: bool, highlighted: bool) -> usize {
    if pressed {
        1
    } else if highlighted {
        2
    } else {
        0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ButtonVisual {
    pub pressed: bool,
    pub highlighted: bool,
}
impl From<bool> for ButtonVisual {
    fn from(pressed: bool) -> Self {
        Self {
            pressed,
            highlighted: false,
        }
    }
}
