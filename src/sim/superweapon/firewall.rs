use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::world::{FrameEffects, Simulation};

pub(super) fn activate(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    is_player: bool,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    sim.ares_set_firestorm_state(owner, true, rules, registry, effects);
    if is_player {
        sim.houses.request_house_tech_tree_recheck(owner);
    }
}

pub(super) fn deactivate(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    is_player: bool,
    effects: &mut FrameEffects<'_>,
) {
    sim.ares_set_firestorm_state(owner, false, rules, Some(rules.overlay_registry()), effects);
    if is_player {
        sim.houses.request_house_tech_tree_recheck(owner);
    }
}
