use super::*;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::combat::destruction_effects::emit_debris_anim;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::dispatch_unit_lost_events;
use crate::sim::world::emit_debris_voxel;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::house_is_human_player;

pub(crate) fn death_announcement_event(
    obj: &crate::rules::object_type::ObjectType,
    type_id: InternedId,
    category: EntityCategory,
    rx: u16,
    ry: u16,
    owner: InternedId,
    ares: bool,
) -> Option<UnitLostEvent> {
    if category == EntityCategory::Structure || obj.spawned {
        return None;
    }
    if ares {
        if obj.dont_score || obj.insignificant {
            return None;
        }
        Some(UnitLostEvent {
            rx,
            ry,
            owner,
            type_id,
            ares: Some(AresUnitLost {
                eva: obj
                    .unit_lost_eva()
                    .unwrap_or(Some("EVA_UnitLost"))?
                    .to_owned(),
                radar_event: true,
            }),
        })
    } else {
        Some(UnitLostEvent {
            rx,
            ry,
            owner,
            type_id,
            ares: None,
        })
    }
}

pub(crate) fn ares_building_lost_event(
    obj: &crate::rules::object_type::ObjectType,
    type_id: InternedId,
    rx: u16,
    ry: u16,
    owner: InternedId,
) -> Option<UnitLostEvent> {
    if obj.dont_score || obj.insignificant {
        return None;
    }
    Some(UnitLostEvent {
        rx,
        ry,
        owner,
        type_id,
        ares: Some(AresUnitLost {
            eva: obj.unit_lost_eva().flatten()?.to_owned(),
            radar_event: false,
        }),
    })
}

pub(crate) fn building_death_announcement(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    has_killer: bool,
    unit_lost_suppressed: bool,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if rules.ares_form()
        && !unit_lost_suppressed
        && let Some(entity) = entities.get(id)
        && let Some(object) = interner.object_type(entity.type_ref(), rules)
        && let Some(event) = ares_building_lost_event(
            object,
            entity.type_ref(),
            entity.position.rx(),
            entity.position.ry(),
            entity.owner(),
        )
    {
        dispatch_unit_lost_events(&mut *interner, session, &mut *sounds, houses, &[event]);
    }
    if !has_killer {
        return;
    }
    if let Some(entity) = entities.get(id)
        && house_is_human_player(session, houses, entity.owner())
        && let Ok(coord) = navigation_target_coordinate(
            entities,
            voxel_anims,
            &*interner,
            terrain_objects,
            terrain,
            crate::sim::components::NavTargetRef::Object { id },
            None,
            rules,
        )
    {
        trigger_effects.emit_all([
            crate::sim::trigger_runtime::TriggerEffect::RecentEventCell {
                cell: ((coord.x / 256) as i16, (coord.y / 256) as i16),
            },
        ]);
    }
}

fn death_weapon_ftol_product_i32_f32(value: i32, multiplier: f32) -> Option<i32> {
    let multiplier = X87Chop53::load_f32(NativeF32Bits::from_bits(multiplier.to_bits())).ok()?;
    let product = X87Chop53::mul(X87Chop53::load_i32(value), multiplier);
    i32::try_from(X87Chop53::ftol_i64(product).ok()?).ok()
}

fn death_weapon_half_strength(strength: i32) -> Option<i32> {
    let half = X87Chop53::load_f64(NativeF64Bits::HALF).ok()?;
    let product = X87Chop53::mul(X87Chop53::load_i32(strength), half);
    i32::try_from(X87Chop53::ftol_i64(product).ok()?).ok()
}

pub(crate) fn death_arm_explodes(
    obj: &ObjectType,
    veterancy: u16,
    numbered_weapon: Option<&WeaponType>,
) -> bool {
    obj.explodes
        || super::veterancy::has_weapon_ability(
            super::veterancy::rank_from_u16(veterancy),
            obj,
            crate::rules::object_type::Ability::Explodes,
        )
        || numbered_weapon.is_some_and(|weapon| weapon.suicide)
}

pub(super) fn fire_death_weapon_payload<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    current_weapon: Option<&'r WeaponType>,
    interner: &mut StringInterner,
) -> Option<DeathWeaponPayload<'r>> {

    let chosen = obj
        .death_weapon
        .as_deref()
        .and_then(|weapon_id| rules.weapon(weapon_id))
        .or(current_weapon);
    if let Some(weapon) = chosen {
        return death_weapon_payload_of(weapon, obj, interner);
    }
    let fallback = rules
        .combat_damage
        .death_weapon
        .as_deref()
        .and_then(|weapon_id| rules.weapon(weapon_id))?;
    let warhead = interner.intern(fallback.warhead.as_ref()?);
    let weapon_ref = interner.intern(&fallback.id);
    Some(DeathWeaponPayload {
        damage: death_weapon_half_strength(obj.strength)?,
        warhead,
        weapon_ref,
        weapon: fallback,
    })
}

