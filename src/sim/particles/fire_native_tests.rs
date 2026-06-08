use super::fire::{FireHit, FireWorld, OwnerFacts, OwnerSweep, wobble_target};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
use glam::IVec3;
use serde_json::{Value, json};
use std::collections::HashMap;

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn xyz(value: &Value) -> IVec3 {
    IVec3::new(int(&value[0]), int(&value[1]), int(&value[2]))
}

struct Replay<'a> {
    case: &'a Value,
    visit: usize,
    swept: bool,
    hits: Vec<(usize, FireHit)>,
}

impl FireWorld for Replay<'_> {
    fn owner(
        &mut self,
        _entities: &EntityStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _terrain: Option<&ResolvedTerrainGrid>,
        _binary_frame: u32,
        _: &RuleSet,
        owner: Option<u64>,
    ) -> Option<OwnerFacts> {
        assert!(owner.is_some(), "FireAt's system keeps its owner");
        let script = &self.case["script"][self.visit - 1];
        let alive = script["alive"].as_bool().unwrap();
        self.swept = alive
            && script["has_target"].as_bool().unwrap()
            && script["rotating"].as_bool().unwrap();
        Some(OwnerFacts {
            alive,
            sweep: self.swept.then(|| OwnerSweep {
                target: xyz(&self.case["target"]),
                location: xyz(&self.case["owner"]),
                facing: script["facing"].as_u64().unwrap() as u16,
                flh: xyz(&self.case["flh"]),
            }),
        })
    }

    fn receive_damage(&mut self, _: &mut Simulation, _: &RuleSet, hit: FireHit) {
        self.hits.push((self.visit, hit));
    }
}

fn particle_state(p: &super::Particle) -> Value {
    json!({
        "native_id": p.native_unique_id(),
        "location": p.coords.to_array(),
        "step": p.prev_delta,
        "direction_bits": p.direction.map(|axis| axis.bits()),
        "speed_bits": p.velocity.bits(),
        "remaining": p.lifetime_remaining as u16,
        "damage_counter": p.damage_counter,
        "advance": p.state_ai_advance,
        "state": p.animation_state,
        "translucency": p.translucency,
        "marked": p.marked_for_deletion,
    })
}

#[test]
fn jim_only_wobble_keeps_the_far_arm() {
    let location = IVec3::new(46_341, 46_341, 0);
    let target = IVec3::ZERO;
    assert!(
        (0..500).any(|frame| {
            wobble_target(frame, location, target, false)
                != wobble_target(frame, location, target, true)
        }),
        "a JIM-only map must not keep the wrapped near arm"
    );
}
