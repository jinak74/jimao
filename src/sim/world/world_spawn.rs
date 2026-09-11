mod authored_health;
mod construction;
mod wall_unlimbo;
pub(in crate::sim) use construction::TypeProjectionWrite;
pub(crate) use construction::{CrushableFacts, MoverFacts, TypeFacts};

use crate::sim::house_tracking::HouseTracking;
use crate::sim::world::FrameEffects;
use std::collections::BTreeMap;
use std::fmt;

use super::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, SimSoundEvent, Simulation,
};
use crate::map::entities::{EntityCategory, MapEntity};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::{Ability, ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::base_plan::pack_base_plan_cell;
use crate::sim::base_plan_generation::{preflight_recalc, recalc_base_plan};
use crate::sim::bomb::transfer_ivan_bomb;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::Health;
use crate::sim::combat::TargetKind;
use crate::sim::combat::veterancy::{has_weapon_ability, rank_from_u16};
use crate::sim::deploy::can_deploy_slash_unload;
use crate::sim::entity_store::EntityStore;
use crate::sim::factory_owners::transfer_factory_country;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::copy_ares_emp_to_undeployed;
use crate::sim::game_entity::{GameEntity, GeneratedTechnoInit, TechnoConstructorInit};
use crate::sim::house_diplomacy::HouseAlliances;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::begin_phobos_map_objects;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::finish_phobos_map_objects;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::production;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::vision::FogState;
use crate::sim::vision::MAX_SIGHT_RANGE;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::follow_ups::has_world_follow_ups;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::object_entry::aircraft_can_enter_cell;
use crate::sim::world::object_entry::foot_can_enter;
use crate::sim::world::planning::initialize_planning_token;
use crate::sim::world::sim_combat_commit::terrain_cell_level;
use crate::sim::world::sim_frame_upkeep::move_unit_voice;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::spotlight::set_spotlight_behavior;
use crate::sim::world::world_spawn::construction::construct_resolved_runtime_techno;
use crate::sim::world::world_spawn::construction::construct_runtime_techno;
use crate::util::fixed_math::SimFixed;
pub(crate) use construction::entity_object_type;
pub(crate) use construction::is_evacuation_civilian;

#[derive(Clone, Copy)]
enum MapEntityOwner {
    Registered(InternedId),
    UnregisteredDiagnostic,
}

#[derive(Debug, Clone, Default)]
pub struct GeneratedTechnoInitTable {
    entries: BTreeMap<usize, GeneratedTechnoInit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneratedTechnoInitError {
    TraceOrdinalMismatch {
        expected: usize,
        found: usize,
    },
    DuplicateEntityIndex(usize),
    MissingEntityIndex(usize),
    UnexpectedEntityIndex(usize),
    IdentityMismatch {
        entity_index: usize,
        expected_type: String,
        found_type: String,
        expected_cell: (u16, u16),
        found_cell: (u16, u16),
    },
    UnresolvableEntity {
        entity_index: usize,
        techno_type: String,
        owner: String,
    },
}

impl fmt::Display for GeneratedTechnoInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TraceOrdinalMismatch { expected, found } => write!(
                f,
                "generated construction trace expected ordinal {expected}, found {found}"
            ),
            Self::DuplicateEntityIndex(index) => {
                write!(
                    f,
                    "duplicate generated Techno binding for entity index {index}"
                )
            }
            Self::MissingEntityIndex(index) => {
                write!(
                    f,
                    "missing generated Techno binding for entity index {index}"
                )
            }
            Self::UnexpectedEntityIndex(index) => {
                write!(
                    f,
                    "unexpected generated Techno binding for entity index {index}"
                )
            }
            Self::IdentityMismatch {
                entity_index,
                expected_type,
                found_type,
                expected_cell,
                found_cell,
            } => write!(
                f,
                "generated Techno binding {entity_index} expected {expected_type} at {expected_cell:?}, found {found_type} at {found_cell:?}"
            ),
            Self::UnresolvableEntity {
                entity_index,
                techno_type,
                owner,
            } => write!(
                f,
                "generated Techno {entity_index} cannot resolve type {techno_type} or owner {owner}"
            ),
        }
    }
}

impl std::error::Error for GeneratedTechnoInitError {}

impl GeneratedTechnoInitTable {
    pub(crate) fn try_new(
        entries: impl IntoIterator<Item = GeneratedTechnoInit>,
    ) -> Result<Self, GeneratedTechnoInitError> {
        let mut by_index = BTreeMap::new();
        for entry in entries {
            let index = entry.entity_index;
            if by_index.insert(index, entry).is_some() {
                return Err(GeneratedTechnoInitError::DuplicateEntityIndex(index));
            }
        }
        Ok(Self { entries: by_index })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entry(&self, entity_index: usize) -> Option<&GeneratedTechnoInit> {
        self.entries.get(&entity_index)
    }

    fn validate<'a>(
        &'a self,
        entities: &[MapEntity],
    ) -> Result<Vec<&'a GeneratedTechnoInit>, GeneratedTechnoInitError> {
        if let Some((&index, _)) = self
            .entries
            .iter()
            .find(|(index, _)| **index >= entities.len())
        {
            return Err(GeneratedTechnoInitError::UnexpectedEntityIndex(index));
        }
        let mut ordered = Vec::with_capacity(entities.len());
        for (entity_index, entity) in entities.iter().enumerate() {
            let init = self
                .entries
                .get(&entity_index)
                .ok_or(GeneratedTechnoInitError::MissingEntityIndex(entity_index))?;
            if !init.techno_type.eq_ignore_ascii_case(&entity.type_id)
                || init.cell != (entity.cell_x, entity.cell_y)
            {
                return Err(GeneratedTechnoInitError::IdentityMismatch {
                    entity_index,
                    expected_type: init.techno_type.clone(),
                    found_type: entity.type_id.clone(),
                    expected_cell: init.cell,
                    found_cell: (entity.cell_x, entity.cell_y),
                });
            }
            ordered.push(init);
        }
        Ok(ordered)
    }
}

impl Simulation {

    #[doc(hidden)]
    pub fn insert_synthetic_techno_for_diagnostics(
        &mut self,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
    ) -> u64 {
        insert_synthetic_techno_for_diagnostics(
            &mut self.substrate,
            &mut self.scenario_rng,
            self.session.binary_frame(),
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
        )
    }
}

#[doc(hidden)]
pub fn insert_synthetic_techno_for_diagnostics(
    substrate: &mut ObjectSubstrate,
    rng: &mut crate::sim::rng::SimRng,
    binary_frame: u32,
    rx: u16,
    ry: u16,
    z: u8,
    facing: u8,
    owner: InternedId,
    health: Health,
    type_ref: InternedId,
    category: EntityCategory,
    veterancy: u16,
    vision_range: u16,
    is_voxel: bool,
) -> u64 {
    let stable_id = substrate.allocate_stable_id();
    let techno_ctor_random_word =
        resolve_techno_constructor_word(&mut *rng, TechnoConstructorInit::FreshScenario, None)
            .expect("fresh Techno constructor initialization cannot fail");
    let entity = GameEntity::new_at_frame_from_constructor_word(
        stable_id,

        0,
        rx,
        ry,
        z,
        facing,
        owner,
        health,
        type_ref,
        category,
        veterancy,
        vision_range,
        is_voxel,
        binary_frame,
        techno_ctor_random_word,
    );
    substrate.entities.insert(entity);
    stable_id
}

impl Simulation {

    #[doc(hidden)]
    #[cfg(feature = "telemetry")]
    pub fn place_synthetic_for_diagnostics(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
    ) -> bool {
        place_synthetic_for_diagnostics(&mut self.substrate.entities, stable_id, coord)
    }
}

#[doc(hidden)]
#[cfg(feature = "telemetry")]
pub fn place_synthetic_for_diagnostics(
    entities: &mut EntityStore,
    stable_id: u64,
    coord: crate::sim::components::DriveCoord,
) -> bool {
    let Some(entity) = entities.get_mut(stable_id) else {
        return false;
    };
    if entity.seldom.in_logic_vector.is_member() {
        return false;
    }
    entity.position.put_location(coord);
    true
}

