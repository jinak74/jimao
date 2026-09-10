#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GadgetFlash {

    pub state: u8,

    pub period: u32,

    pub countdown: u32,

    pub disabled: bool,
}

impl GadgetFlash {

    pub(crate) fn start_tab_flash(&mut self, frame: i32) -> bool {
        let delay = 10 - frame % 10;
        let next_boundary = frame.wrapping_add(delay) / 10;
        self.start(10, delay as u32, u8::from(next_boundary % 2 == 0))
    }

    pub fn start(&mut self, period: u32, extra_delay: u32, initial_state: u8) -> bool {
        if self.period != 0 {
            return false;
        }
        self.period = period;
        self.countdown = period + extra_delay;
        self.state = initial_state;
        true
    }

    pub fn stop(&mut self) -> bool {
        if self.period == 0 {
            return false;
        }
        self.state = 0;
        self.countdown = 0;
        self.period = 0;
        true
    }

    pub fn tick(&mut self) -> bool {
        if self.disabled {
            if self.period != 0 {
                self.state = 0;
                self.countdown = 0;
                self.period = 0;
                return true;
            }
            return false;
        }
        if self.countdown == 0 {
            return false;
        }
        self.countdown -= 1;
        if self.countdown == 0 {
            self.state ^= 1;
            self.countdown = self.period;
            return true;
        }
        false
    }

    pub fn is_active(&self) -> bool {
        self.period != 0
    }
}

