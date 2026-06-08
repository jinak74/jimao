use crate::sim::mission::MissionType;

#[cfg(all(test, tests_sim_a_b))]
#[path = "guard_mission_tests.rs"]
mod tests;

const GUARD_IDLE_FRAMES: i32 = 0x2D;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GuardFacts {

    pub(crate) height: i32,

    pub(crate) flight_level: i32,

    pub(crate) team: bool,

    pub(crate) nav_com: bool,

    pub(crate) weapon: bool,

    pub(crate) armed: bool,

    pub(crate) ammo: i32,

    pub(crate) type_ammo: i32,

    pub(crate) human: bool,
}

pub(crate) trait GuardHost {

    fn set_transition_ready(&mut self);

    fn queue(&mut self, mission: MissionType);

    fn rate(&mut self) -> i32;

    fn assign_own_cell(&mut self);

    fn enter_idle_mode(&mut self);

    fn in_radio_contact(&mut self) -> bool;

    fn find_dock(&mut self) -> Option<u64>;

    fn assign_dock(&mut self, dock: u64);

    fn clear_target(&mut self);

    fn contact_reloads(&mut self) -> bool;

    fn target(&mut self) -> bool;

    fn attack_bridge_unit(&mut self);

    fn in_air(&mut self) -> bool;

    fn jitter(&mut self) -> i32;

    fn foot_guard(&mut self) -> i32;

    fn foot_area_guard(&mut self) -> i32;
}

pub(crate) fn guard_visit(facts: &GuardFacts, host: &mut impl GuardHost) -> i32 {
    if facts.height == facts.flight_level {
        if facts.team {
            if facts.nav_com {
                host.set_transition_ready();
                host.queue(MissionType::Move);
            }
            return host.rate();
        }
        if !facts.weapon {
            host.assign_own_cell();
            host.queue(MissionType::Move);
        } else {
            host.set_transition_ready();
            host.enter_idle_mode();
        }
        return 1;
    }

    if facts.armed
        && facts.ammo < facts.type_ammo
        && !host.in_radio_contact()
        && let Some(dock) = host.find_dock()
    {
        host.queue(MissionType::Enter);
        host.assign_dock(dock);
        host.clear_target();
        return 1;
    }

    if facts.ammo != -1
        && facts.ammo < facts.type_ammo / 2
        && host.in_radio_contact()
        && host.contact_reloads()
    {
        return 1;
    }
    if host.target() {
        host.queue(MissionType::Attack);
        return 1;
    }
    if !facts.armed || facts.height == 0 && !host.in_radio_contact() {
        return GUARD_IDLE_FRAMES;
    }
    if !facts.human {
        host.attack_bridge_unit();
    }
    if facts.human && !host.in_air() {
        let rate = host.rate();
        return rate.wrapping_add(host.jitter());
    }
    host.foot_guard()
}

pub(crate) fn area_guard_visit(facts: &GuardFacts, host: &mut impl GuardHost) -> i32 {
    if facts.height == facts.flight_level {
        if !facts.team {
            host.enter_idle_mode();
        }
        return 1;
    }
    if facts.ammo == 0 && facts.armed && !host.in_radio_contact() {
        host.enter_idle_mode();
    }
    if host.target() {
        host.queue(MissionType::Attack);
        return 1;
    }
    host.foot_area_guard()
}
