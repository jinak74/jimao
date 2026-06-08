use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

#[cfg(debug_assertions)]
use super::MinerState;
use super::miner_system::{
    MinerSnapshot, build_miner_snapshot, commit_miner_snapshot, process_miner,
};

pub(crate) fn mission_harvest(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<Option<i32>, TiberiumImageError> {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return Ok(None);
    };
    if entity.death.is_dying() {
        return Ok(None);
    }

    let slave_master = entity.slave_manager().is_some()
        && sim
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.resource_destination && object.resource_gatherer);
    if slave_master {
        sim.handle_returned_slaves(id, rules, frame_effects);
        return Ok(Some(Simulation::mission_rate_epilogue_for(
            &mut sim.scenario_rng,
            &sim.substrate,
            rules,
            id,
            crate::sim::mission::MissionType::Harvest,
        )));
    }
    if !entity.is_harvester() {
        return Ok(Some(450));
    }
    let Some(mut snap) = build_miner_snapshot(&sim.substrate.entities, id) else {
        return Ok(None);
    };
    let result = harvest_mission_step(sim, rules, overlay_registry, &mut snap, frame_effects);

    let delay = snap.dispatch_delay;
    commit_miner_snapshot(&mut sim.substrate, snap);
    result?;
    Ok(Some(delay))
}

fn harvest_mission_step(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<(), TiberiumImageError> {

    #[cfg(debug_assertions)]
    if let Some(entity) = sim.substrate.entities.get(snap.entity_id) {
        debug_assert_eq!(
            MinerState::from_cursor(entity.mission.handler_state())
                .unwrap_or(MinerState::SearchOre),
            snap.state,
            "Harvest dispatch entry: entity {} working cursor must equal the \
             decoded MissionCom.handler_state",
            snap.entity_id,
        );
    }

    process_miner(sim, rules, overlay_registry, snap, frame_effects)
}
