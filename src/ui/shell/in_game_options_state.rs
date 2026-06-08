use super::game_speed::SpeedContext;

pub const OPTIONS_SPEED_MAX: u32 = 6;

pub const OPTIONS_DETAIL_MAX: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InGameOptionsState {

    pub game_speed: u32,

    pub speed_context: SpeedContext,

    pub scroll_rate: u32,

    pub detail_level: u32,
    pub unit_action_lines: bool,
    pub show_hidden: bool,
    pub tooltips: bool,

    pub game_speed_hidden: bool,

    pub game_speed_fastest: u32,
}

impl Default for InGameOptionsState {
    fn default() -> Self {

        Self {
            game_speed: 3,
            speed_context: SpeedContext::Offline,
            scroll_rate: 3,
            detail_level: 2,
            unit_action_lines: true,
            show_hidden: false,
            tooltips: true,
            game_speed_hidden: false,
            game_speed_fastest: super::game_speed::MAX_POSITION as u32,
        }
    }
}

impl InGameOptionsState {

    pub fn game_speed_position(&self) -> u32 {
        self.speed_context
            .visual_position(self.game_speed as i32)
            .max(0) as u32
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_gamemd_setdefaults() {
        let s = InGameOptionsState::default();
        assert_eq!((s.game_speed, s.scroll_rate, s.detail_level), (3, 3, 2));
        assert!(s.unit_action_lines && !s.show_hidden && s.tooltips);
        assert_eq!(s.game_speed_position(), 3);
    }
}