fn resolve_techno_constructor_word(
    rng: &mut crate::sim::rng::SimRng,
    init: TechnoConstructorInit,
    expected_generated_identity: Option<(usize, &str, (u16, u16))>,
) -> Result<u16, GeneratedTechnoInitError> {
    match init {
        TechnoConstructorInit::FreshScenario => Ok((rng.next_u32() & 0xFFFF) as u16),
        TechnoConstructorInit::PreconsumedGenerated(generated) => {
            let Some((entity_index, techno_type, cell)) = expected_generated_identity else {
                return Err(GeneratedTechnoInitError::UnexpectedEntityIndex(
                    generated.entity_index,
                ));
            };
            if generated.entity_index != entity_index
                || !generated.techno_type.eq_ignore_ascii_case(techno_type)
                || generated.cell != cell
            {
                return Err(GeneratedTechnoInitError::IdentityMismatch {
                    entity_index,
                    expected_type: generated.techno_type,
                    found_type: techno_type.to_string(),
                    expected_cell: generated.cell,
                    found_cell: cell,
                });
            }
            Ok(generated.techno_ctor_random_word)
        }
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_from_map(&mut self, entities: &[MapEntity], rules: Option<&RuleSet>) -> u32 {
        self.spawn_from_map_with_resolved(entities, rules, None)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_from_map_with_resolved(
        &mut self,
        entities: &[MapEntity],
        rules: Option<&RuleSet>,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
    ) -> u32 {
        self.spawn_from_map_with_resolved_and_overlay_registry(
            entities,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            resolved_terrain,
            None,
        )
    }

    pub(crate) fn spawn_from_map_with_resolved_and_overlay_registry(
        &mut self,
        entities: &[MapEntity],
        rules: &RuleSet,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> u32 {
        self.spawn_from_map_with_constructor_inits(
            entities,
            rules,
            resolved_terrain,
            overlay_registry,
            None,
        )
        .expect("fresh fixed-map Techno constructor initialization cannot fail")
    }

    pub(crate) fn spawn_generated_from_map_with_resolved(
        &mut self,
        entities: &[MapEntity],
        rules: &RuleSet,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        constructor_inits: &GeneratedTechnoInitTable,
    ) -> Result<u32, GeneratedTechnoInitError> {
        self.spawn_from_map_with_constructor_inits(
            entities,
            rules,
            resolved_terrain,
            Some(rules.overlay_registry()),
            Some(constructor_inits),
        )
    }

    fn spawn_from_map_with_constructor_inits(
        &mut self,
        entities: &[MapEntity],
        rules: &RuleSet,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        constructor_inits: Option<&GeneratedTechnoInitTable>,
    ) -> Result<u32, GeneratedTechnoInitError> {
        let generated_inits = constructor_inits
            .map(|table| table.validate(entities))
            .transpose()?;

        let authored_names = generated_inits.is_none()
            && self
                .houses
                .values()
                .any(|house| house.native_scenario_name().is_some());

        if generated_inits.is_some() {
            for (entity_index, entity) in entities.iter().enumerate() {
                if map_entity_owner_before_constructor(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    entity,
                    rules,
                    true,
                    authored_names,
                )
                .is_none()
                {
                    return Err(GeneratedTechnoInitError::UnresolvableEntity {
                        entity_index,
                        techno_type: entity.type_id.clone(),
                        owner: entity.owner.clone(),
                    });
                }
            }
        }

        #[cfg(feature = "phobos")]
        begin_phobos_map_objects(&mut self.substrate.phobos_limbo_control, &mut self.houses);
        let result = self.with_object_placement_scope(|sim| {
            let mut count: u32 = 0;
            let mut follows = Vec::new();
            let mut unit_reader_finished = false;

            let mut upgrade_slots: [Option<String>; 3] = Default::default();

            for (entity_index, map_ent) in entities.iter().enumerate() {

                if generated_inits.is_none()
                    && !unit_reader_finished
                    && map_ent.category != EntityCategory::Unit
                {
                    link_authored_unit_followers(&mut sim.substrate.entities, &follows);
                    unit_reader_finished = true;
                }
                let Some(owner) = map_entity_owner_before_constructor(&sim.interner, &sim.session, &sim.houses,
                    map_ent,
                    rules,
                    generated_inits.is_some(),
                    authored_names,
                ) else {
                    log::warn!(
                        "Skipping map Techno {} owned by {} before constructor resolution",
                        map_ent.type_id,
                        map_ent.owner
                    );
                    continue;
                };

                if map_ent.category == EntityCategory::Structure {
                    for (slot, token) in upgrade_slots
                        .iter_mut()
                        .zip(&map_ent.structure_columns.upgrade_tokens)
                    {
                        let Some(token) = token.as_deref() else {
                            continue;
                        };
                        *slot = rules
                            .object(token)
                            .is_some_and(|object| object.category == ObjectCategory::Building)
                            .then(|| token.to_owned());
                    }
                }

                let unit_high = map_ent.category == EntityCategory::Unit && map_ent.high;
                let authored_terrain = resolved_terrain.or(sim.resolved_terrain.as_ref());
                let corrected_deck = if map_ent.high
                    && matches!(map_ent.category, EntityCategory::Unit | EntityCategory::Infantry)
                {
                    authored_terrain.and_then(|terrain| {
                        terrain.corrected_high_bridge_deck_level((map_ent.cell_x, map_ent.cell_y))
                    })
                } else {
                    None
                };
                let bridge_spawn = if unit_high {
                    Some(corrected_deck.map_or_else(
                        || {
                            authored_terrain
                                .and_then(|terrain| terrain.cell(map_ent.cell_x, map_ent.cell_y))
                                .map_or(0, |cell| cell.level)
                                .wrapping_add(4)
                        },
                        |deck| deck as u8,
                    ))
                } else if map_ent.high {
                    let bridge_terrain = if corrected_deck.is_some() {
                        authored_terrain
                    } else {
                        resolved_terrain
                    };
                    bridge_terrain
                        .and_then(|terrain| terrain.cell(map_ent.cell_x, map_ent.cell_y))
                        .filter(|cell| cell.bridge_walkable)
                        .map(|cell| corrected_deck.map_or(cell.bridge_deck_level, |deck| deck as u8))
                } else {
                    None
                };
                if map_ent.high && bridge_spawn.is_none() {
                    log::warn!(
                        "Map entity {} at ({},{}) requested HIGH spawn but no bridge deck was resolved; falling back to ground",
                        map_ent.type_id,
                        map_ent.cell_x,
                        map_ent.cell_y
                    );
                }
                let z: u8 = bridge_spawn.unwrap_or_else(|| {
                    resolved_terrain
                        .or(sim.resolved_terrain.as_ref())
                        .and_then(|terrain| terrain.cell(map_ent.cell_x, map_ent.cell_y))
                        .map_or(0, |cell| cell.level)
                });

                let strength = authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules)
                    .expect("resolved map type")
                    .strength;
                let health = Health::new(strength);

                let uses_voxel_default: bool = match map_ent.category {
                    EntityCategory::Unit | EntityCategory::Aircraft => true,
                    EntityCategory::Infantry | EntityCategory::Structure => false,
                };
                let uses_voxel: bool = {
                        authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules)
                            .map(|object| GameEntity::object_uses_voxel(&map_ent.type_id, object, rules))
                    }
                    .unwrap_or(uses_voxel_default);

                let sight_range = authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules)
                    .map(|obj| (obj.sight.max(0) as u16).min(MAX_SIGHT_RANGE))
                    .unwrap_or_else(|| Self::default_vision_range_for_category(map_ent.category));

                let stable_id = sim.substrate.allocate_stable_id();
                let owner_id = match owner {
                    MapEntityOwner::Registered(owner) => owner,
                    MapEntityOwner::UnregisteredDiagnostic => sim.interner.intern(&map_ent.owner),
                };
                let type_id = sim.interner.intern(&map_ent.type_id);
                let constructor_init = generated_inits
                    .as_ref()
                    .map_or(TechnoConstructorInit::FreshScenario, |inits| {
                        TechnoConstructorInit::PreconsumedGenerated((*inits[entity_index]).clone())
                    });
                let techno_ctor_random_word = resolve_techno_constructor_word(
                    &mut sim.scenario_rng,
                    constructor_init,
                    generated_inits.as_ref().map(|_| {
                        (
                            entity_index,
                            map_ent.type_id.as_str(),
                            (map_ent.cell_x, map_ent.cell_y),
                        )
                    }),
                )?;

                let native_unique_id = generated_inits.as_ref().map_or_else(
                    || next_native_runtime_id(&mut sim.native_unique_ids),
                    |inits| inits[entity_index].native_unique_id,
                );

                let mut ge = GameEntity::new_at_frame_from_constructor_word(
                    stable_id,
                    native_unique_id,
                    map_ent.cell_x,
                    map_ent.cell_y,
                    z,
                    map_ent.facing,
                    owner_id,
                    health,
                    type_id,
                    map_ent.category,
                    0,
                    sight_range,
                    uses_voxel,
                    sim.session.binary_frame(),
                    techno_ctor_random_word,
                );
                if map_ent.category == EntityCategory::Unit {
                    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&ge.position);
                    let mut requested = crate::sim::components::DriveCoord { x, y, z: 0 };
                    if unit_high {
                        requested.z = i32::from(z as i8)
                            .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
                        if let Some(terrain) = resolved_terrain.or(sim.resolved_terrain.as_ref()) {
                            match crate::sim::movement::ground_pose::query_surface_z(
                                &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
                                requested,
                                true,
                            ) {
                                Ok(surface) => requested.z = surface,

                                Err(cause) => log::warn!("authored Unit HIGH height: {cause}"),
                            }
                        }
                    }

                    ge.position.put_location(requested);
                }
                ge.seldom.base_defense_response
                    .author_recruitable(map_ent.recruitable_a, map_ent.recruitable_b);

                ge.assign_object_group(map_ent.group);

                if generated_inits.is_none()
                    && map_ent.category == EntityCategory::Unit
                    && let Some(index) = map_ent.follows
                {
                    follows.push(index);
                }

                Self::install_techno_components(&mut sim.interner, &sim.session, &sim.houses,
                    &mut ge,
                    authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules),
                    rules,
                    construction::ComponentOrigin::Authored {
                        sub_cell: map_ent.sub_cell,
                        bridge_deck: bridge_spawn,
                    },
                );
                if map_ent.category == EntityCategory::Infantry
                    && bridge_spawn.is_some()
                    && corrected_deck.is_some()
                    && let Some(terrain) = resolved_terrain.or(sim.resolved_terrain.as_ref())
                {

                    let point = crate::sim::movement::ground_pose::position_world_coord(&ge.position);
                    match crate::sim::movement::ground_pose::query_surface_z(
                        &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
                        point,
                        true,
                    ) {
                        Ok(surface) => ge.position.put_z(surface),
                        Err(cause) => log::warn!("authored Infantry HIGH height: {cause}"),
                    }
                }

                if map_ent.category == EntityCategory::Structure {
                    ge.seldom.ai_sell_repair.read_map_line(
                        map_ent.structure_ai_sellable,
                        map_ent.structure_ai_repairable,
                    );
                }

                if let Some(percent) = map_ent.veterancy {
                    ge.veterancy.set_from_percent(percent);
                }

                attach_object_trigger_tag(&sim.session, &mut sim.scenario_rng, &mut sim.trigger_runtime, ge.stable_id(), map_ent.trigger_tag.as_deref());
                let (stable_id, outcome) =
                    sim.unlimbo_authored_techno(ge, map_ent.health, rules, overlay_registry);

                if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
                    sim.apply_world_follow_ups(rules, &mut FrameEffects::default());
                }
                if !matches!(outcome, RevealOutcome::Revealed { .. } | RevealOutcome::Consumed) {
                    sim.discard_constructed_limbo(stable_id, rules, &mut FrameEffects::default());
                    continue;
                }
                if matches!(outcome, RevealOutcome::Revealed { .. }) {
                    Self::initialize_cloak_after_unlimbo(&sim.interner, &sim.session, &mut sim.substrate, stable_id, rules);

                }
                commit_map_placement_mission(&mut sim.substrate, &sim.interner, &sim.houses, sim.resolved_terrain.as_ref(), sim.session.binary_frame(), stable_id, map_ent.mission, rules);

                if map_ent.category == EntityCategory::Structure {

                    if let Some(light) = sim
                        .substrate
                        .entities
                        .get(stable_id)
                        .and_then(|entity| entity.building.building_light.light())
                    {
                        set_spotlight_behavior(&sim.substrate.occupancy, &sim.substrate.entities, &mut sim.substrate.spotlights, &sim.interner, &sim.house_alliances, sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy,
                            light,
                            map_ent.structure_columns.light_behaviour,
                        );
                    }
                    if map_ent.structure_online {
                        sim.go_building_online(stable_id, rules, &mut FrameEffects::default());
                    } else {
                        sim.go_building_offline(stable_id, rules, &mut FrameEffects::default());
                    }
                }
                sim.finish_authored_building_enable(stable_id, rules);
                count += 1;

                if map_ent.category == EntityCategory::Structure {

                    let declared = usize::try_from(map_ent.structure_columns.upgrade_count)
                        .unwrap_or(0)
                        .min(3);
                    for upgrade_type in &upgrade_slots[..declared] {
                        let Some(upgrade_type) = upgrade_type.as_deref() else {
                            continue;
                        };
                        if sim
                            .spawn_authored_building_upgrade(
                                upgrade_type,
                                owner_id,
                                map_ent.cell_x,
                                map_ent.cell_y,
                                z,
                                map_ent.facing,
                                rules,
                            )
                            .is_some()
                        {
                            count += 1;
                        }
                        if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
                            sim.apply_world_follow_ups(rules, &mut FrameEffects::default());
                        }
                    }
                }
            }

            if generated_inits.is_none() && !unit_reader_finished {
                link_authored_unit_followers(&mut sim.substrate.entities, &follows);
            }
            log::info!("Spawned {} entities", count);
            Ok(count)
        });
        #[cfg(feature = "phobos")]
        finish_phobos_map_objects(
            &self.substrate.entities,
            &mut self.substrate.phobos_limbo_control,
            &mut self.houses,
        );
        result
    }
}

