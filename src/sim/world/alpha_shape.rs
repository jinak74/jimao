use super::Simulation;
use super::substrate::ObjectKind;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::world_spawn::entity_object_type;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AlphaShape {

    object: u64,

    origin: [i32; 2],

    image: String,

    disabled: bool,

    #[serde(default)]
    anim_listener: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct AlphaShapes {
    shapes: VecDeque<AlphaShape>,
}

impl AlphaShapes {

    fn construct(
        &mut self,
        object: u64,
        origin: [i32; 2],
        image: &str,
        anim_listener: bool,
        ares: bool,
    ) {
        let earlier = if ares { self.take(object) } else { None };

        let image = earlier
            .map(|shape| shape.image)
            .filter(|earlier| earlier == image)
            .unwrap_or_else(|| image.to_owned());
        self.shapes.push_back(AlphaShape {
            object,
            origin,
            image,
            disabled: false,
            anim_listener,
        });
    }

    fn delete(&mut self, object: u64) {
        self.take(object);
    }

    fn take(&mut self, object: u64) -> Option<AlphaShape> {
        let index = self
            .shapes
            .iter()
            .position(|shape| shape.object == object)?;
        self.shapes.remove(index)
    }

    pub(super) fn pointer_expired(&mut self, expired_id: u64) {
        for shape in &mut self.shapes {
            if shape.object == expired_id {
                shape.disabled = true;
            }
        }
    }

    pub(super) fn anim_pointer_expired(&mut self, expired_id: u64) {
        for shape in &mut self.shapes {
            if shape.anim_listener && shape.object == expired_id {
                shape.disabled = true;
            }
        }
    }

    pub(super) fn anim_destroyed(&mut self, anim: u64) {
        self.shapes
            .retain(|shape| !(shape.anim_listener && shape.object == anim));
    }

    pub(super) fn purge_disabled(&mut self) {
        self.shapes.retain(|shape| !shape.disabled);
    }
}

struct AlphaSource<'r> {
    coord: [i32; 3],
    image: &'r str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlphaShapeDraw<'a> {
    pub origin: [i32; 2],
    pub image: &'a str,
    pub frame: u16,
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn alpha_shape_slots_for_test(&self) -> Vec<(u64, [i32; 2], &str, bool, bool)> {
        alpha_shape_slots_for_test(&self.alpha_shapes)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn alpha_shape_slots_for_test(
    alpha_shapes: &crate::sim::world::alpha_shape::AlphaShapes,
) -> Vec<(u64, [i32; 2], &str, bool, bool)> {
    alpha_shapes
        .shapes
        .iter()
        .map(|shape| {
            (
                shape.object,
                shape.origin,
                shape.image.as_str(),
                shape.disabled,
                shape.anim_listener,
            )
        })
        .collect()
}

fn alpha_source<'r>(
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    object: u64,
    kind: ObjectKind,
    rules: &'r RuleSet,
) -> Option<AlphaSource<'r>> {
    let named = |image: &'r str| (!image.is_empty()).then_some(image);
    let (image, coord) = match kind {
        ObjectKind::Entity => {
            let entity = entities.get(object)?;
            let image = named(&entity_object_type(interner, entity, rules)?.alpha_image)?;
            let coord = ground_pose::object_get_coords(entity, resolved_terrain);
            (image, [coord.x, coord.y, coord.z])
        }

        ObjectKind::Anim => {
            let anim = anims.get(object)?;
            let config = interner.anim_type_config_handle(anim.type_id(), rules)?;
            let image = named(&rules.art().anim_config(config).alpha_image)?;
            let coord = anim_absolute_coord(entities, anims, resolved_terrain, object)?;
            (image, [coord.x, coord.y, coord.z])
        }

        ObjectKind::Terrain => {
            let terrain = terrain_objects.get(object)?;
            let terrain_type =
                rules.terrain_object_type_case_insensitive(interner.resolve(terrain.type_ref()))?;
            let coord = terrain.world_coord();
            (
                named(&terrain_type.alpha_image)?,
                [coord.x, coord.y, coord.z],
            )
        }
        ObjectKind::Projectile => {
            let bullet = projectiles.get(object)?;
            let bullet_type =
                interner.projectile_type(bullet.payload().projectile_type()?, rules)?;
            let coord = bullet.position();
            (
                named(&bullet_type.alpha_image)?,
                [coord.x, coord.y, coord.z],
            )
        }
        ObjectKind::ParticleSystem => {
            let system = particle_systems.get(object)?;
            (
                named(&rules.particle_system_type(system.type_id()).alpha_image)?,
                system.coords().to_array(),
            )
        }
        ObjectKind::VoxelAnim => {
            let piece = voxel_anims.get(object)?;
            (
                named(&rules.find_voxel_anim_type(piece.type_id())?.alpha_image)?,
                piece.world_coord().to_array(),
            )
        }

        ObjectKind::Particle | ObjectKind::Spotlight | ObjectKind::Wave | ObjectKind::Smudge => {
            return None;
        }
    };
    Some(AlphaSource { coord, image })
}

impl Simulation {

    pub(crate) fn unlimbo_alpha_shape(&mut self, object: u64, kind: ObjectKind, rules: &RuleSet) {
        unlimbo_alpha_shape(
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            &self.projectiles,
            self.resolved_terrain.as_ref(),
            &mut self.alpha_shapes,
            object,
            kind,
            rules,
        )
    }
}

pub(crate) fn unlimbo_alpha_shape(
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut crate::sim::world::alpha_shape::AlphaShapes,
    object: u64,
    kind: ObjectKind,
    rules: &RuleSet,
) {
    if let Some(source) = alpha_source(
        entities,
        anims,
        voxel_anims,
        particle_systems,
        interner,
        terrain_objects,
        projectiles,
        terrain,
        object,
        kind,
        rules,
    ) {
        construct_unlimbo_alpha_shape(alpha_shapes, object, kind, source, rules);
    }
}

pub(crate) fn unlimbo_particle_alpha_shape(
    alpha_shapes: &mut crate::sim::world::alpha_shape::AlphaShapes,
    particle: &crate::sim::particles::Particle,
    rules: &RuleSet,
) {
    let image = rules.particle_type(particle.type_id()).alpha_image.as_str();
    if image.is_empty() {
        return;
    }
    let source = AlphaSource {
        coord: particle.coords().to_array(),
        image,
    };
    construct_unlimbo_alpha_shape(
        alpha_shapes,
        particle.stable_id(),
        ObjectKind::Particle,
        source,
        rules,
    );
}

fn construct_unlimbo_alpha_shape(
    alpha_shapes: &mut crate::sim::world::alpha_shape::AlphaShapes,
    object: u64,
    kind: ObjectKind,
    source: AlphaSource<'_>,
    rules: &RuleSet,
) {

    if source.coord == [0, 0, 0] {
        return;
    }
    let Some(image) = rules.alpha_image(source.image) else {
        return;
    };
    let [x, y] = crate::sim::world::Simulation::alpha_screen(source.coord);
    let [width, height] = image.canvas();
    alpha_shapes.construct(
        object,
        [x - width / 2, y - height / 2],
        source.image,
        rules.ares() && kind == ObjectKind::Anim,
        rules.ares(),
    );
}

impl Simulation {

    fn alpha_screen([x, y, z]: [i32; 3]) -> [i32; 2] {
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
        [x as i32, y as i32]
    }
}

pub(crate) fn delete_alpha_shape(
    alpha_shapes: &mut crate::sim::world::alpha_shape::AlphaShapes,
    object: u64,
    rules: &RuleSet,
) {
    if rules.ares() {
        alpha_shapes.delete(object);
    }
}

pub(crate) fn delete_anim_alpha_shape(
    alpha_shapes: &mut crate::sim::world::alpha_shape::AlphaShapes,
    anim: u64,
) {
    alpha_shapes.anim_destroyed(anim);
}

impl Simulation {

    pub(crate) fn update_alpha_shape(&mut self, object: u64, kind: ObjectKind, rules: &RuleSet) {
        update_alpha_shape(
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            &self.projectiles,
            self.resolved_terrain.as_ref(),
            &self.power_states,
            &mut self.alpha_shapes,
            self.session.binary_frame(),
            object,
            kind,
            rules,
        )
    }
}

pub(crate) fn update_alpha_shape(
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    alpha_shapes: &mut crate::sim::world::alpha_shape::AlphaShapes,
    binary_frame: u32,
    object: u64,
    kind: ObjectKind,
    rules: &RuleSet,
) {
    let Some(source) = alpha_source(
        entities,
        anims,
        voxel_anims,
        particle_systems,
        interner,
        terrain_objects,
        projectiles,
        terrain,
        object,
        kind,
        rules,
    ) else {
        return;
    };
    let Some(image) = rules.alpha_image(source.image) else {
        return;
    };
    if alpha_shape_withheld(
        entities,
        interner,
        terrain,
        power_states,
        binary_frame,
        object,
        kind,
        rules,
    ) {
        alpha_shapes.delete(object);
        return;
    }
    if binary_frame % 2 == 0 {
        return;
    }
    let [x, y] = crate::sim::world::Simulation::alpha_screen(source.coord);
    let [width, height] = image.canvas();
    alpha_shapes.construct(
        object,
        [x - (width + 1) / 2, y - (height + 1) / 2],
        source.image,
        kind == ObjectKind::Anim,
        true,
    );
}

fn alpha_shape_withheld(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    object: u64,
    kind: ObjectKind,
    rules: &RuleSet,
) -> bool {
    if kind != ObjectKind::Entity {
        return false;
    }
    let Some(entity) = entities.get(object) else {
        return false;
    };
    if entity.in_limbo()
        || entity.deactivated.is_offline()
        || entity.cloak().is_some_and(|cloak| cloak.state() == 2)
        || crate::sim::movement::air_movement::current_fly_height(entity, terrain) < -10
    {
        return true;
    }
    let disguised_as_terrain = matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && entity
        .seldom
        .disguise
        .as_ref()
        .filter(|disguise| disguise.is_disguised())
        .and_then(|disguise| disguise.type_id())
        .is_some_and(|disguise| {
            rules
                .terrain_object_type_case_insensitive(interner.resolve(disguise))
                .is_some()
        });
    disguised_as_terrain
        || (entity.category() == EntityCategory::Structure
            && entity.mission.effective().raw() != 0x12
            && building_operational_state(
                entities,
                interner,
                power_states,
                binary_frame,
                object,
                rules,
            ) == Some(false))
}

impl Simulation {

    pub fn alpha_shape_draws<'a>(
        &'a self,
        rules: &'a RuleSet,
    ) -> impl Iterator<Item = AlphaShapeDraw<'a>> + 'a {
        alpha_shape_draws(
            &self.substrate.entities,
            &self.interner,
            &self.alpha_shapes,
            self.session.binary_frame(),
            rules,
        )
    }
}

