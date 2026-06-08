use super::Particle;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::cell_objects;

pub(super) fn tick_particle(
    p: &mut Particle,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
) {
    let pt = rules.particle_type(p.type_id);
    if let Some(warhead) = pt
        .warhead
        .as_deref()
        .filter(|&name| rules.warhead(name).is_some_and(|w| w.webby().is_some()))
    {
        let warhead = interner.intern(warhead);
        let cell = ((p.coords.x >> 8) as u16, (p.coords.y >> 8) as u16);
        let mut current =
            cell_objects(occupancy, terrain_objects, cell, MovementLayer::Ground).next();
        while let Some(member) = current {
            let next = {
                let mut members =
                    cell_objects(occupancy, terrain_objects, cell, MovementLayer::Ground);
                members.find(|candidate| *candidate == member);
                members.next()
            };
            if let CellObjectMember::Entity(id) = member
                && entities
                    .get(id)
                    .is_some_and(|e| e.lifecycle.object_alive() && e.health.current() > 0)
            {
                call_follow_ups.damage(DamageNote::Object(EntityDamageEvent::direct_receiver(
                    id,
                    0,
                    0,
                    RAD_NO_ATTACKER,
                    None,
                    warhead,
                    ReceiverCallFlags {
                        ignore_defenses: false,
                        arg6: false,
                    },
                )));
            }
            current = next;
        }
    }
    if super::system_ai::state_advance_due(p, pt.max_ec, pt.state_ai_advance) {
        p.animation_state = p.animation_state.wrapping_add(1);
    }
    if p.animation_state == pt.end_state_ai {
        if pt.delete_on_state_limit {
            p.marked_for_deletion = true;
        } else {
            p.animation_state = 0;
        }
    }
}
