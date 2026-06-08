use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::scalar_delete_anim;
use crate::sim::animation::SequenceKind;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::destruction_effects::admit_death_anim;
use crate::sim::combat::destruction_effects::ares_set_make_inf_owner;
use crate::sim::combat::destruction_effects::dropped_bomb_water_death_location;
use crate::sim::combat::destruction_effects::emit_death_anim;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_action::DO_PARADROP;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_stop_driver;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::gas::spawn_gas_particle;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
#[cfg(all(test, tests_sim_world_c_o))]
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum InfantryDeathSequence {
    Die1,
    Die2,
}

impl InfantryDeathSequence {

    pub(crate) fn for_inf_death(inf_death: i32) -> Option<Self> {
        match inf_death {
            1 => Some(Self::Die1),
            2 => Some(Self::Die2),
            _ => None,
        }
    }
    pub(crate) fn animation(self) -> SequenceKind {
        match self {
            Self::Die1 => SequenceKind::Die1,
            Self::Die2 => SequenceKind::Die2,
        }
    }
}

fn inf_death_spawns_anim(inf_death: i32) -> bool {
    (3..=10).contains(&inf_death)
}

enum ReceiverDeathRecipe {
    Sequence,
    ExternalAnim(i32),

    Cleanup,

    WaterSplash,

    CrashExplode,

    Mutate,

    AresInfDeathAnim(String),
}

#[must_use]
pub struct InfantryDeathPostlude {
    id: u64,

    location: crate::sim::anim_class::AnimWorldCoord,

    house: Option<crate::sim::intern::InternedId>,

    victim_house: crate::sim::intern::InternedId,
    recipe: ReceiverDeathRecipe,
}

impl InfantryDeathPostlude {

    pub(crate) fn commit(
        self,
        world: &mut Simulation,
        rules: &RuleSet,
        effects: &mut crate::sim::combat::DeathEffects,
        mut uninit: Option<super::UninitContext<'_>>,
    ) {
        use crate::sim::combat::destruction_effects::{
            AresMakeInfTail, DeathAnimFollowUp, DeathAnimSpawn,
        };
        if matches!(self.recipe, ReceiverDeathRecipe::WaterSplash) {
            emit_death_anim(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &world.receiver_fixture,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.houses,
                &world.effect_anims,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                &mut effects.explosion_effects,
                &rules.general.wake.name,
                DeathAnimSpawn::at(self.location, 0),
            );
            if let Some(splash) = rules.combat_damage.splash_list.first() {
                emit_death_anim(
                    world.object_placement_scope_depth(),
                    &mut world.substrate,
                    &mut world.interner,
                    &mut world.terrain_objects,
                    &world.ore_growth_config,
                    &mut world.ore_growth_state,
                    &world.session,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &world.receiver_fixture,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &mut world.houses,
                    &world.effect_anims,
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    &mut effects.explosion_effects,
                    splash,
                    DeathAnimSpawn::at(
                        crate::sim::anim_class::AnimWorldCoord {
                            z: self.location.z.wrapping_add(3),
                            ..self.location
                        },
                        0,
                    ),
                );
            }

            if let Some(context) = uninit.as_mut()
                && world
                    .substrate
                    .entities
                    .get(self.id)
                    .and_then(|entity| world.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.crashable)
                && world.foot_crash(self.id, None, rules, context.effects())
            {
                return;
            }
        }
        let anim = match self.recipe {
            ReceiverDeathRecipe::ExternalAnim(inf_death) => Some((
                inf_death,
                self.house
                    .filter(|_| inf_death == VIRUS_INF_DEATH)
                    .map(DeathAnimFollowUp::Owner),
            )),
            ReceiverDeathRecipe::CrashExplode => Some((INFANTRY_EXPLODE_INF_DEATH, None)),
            ReceiverDeathRecipe::Mutate => Some((
                INFANTRY_MUTATE_INF_DEATH,
                Some(DeathAnimFollowUp::Mutate(self.house)),
            )),
            ReceiverDeathRecipe::Sequence
            | ReceiverDeathRecipe::Cleanup
            | ReceiverDeathRecipe::WaterSplash => None,
            ReceiverDeathRecipe::AresInfDeathAnim(_) => None,
        };

        let anim = if rules.ares() {
            anim.map(|(inf_death, _)| {
                let (invoker, tail) = match inf_death {
                    VIRUS_INF_DEATH => (self.house, AresMakeInfTail::ClearInvokerRemap),
                    INFANTRY_MUTATE_INF_DEATH => (self.house, AresMakeInfTail::MarkCellOccupancy),
                    _ => (None, AresMakeInfTail::None),
                };
                (
                    inf_death,
                    Some(DeathAnimFollowUp::AresMakeInfOwner {
                        invoker,
                        victim: self.victim_house,
                        killer: self.house,
                        tail,
                    }),
                )
            })
        } else {
            anim
        };
        if rules.ares()
            && let ReceiverDeathRecipe::AresInfDeathAnim(name) = &self.recipe
        {
            emit_death_anim(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &world.receiver_fixture,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.houses,
                &world.effect_anims,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                &mut effects.explosion_effects,
                name,
                DeathAnimSpawn {
                    follow_up: Some(DeathAnimFollowUp::AresMakeInfOwner {
                        invoker: self.house,
                        victim: self.victim_house,
                        killer: self.house,
                        tail: AresMakeInfTail::None,
                    }),
                    ..DeathAnimSpawn::at(self.location, 0)
                },
            );
        }
        if let Some((inf_death, follow_up)) = anim
            && let Some(name) = rules.general.infantry_death_anim(inf_death)
        {
            emit_death_anim(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &world.receiver_fixture,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.houses,
                &world.effect_anims,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                &mut effects.explosion_effects,
                name,
                DeathAnimSpawn {
                    follow_up,
                    ..DeathAnimSpawn::at(self.location, 0)
                },
            );
        }
        let ares_anim =
            rules.ares() && matches!(self.recipe, ReceiverDeathRecipe::AresInfDeathAnim(_));
        if ares_anim
            || matches!(
                self.recipe,
                ReceiverDeathRecipe::ExternalAnim(_)
                    | ReceiverDeathRecipe::Mutate
                    | ReceiverDeathRecipe::Cleanup
                    | ReceiverDeathRecipe::WaterSplash
            )
        {
            match uninit {
                Some(context) => world.uninit_with_context(self.id, context),
                None => effects.immediate_uninit_ids.push(self.id),
            }
        }
    }
}

