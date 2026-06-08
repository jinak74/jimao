use super::GameEntity;
use crate::rules::object_type::{ObjectType, WEAPON_SLOT_COUNT};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TurretSelection {
    current_weapon_number: i32,
    current_turret_index: i32,
    charge_turret_delay: i32,
}

impl TurretSelection {

    pub(crate) const fn constructed() -> Self {
        Self {
            current_weapon_number: 0,
            current_turret_index: -1,
            charge_turret_delay: 0,
        }
    }
}

impl GameEntity {
    pub fn current_weapon_number(&self) -> i32 {
        self.seldom.turret_selection.current_weapon_number
    }

    pub fn current_turret_index(&self) -> i32 {
        self.seldom.turret_selection.current_turret_index
    }

    pub(crate) fn update_passenger_turret(&mut self, object: &ObjectType) {
        if object.techno_combat().movement().passenger_turret() {
            let passengers =
                i32::try_from(self.passenger_role().passenger_count()).unwrap_or(i32::MAX);
            self.seldom.turret_selection.current_turret_index =
                passengers.min(17).min(object.turret_count.wrapping_sub(1));
        }
    }

    pub(crate) fn set_gunner_weapon(&mut self, mode: i32, object: &ObjectType, ares: bool) {
        if object.gunner_turrets.is_charge_turret() {
            return;
        }

        let limit = if ares {
            object.weapon_count
        } else {
            WEAPON_SLOT_COUNT as i32
        };
        let mode = if (0..limit).contains(&mode) { mode } else { 0 };
        self.seldom.turret_selection.current_weapon_number = mode;
        self.seldom.turret_selection.current_turret_index =
            object.gunner_turrets.turret_for_weapon(mode);
    }

    pub(crate) fn rearm_after_fire(&mut self, frame: i32, duration: i32) {
        self.seldom.turret_selection.charge_turret_delay = duration;
        self.seldom.rearm_timer.start(frame, duration);
    }

    pub(crate) fn charges_turret(object: &ObjectType) -> bool {
        object.gunner_turrets.is_charge_turret() && object.turret_count > 0 && !object.is_gattling
    }

    pub(crate) fn update_charge_turret(&mut self, frame: i32, object: &ObjectType) {
        if !Self::charges_turret(object) {
            return;
        }
        let rearm_remaining = self.seldom.rearm_timer.remaining(frame);
        let selection = &self.seldom.turret_selection;
        let index = if selection.charge_turret_delay <= 0 {
            0
        } else {
            (object.turret_count.wrapping_mul(rearm_remaining) / selection.charge_turret_delay)
                .clamp(0, object.turret_count - 1)
        };

        if selection.current_turret_index != index {
            self.seldom.turret_selection.current_turret_index = index;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_gunner_selection_for_test(&mut self, weapon: i32, turret: i32) {
        self.seldom.turret_selection.current_weapon_number = weapon;
        self.seldom.turret_selection.current_turret_index = turret;
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "gunner_tests.rs"]
mod tests;