fn death_weapon_payload_of<'r>(
    weapon: &'r WeaponType,
    obj: &ObjectType,
    interner: &mut StringInterner,
) -> Option<DeathWeaponPayload<'r>> {
    let damage =
        death_weapon_ftol_product_i32_f32(weapon.damage, obj.death_weapon_damage_modifier)?;
    let warhead = interner.intern(weapon.warhead.as_ref()?);
    let weapon_ref = interner.intern(&weapon.id);
    Some(DeathWeaponPayload {
        damage,
        warhead,
        weapon_ref,
        weapon,
    })
}

pub(super) struct DeathWeaponPayload<'r> {
    pub(super) damage: i32,
    pub(super) warhead: InternedId,
    pub(super) weapon_ref: InternedId,
    pub(super) weapon: &'r WeaponType,
}

pub(crate) fn death_weapon_detonation(
    interner: &mut StringInterner,
    substrate: &ObjectSubstrate,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<ProjectileDetonation> {
    let entity = substrate.entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let current_weapon =
        combat_weapon::current_weapon(entity, object, &substrate.entities, rules, interner);
    let impact =
        crate::sim::movement::ground_pose::object_get_coords(entity, resolved_terrain.as_ref());
    let DeathWeaponPayload {
        damage,
        warhead,
        weapon_ref,
        weapon,
    } = fire_death_weapon_payload(rules, object, current_weapon, interner)?;
    Some(ProjectileDetonation {
        projectile_id: id,
        source_id: id,
        target: ProjectileTarget::Entity(id),
        impact: ProjectileCoord::new(impact.x, impact.y, impact.z),
        payload: ProjectilePayload::new(
            damage,
            warhead,
            weapon.projectile.as_deref().map(|id| interner.intern(id)),
            weapon.bright,
        )
        .with_installed_weapon(Some(weapon_ref)),
        reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalLifecycleStage {

    MaintainDamageSmoke {
        state: damage::DamageState,
    },

    BeforeBuildingDestruction,
    AfterDeathEffects,
}

pub(super) fn throw_debris_for_death(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    object_type: &ObjectType,
    rules: &RuleSet,
    owner: InternedId,
    origin: glam::IVec3,
    voxel_debris: &mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    explosion_effects: &mut Vec<ExplosionEffect>,
) {
    use crate::sim::voxel_anim::{DebrisTypeData, throw_death_debris};

    if object_type.max_debris <= 0 {
        return;
    }
    let debris_types = rules.object_debris_types(object_type);
    let data = DebrisTypeData {
        max_debris: object_type.max_debris,
        min_debris: object_type.min_debris,
        debris_types: &debris_types,
        debris_maximums: &object_type.debris_maximums,
        debris_anim_count: object_type.debris_anims.len(),
        metallic_debris_count: rules.general.metallic_debris.len(),
    };

    let anim_coord = crate::sim::anim_class::AnimWorldCoord {
        x: origin.x,
        y: origin.y,
        z: origin.z.wrapping_add(0x14),
    };
    let mut host = DeathDebrisWorldHost {
        object_placement_scope_depth,
        substrate: &mut *substrate,
        interner: &mut *interner,
        terrain_objects: &mut *terrain_objects,
        ore_growth_config,
        ore_growth_state: &mut *ore_growth_state,
        session,
        rng: &mut *rng,
        native_unique_ids_slot: &mut *native_unique_ids_slot,
        lifecycle_test_events: &mut *lifecycle_test_events,
        receiver_fixture,
        sounds: &mut *sounds,
        projectiles: &mut *projectiles,
        waves: &mut *waves,
        houses: &mut *houses,
        effect_anims,
        resolved_terrain: &mut *resolved_terrain,
        shared_cell_dummy,
        overlay_grid: &mut *overlay_grid,
        smudge_grid_slot: &mut *smudge_grid_slot,
        dirty_cells: &mut *dirty_cells,
        alpha_shapes: &mut *alpha_shapes,
        object_type,
        rules,
        anim_coord,
        voxel_origin: origin,
        voxel_debris,
        explosion_effects,
    };
    if let Err(error) = throw_death_debris(&data, Some(owner), &mut host) {

        log::debug!("death debris stopped outside verified numeric domain: {error}");
    }
}

struct DeathDebrisWorldHost<'w, 'r> {
    object_placement_scope_depth: u32,
    substrate: &'w mut ObjectSubstrate,
    interner: &'w mut crate::sim::intern::StringInterner,
    terrain_objects: &'w mut TerrainObjectStore,
    ore_growth_config: &'w OreGrowthConfig,
    ore_growth_state: &'w mut OreGrowthState,
    session: &'w ScenarioSession,
    rng: &'w mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &'w mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &'w mut LifecycleTestEvents,
    receiver_fixture: &'w ReceiverFixture,
    sounds: &'w mut FrameChannel<SimSoundEvent>,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    houses: &'w mut Houses,
    effect_anims: &'w EffectAnims,
    resolved_terrain: &'w mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    overlay_grid: &'w mut Option<OverlayGrid>,
    smudge_grid_slot: &'w mut Option<SmudgeGrid>,
    dirty_cells: &'w mut DirtyCells,
    alpha_shapes: &'w mut AlphaShapes,
    object_type: &'r ObjectType,
    rules: &'r RuleSet,
    anim_coord: crate::sim::anim_class::AnimWorldCoord,
    voxel_origin: glam::IVec3,
    voxel_debris: &'w mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    explosion_effects: &'w mut Vec<ExplosionEffect>,
}

impl<'r> DeathDebrisWorldHost<'_, 'r> {
    fn debris_name(
        &self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Option<&'r str> {
        use crate::sim::voxel_anim::ShpDebrisSource;
        match source {
            ShpDebrisSource::TypeDebrisAnims => self.object_type.debris_anims.get(index),
            ShpDebrisSource::RulesMetallicDebris => self.rules.general.metallic_debris.get(index),
        }
        .map(String::as_str)
    }
}

impl crate::sim::voxel_anim::ShpDebrisHost for DeathDebrisWorldHost<'_, '_> {
    fn rng(&mut self) -> &mut SimRng {
        &mut *self.rng
    }

    fn construct_anim(
        &mut self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let name = self.debris_name(source, index);
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            name,
            self.anim_coord,
            self.explosion_effects,
        )
    }
}

impl crate::sim::voxel_anim::VoxelDebrisHost for DeathDebrisWorldHost<'_, '_> {
    fn voxel_origin(&self) -> glam::IVec3 {
        self.voxel_origin
    }

    fn construct_voxel(
        &mut self,
        type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: glam::IVec3,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let admit_inline = world_receiver::callbacks_enabled(self.receiver_fixture);
        emit_debris_voxel(
            &mut *self.substrate,
            &*self.interner,
            &mut *self.terrain_objects,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.projectiles,
            &mut *self.waves,
            &*self.resolved_terrain,
            self.smudge_grid_slot.as_ref(),
            &mut *self.alpha_shapes,
            type_id,
            self.rules.voxel_anim_type(type_id),
            owner_house,
            origin,
            admit_inline,
            self.voxel_debris,
            self.rules,
        )
    }
}

pub(crate) fn select_death_sound<'a>(
    choices: &'a [String],
    main_rng: &mut crate::sim::rng::SimRng,
) -> Option<&'a str> {
    if choices.is_empty() {
        None
    } else {
        Some(&choices[(main_rng.next_u32() % choices.len() as u32) as usize])
    }
}