fn link_authored_unit_followers(entities: &mut EntityStore, follows: &[i32]) {
    let units: Vec<_> = entities.unit_registry_ids().collect();
    for (&id, &index) in units.iter().zip(follows) {
        let peer = usize::try_from(index)
            .ok()
            .and_then(|index| units.get(index))
            .copied();
        entities.get_mut(id).unwrap().set_unit_follower(peer);
        if let Some(peer) = peer {
            entities.get_mut(peer).unwrap().set_is_unit_follower(true);
        }
    }
    if follows.len() < units.len() {

        log::warn!(
            "UnitReadINI743664 has {} Units but only {} initialized FOLLOWS operands; unmatched native reads are unsupported",
            units.len(),
            follows.len()
        );
    }
}

fn map_entity_owner_before_constructor(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    map_ent: &MapEntity,
    rules: &RuleSet,
    require_owner: bool,
    authored_names: bool,
) -> Option<MapEntityOwner> {
    let owner = if authored_names {

        let owner = crate::sim::world::Simulation::scenario_house_named(houses, &map_ent.owner)?;
        if map_ent.category == EntityCategory::Structure
            && session
                .rule_policy()
                .skips_local_player_authored_buildings()
            && !session.execution_topology().is_lockstep()
            && session.current_house() == Some(owner)
        {
            return None;
        }
        MapEntityOwner::Registered(owner)
    } else if let Some(house) =
        crate::sim::house_state::house_state_for_owner(houses, &map_ent.owner, interner)
    {
        MapEntityOwner::Registered(house.name())
    } else if !require_owner && houses.is_empty() {
        MapEntityOwner::UnregisteredDiagnostic
    } else {
        return None;
    };
    if authored_health::map_object_type(map_ent.category, &map_ent.type_id, rules).is_none() {
        return None;
    }
    Some(owner)
}

pub(crate) fn building_upgrade_host_at(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
    game_active: bool,
) -> Option<u64> {
    use crate::sim::movement::locomotor::MovementLayer;
    if game_active
        && cell_objects(occupancy, terrain_objects, cell, MovementLayer::Ground).any(|member| {
            matches!(member, crate::sim::occupancy::CellObjectMember::Entity(id)
                if entities.get(id)
                    .is_some_and(|entity| entity.category() == EntityCategory::Aircraft))
        })
    {
        return None;
    }
    nearest_cell_object(occupancy, entities, cell, MovementLayer::Ground, None).filter(|&id| {
        entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
    })
}

impl Simulation {

    fn unlimbo_constructed_upgrade(
        &mut self,
        temporary: u64,
        position: RevealPosition,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_active: bool,
    ) -> Option<RevealOutcome> {
        let entity = self.substrate.entities.get(temporary)?;
        if entity.category() != EntityCategory::Structure
            || entity_object_type(&self.interner, entity, rules)?
                .building_upgrade()
                .host()
                .is_none()
        {
            return None;
        }
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&position);

        if let Some(terrain) = self.resolved_terrain.as_ref() {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let _ = super::object_entry::classify_object(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.fog,
                &self.house_alliances,
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                rules,
                crate::sim::occupancy::CellObjectMember::Entity(temporary),
                cells.lookup_world(x, y),
                crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
            );
        }
        let host = Self::map_coord_cell(&self.resolved_terrain, x, y).and_then(|cell| {
            building_upgrade_host_at(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                cell,
                game_active,
            )
        });
        let installed = host.is_some_and(|host| {
            self.try_install_building_upgrade(
                temporary,
                host,
                rules,
                super::lifecycle::UninitContext::new(rules).with_effects(effects),
            )
        });
        Some(if installed {
            RevealOutcome::Consumed
        } else {
            RevealOutcome::Failed(super::lifecycle::RevealFailure::RejectedEarly)
        })
    }

    fn spawn_authored_building_upgrade(
        &mut self,
        type_id: &str,
        owner: InternedId,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        let stable_id = self.construct_object_limbo_at_height(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )?;

        let position = RevealPosition::new(
            rx,
            ry,
            z,
            None,
            SimFixed::from_num(128),
            SimFixed::from_num(128),
        );
        let (_, outcome) = self.unlimbo_constructed_parent(
            stable_id,
            position,
            rules,
            Some(rules.overlay_registry()),
            true,
            &mut FrameEffects::default(),
        );
        if !matches!(
            outcome,
            RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
        ) {
            self.discard_constructed_limbo(stable_id, rules, &mut FrameEffects::default());
            return None;
        }
        Some(stable_id)
    }
}

fn commit_map_placement_mission(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    stable_id: u64,
    authored: Option<crate::sim::mission::MissionType>,
    rules: &RuleSet,
) {
    let Some(category) = substrate.entities.get(stable_id).map(GameEntity::category) else {
        return;
    };
    if category == EntityCategory::Structure {
        return;
    }
    let now = binary_frame;
    let requested = authored.map_or(
        crate::sim::mission::MissionId::NONE,
        crate::sim::mission::MissionId::from_known,
    );
    let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        stable_id,
        requested,
        0,
        now,
        &readiness,
    );
    if category == EntityCategory::Unit
        && !mission_ready_to_commence(
            &substrate.occupancy,
            &substrate.entities,
            interner,
            houses,
            terrain,
            binary_frame,
            stable_id,
            rules,
        )
    {
        return;
    }
    let _ = substrate.mission_commence_exact(stable_id, now);
}

impl Simulation {

    pub(crate) fn building_enter_idle_mode(
        &mut self,
        stable_id: u64,
        initial: bool,
        rules: &RuleSet,
    ) -> bool {
        building_enter_idle_mode(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            *self.object_placement_scope_depth,
            *self.buildup_bypass,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            stable_id,
            initial,
            rules,
        )
    }
}

pub(crate) fn building_enter_idle_mode(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    buildup_bypass: bool,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    stable_id: u64,
    initial: bool,
    rules: &RuleSet,
) -> bool {
    use crate::sim::building_construction::BuildingBodyMode;
    use crate::sim::mission::MissionType;
    let (body, mission) = if initial
        && !object_placement_scope_active(object_placement_scope_depth)
        && !buildup_bypass
    {
        (BuildingBodyMode::Construction, MissionType::Construction)
    } else {
        (BuildingBodyMode::Idle, MissionType::Guard)
    };
    let now = binary_frame;
    if let Some(entity) = entities.get_mut(stable_id) {
        entity.begin_building_body(body, now as i32);
    }
    let mission = crate::sim::mission::MissionId::from_known(mission);
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        stable_id,
        mission,
        0,
        now,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    false
}

