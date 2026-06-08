use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::Simulation;
use crate::sim::world::building_operational_state;

impl Simulation {

    pub fn psychic_detection_sites<'a>(
        &'a self,
        viewer: InternedId,
        rules: &'a RuleSet,
    ) -> impl Iterator<Item = (DriveCoord, i32)> + 'a {
        psychic_detection_sites(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            &self.power_states,
            self.session.binary_frame(),
            viewer,
            rules,
        )
    }
}

pub(crate) fn psychic_detection_sites<'a>(
    entity_store: &'a EntityStore,
    interner: &'a StringInterner,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    power_states: &'a PowerStates,
    binary_frame: u32,
    viewer: InternedId,
    rules: &'a RuleSet,
) -> impl Iterator<Item = (DriveCoord, i32)> + 'a {
    let terrain = resolved_terrain;

    let entities = entity_store;
    let owned = entities.owned_ids(viewer, crate::map::entities::EntityCategory::Structure);
    owned.iter().filter_map(move |&id| {
        let entity = entities.get(id)?;
        if !entity.lifecycle.object_alive() || entity.lifecycle.in_limbo() {
            return None;
        }
        let radius = interner
            .object_type(entity.type_ref(), rules)
            .map_or(0, |object| i32::from(object.psychic_detection_radius));
        if radius <= 0
            || building_operational_state(
                entity_store,
                interner,
                power_states,
                binary_frame,
                entity.stable_id(),
                rules,
            ) != Some(true)
        {
            return None;
        }
        Some((
            crate::sim::movement::ground_pose::object_get_coords(entity, terrain),
            radius << 8,
        ))
    })
}

impl Simulation {

    pub fn techno_intent_psychically_detected(
        &self,
        id: u64,
        viewer: InternedId,
        sites: &[(DriveCoord, i32)],
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> bool {
        techno_intent_psychically_detected(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            id,
            viewer,
            sites,
            cells,
        )
    }
}

pub fn techno_intent_psychically_detected(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    id: u64,
    viewer: InternedId,
    sites: &[(DriveCoord, i32)],
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if sites.is_empty()
        || crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            viewer,
            entity.owner(),
        )
    {
        return false;
    }

    let coords = |target: TargetKind| match target {
        TargetKind::Entity(id) if !entities.contains(id) => None,
        target => crate::sim::movement::ground_pose::target_get_coords(
            target,
            entities,
            voxel_anims,
            terrain_objects,
            cells,
        ),
    };
    let target = entity.attack_target.target().and_then(coords);
    let destination = entity
        .category()
        .is_foot()
        .then(|| {
            entity
                .navigation
                .nav_queue()
                .last()
                .copied()
                .or(entity.navigation.nav_com())
        })
        .flatten()
        .map(TargetKind::from)
        .and_then(coords);
    sites.iter().any(|&(site, radius)| {
        [target, destination].into_iter().flatten().any(|at| {
            crate::util::native_x87::distance_3d_leptons(
                [site.x, site.y, site.z],
                [at.x, at.y, at.z],
            ) <= radius
        })
    })
}

#[cfg(any(test, feature = "test-support"))]
pub fn psychic_sensor_watch_fixture(rules: &RuleSet) -> (Simulation, u64, InternedId) {
    let mut sim = Simulation::with_seed(3);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    for (id, side, human) in [(americans, 0, true), (russians, 1, false)] {
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                id, side, None, human, 0, 10,
            ));
    }
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.spawn_object_at_height("NAPOWR", "Americans", 10, 10, 0, 0, rules)
        .expect("the power plant stands");
    sim.spawn_object_at_height("NAPSIS", "Americans", 16, 16, 0, 0, rules)
        .expect("the sensor stands");
    let tank = sim
        .spawn_object_at_height("HTNK", "Russians", 2, 2, 0, 0, rules)
        .expect("the tank stands");
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), None, None, 33);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Cell(18, 18)));
    sim.session.set_current_house_for_test(Some(americans));
    (sim, tank, americans)
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "psychic_detection_tests.rs"]
mod tests;
