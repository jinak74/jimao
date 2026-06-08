use super::AnimWorldCoord;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn::reveal_drop_zone_from_anim;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnimFollowUp {

    RevealDropZone(AnimWorldCoord),

    RetireSmudge(u64),

    ChainReaction {
        coord: AnimWorldCoord,
        location: AnimWorldCoord,
    },
}

impl Simulation {

    pub(crate) fn apply_anim_follow_up(
        &mut self,
        follow_up: AnimFollowUp,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        match follow_up {
            AnimFollowUp::RevealDropZone(location) => reveal_drop_zone_from_anim(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &mut self.reveal_viewers,
                self.resolved_terrain.as_ref(),
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                rules,
                location,
            ),
            AnimFollowUp::RetireSmudge(id) => {
                self.uninit_with_context(id, UninitContext::new(rules))
            }
            AnimFollowUp::ChainReaction { coord, location } => {
                if let Err(error) = self.apply_chain_reaction(coord, location, rules, frame_effects)
                {
                    log::warn!("Anim.Start mineral chain reaction stopped: {error}");
                }
            }
        }
    }
}