impl Simulation {

    pub fn spawn_object<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        let z: u8 = terrain_cell_level(self.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        self.spawn_object_at_height(type_id, owner, rx, ry, facing, z, rules)
    }

    pub fn spawn_object_with_map_overlays<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        let z = terrain_cell_level(self.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        self.spawn_object_at_height_with_overlay_context(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            Some(rules.overlay_registry()),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_object_with_overlay_registry<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        rules: &RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Option<u64> {
        let z = terrain_cell_level(self.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        self.spawn_object_at_height_with_overlay_registry(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            overlay_registry,
        )
    }

    pub fn spawn_object_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        self.spawn_object_at_height_with_overlay_context(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            Some(rules.overlay_registry()),
        )
    }

    pub(crate) fn spawn_object_at_height_with_overlay_context<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Option<u64> {
        let type_id = type_id.into();
        let object = self.interner.key_object_type(type_id, rules)?;
        let owner = self.interner.intern_key(owner.into());
        let type_id = self.interner.intern_key(type_id);
        self.spawn_resolved_object_at_height(
            object,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            overlay_registry,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_object_at_height_with_overlay_registry<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Option<u64> {
        self.spawn_object_at_height_with_overlay_context(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            Some(overlay_registry),
        )
    }

    pub(crate) fn spawn_resolved_object_at_height(
        &mut self,
        object: &ObjectType,
        type_id: InternedId,
        owner: InternedId,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Option<u64> {
        let ge = construct_resolved_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            *self.object_placement_scope_depth,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            object,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
        )
        .expect("fresh Techno constructor initialization cannot fail")?;

        let (stable_id, outcome) = self.with_buildup_bypass(|sim| {
            let (stable_id, outcome) = sim.unlimbo_after_constructor_managers(
                ge,
                rules,
                overlay_registry,
                &mut FrameEffects::default(),
            );

            if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
                sim.apply_world_follow_ups(rules, &mut FrameEffects::default());
            }
            if matches!(outcome, RevealOutcome::Revealed { .. }) {

                if sim.substrate.entities.get(stable_id).is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure
                        && !entity.building_up()
                        && sim.houses.get(&entity.owner()).is_some_and(|house| {
                            house.is_controlled_by_human(sim.session.rule_policy())
                        })
                }) {
                    sim.grand_opening(
                        stable_id,
                        false,
                        false,
                        rules,
                        overlay_registry,
                        &mut FrameEffects::default(),
                    );
                }
            }
            (stable_id, outcome)
        });
        if outcome == RevealOutcome::Consumed {
            return Some(stable_id);
        }
        if !matches!(outcome, RevealOutcome::Revealed { .. }) {

            self.discard_constructed_limbo(stable_id, rules, &mut FrameEffects::default());
            return None;
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            stable_id,
            rules,
        );
        self.substrate.ready_finished_spawn_adapter(stable_id);
        Some(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_object_limbo_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        self.spawn_object_limbo_at_height_with_init(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
            &mut FrameEffects::default(),
        )
        .expect("fresh Techno constructor initialization cannot fail")
    }

    fn spawn_object_limbo_at_height_with_init<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        init: TechnoConstructorInit,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<u64>, GeneratedTechnoInitError> {
        let type_id = type_id.into();
        let Some(obj) = self.interner.key_object_type(type_id, rules) else {
            return Ok(None);
        };
        let owner = self.interner.intern_key(owner.into());
        let type_id = self.interner.intern_key(type_id);
        self.spawn_resolved_object_limbo_at_height_with_init(
            obj,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            init,
            frame_effects,
        )
    }

    fn spawn_resolved_object_limbo_at_height_with_init(
        &mut self,
        obj: &ObjectType,
        type_id: InternedId,
        owner: InternedId,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        init: TechnoConstructorInit,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<u64>, GeneratedTechnoInitError> {
        let Some(ge) = construct_resolved_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            *self.object_placement_scope_depth,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            obj,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            init,
        )?
        else {
            return Ok(None);
        };

        let stable_id = Self::create_limbo(&mut self.substrate, &mut self.houses, ge);
        self.commit_constructor_owned_techno_children(stable_id, rules, frame_effects);
        Self::register_house_base_building(
            &self.interner,
            &self.substrate,
            &mut self.houses,
            stable_id,
            rules,
        );
        Ok(Some(stable_id))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn create_production_object_limbo_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
    ) -> Option<u64> {
        self.construct_object_limbo_at_height(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    }

    pub fn construct_object_limbo_at_height<'k>(
        &mut self,
        type_id: impl Into<InternKey<'k>>,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        self.spawn_object_limbo_at_height_with_init(
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
            frame_effects,
        )
        .expect("fresh Techno constructor initialization cannot fail")
    }

    pub(crate) fn construct_resolved_object_limbo_at_height<'k>(
        &mut self,
        obj: &ObjectType,
        owner: impl Into<InternKey<'k>>,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let owner = self.interner.intern_key(owner.into());
        let type_id = self.interner.intern(&obj.id);
        self.spawn_resolved_object_limbo_at_height_with_init(
            obj,
            type_id,
            owner,
            rx,
            ry,
            facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
            effects,
        )
        .expect("fresh Techno constructor initialization cannot fail")
    }

    pub(crate) fn reveal_constructed_object_at_height(
        &mut self,
        stable_id: u64,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        self.reveal_constructed_object_at_height_with_overlay_context(
            stable_id,
            rx,
            ry,
            facing,
            z,
            placement,
            rules,
            Some(rules.overlay_registry()),
            frame_effects,
        )
    }

    pub(crate) fn reveal_constructed_object_at_coord_with_overlay_context(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let position = self
            .substrate
            .entities
            .get(stable_id)?
            .position
            .at_location_with_level(coord);
        self.reveal_constructed_object(
            stable_id,
            position,
            facing,
            placement,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    pub(crate) fn reveal_constructed_object_at_height_with_overlay_context(
        &mut self,
        stable_id: u64,
        rx: u16,
        ry: u16,
        facing: u8,
        z: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let requested_position = RevealPosition::new(
            rx,
            ry,
            z,
            None,

            SimFixed::from_num(128),
            SimFixed::from_num(128),
        );
        self.reveal_constructed_object(
            stable_id,
            requested_position,
            facing,
            placement,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    pub(crate) fn reveal_delivered_object_at_coord(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        on_bridge: bool,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let entity = self.substrate.entities.get_mut(stable_id)?;
        entity.on_bridge.store(on_bridge);
        if let Some(locomotor) = entity.locomotor.as_mut() {
            locomotor.store_ground_layer(on_bridge);
        }
        let result = self.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            facing,
            PlacementEvidence::EvaluateMark,
            rules,
            registry,
            effects,
        )?;
        let Some((owner, building)) = self.substrate.entities.get(result).map(|entity| {
            (
                entity.owner(),
                entity.category() == EntityCategory::Structure,
            )
        }) else {
            return Some(result);
        };
        if building {
            self.discover_techno(
                result,
                owner,
                super::lifecycle::UninitContext::new(rules).with_effects(effects),
            );
            if let Some(entity) = self.substrate.entities.get_mut(result) {
                entity.mission_leaf.set_building_ready_latch(1);
            }
        }
        Some(result)
    }

    fn reveal_constructed_object(
        &mut self,
        stable_id: u64,
        requested_position: RevealPosition,
        facing: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        if let Some(outcome) = self.unlimbo_constructed_upgrade(
            stable_id,
            requested_position,
            rules,
            frame_effects,
            true,
        ) {
            return (outcome == RevealOutcome::Consumed).then_some(stable_id);
        }
        if let Some(outcome) = self.unlimbo_constructed_wall(
            stable_id,
            requested_position,
            rules,
            overlay_registry,
            frame_effects,
            true,
        ) {
            return (outcome == RevealOutcome::Consumed).then_some(stable_id);
        }
        let is_infantry = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
        let (requested_position, placement) = unlimbo_class_entry(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            stable_id,
            requested_position,
            placement,
            rules,
        )?;
        if placement == PlacementEvidence::RejectedEarly {
            let _ = self.try_reveal_entity_with_context(
                stable_id,
                RevealRequest {
                    position: requested_position,
                    placement,
                    logic_eligible: true,
                },
                super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
            );
            return None;
        }

        let outcome = self.try_reveal_entity_with_context(
            stable_id,
            RevealRequest {
                position: requested_position,
                placement,
                logic_eligible: true,
            },
            super::lifecycle::UninitContext::new(rules)
                .with_effects(frame_effects)
                .with_unlimbo_facing(Some(facing)),
        );
        if !matches!(outcome, RevealOutcome::Revealed { .. }) {
            return None;
        }
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && is_infantry
        {

            entity.mission_leaf.reset_infantry_water_state();
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            stable_id,
            rules,
        );
        Some(stable_id)
    }

    pub(crate) fn place_building_with_cleared_foundation(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        use crate::map::cell_index::NativeCellIdentity;
        let building = self.substrate.entities.get(stable_id)?;
        if building.category() != EntityCategory::Structure {
            return None;
        }

        let foundation: Vec<_> = building
            .seldom
            .type_facts
            .foundation()
            .cell_offsets()
            .collect();
        let origin = (
            crate::util::lepton::lepton_to_cell_packed(coord.x),
            crate::util::lepton::lepton_to_cell_packed(coord.y),
        );
        let mut context = super::lifecycle::UninitContext::new(rules).with_effects(frame_effects);
        let mut displaced = Vec::with_capacity(foundation.len());
        for (dx, dy) in foundation {
            let terrain = self.resolved_terrain.as_ref()?;
            let cell = terrain
                .native_cell_identity((origin.0.wrapping_add(dx), origin.1.wrapping_add(dy)));
            let at = terrain.native_cell_coord(cell);
            match cell {
                NativeCellIdentity::Real(_) => {
                    if let (Some(grid), Some(terrain)) =
                        (self.overlay_grid.as_mut(), self.resolved_terrain.as_mut())
                    {
                        grid.clear_building_placement_fields(terrain, at.0 as u16, at.1 as u16);
                    }
                }
                NativeCellIdentity::Dummy => {

                    let dummy = self.resolved_terrain.as_ref()?.shared_cell_dummy();
                    if dummy.overlay_identity_state().0 != -1 {
                        dummy.write_overlay_identity_state(-1, 0);
                    }
                }
            }
            if !self.clear_mobile_placement_cell(cell, &mut displaced, context.reborrow()) {
                self.restore_displaced_placement_technos(
                    displaced,
                    false,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
                return None;
            }
        }

        let placed = self.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            facing,
            PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            context.effects(),
        );
        if placed.is_none() {

            self.uninit_with_context(stable_id, context);
        }
        self.restore_displaced_placement_technos(
            displaced,
            placed.is_some(),
            rules,
            overlay_registry,
            frame_effects,
        );
        placed
    }

    pub(crate) fn place_foot_with_cleared_cell(
        &mut self,
        stable_id: u64,
        coord: crate::sim::components::DriveCoord,
        facing: u8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let foot = self.substrate.entities.get(stable_id)?;
        if !matches!(
            foot.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        ) {
            return None;
        }
        let at = (
            crate::util::lepton::lepton_to_cell_packed(coord.x),
            crate::util::lepton::lepton_to_cell_packed(coord.y),
        );
        let cell = self.resolved_terrain.as_ref()?.native_cell_identity(at);
        let mut context = super::lifecycle::UninitContext::new(rules).with_effects(frame_effects);
        let mut displaced = Vec::new();
        if !self.clear_mobile_placement_cell(cell, &mut displaced, context.reborrow()) {
            self.restore_displaced_placement_technos(
                displaced,
                false,
                rules,
                overlay_registry,
                frame_effects,
            );
            return None;
        }
        let placed = self.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            facing,
            PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            context.effects(),
        );
        if placed.is_none() {

            self.uninit_with_context(stable_id, context);
        }
        self.restore_displaced_placement_technos(
            displaced,
            placed.is_some(),
            rules,
            overlay_registry,
            frame_effects,
        );
        placed
    }

    fn clear_mobile_placement_cell(
        &mut self,
        cell: crate::map::cell_index::NativeCellIdentity,
        displaced: &mut Vec<u64>,
        mut context: super::lifecycle::UninitContext<'_>,
    ) -> bool {
        use crate::map::cell_index::NativeCellIdentity;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellObjectMember;
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return false;
        };
        let at = terrain.native_cell_coord(cell);
        loop {
            let member = match cell {
                NativeCellIdentity::Real(_) => cell_objects(
                    &self.substrate.occupancy,
                    &self.terrain_objects,
                    (at.0 as u16, at.1 as u16),
                    MovementLayer::Ground,
                )
                .next(),
                NativeCellIdentity::Dummy => None,
            };
            let Some(member) = member else {
                return true;
            };
            let movable = match member {
                CellObjectMember::Entity(id) => self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| {
                        matches!(
                            entity.category(),
                            EntityCategory::Unit
                                | EntityCategory::Infantry
                                | EntityCategory::Aircraft
                        )
                    })
                    .then_some(id),
                CellObjectMember::Terrain(_) => None,
            };
            let Some(id) = movable else {
                return false;
            };
            displaced.push(id);
            self.techno_limbo_with_context(id, context.reborrow());
        }
    }

