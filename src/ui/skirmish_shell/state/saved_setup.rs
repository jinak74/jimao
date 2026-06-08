use std::ops::Range;

use crate::map::scenario_menu::MapMenuEntry;
use crate::skirmish_launch::LaunchStartPosition;

use super::super::layout::SkirmishTrackbarId;
use super::combos::{apply_combo_selection, combo_open};
use super::player_name::selected_player_rows;
use super::{
    SkirmishAiRowType, SkirmishComboId, SkirmishComboItem, SkirmishCountryChoice,
    SkirmishShellState, combo_items, selected_combo_item,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishSetupSeat {
    pub country: SkirmishCountryChoice,

    pub color: Option<usize>,
    pub start: LaunchStartPosition,

    pub team: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishSetupComputer {
    pub row_type: SkirmishAiRowType,
    pub seat: SkirmishSetupSeat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishSavedSetup {
    pub player: SkirmishSetupSeat,
    pub computers: Vec<SkirmishSetupComputer>,

    pub game_speed: i32,
    pub credits: i32,
    pub unit_count: i32,
    pub short_game: bool,
    pub super_weapons: bool,
    pub build_off_ally: bool,
    pub crates: bool,
    pub mcv_redeploy: bool,

    pub session: crate::skirmish_launch::SessionOptions,
}

impl SkirmishSavedSetup {

    pub fn capture(state: &SkirmishShellState, maps: &[MapMenuEntry]) -> Self {
        let computers = computer_rows(state, maps)
            .map(|idx| SkirmishSetupComputer {
                row_type: state.opponents[idx].row_type,
                seat: seat_shown(state, idx + 1),
            })
            .collect();
        Self {
            player: seat_shown(state, 0),
            computers,
            game_speed: state.game_speed,
            credits: state.credits(),
            unit_count: state.unit_count,
            short_game: state.short_game,
            super_weapons: state.super_weapons,
            build_off_ally: state.build_off_ally,
            crates: state.crates,
            mcv_redeploy: state.mcv_redeploy,
            session: state.session,
        }
    }

    pub fn apply(&self, state: &mut SkirmishShellState, maps: &[MapMenuEntry]) {

        for idx in 0..state.opponents.len() {
            apply_combo_selection(
                state,
                SkirmishComboId::AiType(idx),
                SkirmishComboItem::AiType(SkirmishAiRowType::None),
            );
        }
        apply_combo_selection(
            state,
            SkirmishComboId::Color(0),
            SkirmishComboItem::ColorSentinel(-2),
        );
        apply_combo_selection(
            state,
            SkirmishComboId::Start(0),
            SkirmishComboItem::Start(LaunchStartPosition::Auto),
        );

        pick_seat(state, maps, 0, self.player);
        let rows = computer_rows(state, maps).len();
        for (idx, computer) in self.computers.iter().enumerate().take(rows) {
            let row_type = SkirmishComboItem::AiType(computer.row_type);
            pick(state, maps, SkirmishComboId::AiType(idx), row_type);
            pick_seat(state, maps, idx + 1, computer.seat);
        }

        let bounds = state.trackbar_bounds;
        let fits = |id, value| {
            let range = bounds.range(id);
            (range.min..=range.max).contains(&value)
        };
        let speed =
            crate::ui::shell::game_speed::SpeedContext::Offline.visual_position(self.game_speed);
        if fits(SkirmishTrackbarId::GameSpeed0x529, speed) {
            state.game_speed = self.game_speed;
        }
        if bounds.accepts_credits(self.credits) {
            state.starting_credits = self.credits;
        }
        if fits(SkirmishTrackbarId::UnitCount0x50c, self.unit_count) {
            state.unit_count = self.unit_count;
        }
        state.short_game = self.short_game;
        state.super_weapons = self.super_weapons;
        state.build_off_ally = self.build_off_ally;
        state.crates = self.crates;
        state.mcv_redeploy = self.mcv_redeploy;
        state.session = crate::skirmish_launch::SessionOptions {
            tech_level: crate::ui::skirmish_shell::game_options::admitted_tech_level(
                self.session.tech_level,
            )
            .unwrap_or(state.session.tech_level),
            ..self.session
        };
    }
}

fn computer_rows(state: &SkirmishShellState, maps: &[MapMenuEntry]) -> Range<usize> {
    0..selected_player_rows(state, maps)
        .saturating_sub(1)
        .min(state.opponents.len())
}

fn seat_shown(state: &SkirmishShellState, row: usize) -> SkirmishSetupSeat {
    let shown = |id| selected_combo_item(state, id);
    SkirmishSetupSeat {
        country: match shown(SkirmishComboId::Side(row)) {
            Some(SkirmishComboItem::Country(choice)) => choice,
            _ => SkirmishCountryChoice::Random,
        },
        color: match shown(SkirmishComboId::Color(row)) {
            Some(SkirmishComboItem::Color(color)) => Some(color),
            _ => None,
        },
        start: match shown(SkirmishComboId::Start(row)) {
            Some(SkirmishComboItem::Start(start)) => start,
            _ => LaunchStartPosition::Auto,
        },
        team: match shown(SkirmishComboId::Team(row)) {
            Some(SkirmishComboItem::Team(team)) => team,
            _ => -2,
        },
    }
}

fn pick_seat(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    row: usize,
    seat: SkirmishSetupSeat,
) {
    let color = seat.color.map_or(
        SkirmishComboItem::ColorSentinel(-2),
        SkirmishComboItem::Color,
    );
    for (id, item) in [
        (
            SkirmishComboId::Side(row),
            SkirmishComboItem::Country(seat.country),
        ),
        (SkirmishComboId::Color(row), color),
        (
            SkirmishComboId::Start(row),
            SkirmishComboItem::Start(seat.start),
        ),
        (
            SkirmishComboId::Team(row),
            SkirmishComboItem::Team(seat.team),
        ),
    ] {
        pick(state, maps, id, item);
    }
}

fn pick(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
    item: SkirmishComboItem,
) {
    if combo_open(state, id) && combo_items(state, maps, id).contains(&item) {
        apply_combo_selection(state, id, item);
    }
}
