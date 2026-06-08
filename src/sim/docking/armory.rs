use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::MissionType;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering as Ordering, NativeF64Bits,
};

pub(crate) fn promotions_remaining(building: &GameEntity) -> i32 {
    building.ammo().map_or(0, |ammo| {
        let current = ammo.current();
        if current < 0 { 1 } else { current }
    })
}

fn spend_promotion(building: &mut GameEntity) {
    if let Some(ammo) = building.ammo_mut() {
        match ammo.current() {
            current if current > 0 => {
                ammo.add(-1);
            }
            current if current < 0 => {
                ammo.add(1);
            }
            _ => {}
        }
    }
}

pub(super) fn mission_repair(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    binary_frame: u32,
    rules: &RuleSet,
    armory: u64,
) -> i32 {
    let now = binary_frame;
    let Some(building) = entities.get_mut(armory) else {
        return 1;
    };
    let state = building.mission.handler_state();
    if state == 0 {
        building.mission.set_handler_state(2);
        building.mission_leaf.set_building_ready_latch(0);
        building
            .mission_leaf
            .start_building_repair_progress(now as i32);
        spend_promotion(building);
        return 1;
    }
    if state != 2 {
        return 1;
    }
    let progress = building
        .mission_leaf
        .advance_building_repair_progress(now as i32);
    let threshold = X87::mul(
        X87::load_f64(NativeF64Bits::from_bits(
            rules.general.infantry_repair_rate.to_bits(),
        )),
        X87::load_i32(900),
    );
    if X87::compare(threshold, X87::load_i32(progress)) == Ordering::Greater {
        return 1;
    }
    building.mission_leaf.set_building_ready_latch(0);
    building.mission_leaf.reset_building_repair_progress();

    call_follow_ups.push(CallFollowUp::HospitalExit {
        building: armory,
        promote: true,
    });
    call_follow_ups.push(CallFollowUp::QueueMission {
        id: armory,
        mission: MissionType::Guard,
        commence: false,
    });
    1
}