    fn restore_displaced_placement_technos(
        &mut self,
        displaced: Vec<u64>,
        nearby: bool,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::movement::ground_pose;
        for id in displaced.into_iter().rev() {
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };
            let location = ground_pose::position_world_coord(&entity.position);
            let coord = if nearby {
                let Some(object) = self.object_type(entity.type_ref(), rules) else {
                    continue;
                };

                let at = nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    (
                        i32::from(crate::util::lepton::lepton_to_cell_packed(location.x)),
                        i32::from(crate::util::lepton::lepton_to_cell_packed(location.y)),
                    ),

                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type: object.speed_type,
                            required_zone_id: None,
                            movement_zone: MovementZone::Normal,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::SINGLE,
                    ),
                )

                .unwrap_or((0, 0));
                self.resolved_terrain.as_ref().and_then(|terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    crate::sim::cell_kernel::native_cell_own_coords(
                        cells.lookup((at.0 as i16, at.1 as i16)),
                        &cells,
                    )
                    .map(|(x, y, z)| crate::sim::components::DriveCoord {
                        x: x as i32,
                        y: y as i32,
                        z: z as i32,
                    })
                })
            } else {
                Some(location)
            };
            let placed = coord.and_then(|coord| {
                self.reveal_constructed_object_at_coord_with_overlay_context(
                    id,
                    coord,
                    0,
                    PlacementEvidence::EvaluateMark,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            });
            if placed.is_none() {
                self.uninit_with_context(
                    id,
                    super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
        }
    }

    pub(crate) fn infantry_unlimbo_position(
        &mut self,
        position: RevealPosition,
        rules: &RuleSet,
    ) -> Option<RevealPosition> {
        infantry_unlimbo_position(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            *self.object_placement_scope_depth,
            &mut self.scenario_rng,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            position,
            rules,
        )
    }
}

pub(crate) fn infantry_unlimbo_position(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    rng: &mut crate::sim::rng::SimRng,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    mut position: RevealPosition,
    rules: &RuleSet,
) -> Option<RevealPosition> {
    use crate::sim::movement::{bump_crush, ground_pose, locomotor::MovementLayer, walk_head};
    use crate::sim::occupancy::RawCellKey;
    let input = ground_pose::position_world_coord(&position);
    let xy = [input.x, input.y];
    let floor = ground_pose::ground_surface_z_at(xy, false, resolved_terrain, path_grid);

    let requested_z = input.z;
    if floor.is_some_and(|floor| requested_z != floor) {
        return Some(position);
    }
    let packed_cell = (
        crate::util::lepton::lepton_to_cell_packed(xy[0]),
        crate::util::lepton::lepton_to_cell_packed(xy[1]),
    );

    let priority = object_placement_scope_active(object_placement_scope_depth)
        || resolved_terrain
            .zip(playfield_bounds)
            .is_some_and(|(terrain, bounds)| {
                !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(packed_cell.0), i32::from(packed_cell.1)),
                    Some(bounds),
                    Some(terrain),
                )
            });
    let key = resolved_terrain.map_or(RawCellKey::Real(position.rx(), position.ry()), |terrain| {
        RawCellKey::from_native(terrain, terrain.native_cell_identity(packed_cell))
    });
    let spot = bump_crush::place_infantry_in_native_cell(
        raw_occupation,
        key,
        MovementLayer::Ground,
        input,
        priority,
        bump_crush::GroundGate::Live {
            occupancy,
            entities,
            rules,
            interner,
        },
        &mut *rng,
    )?;

    let selected = walk_head::selected_head(input, spot, requested_z, false);
    position.put_world_xy([selected.x, selected.y]);
    Some(position)
}

impl Simulation {

    fn store_spawned_limbo(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        mut ge: GameEntity,
    ) -> u64 {
        let stable_id = ge.stable_id();

        ge.position
            .put_location_with_level(crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 });

        ge.lifecycle.reset_constructed();

        ge.seldom.in_logic_vector.mark(false);
        ge.seldom.kill_record.reset_constructed();

        substrate.entities.insert(ge);
        substrate.import_capture_manager_cache(stable_id);
        substrate.import_spawn_manager_cache(stable_id);
        substrate.import_slave_manager_cache(stable_id);
        substrate.import_cloak_cache(stable_id);
        substrate.import_miner_cache(stable_id);

        #[cfg(feature = "phobos")]
        if let Some(entity) = substrate.entities.get(stable_id)
            && entity.category().is_foot()
        {
            houses.request_house_tech_tree_recheck(entity.owner());
        }