pub fn alpha_shape_draws<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    alpha_shapes: &'a crate::sim::world::alpha_shape::AlphaShapes,
    binary_frame: u32,
    rules: &'a RuleSet,
) -> impl Iterator<Item = AlphaShapeDraw<'a>> + 'a {
    let ares = rules.ares();
    let frame = binary_frame;
    alpha_shapes.shapes.iter().filter_map(move |shape| {
        let mut draw = AlphaShapeDraw {
            origin: shape.origin,
            image: &shape.image,
            frame: 0,
        };
        if !ares {
            return Some(draw);
        }
        if shape.disabled {
            return None;
        }
        if let Some(techno) = entities.get(shape.object) {
            let object = entity_object_type(interner, techno, rules);
            let cloaking_stages = object.map_or(rules.general.cloaking_stages, |object| {
                object.cloaking_stages(rules.general.cloaking_stages)
            });
            let invisible = object.is_some_and(|object| {
                object.invisible
                    || (techno.category() == EntityCategory::Structure && object.invisible_in_game)
            });

            let character = techno.visual_character(
                cloaking_stages,
                invisible,
                techno.seldom.discovery.owned_by_current_house(),
                crate::sim::cloak_disguise::VisualCharacterQuery::sensor(true, false, false),
            );
            let disguised = techno
                .seldom
                .disguise
                .as_ref()
                .is_some_and(|disguise| disguise.is_disguised());
            if character != 0 || disguised {
                return None;
            }

            draw.frame = rules.alpha_image(&shape.image).map_or(0, |image| {
                image.facing_frame(techno.body_facing_current_ares(frame))
            });
        }
        Some(draw)
    })
}

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "alpha_shape_tests.rs"]
mod tests;
