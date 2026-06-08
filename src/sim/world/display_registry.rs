use super::Simulation;
use super::display_layers::DisplayLayer;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{building_render_order_parts, position_world_coord};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::display_layers::DisplayLayers;

pub(crate) fn entity_layer(
    entity: &GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: Option<(&RuleSet, &crate::sim::intern::StringInterner)>,
) -> DisplayLayer {
    let kind = entity.locomotor.as_ref().map(|l| l.active_kind());
    if entity.category() != EntityCategory::Structure {

        if kind == Some(LocomotorKind::Rocket) {
            return DisplayLayer::AIR;
        }

        if entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.tunnel_runtime())
            .is_some_and(crate::sim::movement::tunnel_movement::TunnelRuntime::underground)
        {
            return DisplayLayer::UNDERGROUND;
        }
        if !matches!(kind, Some(LocomotorKind::Fly | LocomotorKind::Jumpjet)) {
            return DisplayLayer::GROUND;
        }
        if kind == Some(LocomotorKind::Fly) {
            return if crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 0 {
                DisplayLayer::TOP
            } else {
                DisplayLayer::GROUND
            };
        }
    }
    let raw = position_world_coord(&entity.position);
    let height = crate::sim::movement::air_movement::current_fly_height(entity, terrain);
    let mut adjusted_height = height;
    if kind == Some(LocomotorKind::Jumpjet) && !entity.on_bridge() {

        if let Some(terrain) = terrain {
            let cell = terrain.native_cell_identity(((raw.x / 256) as i16, (raw.y / 256) as i16));
            if terrain.native_cell_flags(cell) & 0x100 != 0 && !entity.is_falling_down() {
                let above_deck = crate::sim::movement::ground_pose::corrected_deck_z(terrain, cell)
                    .map_or_else(
                        || height.wrapping_sub(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS),
                        |deck| raw.z.wrapping_sub(deck),
                    );
                if above_deck >= 0 {
                    adjusted_height = above_deck;
                }
            }
        }
    }

    if !crate::sim::movement::air_movement::is_high_flying(entity, terrain, rules)
        || adjusted_height == 0
    {
        return DisplayLayer::GROUND;
    }
    let cruise_height = if kind == Some(LocomotorKind::Jumpjet) {
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.jumpjet_runtime())
            .expect("active Jumpjet owns its runtime")
            .params()
            .height()
    } else {

        rules.map_or(400, |(rules, _)| rules.general.display_cruise_height)
    };
    DisplayLayer::for_object(true, || adjusted_height, cruise_height)
}

fn entity_sort_key(
    entity: &GameEntity,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> i32 {
    let raw = position_world_coord(&entity.position);
    let (coord, adjust) = if entity.category() == EntityCategory::Structure {
        building_render_order_parts(
            raw,
            object.is_some_and(|object| object.turret_anim_is_voxel),
            object.is_some_and(|object| object.gate),
        )
    } else {
        (raw, 0)
    };
    coord.x.wrapping_add(coord.y).wrapping_add(adjust)
}

struct GroundSortView<'a> {
    entities: &'a crate::sim::entity_store::EntityStore,
    anims: &'a crate::sim::anim_class::AnimStore,
    particles: &'a crate::sim::particles::ParticleSystemStore,
    terrain: &'a std::collections::BTreeMap<u64, crate::sim::terrain_object::TerrainObjectState>,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a RuleSet>,
}

impl GroundSortView<'_> {

    fn key(&self, id: u64) -> Option<i32> {
        if let Some(entity) = self.entities.get(id) {

            let object = (entity.category() == EntityCategory::Structure)
                .then_some(self.rules)
                .flatten()
                .and_then(|rules| {
                    self.interner.object_type_in_category(
                        entity.type_ref(),
                        entity.category().into(),
                        rules,
                    )
                });
            return Some(entity_sort_key(entity, object));
        }
        if let Some(system) = self.particles.get(id) {

            return Some(system.coords().x.wrapping_add(system.coords().y));
        }
        if let Some(anim) = self.anims.get(id) {

            return Some(crate::sim::anim_class::anim_display_sort_key(
                anim,
                self.entities,
            ));
        }

        let coord = self.terrain.get(&id)?.world_coord();
        Some(coord.x.wrapping_add(coord.y))
    }
}