        HouseTracking::register_object(substrate, houses, stable_id);
        stable_id
    }

    pub(crate) fn discard_constructed_limbo(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        debug_assert!(entity.lifecycle.in_limbo() && !entity.lifecycle.cell_marked());
        let spawn_children = self
            .substrate
            .entities
            .get(stable_id)
            .and_then(|entity| entity.spawn_manager())
            .map(|manager| {
                manager
                    .slots()
                    .iter()
                    .filter_map(|slot| slot.spawn())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let slave_children = self
            .substrate
            .slave_manager(stable_id)
            .map(|manager| manager.slaves().collect::<Vec<_>>())
            .unwrap_or_default();

        self.finalize_and_remove_common(
            stable_id,
            super::lifecycle::UninitContext::new(rules).with_effects(frame_effects),

            1,
        );
        for child_id in spawn_children.into_iter().chain(slave_children) {
            if self.substrate.entities.contains(child_id) {
                let discarded = self.discard_constructed_limbo(child_id, rules, frame_effects);
                debug_assert!(discarded, "constructor-owned child must remain in limbo");
            }
        }
        true
    }

    pub(crate) fn create_limbo(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        ge: GameEntity,
    ) -> u64 {
        Self::store_spawned_limbo(substrate, houses, ge)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn unlimbo(&mut self, ge: GameEntity) -> (u64, RevealOutcome) {
        let position = ge.position;
        let stable_id = Self::store_spawned_limbo(&mut self.substrate, &mut self.houses, ge);
        let outcome = self.try_reveal_entity(
            stable_id,
            RevealRequest {
                position,
                placement: PlacementEvidence::EvaluateMark,
                logic_eligible: true,
            },
        );
        (stable_id, outcome)
    }

    fn unlimbo_after_constructor_managers(
        &mut self,
        ge: GameEntity,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (u64, RevealOutcome) {
        let (stable_id, position) = self.store_with_constructor_managers(ge, rules, frame_effects);
        self.unlimbo_constructed_parent(
            stable_id,
            position,
            rules,
            overlay_registry,
            false,
            frame_effects,
        )
    }

    fn store_with_constructor_managers(
        &mut self,
        ge: GameEntity,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (u64, RevealPosition) {
        let position = ge.position;
        let stable_id = Self::store_spawned_limbo(&mut self.substrate, &mut self.houses, ge);
        self.commit_constructor_owned_techno_children(stable_id, rules, frame_effects);
        Self::register_house_base_building(
            &self.interner,
            &self.substrate,
            &mut self.houses,
            stable_id,
            rules,
        );
        (stable_id, position)
    }

    fn unlimbo_constructed_parent(
        &mut self,
        stable_id: u64,
        position: RevealPosition,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        scenario_initialization: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> (u64, RevealOutcome) {

        if scenario_initialization
            && !object_placement_scope_active(*self.object_placement_scope_depth)
        {
            return self.with_object_placement_scope(|sim| {
                sim.unlimbo_constructed_parent(
                    stable_id,
                    position,
                    rules,
                    overlay_registry,
                    scenario_initialization,
                    frame_effects,
                )
            });
        }
        if let Some(outcome) = self.unlimbo_constructed_upgrade(
            stable_id,
            position,
            rules,
            frame_effects,
            !scenario_initialization,
        ) {
            return (stable_id, outcome);
        }
        if let Some(outcome) = self.unlimbo_constructed_wall(
            stable_id,
            position,
            rules,
            overlay_registry,
            frame_effects,
            !scenario_initialization,
        ) {
            return (stable_id, outcome);
        }
        let Some((position, placement)) = unlimbo_class_entry(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            stable_id,
            position,
            PlacementEvidence::EvaluateMark,
            rules,
        ) else {
            return (
                stable_id,
                RevealOutcome::Failed(super::lifecycle::RevealFailure::RejectedEarly),
            );
        };
        let facing = self
            .substrate
            .entities
            .get(stable_id)
            .map(|entity| entity.body_facing_dir(self.session.binary_frame()));
        let outcome = self.try_reveal_entity_with_context(
            stable_id,
            RevealRequest {
                position,
                placement,
                logic_eligible: true,
            },
            super::lifecycle::UninitContext::new(rules)
                .with_effects(frame_effects)
                .with_unlimbo_facing(facing),
        );
        if matches!(outcome, RevealOutcome::Revealed { .. }) {
            if self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure && !entity.building_up()
                })
            {

                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.initialize_building_idle_body(self.session.binary_frame() as i32);
                }

            }
        }
        (stable_id, outcome)
    }
}

pub(crate) fn unlimbo_class_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    stable_id: u64,
    requested: RevealPosition,
    placement: PlacementEvidence,
    rules: &RuleSet,
) -> Option<(RevealPosition, PlacementEvidence)> {
    let infantry = entities
        .get(stable_id)
        .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
    let position = if infantry {
        infantry_unlimbo_position(
            playfield_bounds,
            occupancy,
            raw_occupation,
            &*entities,
            interner,
            object_placement_scope_depth,
            &mut *rng,
            path_grid,
            terrain,
            requested,
            rules,
        )?
    } else {
        requested
    };
    let placement = match placement {
        PlacementEvidence::EvaluateMark => constructor_unlimbo_placement(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            &*entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            terrain,
            overlays,
            ares_firestorm,
            stable_id,
            position,
            rules,
        ),
        _ => placement,
    };
    if infantry
        && placement != PlacementEvidence::RejectedEarly
        && let Some(entity) = entities.get_mut(stable_id)
    {
        entity
            .seldom
            .sub_cell
            .hold_offset(position.sub_x(), position.sub_y());
    }
    Some((position, placement))
}

fn constructor_unlimbo_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    stable_id: u64,
    position: RevealPosition,
    rules: &RuleSet,
) -> PlacementEvidence {
    let Some(entity) = entities.get(stable_id) else {
        return PlacementEvidence::RejectedEarly;
    };

    let Some(terrain) = resolved_terrain else {
        return PlacementEvidence::EvaluateMark;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&position);
    if entity.category() == EntityCategory::Aircraft {

        return if object_placement_scope_active(object_placement_scope_depth)
            || aircraft_can_enter_cell(
                playfield_bounds,
                entities,
                session,
                fog,
                teams,
                resolved_terrain,
                stable_id,
                cells.lookup_world(x, y),
            ) == 0
        {
            PlacementEvidence::FootEntryAdmitted
        } else {
            PlacementEvidence::RejectedEarly
        };
    }
    if entity.category() != EntityCategory::Structure
        && object_placement_scope_active(object_placement_scope_depth)
    {
        return PlacementEvidence::FootEntryAdmitted;
    }
    let cell = cells.lookup_world(x, y);
    if entity.category() == EntityCategory::Structure {

        let admitted = super::object_entry::classify_object(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain,
            overlays,
            ares_firestorm,
            rules,
            crate::sim::occupancy::CellObjectMember::Entity(stable_id),
            cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        );
        if !matches!(admitted, Ok(0)) {
            return PlacementEvidence::RejectedEarly;
        }
        if !object_placement_scope_active(object_placement_scope_depth)
            && !matches!(
                super::object_entry::classify_object(
                    playfield_bounds,
                    object_placement_scope_depth,
                    occupancy,
                    raw_occupation,
                    entities,
                    interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    fog,
                    alliances,
                    teams,
                    houses,
                    resolved_terrain,
                    overlays,
                    ares_firestorm,
                    rules,
                    crate::sim::occupancy::CellObjectMember::Entity(stable_id),
                    cells.lookup_world(x, y),
                    crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                ),
                Ok(0)
            )
        {
            return PlacementEvidence::RejectedEarly;
        }

        return PlacementEvidence::EvaluateMark;
    }
    match foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        stable_id,
        cell,
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        rules,
    ) {
        Ok(0) => PlacementEvidence::FootEntryAdmitted,
        Ok(_) => PlacementEvidence::RejectedEarly,
        Err(cause) => {
            log::debug!("Foot {stable_id} Unlimbo admission: {cause}");
            PlacementEvidence::RejectedEarly
        }
    }
}

impl Simulation {

    fn commit_constructor_owned_techno_children(
        &mut self,
        parent_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {

        initialize_planning_token(&mut self.planning, parent_id);
        crate::sim::spawn_manager::commit_spawn_manager_pool(self, parent_id, rules, frame_effects);
        self.create_slave_manager(parent_id, rules, frame_effects);
        Self::initialize_airstrike(&self.interner, &mut self.substrate, parent_id, rules);
    }

    fn initialize_cloak_after_unlimbo(
        interner: &StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let Some((category, veterancy, in_playfield, type_ref, stealth_ability, attached_cloak)) =
            substrate.entities.get(stable_id).map(|entity| {
                (
                    entity.category(),
                    entity.veterancy.rank(),
                    entity.in_playfield(),
                    entity.type_ref(),
                    entity.stealth_ability,
                    entity.cloak_attached(),
                )
            })
        else {
            return;
        };
        if !matches!(category, EntityCategory::Unit | EntityCategory::Infantry) {
            return;
        }
        let Some(object) = interner.object_type_in_category(type_ref, category.into(), rules)
        else {
            return;
        };
        let rank_cloak = has_weapon_ability(rank_from_u16(veterancy), object, Ability::Cloak);
        let intrinsic_cloak = attached_cloak || stealth_ability.active(object.cloakable);
        if !intrinsic_cloak && !rank_cloak {
            return;
        }
        let frame = session.binary_frame() as i32;

        let fully_cloaked = category == EntityCategory::Unit && intrinsic_cloak && !in_playfield;
        substrate.install_cloak_state(stable_id, frame, fully_cloaked);
    }
}

#[cfg(feature = "phobos")]
fn curtain_to_carry(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    from: u64,
    rules: &RuleSet,
) -> Option<crate::sim::superweapon::invulnerability::InvulnerabilityState> {
    use crate::sim::superweapon::invulnerability::InvulnKind;
    let source = entities.get(from)?;
    let frame = binary_frame as i32;
    let state = source
        .invulnerability
        .as_ref()
        .filter(|state| state.is_active(frame))?;
    let object = interner.object_type(source.type_ref(), rules)?;
    let globals = rules.invulnerability_globals();
    let (kept, fallback) = match state.kind() {
        InvulnKind::IronCurtain => (
            object.phobos_invulnerability.iron_curtain.kept_on_deploy,
            globals.iron_curtain.kept_on_deploy,
        ),
        InvulnKind::ForceShield => (
            object.phobos_invulnerability.force_shield.kept_on_deploy,
            globals.force_shield.kept_on_deploy,
        ),
    };
    kept.unwrap_or(fallback).then(|| state.synced())
}

impl Simulation {