const INFANTRY_EXPLODE_INF_DEATH: i32 = 3;

const VIRUS_INF_DEATH: i32 = 8;

const INFANTRY_MUTATE_INF_DEATH: i32 = 9;

const PARADROP_INF_DEATH: i32 = INFANTRY_EXPLODE_INF_DEATH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfantryDeathArm {

    WaterSplash(crate::sim::anim_class::AnimWorldCoord),

    JumpJetExplode { crashable: bool },

    NotHuman,

    Table(i32),
}

fn emit_inline_virus_particle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    location: crate::sim::anim_class::AnimWorldCoord,
    house: Option<crate::sim::intern::InternedId>,
    victim: crate::sim::intern::InternedId,
) {
    let Some(name) = rules.general.infantry_death_anim(VIRUS_INF_DEATH) else {
        return;
    };
    let type_id = interner.intern(name);
    let Some(anim) = admit_death_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        type_id,
        crate::sim::combat::destruction_effects::DeathAnimSpawn::at(location, 0),
    ) else {
        return;
    };
    if rules.ares() {
        ares_set_make_inf_owner(
            &mut *substrate,
            &*interner,
            &mut *rng,
            &mut *houses,
            anim,
            type_id,
            house,
            Some(victim),
            house,
            rules,
        );
        let spawns_particle = substrate
            .anims
            .get(anim)
            .and_then(|anim| {
                rules
                    .art()
                    .anim_runtime_config(interner.resolve(anim.type_id()))
            })
            .and_then(|config| config.spawns_particle.as_deref())
            .and_then(|name| rules.p_type_id_by_name(name))
            .is_some();
        if !spawns_particle {
            return;
        }
    }
    if let Some(kind) = substrate
        .anims
        .get(anim)
        .and_then(|anim| {
            rules
                .art()
                .anim_runtime_config(interner.resolve(anim.type_id()))
        })
        .and_then(|config| config.spawns_particle.as_deref())
        .and_then(|name| rules.p_type_id_by_name(name))
    {
        spawn_gas_particle(
            substrate,
            &*interner,
            terrain_objects,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            waves,
            resolved_terrain.as_ref(),
            smudge_grid_slot.as_ref(),
            alpha_shapes,
            kind,
            glam::IVec3::new(location.x, location.y, location.z),
            rules,
        );
    }
    scalar_delete_anim(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *fog,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *expiry_listeners,
        smudge_grid_slot.as_ref(),
        &mut *alpha_shapes,
        anim,
    );
}