impl Simulation {

    pub(crate) fn submit_object_display(
        substrate: &mut ObjectSubstrate,
        id: u64,
        layer: DisplayLayer,
    ) {
        substrate.display.submit(id, Some(layer));
    }

    pub fn ground_draw_order(&self, rules: Option<&RuleSet>) -> Vec<u64> {
        ground_draw_order(
            &self.substrate.display,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            rules,
        )
    }
}

pub fn ground_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
) -> Vec<u64> {
    let mut order = Vec::with_capacity(display.members(DisplayLayer::GROUND).len());
    visit_layer_draws(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        DisplayLayer::GROUND,
        rules,
        &[],
        |id, _| order.push(id),
    );
    order
}

impl Simulation {

    pub fn display_draw_order(&self, rules: Option<&RuleSet>) -> Vec<(DisplayLayer, u64)> {
        display_draw_order(
            &self.substrate.display,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            rules,
        )
    }
}

pub fn display_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
) -> Vec<(DisplayLayer, u64)> {
    draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        false,
    )
}

#[cfg(test)]
pub fn picture_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
) -> Vec<(DisplayLayer, u64)> {
    draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        true,
    )
}

impl Simulation {

    pub fn visit_picture_draw_order(
        &self,
        rules: Option<&RuleSet>,
        visit: impl FnMut(DisplayLayer, u64, i32),
    ) {
        visit_picture_draw_order(
            &self.substrate.display,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            rules,
            visit,
        )
    }
}

pub fn visit_picture_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
    visit: impl FnMut(DisplayLayer, u64, i32),
) {
    visit_draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        true,
        visit,
    );
}

fn draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
    presentation: bool,
) -> Vec<(DisplayLayer, u64)> {
    let mut order = Vec::with_capacity(display.members(DisplayLayer::GROUND).len());
    visit_draw_order(
        display,
        entities,
        anims,
        particle_systems,
        interner,
        terrain_objects,
        rules,
        presentation,
        |layer, id, _| order.push((layer, id)),
    );
    order
}

fn visit_draw_order(
    display: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: Option<&RuleSet>,
    presentation: bool,
    mut visit: impl FnMut(DisplayLayer, u64, i32),
) {
    let mut unshared: [Vec<(u64, u64)>; 5] = Default::default();
    if presentation {
        for (&id, anim) in anims.presentation_iter() {
            if let Some(layer) = anim.presentation_layer()
                && !anims.local_delete_queued(id)
            {
                unshared[usize::from(layer.index())].push((anim.presentation_order(), id));
            }
        }

        for (id, system) in particle_systems.presented_systems() {
            unshared[usize::from(DisplayLayer::GROUND.index())]
                .push((system.presentation_order(), id));
            unshared[usize::from(DisplayLayer::AIR.index())].extend(
                system
                    .particles()
                    .iter()
                    .map(|particle| (particle.presentation_order(), particle.stable_id())),
            );
        }
    }
    for (index, unshared) in unshared.iter().enumerate() {
        let layer = DisplayLayer::from_index(index as u8).expect("native Display layer index");
        visit_layer_draws(
            display,
            entities,
            anims,
            particle_systems,
            interner,
            terrain_objects,
            layer,
            rules,
            unshared,
            |id, key| visit(layer, id, key),
        );
    }
}