    pub(crate) fn refresh_ai_base_after_deploy(
        &mut self,
        owner_id: InternedId,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(house) = self.houses.get(&owner_id) else {
            return;
        };

        if self.session.rule_policy().permits_paranoid_reactions() && !house.is_human() {
            self.computer_paranoid(rules, registry, frame_effects);
        }
        let house = &self.houses[&owner_id];
        if house.base_plan().nodes().is_empty() {
            let country_name = house
                .country()
                .map(|country| self.interner.resolve(country).to_owned());
            let (side_index, difficulty, tech_level) =
                (house.side_index(), house.difficulty(), house.tech_level());
            match country_name {
                Some(country_name)
                    if preflight_recalc(
                        rules,
                        &country_name,
                        side_index,
                        difficulty,
                        self.session.game_options().super_weapons,
                    )
                    .is_ok() =>
                {
                    recalc_base_plan(
                        self.houses
                            .get_mut(&owner_id)
                            .expect("refreshed owner remains registered")
                            .base_plan_mut(),
                        rules,
                        &self.type_tech_levels,
                        &country_name,
                        side_index,
                        difficulty,
                        tech_level,
                        self.session.game_options().super_weapons,
                        &mut self.scenario_rng,
                    );
                }
                _ => log::warn!(
                    "AI base Recalc skipped: unusable country, difficulty tables or BuildPower/BuildRefinery lists"
                ),
            }
        }
        let house = self
            .houses
            .get_mut(&owner_id)
            .expect("refreshed owner remains registered");
        house
            .base_plan_mut()
            .anchor_first_node(pack_base_plan_cell(i32::from(cell.0), i32::from(cell.1)));
        house.anchor_base_plan(cell);
        house.enable_ai_deploy_latches();
    }

    pub(crate) fn deploy_mcv(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {

        let Some(source) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        if source.death.is_dying() || source.lifecycle.in_limbo() {
            return false;
        }

        if !can_deploy_slash_unload(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            stable_id,
            rules,
        ) {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        }
        let Some(source) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        if source.navigation.nav_com().is_some()
            || crate::sim::movement::motion_query::is_moving(source) == Some(true)
        {
            return false;
        }

        let deploy_data = self.substrate.entities.get(stable_id).and_then(|entity| {
            let type_str = self.interner.resolve(entity.type_ref());
            let yard_obj = crate::sim::mcv_deploy::deploys_into(&self.interner, entity, rules)?;
            let origin = deploy_origin_from_unit_cell(
                entity.position.rx(),
                entity.position.ry(),
                &yard_obj.foundation,
            );
            Some((
                entity.owner(),
                origin,
                entity.position.z(),
                yard_obj.id.clone(),
                yard_obj.deploy_facing,
                (
                    entity.seldom.selection.is_selected(),
                    entity.veterancy.clone(),
                    entity.object_group_copy(),
                    entity.attack_target.target(),
                ),

                entity.body_facing_dir(self.session.binary_frame()),
                yard_obj.construction_yard,

                rules
                    .object(type_str)
                    .and_then(|obj| obj.deploy_sound.clone())
                    .filter(|sound| !sound.is_empty())
                    .map(|sound| {
                        (
                            sound,
                            crate::sim::movement::ground_pose::object_location(
                                entity,
                                self.resolved_terrain.as_ref(),
                            ),
                        )
                    }),
                rules
                    .object(type_str)
                    .is_some_and(|obj| obj.resource_gatherer),
            ))
        });
        let Some((
            owner_id,
            origin,
            z,
            yard_type,
            deploy_facing,
            (was_selected, veterancy, source_group, source_target),
            source_facing,
            is_construction_yard,
            deploy_cue,
            resource_gatherer,
        )) = deploy_data
        else {
            return false;
        };

        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            stable_id,
            rules,
            registry,
        );
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.path_grid,
            &self.resolved_terrain,
            stable_id,
            false,
            rules.ares_form(),
        );
        let yard = rules.object(&yard_type);
        let placeable = yard.is_some_and(|yard| {
            crate::sim::build_site::can_place_building_at(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                rules,
                registry,
                yard,
                origin,
                None,
                None,
                None,
            )
        });

        if !placeable
            && !owner_is_human(&self.session, &self.houses, owner_id)
            && let Some(yard) = yard
        {
            crate::sim::build_site::flush_for_placement(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &self.houses,
                self.overlay_grid.as_ref(),
                rules,
                yard,
                origin,
                owner_id,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.path_grid,
            &self.resolved_terrain,
            stable_id,
            true,
            rules.ares_form(),
        );
        foot_mark_put(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            rules,
            registry,
        );
        if !placeable {
            log::info!("MCV deploy blocked at origin {origin:?}");

            if !resource_gatherer {
                self.sound_events
                    .emit(SimSoundEvent::CannotDeployHere { owner: owner_id });
            }

            self.substrate
                .entities
                .get_mut(stable_id)
                .unwrap()
                .seldom
                .mcv_deploy_pending
                .clear();
            crate::sim::mcv_deploy::queue_guard(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                stable_id,
                rules,
            );
            return false;
        }

        let (rx, ry) = (origin.0 as u16, origin.1 as u16);

        if source_facing != deploy_facing {

            let now = self.session.binary_frame();
            if let Some(entity) = self.substrate.entities.get_mut(stable_id)
                && !crate::sim::movement::motion_query::is_moving_now(
                    entity,
                    crate::sim::movement::SpeedRules::new(rules, &self.interner, &self.houses),
                    now,
                )
            {
                crate::sim::movement::drive_do_turn(entity, u16::from(deploy_facing) << 8, now);
            }
            crate::sim::radio::transmit_object_message_to_contact(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                &self.ares_tunnels,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                &mut self.lifecycle_test_events,
                stable_id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.raise();
            }
            return true;
        }


        let policy = self.session.rule_policy();
        let recalc_context = self.houses.get(&owner_id).and_then(|house| {
            (is_construction_yard
                && policy.uses_managed_ai_base()
                && !house.is_controlled_by_human(policy))
            .then(|| {
                let country_name = house
                    .country()
                    .map(|country| self.interner.resolve(country).to_owned());
                (
                    country_name,
                    house.side_index(),
                    house.difficulty(),
                    house.base_plan().nodes().is_empty(),
                )
            })
        });
        if let Some((country_name, side_index, difficulty, true)) = &recalc_context {
            let Some(country_name) = country_name.as_deref() else {

                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.seldom.mcv_deploy_pending.clear();
                }
                return false;
            };
            if preflight_recalc(
                rules,
                country_name,
                *side_index,
                *difficulty,
                self.session.game_options().super_weapons,
            )
            .is_err()
            {
                log::warn!("MCV deploy refused: no usable AI base plan for {country_name}");
                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.seldom.mcv_deploy_pending.clear();
                }
                return false;
            }
        }