fn infantry_death_arm(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    entity: &crate::sim::game_entity::GameEntity,
    inf_death: i32,
    rules: &RuleSet,
) -> InfantryDeathArm {
    if let Some(location) =
        dropped_bomb_water_death_location(entities, terrain, shared_cell_dummy, entity.stable_id())
    {
        return InfantryDeathArm::WaterSplash(location);
    }
    let (jumpjet, crashable, not_human) = interner
        .object_type(entity.type_ref(), rules)
        .map_or((false, false, false), |object| {
            (object.jumpjet, object.crashable, object.not_human)
        });
    if jumpjet {
        return InfantryDeathArm::JumpJetExplode { crashable };
    }
    let paradrop = entity
        .mission_leaf
        .as_infantry()
        .is_some_and(|leaf| leaf.doing() == DO_PARADROP);
    if not_human {
        return InfantryDeathArm::NotHuman;
    }
    InfantryDeathArm::Table(if paradrop {
        PARADROP_INF_DEATH
    } else {
        inf_death
    })
}

impl Simulation {

    fn infantry_mutation_admits(
        interner: &StringInterner,
        scenario_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) -> bool {
        let Some(entity) = substrate.entities.get(id) else {
            return false;
        };
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        let location = crate::sim::components::DriveCoord {
            x,
            y,
            z: crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                resolved_terrain.as_ref(),
            ),
        };
        let on_bridge = entity.on_bridge();
        Self::object_raw_receiver_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            location,
            false,
            rules.ares_form(),
        );
        let (rx, ry) = ((x / 256) as u16, (y / 256) as u16);
        let building = substrate
            .occupancy
            .get(rx, ry)
            .is_some_and(|cell| cell.has_building_on(MovementLayer::Ground));
        let footless = resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(rx, ry))
            .is_some_and(|cell| {

                cell.speed_costs
                    .cost_for_speed_type(crate::rules::locomotor_type::SpeedType::Foot)
                    .is_some_and(|cost| cost.is_zero())
            });
        if footless && !on_bridge {
            return false;
        }
        if Self::place_infantry_in_ground_cell(
            interner,
            scenario_rng,
            substrate,
            resolved_terrain,
            rules,
            location,
        )
        .is_none()
            || building
        {
            return false;
        }
        Self::object_raw_receiver_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            location,
            true,
            rules.ares_form(),
        );
        true
    }

    pub(crate) fn begin_infantry_receiver_death(
        &mut self,
        id: u64,
        inf_death: i32,
        house: Option<crate::sim::intern::InternedId>,
        inf_death_anim: Option<&str>,
        rules: &RuleSet,
        effects: &mut super::FrameEffects<'_>,
    ) -> InfantryDeathPostlude {
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(crate::sim::movement::infantry_action::uses_jumpjet_locomotor)
        {
            let answer = infantry_stop_driver(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {id} death Stop_Driver: {cause}");
            }
            self.stun(id, super::UninitContext::new(rules).with_effects(effects));
        }

        if let Some(entity) = self.substrate.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            );
        }
        let now = self.session.binary_frame();
        let _ = self.substrate.mission_commence_exact(id, now);
        let entity = self
            .substrate
            .entities
            .get(id)
            .expect("fatal Infantry retained for postlude");
        debug_assert_eq!(entity.category(), EntityCategory::Infantry);
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        let mut location = crate::sim::anim_class::AnimWorldCoord {
            x,
            y,
            z: crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                self.resolved_terrain.as_ref(),
            ),
        };
        let arm = infantry_death_arm(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            entity,
            inf_death,
            rules,
        );
        let entity_owner = entity.owner();
        let ares_anim = if rules.ares() {
            inf_death_anim.filter(|_| {
                matches!(arm, InfantryDeathArm::Table(_))
                    && crate::sim::movement::air_movement::current_fly_height(
                        entity,
                        self.resolved_terrain.as_ref(),
                    ) < 10
            })
        } else {
            None
        };
        if inf_death == VIRUS_INF_DEATH
            && matches!(arm, InfantryDeathArm::Table(PARADROP_INF_DEATH))
        {
            emit_inline_virus_particle(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                location,
                house,
                entity_owner,
            );
        }
        let recipe = match arm {
            InfantryDeathArm::WaterSplash(raw_location) => {
                location = raw_location;
                ReceiverDeathRecipe::WaterSplash
            }
            InfantryDeathArm::JumpJetExplode { crashable } => {
                if crashable && self.foot_crash(id, None, rules, effects) {
                    ReceiverDeathRecipe::CrashExplode
                } else {
                    ReceiverDeathRecipe::ExternalAnim(INFANTRY_EXPLODE_INF_DEATH)
                }
            }
            InfantryDeathArm::NotHuman => {
                begin_infantry_death_sequence(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    InfantryDeathSequence::Die1,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if inf_death == VIRUS_INF_DEATH {
                    emit_inline_virus_particle(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.fog,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.houses,
                        &mut self.expiry_listeners,
                        &mut self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.overlay_grid,
                        &mut self.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        location,
                        house,
                        entity_owner,
                    );
                }
                ReceiverDeathRecipe::Sequence
            }
            InfantryDeathArm::Table(_) if ares_anim.is_some() => {
                ReceiverDeathRecipe::AresInfDeathAnim(ares_anim.unwrap_or_default().to_owned())
            }
            InfantryDeathArm::Table(INFANTRY_MUTATE_INF_DEATH) => {
                if Self::infantry_mutation_admits(
                    &self.interner,
                    &mut self.scenario_rng,
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    id,
                    rules,
                ) {
                    ReceiverDeathRecipe::Mutate
                } else {
                    begin_infantry_death_sequence(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.zone_grid.as_ref(),
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        InfantryDeathSequence::Die2,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    ReceiverDeathRecipe::Sequence
                }
            }
            InfantryDeathArm::Table(inf_death) => {
                if let Some(sequence) = InfantryDeathSequence::for_inf_death(inf_death) {
                    begin_infantry_death_sequence(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.zone_grid.as_ref(),
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        sequence,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    ReceiverDeathRecipe::Sequence
                } else if inf_death_spawns_anim(inf_death) {
                    ReceiverDeathRecipe::ExternalAnim(inf_death)
                } else {
                    ReceiverDeathRecipe::Cleanup
                }
            }
        };
        InfantryDeathPostlude {
            id,
            location,
            house,
            victim_house: entity_owner,
            recipe,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn begin_infantry_death_sequence(
        &mut self,
        id: u64,
        sequence: InfantryDeathSequence,
        rules: &RuleSet,
    ) {
        begin_infantry_death_sequence(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            sequence,
            rules,
        )
    }
}

pub fn begin_infantry_death_sequence(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    sequence: InfantryDeathSequence,
    rules: &RuleSet,
) {
    let action = i32::from(crate::rules::infantry_sequence::action_id(
        sequence.animation(),
    ));
    if let Err(cause) = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        action,
        true,
        rules,
    ) {
        log::debug!("infantry {id} death Do_Action: {cause}");
    }
}

pub(crate) fn leave_dead_body(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    let entity = substrate.entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let bodies = if !object.dead_bodies.is_empty() {
        &object.dead_bodies
    } else if !object.not_human {
        &rules.general.dead_bodies
    } else {
        return None;
    };
    if bodies.is_empty() {
        return None;
    }
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let body =
        crate::sim::combat::destruction_effects::pick_death_anim(&mut *rng, bodies).to_string();
    let body = interner.intern(&body);
    admit_death_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        body,
        crate::sim::combat::destruction_effects::DeathAnimSpawn::at(
            crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            0,
        ),
    );
    Some(body)
}

#[cfg(all(test, tests_sim_world_c_o))]
mod corpse_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn corpse_scene() -> (Simulation, RuleSet, u64) {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [E1]\nImage=GI\nStrength=100\nSpeed=4\n\
             [Warheads]\n0=RadSite\n\
             [RadSite]\nVerses=100%,100%,100%,50%,10%,10%,0%,0%,0%,100%,100%\n\
             InfDeath=7\nRadiation=yes\n\
             [Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\n\
             RadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=RadSite\n\
             [General]\nInfantryNuked=NUKEDIE\n",
        );
        let art = IniFile::from_str(&format!(
            "{}\n[NUKEDIE]\nEnd=20\n",
            crate::rules::retail_ini_fixture::GI_ART_EXCERPT
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("NUKEDIE", 20);
        rules.install_art_data(registry);
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let id = sim
            .spawn_object("E1", "Americans", 5, 5, 0, &rules)
            .unwrap();
        (sim, rules, id)
    }

    fn kill_with_die1(sim: &mut Simulation, rules: &RuleSet, id: u64) {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.health.set_for_test(0);
        sim.begin_infantry_death_sequence(id, InfantryDeathSequence::Die1, rules);
    }

    #[test]
    fn a_corpse_in_radiation_dies_again_at_the_next_application() {
        let (mut sim, rules, id) = corpse_scene();
        sim.session.set_binary_frame_for_test(10);
        kill_with_die1(&mut sim, &rules, id);
        sim.radiation.apply_detonation(
            crate::sim::radiation::RadDetonation {
                rx: 5,
                ry: 5,
                rad_level: 500,
                spread: 2,
                rad_type: None,
                firing_house: None,
                invoker: None,
            },
            10,
            &sim.session.theater(),
            &rules,
            sim.resolved_terrain.as_ref(),
            &mut sim.lighting_sources,
        );
        let nukedie = |sim: &Simulation| {
            sim.anims()
                .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "NUKEDIE")
                .count()
        };
        for frame in 10..16 {
            sim.session.set_binary_frame_for_test(frame);
            sim.advance_tick(&[], Some(&rules), None, None, 100);
            assert!(
                sim.substrate
                    .entities
                    .get(id)
                    .is_some_and(|corpse| corpse.lifecycle.object_alive()),
                "frame {frame}: no application yet"
            );
        }
        assert_eq!(nukedie(&sim), 0);
        sim.session.set_binary_frame_for_test(16);
        sim.advance_tick(&[], Some(&rules), None, None, 100);
        assert!(
            sim.substrate
                .entities
                .get(id)
                .is_none_or(|corpse| !corpse.lifecycle.object_alive())
        );
        assert_eq!(nukedie(&sim), 1);
    }

    #[test]
    fn inf_death_table_arms_are_exclusive() {
        let sequence = |inf_death| {
            InfantryDeathSequence::for_inf_death(inf_death).map(InfantryDeathSequence::animation)
        };
        for off_table in [0, -1, 11] {
            assert_eq!(sequence(off_table), None);
            assert!(!inf_death_spawns_anim(off_table));
        }
        assert_eq!(sequence(1), Some(SequenceKind::Die1));
        assert_eq!(sequence(2), Some(SequenceKind::Die2));
        assert!(!inf_death_spawns_anim(1));
        assert!(!inf_death_spawns_anim(2));
        for inf_death in 3..=10 {
            assert_eq!(sequence(inf_death), None);
            assert!(inf_death_spawns_anim(inf_death));
        }
    }

    #[test]
    fn retail_warheads_without_inf_death_remove_the_infantryman_at_once() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        for (warhead, inf_death) in [("CometWH", 0), ("GrandCannonWH", 0), ("SA", 1)] {
            assert_eq!(
                rules.warhead(warhead).unwrap().inf_death,
                inf_death,
                "{warhead}"
            );
            let mut sim = Simulation::new();
            crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
            let id = sim
                .spawn_object("E1", "Americans", 5, 5, 0, &rules)
                .unwrap();
            let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                100_000,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                sim.interner.intern(warhead),
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            );
            sim.commit_noncombat_aoe_hits(&rules, None, &[hit], &mut FrameEffects::default());
            let entity = sim.substrate.entities.get(id).unwrap();
            assert_eq!(entity.health.current(), 0, "{warhead}");
            assert_eq!(sim.anims().count(), 0, "{warhead}: no InfDeath anim");
            let doing = entity.mission_leaf.as_infantry().unwrap().doing();
            if inf_death == 0 {
                assert!(!entity.lifecycle.object_alive(), "{warhead}: UnInit");
                assert!(sim.substrate.pending_delete.contains_object(&id));
                assert_ne!(doing, 11, "{warhead}: no Die1");
            } else {
                assert!(entity.lifecycle.object_alive(), "the Die1 corpse stays");
                assert!(!sim.substrate.pending_delete.contains_object(&id));
                assert_eq!(doing, 11);
            }
        }
    }

    #[test]
    fn retail_infantry_without_die_frames_are_the_weedguy() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        assert!(!rules.infantry_ids.is_empty());
        let without: Vec<&String> = rules
            .infantry_ids
            .iter()
            .filter(|id| {
                [11, 12].into_iter().any(|action| {
                    rules
                        .animation_sequence(id)
                        .and_then(|set| set.infantry_action(action))
                        .is_none_or(|record| record.frames_per_facing == 0)
                })
            })
            .collect();
        assert_eq!(without, ["WEEDGUY"]);
        assert_eq!(rules.object("WEEDGUY").unwrap().tech_level, -1);
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod dead_body_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use serde_json::Value;

}