pub(super) enum ConcreteDeathSmudgePlan {
    Infantry(crate::sim::world::InfantryDeathPostlude),
    Building,
}

#[cfg(test)]
#[test]
fn ares_unit_lost_lines_follow_eva_lost_and_the_score_gate() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::sound_ini::EvaRegistry;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n1=E2\n2=E3\n[BuildingTypes]\n0=POWR\n1=PILL\n\
         [E1]\nStrength=1\n[E2]\nStrength=1\nDontScore=yes\n[E3]\nStrength=1\nEVA.Lost=none\n\
         [POWR]\nStrength=1\n[PILL]\nStrength=1\nEVA.Lost=EVA_StructureSold\n",
    );
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    let eva = EvaRegistry::from_ini(&IniFile::from_str(
        "[DialogList]\n0=EVA_UnitLost\n1=EVA_StructureSold\n\
         [EVA_UnitLost]\nAllied=LOST\n[EVA_StructureSold]\nAllied=SOLD\n",
    ));
    rules.bind_type_eva_references(&ini, &eva);
    let owner = InternedId::from_index(1);
    let type_id = InternedId::from_index(2);
    let object = |name: &str| rules.object(name).unwrap();

    let line = |event: UnitLostEvent| {
        let ares = event.ares.expect("an Ares event carries its line");
        (ares.eva, ares.radar_event)
    };
    let foot = |name: &str| {
        death_announcement_event(
            object(name),
            type_id,
            EntityCategory::Infantry,
            3,
            4,
            owner,
            rules.ares_form(),
        )
        .map(line)
    };
    assert_eq!(foot("E1"), Some(("EVA_UnitLost".to_owned(), true)));
    assert_eq!(foot("E2"), None);
    assert_eq!(foot("E3"), None);
    let building =
        |name: &str| ares_building_lost_event(object(name), type_id, 3, 4, owner).map(line);
    assert_eq!(building("POWR"), None);
    assert_eq!(
        building("PILL"),
        Some(("EVA_StructureSold".to_owned(), false))
    );
}