        let Some(converted_health) = self.substrate.entities.get(stable_id).and_then(|source| {
            Some(crate::sim::conversion_health::ConversionHealth::capture(
                source,
                self.object_type(source.type_ref(), rules)?,
                rules.object(&yard_type)?,
                crate::sim::conversion_health::ConversionKind::Unit,
            ))
        }) else {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        };

        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            stable_id,
            rules,
            registry,
        );
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.path_grid,
            &self.resolved_terrain,
            stable_id,
            false,
            rules.ares_form(),
        );
        let Some(mut destination) = construct_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            *self.object_placement_scope_depth,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            &yard_type,
            owner_id,
            rx,
            ry,
            0,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
        )
        .expect("fresh Techno constructor initialization cannot fail") else {

            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.path_grid,
                &self.resolved_terrain,
                stable_id,
                true,
                rules.ares_form(),
            );
            foot_mark_put(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                rules,
                registry,
            );
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        };

        converted_health.apply(&mut destination);
        if let Some(source) = self.substrate.entities.get(stable_id) {
            crate::sim::limpet::carry(source, &mut destination);
        }
        #[cfg(feature = "phobos")]
        {
            destination.invulnerability = curtain_to_carry(
                &self.substrate.entities,
                &self.interner,
                self.session.binary_frame(),
                stable_id,
                rules,
            );
        }

        if was_selected {
            destination.seldom.selection.select();
        }

        crate::sim::mission::authority::queue_entity_mission_deferred(
            &mut destination,
            crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Construction,
            ),
        );
        let (new_sid, outcome) =
            self.unlimbo_after_constructor_managers(destination, rules, registry, frame_effects);
        if !matches!(
            outcome,
            RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
        ) {

            self.discard_constructed_limbo(new_sid, rules, frame_effects);
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.path_grid,
                &self.resolved_terrain,
                stable_id,
                true,
                rules.ares_form(),
            );
            foot_mark_put(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                rules,
                registry,
            );

            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.seldom.mcv_deploy_pending.clear();
            }
            return false;
        }

        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            stable_id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );

        let hijacker_drops = is_construction_yard;
        let targeters: Vec<(u64, bool)> = self
            .substrate
            .entities
            .iter_sorted()
            .filter(|(id, entity)| {
                *id != stable_id
                    && *id != new_sid
                    && entity.lifecycle.object_alive()
                    && entity
                        .attack_target
                        .target()
                        .is_some_and(|target| target == TargetKind::Entity(stable_id))
            })
            .map(|(id, entity)| {
                let drops = hijacker_drops
                    && entity.category() == EntityCategory::Infantry
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|obj| obj.vehicle_thief);
                (id, drops)
            })
            .collect();
        for (targeter, drops) in targeters {
            let target = (!drops).then_some(TargetKind::Entity(new_sid));
            let _ = self.assign_target_represented(targeter, target, rules, frame_effects);
        }

        if let Some(building) = self.substrate.entities.get_mut(new_sid) {
            building.assign_object_group_copy(source_group);
        }

        if let Some(building) = self.substrate.entities.get_mut(new_sid) {
            building.veterancy.inherit(&veterancy);
        }

        if !owner_is_human(&self.session, &self.houses, owner_id)
            && let Some(building) = self.substrate.entities.get_mut(new_sid)
        {
            building.seldom.ai_sell_repair.make_repairable();
        }

        let _ = self.assign_target_represented(new_sid, source_target, rules, frame_effects);

        self.discover_techno(
            new_sid,
            owner_id,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
        if let Some(building) = self.substrate.entities.get_mut(new_sid) {
            building.mission_leaf.set_building_ready_latch(1);
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            new_sid,
            rules,
        );
        *self.mission_spawned_entities = true;
        if recalc_context.is_some() {

            self.houses
                .get_mut(&owner_id)
                .expect("qualifying deploy owner remains registered")
                .set_base_center((rx, ry));
            self.refresh_ai_base_after_deploy(owner_id, (rx, ry), rules, registry, frame_effects);

            let gather = !rules.phobos() || rules.general.gather_when_mcv_deploy;

            if gather
            {
                self.move_ground_forces_to_base(owner_id, rules, frame_effects);
            }
        }

        if rules.ares() {
            transfer_ivan_bomb(
                &mut self.substrate.entities,
                &mut self.sound_events,
                &mut self.bombs,
                stable_id,
                new_sid,
            );
            transfer_factory_country(&mut self.substrate.entities, stable_id, new_sid);
        }
        self.transfer_slave_manager(stable_id, new_sid, true, rules, registry, frame_effects);

        move_unit_voice(
            &mut self.unit_voice_visit_interest,
            &mut self.sound_events,
            stable_id,
            new_sid,
        );

        self.uninit_with_context(
            stable_id,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );

        if let Some((sound, location)) = deploy_cue {
            let deploy_sound_id = self.interner.intern(&sound);
            self.sound_events.emit(SimSoundEvent::EntityDeployed {
                deploy_sound_id,
                world: location.into(),
            });
        }

        true
    }

    pub(crate) fn undeploy_building(
        &mut self,
        stable_id: u64,
        delegated: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let order = if delegated {
            production::SellOrder::DelegatedRedeploy { explicit: true }
        } else {
            production::SellOrder::Undeploy
        };
        can_undeploy_building_runtime(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            delegated,
            rules,
        ) && production::sell_back(self, rules, stable_id, order, registry, frame_effects)
    }

    pub(crate) fn finish_undeploy(
        &mut self,
        sid: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some((unit_type, owner_id, rx, ry, z, was_selected, unlimbo_facing)) =
            self.substrate.entities.get(sid).and_then(|entity| {
                let type_str = self.interner.resolve(entity.type_ref());
                let unit_type = production::undeploy_target(rules, type_str)?;
                let building_type = rules.object(type_str)?;
                let (rx, ry) = undeploy_unit_cell(
                    entity.position.rx(),
                    entity.position.ry(),
                    &building_type.foundation,
                );
                Some((
                    unit_type,
                    entity.owner(),
                    rx,
                    ry,
                    entity.position.z(),
                    entity.seldom.selection.is_selected(),

                    building_type.deploy_facing,
                ))
            })
        else {
            return;
        };
        let unit_type_id = self.interner.intern(unit_type);

        let Some((converted_health, archive, veterancy, source_group)) =
            self.substrate.entities.get(sid).and_then(|building| {
                let health = crate::sim::conversion_health::ConversionHealth::capture(
                    building,
                    self.object_type(building.type_ref(), rules)?,
                    self.interner.object_type(unit_type_id, rules)?,
                    crate::sim::conversion_health::ConversionKind::Building,
                );
                Some((
                    health,
                    building.archive_target(),
                    building.veterancy.clone(),
                    building.object_group_copy(),
                ))
            })
        else {
            return;
        };
        let Some(unit) = construct_runtime_techno(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            *self.object_placement_scope_depth,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &self.houses,
            unit_type_id,
            owner_id,
            rx,
            ry,
            unlimbo_facing,
            z,
            rules,
            TechnoConstructorInit::FreshScenario,
        )
        .expect("fresh Techno constructor initialization cannot fail") else {
            self.uninit_with_context(
                sid,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            return;
        };
        #[cfg(feature = "phobos")]
        let unit = {
            let mut unit = unit;
            unit.invulnerability = curtain_to_carry(
                &self.substrate.entities,
                &self.interner,
                self.session.binary_frame(),
                sid,
                rules,
            );
            unit
        };
        let mut unit = unit;
        if let Some(building) = self.substrate.entities.get(sid) {
            crate::sim::limpet::carry(building, &mut unit);
        }
        let (new_sid, position) = self.store_with_constructor_managers(unit, rules, frame_effects);

        let failed_unlimbo_refund = production::techno_refund(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            rules,
            sid,
        );

        self.lighting_sources.set_building_light_active(sid, false);
        let targeters: Vec<u64> = self
            .substrate
            .entities
            .iter_sorted()
            .filter(|(id, entity)| {
                *id != sid
                    && *id != new_sid
                    && entity.lifecycle.object_alive()
                    && entity
                        .attack_target
                        .target()
                        .is_some_and(|target| target == TargetKind::Entity(sid))
            })
            .map(|(id, _)| id)
            .collect();
        let _ = self.techno_limbo_with_context(
            sid,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );

        let (new_sid, outcome) = self.unlimbo_constructed_parent(
            new_sid,
            position,
            rules,
            overlay_registry,
            rules.ares(),
            frame_effects,
        );
        if !matches!(
            outcome,
            RevealOutcome::Revealed { .. } | RevealOutcome::Consumed
        ) {

            if !rules.ares()
                && let Some(refund) = failed_unlimbo_refund
                && let Some(owner) = self
                    .substrate
                    .entities
                    .get(sid)
                    .map(|entity| entity.owner())
            {
                crate::sim::credit_income::add_credits(&mut self.houses, owner, refund);
            }
            self.uninit_with_context(
                sid,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );

            if rules.npatch_fixes() {
                self.uninit_with_context(
                    new_sid,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            return;
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            new_sid,
            rules,
        );
        if let Some(unit) = self.substrate.entities.get_mut(new_sid) {
            converted_health.apply(unit);

            if was_selected {
                unit.seldom.selection.select();
            }

            unit.assign_object_group_copy(source_group);

            unit.veterancy.inherit(&veterancy);
        }

        if rules.ares() {
            transfer_ivan_bomb(
                &mut self.substrate.entities,
                &mut self.sound_events,
                &mut self.bombs,
                sid,
                new_sid,
            );
            transfer_factory_country(&mut self.substrate.entities, sid, new_sid);
        }
        self.transfer_slave_manager(sid, new_sid, false, rules, overlay_registry, frame_effects);

        if rules.ares() {
            copy_ares_emp_to_undeployed(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                sid,
                new_sid,
                rules,
            );
        }

        move_unit_voice(
            &mut self.unit_voice_visit_interest,
            &mut self.sound_events,
            sid,
            new_sid,
        );

        if let Some(archive) = archive {
            if !self.set_unit_destination(new_sid, archive.into(), rules, true, frame_effects) {
                log::debug!("undeployed unit {new_sid} refused its archive {archive:?}");
            }
            if let Some(unit) = self.substrate.entities.get_mut(new_sid) {
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    unit,
                    crate::sim::mission::MissionId::from_known(
                        crate::sim::mission::MissionType::Move,
                    ),
                );
            }
        }
        let target = Some(TargetKind::Entity(new_sid));
        for targeter in targeters {
            let _ = self.assign_target_represented(targeter, target, rules, frame_effects);
        }

        self.uninit_with_context(
            sid,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
    }
}

pub(crate) fn can_undeploy_building_runtime(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    delegated: bool,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure
        || entity.building_up()
        || entity.building_down()
    {
        return false;
    }
    let type_str = interner.resolve(entity.type_ref());
    let Some(obj) = rules.object(type_str) else {
        return false;
    };
    let Some(target) = obj.undeploys_into.as_deref() else {
        return false;
    };
    if rules.object(target).is_none() {
        return false;
    }
    if !obj.construction_yard {
        return true;
    }
    (!delegated || session.rule_policy().allows_construction_yard_redeploy())
        && construction_yard_redeploy_core_gate(
            session,
            entity,
            delegated
                || houses
                    .get(&entity.owner())
                    .is_some_and(|house| house.is_human()),
        )
}

pub(crate) fn construction_yard_redeploy_core_gate(
    session: &ScenarioSession,
    entity: &GameEntity,
    authorized: bool,
) -> bool {

    if !session.game_options().mcv_redeploy {
        return false;
    }

    if entity.seldom.mind_control.controller().is_some() {
        return false;
    }
    authorized
}

impl crate::sim::world::ObjectSubstrate {

    fn ready_finished_spawn_adapter(&mut self, stable_id: u64) {
        if let Some(entity) = self
            .entities
            .get_mut(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
        {
            entity.mission_leaf.set_building_ready_latch(1);
        }
    }
}

pub(super) fn deploy_origin_from_unit_cell(
    unit_rx: u16,
    unit_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> (i16, i16) {
    let (width, height) = foundation.dimensions();
    let (x, y) = (unit_rx as i16, unit_ry as i16);
    if width > 2 || height > 2 {
        (x.wrapping_sub(1), y.wrapping_sub(1))
    } else {
        (x, y)
    }
}

fn undeploy_unit_cell(
    origin_rx: u16,
    origin_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> (u16, u16) {
    let (width, height) = foundation.dimensions();
    if width > 2 || height > 2 {
        (origin_rx.saturating_add(1), origin_ry.saturating_add(1))
    } else {
        (origin_rx, origin_ry)
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "world_spawn/tests.rs"]
mod techno_constructor_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "failed_yard_repack_tests.rs"]
mod failed_yard_repack_tests;

#[cfg(test)]
#[path = "failed_undeploy_defeat_tests.rs"]
mod failed_undeploy_defeat_tests;