fn visit_layer_draws(
    display_layers: &DisplayLayers,
    entities: &crate::sim::entity_store::EntityStore,
    anims: &crate::sim::anim_class::AnimStore,
    particle_systems: &crate::sim::particles::ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    layer: DisplayLayer,
    rules: Option<&RuleSet>,
    unshared: &[(u64, u64)],
    mut visit: impl FnMut(u64, i32),
) {
    let display = display_layers;
    let members = display.members(layer);
    let local: &[u64] = if layer == DisplayLayer::GROUND {
        display.local_ground()
    } else {
        &[]
    };

    if layer != DisplayLayer::GROUND && unshared.is_empty() {
        for &id in members {
            visit(id, 0);
        }
        return;
    }
    let view = GroundSortView {
        entities,
        anims,
        particles: particle_systems,
        terrain: terrain_objects.objects(),
        interner,
        rules,
    };
    let key = |id: u64| {
        if layer == DisplayLayer::GROUND {
            view.key(id).unwrap_or(i32::MIN)
        } else {
            0
        }
    };
    let mut keyed: Vec<(i32, u64, u64)> = members
        .iter()
        .chain(local)
        .map(|&id| (id, display.submission_order(id).unwrap_or(0)))
        .chain(unshared.iter().map(|&(place, id)| (id, place)))
        .map(|(id, place)| (key(id), place, id))
        .collect();

    keyed.sort_unstable();
    for (key, _, id) in keyed {
        visit(id, key);
    }
}

impl Simulation {
    pub(super) fn submit_entity_display(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let layer = entity_layer(
            entity,
            terrain.or(resolved_terrain.as_ref()),
            Some((rules, interner)),
        );
        Self::submit_object_display(substrate, id, layer);
    }
}

pub(crate) fn entity_display_layer(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<DisplayLayer> {
    entities
        .get(id)
        .map(|entity| entity_layer(entity, terrain, Some((rules, interner))))
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn resubmit_entity_display_for_test(&mut self, id: u64) {
        resubmit_entity_display_for_test(
            &mut self.substrate,
            &self.interner,
            &self.resolved_terrain,
            id,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn resubmit_entity_display_for_test(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
) {
    crate::sim::world::Simulation::submit_entity_display(
        interner,
        &mut *substrate,
        resolved_terrain,
        id,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
    );
}

impl Simulation {

    pub(super) fn complete_jumpjet_display_process(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        before: DisplayLayer,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.lifecycle.object_alive()
            && entity_layer(entity, resolved_terrain.as_ref(), Some((rules, interner))) != before
        {
            Self::submit_entity_display(interner, substrate, resolved_terrain, id, rules, None);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::util::fixed_math::SimFixed;

    #[test]
    fn building_rules_key_terms_feed_the_ground_draw_order() {

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=NORMAL\n1=TURRET\n2=GATE\n3=BOTH\n\
             [NORMAL]\nStrength=100\n[TURRET]\nStrength=100\nTurretAnimIsVoxel=yes\n\
             [GATE]\nStrength=100\nGate=yes\n\
             [BOTH]\nStrength=100\nTurretAnimIsVoxel=yes\nGate=yes\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        for (index, (name, expected)) in [
            ("NORMAL", 7680),
            ("TURRET", 7712),
            ("GATE", 7664),
            ("BOTH", 7696),
        ]
        .into_iter()
        .enumerate()
        {
            let id = index as u64 + 1;
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                20,
                13,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                sim.interner.intern(name),
                EntityCategory::Structure,
                0,
                5,
                false,
            );
            entity.position.set_sub_x_for_test(SimFixed::from_num(128));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            assert_eq!(
                entity_sort_key(&entity, rules.object(name)),
                expected,
                "{name}"
            );
            sim.substrate.entities.insert(entity);
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        assert_eq!(
            ground_draw_order(
                &sim.substrate.display,
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.substrate.particle_systems,
                &sim.interner,
                &sim.terrain_objects,
                Some(&rules)
            ),
            [3, 1, 4, 2]
        );
    }

    #[test]
    fn equal_ground_keys_keep_submission_order_after_a_swap_removal() {
        let mut sim = Simulation::new();
        for id in [1, 2, 3] {
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        sim.substrate.display.remove(1);
        assert_eq!(sim.substrate.display.members(DisplayLayer::GROUND), [3, 2]);

        assert_eq!(
            ground_draw_order(
                &sim.substrate.display,
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.substrate.particle_systems,
                &sim.interner,
                &sim.terrain_objects,
                None
            ),
            [2, 3]
        );
    }

}