pub fn shape_button_frame(
    disabled: bool,
    reflects_state: bool,
    pressed: bool,
    on: bool,
    flashing: bool,
) -> u8 {
    if disabled {
        2
    } else if !reflects_state {
        u8::from(pressed)
    } else if flashing {
        3 + u8::from(on)
    } else {
        u8::from(on)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SidebarGadgetState {

    pub tab_flashes: [GadgetFlash; 4],

    pub tab_disabled: [bool; 4],

    pub repair_mode_on: bool,

    pub sell_mode_on: bool,

    pub place_beacon_mode_on: bool,

    pub power_mode_on: bool,

    pub last_sim_tick: u64,

    pub scroll_down_pressed: bool,
    pub scroll_up_pressed: bool,
    pub top_pressed: [bool; 2],

    pub command_bar_closed: bool,
    pub(crate) battle_command_page: usize,

    pub command_bar_open_at_defeat: bool,
    pub command_pressed: [bool; 11],
    pub command_thumb_pressed: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum SelectionMode {
    Repair,
    Sell,
}

impl SidebarGadgetState {

    pub(crate) fn close_command_bar_at_local_defeat(&mut self) {
        self.command_bar_open_at_defeat = !self.command_bar_closed;
        self.command_bar_closed = true;
    }

    pub(crate) fn reopen_command_bar_at_match_end(&mut self, match_decided: bool) {
        if match_decided && self.command_bar_open_at_defeat {
            self.command_bar_closed = false;
        }
    }

    pub(crate) fn toggle_selection_mode(
        &mut self,
        mode: SelectionMode,
        placement_armed: bool,
        owned_buildings: i32,
    ) -> bool {
        if placement_armed {
            return false;
        }
        self.place_beacon_mode_on = false;
        self.power_mode_on = false;
        let enabled = owned_buildings > 0
            && !match mode {
                SelectionMode::Repair => self.repair_mode_on,
                SelectionMode::Sell => self.sell_mode_on,
            };
        self.repair_mode_on = enabled && matches!(mode, SelectionMode::Repair);
        self.sell_mode_on = enabled && matches!(mode, SelectionMode::Sell);
        enabled
    }

    pub(crate) fn update_tab_flashes(&mut self, visits: u64, frame: i32, ready: [bool; 4]) {
        if visits == 0 {
            return;
        }
        for _ in 1..visits {
            for flash in &mut self.tab_flashes {
                flash.tick();
            }
        }
        for (flash, ready) in self.tab_flashes.iter_mut().zip(ready) {
            if ready {
                flash.start_tab_flash(frame);
            } else {
                flash.stop();
            }
        }
        for flash in &mut self.tab_flashes {
            flash.tick();
        }
    }

    pub(crate) fn disable_selection_modes(&mut self, placement_armed: bool) {
        if !placement_armed {
            self.repair_mode_on = false;
            self.sell_mode_on = false;
        }
    }

    pub(crate) fn set_power_mode(
        &mut self,
        toggle: bool,
        placement_armed: bool,
        owned_buildings: i32,
    ) -> bool {
        let target = toggle && !self.power_mode_on;
        if target == self.power_mode_on || placement_armed {
            return false;
        }
        self.repair_mode_on = false;
        self.sell_mode_on = false;
        self.place_beacon_mode_on = false;
        self.power_mode_on = target && owned_buildings > 0;
        self.power_mode_on
    }

    pub(crate) fn disable_cursor_modes(&mut self) {
        self.disable_selection_modes(false);
        self.power_mode_on = false;
        self.place_beacon_mode_on = false;
    }

    pub(crate) fn clear_for_new_scenario(&mut self) {
        self.repair_mode_on = false;
        self.sell_mode_on = false;
        self.power_mode_on = false;
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set_tab_disabled(&mut self, tab_index: usize, disabled: bool) {
        self.tab_disabled[tab_index] = disabled;
        self.tab_flashes[tab_index].disabled = disabled;
    }

    pub(crate) fn tab_frame(&self, tab_index: usize, is_active_tab: bool) -> u8 {
        shape_button_frame(
            self.tab_disabled[tab_index],
            true,
            false,
            is_active_tab,
            self.tab_flashes[tab_index].state != 0,
        )
    }

    pub fn repair_frame(&self) -> u8 {
        shape_button_frame(false, true, false, self.repair_mode_on, false)
    }

    pub fn sell_frame(&self) -> u8 {
        shape_button_frame(false, true, false, self.sell_mode_on, false)
    }

    pub fn scroll_down_frame(&self, disabled: bool) -> u8 {
        shape_button_frame(disabled, false, self.scroll_down_pressed, false, false)
    }

    pub fn scroll_up_frame(&self, disabled: bool) -> u8 {
        shape_button_frame(disabled, false, self.scroll_up_pressed, false, false)
    }

    pub fn top_button_frame(&self, index: usize) -> u8 {
        shape_button_frame(false, false, self.top_pressed[index], false, false)
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn selection_modes_refuse_placement_and_require_owned_buildings_before_clearing_selection() {
        let mut state = SidebarGadgetState::new();
        state.repair_mode_on = true;
        assert!(!state.toggle_selection_mode(SelectionMode::Sell, true, 1));
        assert!(state.repair_mode_on && !state.sell_mode_on);
        assert!(!state.toggle_selection_mode(SelectionMode::Repair, true, 1));
        assert!(
            state.repair_mode_on,
            "pending type also refuses switching a mode off"
        );
        assert!(!state.toggle_selection_mode(SelectionMode::Sell, false, 0));
        assert!(!state.repair_mode_on && !state.sell_mode_on);
        assert!(state.toggle_selection_mode(SelectionMode::Repair, false, 1));
        assert!(state.repair_mode_on && !state.sell_mode_on);
        assert!(state.toggle_selection_mode(SelectionMode::Sell, false, 1));
        assert!(!state.repair_mode_on && state.sell_mode_on);
        assert!(!state.toggle_selection_mode(SelectionMode::Sell, false, 1));
        assert!(!state.repair_mode_on && !state.sell_mode_on);
    }

    #[test]
    fn disable_selection_modes_refuses_placement_and_leaves_the_beacon_byte() {
        let mut state = SidebarGadgetState::new();
        state.repair_mode_on = true;
        state.sell_mode_on = true;
        state.place_beacon_mode_on = true;
        state.disable_selection_modes(true);
        assert!(
            state.repair_mode_on && state.sell_mode_on,
            "a pending placement refuses 4AC8C0(0)/4AC660(0)"
        );
        assert!(
            state.place_beacon_mode_on,
            "the beacon byte belongs to 4AC960's owner, not this one"
        );
        state.disable_selection_modes(false);
        assert!(!state.repair_mode_on && !state.sell_mode_on);
        assert!(state.place_beacon_mode_on);
    }

    #[test]
    fn power_mode_needs_a_building_and_excludes_the_other_display_modes() {
        let mut state = SidebarGadgetState::new();
        state.sell_mode_on = true;
        state.place_beacon_mode_on = true;
        assert!(!state.set_power_mode(true, true, 1), "placement refuses it");
        assert!(state.sell_mode_on && !state.power_mode_on);
        assert!(!state.set_power_mode(true, false, 0));
        assert!(
            !state.power_mode_on && !state.sell_mode_on && !state.place_beacon_mode_on,
            "a refused entry still clears the other modes"
        );
        assert!(state.set_power_mode(true, false, 1), "entry unselects");
        assert!(state.power_mode_on);
        assert!(state.toggle_selection_mode(SelectionMode::Repair, false, 1));
        assert!(state.repair_mode_on && !state.power_mode_on);
        assert!(state.set_power_mode(true, false, 1));
        assert!(
            !state.set_power_mode(true, false, 1),
            "the key toggles it off"
        );
        assert!(!state.power_mode_on && !state.repair_mode_on);
    }

    #[test]
    fn start_from_idle_initialises_all_fields() {
        let mut g = GadgetFlash::default();
        assert!(g.start(10, 7, 1));
        assert_eq!(g.period, 10);
        assert_eq!(g.countdown, 17, "first countdown is period + extra_delay");
        assert_eq!(g.state, 1);
        assert!(g.is_active());
    }

    #[test]
    fn start_while_active_is_noop() {
        let mut g = GadgetFlash::default();
        g.start(10, 7, 1);
        let snapshot = g;
        assert!(!g.start(20, 0, 0), "guard returns false");
        assert_eq!(g.period, snapshot.period);
        assert_eq!(g.countdown, snapshot.countdown);
        assert_eq!(g.state, snapshot.state);
    }

    #[test]
    fn tick_decrements_countdown_until_toggle() {
        let mut g = GadgetFlash::default();

        g.start(10, 5, 0);
        for _ in 0..14 {
            assert!(!g.tick(), "no toggle yet");
        }
        assert!(g.tick(), "15th tick toggles");
        assert_eq!(g.state, 1, "state XOR-toggled to 1");
        assert_eq!(
            g.countdown, 10,
            "countdown resets to period, not period+extra"
        );
    }

    #[test]
    fn tick_when_disabled_auto_stops_active_flash() {
        let mut g = GadgetFlash::default();
        g.start(10, 0, 1);
        g.disabled = true;
        assert!(g.tick(), "auto-stop reports a change");
        assert_eq!(g.state, 0);
        assert_eq!(g.countdown, 0);
        assert_eq!(g.period, 0);
    }

    #[test]
    fn aggregator_frame_accessors() {
        let mut s = SidebarGadgetState::new();

        assert_eq!(s.tab_frame(0, false), 0);
        assert_eq!(s.tab_frame(0, true), 1);

        s.tab_flashes[3].state = 1;
        s.tab_flashes[3].period = 10;
        assert_eq!(s.tab_frame(3, false), 3, "inactive + flash");
        assert_eq!(s.tab_frame(3, true), 4, "active + flash");

        s.tab_disabled[3] = true;
        assert_eq!(s.tab_frame(3, true), 2);

        assert_eq!(s.repair_frame(), 0);
        s.repair_mode_on = true;
        assert_eq!(s.repair_frame(), 1);
        assert_eq!(s.sell_frame(), 0);
        s.sell_mode_on = true;
        assert_eq!(s.sell_frame(), 1);
    }

    #[test]
    fn scroll_buttons_show_their_press() {
        let mut s = SidebarGadgetState::new();
        s.scroll_down_pressed = true;
        assert_eq!(s.scroll_down_frame(false), 1);
        assert_eq!(s.scroll_up_frame(false), 0, "the pair is independent");
        assert_eq!(s.scroll_down_frame(true), 2, "disabled wins");
    }
}
#[test]
fn tab_flash_catchup_starts_new_ready_state_at_current_frame() {
    let mut caught_up = SidebarGadgetState::default();
    let mut stepped = SidebarGadgetState::default();
    for tick in 1..=100 {
        stepped.update_tab_flashes(1, tick, [tick == 100, false, false, false]);
    }
    caught_up.update_tab_flashes(100, 100, [true, false, false, false]);
    assert_eq!(caught_up.tab_flashes[0].countdown, 19);
    for tick in 101..=200 {
        stepped.update_tab_flashes(1, tick, [true, false, false, false]);
    }
    caught_up.update_tab_flashes(100, 200, [true, false, false, false]);
    let flash = caught_up.tab_flashes[0];
    assert_eq!(flash.state, stepped.tab_flashes[0].state);
    assert_eq!(flash.countdown, stepped.tab_flashes[0].countdown);

    caught_up.update_tab_flashes(0, 200, [false; 4]);
    assert_eq!(caught_up.tab_flashes[0], flash);
    caught_up.update_tab_flashes(1, 201, [false; 4]);
    assert!(!caught_up.tab_flashes[0].is_active());
}

#[test]
fn a_local_loss_closes_the_command_bar_until_the_match_is_over() {
    let mut open = SidebarGadgetState::default();
    open.close_command_bar_at_local_defeat();
    assert!(open.command_bar_closed);
    open.reopen_command_bar_at_match_end(false);
    assert!(open.command_bar_closed, "the match goes on");
    open.reopen_command_bar_at_match_end(true);
    assert!(!open.command_bar_closed);

    let mut closed = SidebarGadgetState {
        command_bar_closed: true,
        ..SidebarGadgetState::default()
    };
    closed.close_command_bar_at_local_defeat();
    closed.reopen_command_bar_at_match_end(true);
    assert!(
        closed.command_bar_closed,
        "a bar the player closed stays closed"
    );
}
