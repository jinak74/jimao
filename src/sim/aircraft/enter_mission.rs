use crate::sim::mission::MissionType;

#[cfg(all(test, tests_sim_a_b))]
#[path = "enter_mission_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnterNav {
    None,

    Building(u64),

    Other,
}

impl EnterNav {
    fn building(self) -> Option<u64> {
        match self {
            Self::Building(id) => Some(id),
            Self::None | Self::Other => None,
        }
    }
}

const STATUS_DESCENDING: i32 = 1;

pub(crate) trait EnterHost {

    fn height(&mut self) -> i32;

    fn airport_bound(&mut self) -> bool;

    fn nav_com(&mut self) -> EnterNav;

    fn building_here(&mut self) -> Option<u64>;

    fn dock(&mut self) -> Option<u64>;

    fn set_dock(&mut self, dock: Option<u64>);

    fn over_out(&mut self);

    fn queue(&mut self, mission: MissionType, start: bool);

    fn on_ground_layer(&mut self) -> bool;

    fn docking(&mut self) -> bool;

    fn approach_pending_entry(&mut self) -> bool;

    fn enter_idle_mode(&mut self);

    fn state(&mut self) -> u32;

    fn set_state(&mut self, state: u32);

    fn set_transition_ready(&mut self, ready: bool);

    fn in_radio_contact(&mut self) -> bool;

    fn status(&mut self) -> i32;

    fn nothing_queued(&mut self) -> bool;

    fn clear_destination(&mut self);

    fn step_toward_nav_com(&mut self);

    fn dock_now(&mut self) -> i32;

    fn board_contact(&mut self);

    fn deliver_cargo(&mut self) -> bool;
}

pub(crate) fn enter_visit(host: &mut impl EnterHost) -> i32 {
    if host.height() == 0 && host.airport_bound() {
        let nav = host.nav_com();
        if nav != EnterNav::None {
            let here = host.building_here();
            if nav.building().is_none() || nav.building() != here {
                host.set_dock(nav.building());
                host.over_out();
                host.queue(MissionType::Move, true);
                return 1;
            }
        }
    }
    if host.height() > 0
        && let EnterNav::Building(building) = host.nav_com()
        && host.dock() != Some(building)
    {
        host.set_dock(Some(building));
    }
    if host.nav_com() == EnterNav::None
        && !host.on_ground_layer()
        && !host.docking()
        && !host.approach_pending_entry()
    {
        host.enter_idle_mode();
        return 1;
    }
    match host.state() {
        0..=5 => {
            if host.state() == 0 {
                host.set_state(6);
            }
            host.set_transition_ready(true);
            1
        }
        6 => {
            if host.airport_bound() && host.height() != 0 {
                host.docking();
            }
            if host.in_radio_contact() {
                if host.status() == STATUS_DESCENDING || host.airport_bound() && host.height() == 0
                {
                    host.set_state(7);
                    host.set_transition_ready(false);
                }
                return 3;
            }
            if !host.approach_pending_entry() {
                if host.status() == STATUS_DESCENDING {
                    host.set_state(7);
                    host.set_transition_ready(true);
                }
                if host.nothing_queued() {
                    host.clear_destination();
                    host.enter_idle_mode();
                }
            }
            host.set_transition_ready(true);
            1
        }
        7 => {
            if host.status() == STATUS_DESCENDING {
                host.step_toward_nav_com();
                host.set_transition_ready(true);
                return 1;
            }
            host.set_transition_ready(true);
            match host.dock_now() {
                5 => host.board_contact(),
                1 => {
                    if !host.deliver_cargo() {
                        host.queue(MissionType::Guard, false);
                    }
                }
                _ => host.enter_idle_mode(),
            }
            1
        }
        _ => 1,
    }
}
