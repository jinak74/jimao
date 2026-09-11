use crate::app::input::commands::{
    command_executed_by, preferred_local_owner_name, try_schedule_command,
};
use crate::app::match_audio::QuietSound;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::world::Simulation;

const CHECK_INTERVAL: u64 = 15;

const MAX_ORDERS: usize = 16;

#[derive(Debug, Default)]
pub(crate) struct AutoRepairState {

    sent: Vec<(u64, u64)>,
}

impl AutoRepairState {

    pub(crate) fn orders(&mut self, wanting: &[u64], now: u64, until: u64) -> Vec<u64> {
        self.sent.retain(|&(_, last)| now < last);
        let mut orders = Vec::with_capacity(wanting.len());
        for &building in wanting {
            if orders.len() == MAX_ORDERS {
                break;
            }
            if self.sent.iter().all(|&(sent, _)| sent != building) {
                self.sent.push((building, until));
                orders.push(building);
            }
        }
        orders
    }

    fn not_sent(&mut self, building: u64) {
        self.sent.retain(|&(sent, _)| sent != building);
    }
}

fn start_sounds(sim: &Simulation, rules: &RuleSet, building: u64) -> Vec<QuietSound> {
    let Some(entity) = sim.entities().get(building) else {
        return Vec::new();
    };
    let mut sounds = vec![QuietSound::Repairing {
        owner: entity.owner(),
        type_id: entity.type_ref(),
    }];
    if let Some(sound_id) = rules.general.generic_click_sound.as_deref() {
        sounds.push(QuietSound::VocAt {
            sound_id: rules.sound_name(sound_id),
            rx: entity.position.rx(),
            ry: entity.position.ry(),
            sub_x: entity.position.sub_x(),
            sub_y: entity.position.sub_y(),
        });
    }
    sounds
}

pub(crate) fn frame_pass(match_state: &mut MatchState, options_profile: &RetailOptionsProfile) {
    if !options_profile.auto_repair {
        match_state.input.auto_repair.sent.clear();
        return;
    }
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    let (now, until, orders) = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let now = sim.session().tick();
        if now % CHECK_INTERVAL != 0 {
            return;
        }
        let Some(owner) = sim.interner().get(&owner_name) else {
            return;
        };
        let until = command_executed_by(match_state, now);
        let wanting = crate::sim::production::buildings_wanting_repair(
            sim.entities(),
            sim.interner(),
            sim.houses(),
            rules,
            owner,
        );
        let orders: Vec<_> = match_state
            .input
            .auto_repair
            .orders(&wanting, now, until)
            .into_iter()
            .map(|building| (building, start_sounds(sim, rules, building)))
            .collect();
        (now, until, orders)
    };
    for (entity_id, sounds) in orders {
        if try_schedule_command(
            match_state,
            &owner_name,
            Command::ToggleRepair { entity_id },
        )
        .is_none()
        {
            match_state.input.auto_repair.not_sent(entity_id);
            continue;
        }

        for sound in sounds {
            match_state.match_audio.quiet.expect(sound, now, until);
        }
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn a_building_gets_one_order_until_the_wait_is_over() {
        let mut state = AutoRepairState::default();
        assert_eq!(state.orders(&[7, 9], 0, 90), [7, 9]);

        assert_eq!(state.orders(&[7, 9, 11], 15, 105), [11]);
        assert_eq!(state.orders(&[7], 89, 179), [0u64; 0]);
        assert_eq!(state.orders(&[7], 90, 180), [7]);
    }

    #[test]
    fn one_look_sends_a_bounded_number_and_the_rest_follow() {
        let mut state = AutoRepairState::default();
        let wanting: Vec<u64> = (1..=MAX_ORDERS as u64 + 3).collect();
        assert_eq!(state.orders(&wanting, 0, 90).len(), MAX_ORDERS);
        assert_eq!(
            state.orders(&wanting, 15, 105),
            [
                MAX_ORDERS as u64 + 1,
                MAX_ORDERS as u64 + 2,
                MAX_ORDERS as u64 + 3
            ]
        );
    }

    #[test]
    fn an_order_the_queue_refused_is_sent_again_at_the_next_look() {
        let mut state = AutoRepairState::default();
        assert_eq!(state.orders(&[7], 0, 90), [7]);
        state.not_sent(7);
        assert_eq!(state.orders(&[7], 15, 105), [7]);
    }
}
