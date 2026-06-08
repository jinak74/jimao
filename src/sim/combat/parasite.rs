use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::mega_mission::mega_mission;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::force_track;
use crate::sim::movement::{ground_pose, target_cell_coord};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::release_object_sight_with_context;
use crate::sim::world::techno_select;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::unregister_non_entity_object;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::{dir_from_facing16, round_facing16_to_8};
pub(crate) use grapple::reset_parasite_grapple;

#[path = "parasite_grapple.rs"]
mod grapple;

pub(crate) const LAUNCH_LOCK_FRAMES: u32 = 0x14;

pub(crate) const FORCED_RELEASE_SUPPRESSION_FRAMES: i32 = 50;

pub(crate) const CHRONO_WARP_SUPPRESSION_FRAMES: i32 = 500;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct ParasiteState {

    victim: Option<u64>,

    suppression: CdTimer,

    damage: CdTimer,

    grapple: grapple::GrappleState,
}

impl std::hash::Hash for ParasiteState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.victim.hash(state);
        self.suppression.hash(state);
        self.damage.hash(state);

        if self.grapple != Default::default() {
            b"parasite-grapple-v371".hash(state);
            self.grapple.hash(state);
        }
    }
}

impl ParasiteState {

    fn constructed(frame: u32) -> Self {
        Self {
            victim: None,
            suppression: CdTimer::started(frame as i32, 0),
            damage: CdTimer::started(frame as i32, 0),
            grapple: Default::default(),
        }
    }

    pub(crate) fn victim(&self) -> Option<u64> {
        self.victim
    }

    pub(crate) fn grapple_anim(&self) -> Option<u64> {
        self.grapple.anim()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn suppression(&self) -> &CdTimer {
        &self.suppression
    }

    fn suppress(&mut self, frame: u32, duration: i32) {
        self.suppression = CdTimer::started(frame as i32, duration);
    }

    fn restart_timers_after_load(&mut self, frame: u32) {
        self.suppression = CdTimer::started(frame as i32, 0);
        self.damage = CdTimer::started(frame as i32, 0);
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FootParasite {

    class: Option<Box<ParasiteState>>,

    eater: Option<u64>,

    launch_lock: u32,

    paralysis: CdTimer,

    limbo_reselect: bool,
}

impl FootParasite {

    pub(crate) fn new(construction_frame: u32) -> Self {
        Self {
            paralysis: CdTimer::started(construction_frame as i32, 0),
            ..Self::default()
        }
    }

    pub(crate) fn class(&self) -> Option<&ParasiteState> {
        self.class.as_deref()
    }

    pub(crate) fn eater(&self) -> Option<u64> {
        self.eater
    }

    pub fn is_infested(&self) -> bool {
        self.eater.is_some()
    }

    pub(crate) fn launch_lock(&self) -> u32 {
        self.launch_lock
    }

    pub(crate) fn paralysis(&self) -> CdTimer {
        self.paralysis
    }

    pub(crate) fn is_paralyzed(&self, frame: u32) -> bool {
        self.paralysis.remaining(frame as i32) != 0
    }

    pub(crate) fn allocate_class(&mut self, frame: u32) {
        self.class = Some(Box::new(ParasiteState::constructed(frame)));
    }

    fn class_mut(&mut self) -> Option<&mut ParasiteState> {
        self.class.as_deref_mut()
    }

    pub(crate) fn end_paralysis(&mut self, frame: u32) {
        self.paralysis = CdTimer::started(frame as i32, 0);
    }

    pub(crate) fn restart_timers_after_load(&mut self, frame: u32) {
        if let Some(class) = self.class_mut() {
            class.restart_timers_after_load(frame);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FootParasite {
    pub(crate) fn set_eater_for_test(&mut self, eater: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.eater = eater;
    }

    pub fn set_paralysis_for_test(&mut self, paralysis: CdTimer) {
        self.paralysis = paralysis;
    }
}

pub(crate) fn owner_uses_grapple(object: &ObjectType) -> bool {
    object.naval && object.organic
}

pub(crate) fn type_allocates_parasite(
    rules: &RuleSet,
    object: &ObjectType,
    category: EntityCategory,
    veterancy: u16,
) -> bool {
    category != EntityCategory::Structure
        && weapon_zero(rules, object, veterancy)
            .and_then(|weapon| rules.weapon_warhead(weapon))
            .is_some_and(|warhead| warhead.parasite)
}

fn weapon_zero<'r>(
    rules: &'r RuleSet,
    object: &ObjectType,
    veterancy: u16,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    super::combat_weapon::weapon_for_index(object, veterancy, 0)?.weapon(rules)
}

pub(crate) fn parasite_can_infect(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: u64,
    victim: Option<u64>,
    rules: &RuleSet,
) -> bool {
    let Some((victim_entity, victim_object)) = victim
        .and_then(|id| entities.get(id))
        .and_then(|entity| Some((entity, interner.object_type(entity.type_ref(), rules)?)))
    else {
        return false;
    };
    let naval_owner = entities
        .get(owner)
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|object| object.naval);
    super::combat_weapon::ParasiteVictimFacts::of(victim_entity, victim_object, terrain)
        .admits(naval_owner)
}

impl Simulation {

    pub(crate) fn parasite_attach(
        &mut self,
        owner: u64,
        victim: Option<u64>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();

        reset_parasite_grapple(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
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
            &mut self.expiry_listeners,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            owner,
            rules,
        );
        let Some(state) = self
            .substrate
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        else {
            return;
        };

        state.damage = CdTimer::started(frame as i32, 0);
        if !parasite_can_infect(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            owner,
            victim,
            rules,
        ) {
            self.parasite_return_to_launch_cell(owner, rules, effects);
            return;
        }
        let victim = victim.expect("CanInfect admitted a victim");

        let victim_coord = ground_pose::position_world_coord(
            &self.substrate.entities.get(victim).unwrap().position,
        );
        force_track(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            owner,
            -1,
            victim_coord,
            rules,
            Some(rules.overlay_registry()),
        );
        self.apply_call_follow_ups(rules, effects);
        let victim_entity = self.substrate.entities.get_mut(victim).unwrap();

        let _ = victim_entity.note_names();
        victim_entity.parasite.eater = Some(owner);
        if let Some(state) = self
            .substrate
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        {
            state.victim = Some(victim);
        }
    }

    fn parasite_return_to_launch_cell(
        &mut self,
        owner: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(cell) = self
            .substrate
            .entities
            .get(owner)
            .map(|o| o.navigation.neighbor_state().cell())
        else {
            return;
        };

        let coords = target_cell_coord(
            cell.0 as u16,
            cell.1 as u16,
            self.resolved_terrain
                .as_ref()
                .map(NativeCellQuery::canonical)
                .as_ref(),
        );
        let mut context = UninitContext::new(rules).with_effects(effects);
        if !self.parasite_unlimbo_owner(owner, coords, 0, rules, context.effects()) {
            self.uninit_with_context(owner, context);
            return;
        }

        release_object_sight_with_context(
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
            &self.reveal_viewers,
            &self.path_grid,
            self.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            context,
        );
        self.parasite_released_owner_orders(owner, false, rules, effects);
    }

    fn parasite_released_owner_orders(
        &mut self,
        owner: u64,
        clear_archive: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !mega_mission(&self.substrate.entities, owner).is_attack_move() {
            if let Some(entity) = self.substrate.entities.get_mut(owner) {
                if clear_archive {
                    entity.set_archive_target(None);
                }
                crate::sim::mission::concrete_effects::represented_assign_target(
                    entity,
                    None,
                    rules.ares_form(),
                    rules.npatch_fixes(),
                );
            }

            assign_null_destination(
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
                &self.ares_tunnels,
                &self.trigger_runtime,
                owner,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        crate::sim::world::enter_idle_mode(
            self,
            owner,
            rules,
            Some(rules.overlay_registry()),
            effects,
        );
    }
}

fn parasite_rejoin_team(call_follow_ups: &mut CallFollowUps, teams: &TeamScriptVm, owner: u64) {
    if let Some(team) = teams.team_to_rejoin(owner) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::TeamAdd { team, id: owner });
    }
}

fn parasite_reselect(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    owner: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = entities.get(owner) else {
        return;
    };
    if !entity.parasite.limbo_reselect || !house_is_human_player(session, houses, entity.owner()) {
        return;
    }
    if let Some(entity) = entities.get_mut(owner) {
        entity.parasite.limbo_reselect = false;
    }
    techno_select(
        entities,
        call_follow_ups,
        interner,
        session,
        fog,
        alliances,
        lifecycle_outputs,
        houses,
        owner,
        UninitContext::new(rules).with_effects(effects),
    );
}

impl Simulation {

    pub(crate) fn parasite_ai_for_victim(
        &mut self,
        victim: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(owner) = self
            .substrate
            .entities
            .get(victim)
            .and_then(|v| v.parasite.eater)
        else {
            return;
        };
        let Some(owner_entity) = self.substrate.entities.get(owner) else {
            return;
        };
        let Some(state) = owner_entity.parasite.class() else {
            return;
        };
        let Some(victim) = state.victim else {
            return;
        };
        let Some(owner_object) = self.object_type(owner_entity.type_ref(), rules) else {
            return;
        };
        if owner_uses_grapple(owner_object) {
            self.parasite_grapple(owner, victim, rules, overlay_registry, effects);
            return;
        }
        let Some(weapon) = weapon_zero(rules, owner_object, owner_entity.veterancy.rank()) else {
            return;
        };
        let Some(warhead_name) = weapon.warhead.as_deref() else {
            return;
        };
        let Some(warhead) = rules.weapon_warhead(weapon) else {
            return;
        };
        if !state.damage.expired(frame as i32) {
            return;
        }
        let (rof, damage, paralyzes) = (weapon.rof, weapon.damage, warhead.paralyzes);
        let anims = &weapon.anim;
        let warhead_id = self.interner.intern(warhead_name);
        self.substrate
            .entities
            .get_mut(owner)
            .unwrap()
            .parasite
            .class_mut()
            .unwrap()
            .damage = CdTimer::started(frame as i32, rof);
        let Some(victim_entity) = self.substrate.entities.get_mut(victim) else {
            return;
        };
        victim_entity.parasite.paralysis = CdTimer::started(frame as i32, paralyzes);
        let infantry = victim_entity.category() == EntityCategory::Infantry;
        let location = ground_pose::position_world_coord(&victim_entity.position);
        let raw = victim_entity.body_facing_current(frame);
        let (amount, ignore_defenses) = if infantry {

            (victim_entity.health.current(), true)
        } else {
            if let Some(system) = rules
                .combat_damage
                .default_spark_system
                .as_deref()
                .and_then(|name| rules.ps_type_id_by_name(name))
            {
                spawn_particle_system(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.resolved_terrain.as_ref(),
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    system,
                    glam::IVec3::new(location.x, location.y, location.z),
                    None,
                    None,
                    glam::IVec3::ZERO,
                    None,
                    rules,
                );
            }

            if let Some(name) = anims
                .get(usize::from(dir_from_facing16(raw)))
                .filter(|_| !anims.is_empty())
            {
                let world = crate::sim::anim_class::AnimWorldCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                };
                let (rx, ry, sx, sy, z) = world.to_cell_sub_z();
                let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                    loop_count: 1,
                    draw_flags: 0x600,
                    ..crate::sim::components::AnimClassSpawnDescriptor::new(
                        self.interner.intern(name),
                        rx,
                        ry,
                        sx,
                        sy,
                        z,
                    )
                };
                if let Err(error) = spawn_anim_at_world(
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
                    rules,
                    descriptor,
                    world,
                ) {
                    log::debug!("parasite bite anim [{name}] did not construct: {error}");
                }
            }

            use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X};
            let lateral = if self.scenario_rng.next_range_i32_inclusive(0, 1) == 0 {
                2
            } else {
                -2
            };
            let angle = X::load_f64(crate::util::direction_tables::radians_from_facing16(
                raw.wrapping_sub(0x3fff),
            ))
            .expect("finite parasite bite facing");
            let trig = crate::util::retail_trig::TrigTable::embedded();
            let y = X::ftol_i32_low_masked(X::sub(
                X::load_i32(location.y),
                X::mul(trig.sin_from_table(angle), X::load_i32(lateral)),
            ));
            let x = X::ftol_i32_low_masked(X::add(
                X::mul(trig.cos_from_table(angle), X::load_i32(lateral)),
                X::load_i32(location.x),
            ));

            let request = self.substrate.entities.get(victim).and_then(|entity| {
                let handle = self.interner.type_handle(entity.type_ref(), rules)?;
                let object = rules.object_by_handle(handle);
                Some(crate::sim::rocking::RockerImpulse {
                    position: [location.x, location.y, location.z],
                    origin: [x, y, location.z],
                    body_facing: raw,
                    force: NativeF32Bits::from_bits(0x3fc0_0000),
                    weight: object.weight,
                    no_dampen: false,
                    has_loaded_voxel: rules.object_has_loaded_voxel(handle),
                })
            });
            if let Some(request) = request {
                crate::sim::rocking::apply_rocker_impulse(
                    &mut self.substrate.entities.get_mut(victim).unwrap().rocking,
                    request,
                );
            }
            (damage, false)
        };
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            victim,
            amount,
            0,
            owner,
            None,
            warhead_id,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses,
                arg6: true,
            },
        );
        self.commit_direct_damage_receiver(rules, overlay_registry, event, effects);
    }

    pub(crate) fn parasite_exit_unit(
        &mut self,
        owner: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(owner_entity) = self.substrate.entities.get(owner) else {
            return;
        };
        let Some(victim) = owner_entity.parasite.class().and_then(|s| s.victim) else {
            return;
        };
        let Some(owner_object) = self.object_type(owner_entity.type_ref(), rules) else {
            return;
        };
        let naval = owner_object.naval;
        let suppressed = owner_entity
            .parasite
            .class()
            .is_some_and(|s| s.suppression.remaining(frame as i32) != 0);
        let (speed_type, movement_zone) = (owner_object.speed_type, owner_object.movement_zone);
        let rof =
            weapon_zero(rules, owner_object, owner_entity.veterancy.rank()).map_or(0, |w| w.rof);
        let Some(victim_entity) = self.substrate.entities.get(victim) else {
            return;
        };
        let raw = victim_entity.body_facing_current(frame);
        let released = if dir_from_facing16(raw) <= 2 {
            raw.wrapping_add(0x3FFF)
        } else {
            raw.wrapping_sub(0x3FFF)
        };
        let victim_cell = (
            victim_entity.position.rx() as i16,
            victim_entity.position.ry() as i16,
        );
        if !naval && suppressed {

            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .health
                .set(0);
            self.substrate.detach_parasite_victim(owner, victim, frame);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
            return;
        }
        let requested = if naval {
            let (dx, dy) = DIRECTION_DELTAS[usize::from(dir_from_facing16(released))];
            (
                victim_cell.0.wrapping_add(dx as i16),
                victim_cell.1.wrapping_add(dy as i16),
            )
        } else {
            victim_cell
        };
        let cell = if cell_clear_for(
            &self.substrate.raw_cell_occupation,
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            requested,
            speed_type,
            movement_zone,
        ) {
            Some(requested)
        } else {
            techno_nearby_location(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                victim,
                None,
                rules,
            )
        };

        let placed = cell.is_some_and(|cell| {
            let coords = target_cell_coord(
                cell.0 as u16,
                cell.1 as u16,
                self.resolved_terrain
                    .as_ref()
                    .map(NativeCellQuery::canonical)
                    .as_ref(),
            );
            parasite_can_place_at_victim(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                owner,
                victim,
                rules,
            ) && self.parasite_unlimbo_owner(
                owner,
                coords,
                round_facing16_to_8(released),
                rules,
                effects,
            )
        });
        if placed {
            parasite_reselect(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                owner,
                rules,
                effects,
            );
            self.apply_call_follow_ups(rules, effects);
            parasite_rejoin_team(
                &mut self.substrate.call_follow_ups,
                &self.team_script_vm,
                owner,
            );
            self.apply_call_follow_ups(rules, effects);
            self.parasite_released_owner_orders(owner, true, rules, effects);
            if let Some(entity) = self.substrate.entities.get_mut(owner) {
                entity.parasite.paralysis = CdTimer::started(frame as i32, rof.wrapping_mul(3));
            }

            reset_parasite_grapple(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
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
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                owner,
                rules,
            );
        } else {
            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .health
                .set(0);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
        }
        self.substrate.detach_parasite_victim(owner, victim, frame);
    }

    pub(crate) fn parasite_pointer_expired(
        &mut self,
        owner: u64,
        expired: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(state) = self
            .substrate
            .entities
            .get(owner)
            .and_then(|o| o.parasite.class())
        else {
            return;
        };
        if state.victim != Some(expired) {
            return;
        }
        let victim = expired;
        let suppressed = state.suppression.remaining(frame as i32) != 0;

        let owner_protected = self.substrate.entities.get(owner).is_some_and(|o| {
            crate::sim::superweapon::invulnerability::is_invulnerable(
                o.invulnerability.as_ref(),
                frame,
            )
        });
        if suppressed && !owner_protected {
            if let Some(entity) = self.substrate.entities.get_mut(victim) {
                entity.parasite.eater = None;
            }
            self.substrate.clear_parasite_victim(owner);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
            return;
        }
        let victim_raw = self
            .substrate
            .entities
            .get(victim)
            .map_or(0, |v| v.body_facing_current(frame));
        let coords = parasite_release_coords(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &mut self.scenario_rng,
            &self.resolved_terrain,
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            owner,
            victim,
            rules,
        );

        let coords = if rules.ares() {
            let terrain = self.resolved_terrain.as_ref();
            let falls =
                self.substrate
                    .entities
                    .get(owner)
                    .is_some_and(|eater| match eater.category() {
                        EntityCategory::Unit => self
                            .object_type(eater.type_ref(), rules)
                            .is_some_and(|object| !object.naval),
                        EntityCategory::Infantry => true,
                        _ => false,
                    });
            let drop = self
                .substrate
                .entities
                .get(victim)
                .filter(|victim| {
                    falls
                        && crate::sim::movement::air_movement::current_fly_height(victim, terrain)
                            >= 2 * crate::util::lepton::LEPTONS_PER_LEVEL as i32
                })
                .map(|victim| ground_pose::object_location(victim, terrain));
            if drop.is_some()
                && let Some(eater) = self.substrate.entities.get_mut(owner)
            {
                eater.begin_bomb_fall();
            }
            drop.or(coords)
        } else {
            coords
        };

        let placed = coords.is_some_and(|coords| {
            self.with_object_placement_scope(|sim| {
                sim.parasite_unlimbo_owner(
                    owner,
                    coords,
                    round_facing16_to_8(victim_raw),
                    rules,
                    effects,
                )
            })
        });
        if placed {
            parasite_reselect(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                owner,
                rules,
                effects,
            );
            self.apply_call_follow_ups(rules, effects);
            parasite_rejoin_team(
                &mut self.substrate.call_follow_ups,
                &self.team_script_vm,
                owner,
            );
            self.apply_call_follow_ups(rules, effects);
            self.parasite_released_owner_orders(owner, true, rules, effects);
        } else {
            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .health
                .set(0);
            self.uninit_with_context(owner, UninitContext::new(rules).with_effects(effects));
        }
        self.substrate.clear_parasite_victim(owner);
    }
}

fn parasite_release_coords(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    owner: u64,
    victim: u64,
    rules: &RuleSet,
) -> Option<DriveCoord> {
    let victim_entity = substrate.entities.get(victim)?;
    let owner_is_unit = substrate
        .entities
        .get(owner)
        .is_some_and(|o| o.category() == EntityCategory::Unit);
    let victim_on_bridge = victim_entity.on_bridge();
    let terrain = resolved_terrain.as_ref();
    let cells = terrain.map(NativeCellQuery::canonical);
    let fixed_deck_at = |(x, y)| {
        let terrain = terrain?;
        let index = terrain.native_fixed_cell_index(x, y)?;
        ground_pose::corrected_deck_z(
            terrain,
            crate::map::cell_index::NativeCellIdentity::Real(index),
        )
    };
    if parasite_can_place_at_victim(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        terrain_objects,
        resolved_terrain.as_ref(),
        overlays,
        owner,
        victim,
        rules,
    ) {
        let victim_entity = substrate.entities.get(victim)?;
        let mut coords = ground_pose::position_world_coord(&victim_entity.position);
        if owner_is_unit {
            let cell = ((coords.x / 256) as i16, (coords.y / 256) as i16);
            coords = target_cell_coord(cell.0 as u16, cell.1 as u16, cells.as_ref());
            if victim_on_bridge {
                coords.z = fixed_deck_at(cell)
                    .unwrap_or_else(|| ground_pose::z_at_height(coords.z, 0, true));
            }
        }
        substrate
            .entities
            .get_mut(owner)?
            .on_bridge
            .store(victim_on_bridge);
        return Some(coords);
    }
    let frame = binary_frame;
    let raw = victim_entity.body_facing_current(frame);
    let victim_cell = (
        victim_entity.position.rx() as i16,
        victim_entity.position.ry() as i16,
    );
    let (dx, dy) = DIRECTION_DELTAS[usize::from(dir_from_facing16(raw))];
    let adjacent = (
        victim_cell.0.wrapping_add(dx as i16),
        victim_cell.1.wrapping_add(dy as i16),
    );
    let naval_owner = substrate
        .entities
        .get(owner)
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|o| o.naval);
    if !naval_owner
        && land_blocks_release(resolved_terrain.as_ref(), overlays, adjacent, victim_cell)
    {
        return None;
    }

    let center = target_cell_coord(adjacent.0 as u16, adjacent.1 as u16, cells.as_ref());
    let empty = DriveCoord { x: 0, y: 0, z: 0 };
    let mut coords = Simulation::place_infantry_in_ground_cell(
        interner,
        &mut *rng,
        &*substrate,
        resolved_terrain,
        rules,
        center,
    )
    .map_or(empty, |spot| {
        crate::sim::movement::walk_head::selected_head(center, spot, center.z, false)
    });
    if owner_is_unit {
        coords = crate::sim::cell_rect::get_cellclass_fallback_leptons(terrain, coords.x, coords.y)
            .get_coords();
    }

    let release_cell = ((coords.x / 256) as i16, (coords.y / 256) as i16);
    let on_bridge = cell_has_bridge(resolved_terrain.as_ref(), release_cell)
        && (victim_on_bridge
            || coords.z
                < target_cell_coord(victim_cell.0 as u16, victim_cell.1 as u16, cells.as_ref()).z);
    if on_bridge {
        coords.z = fixed_deck_at(release_cell)
            .unwrap_or_else(|| ground_pose::z_at_height(coords.z, 0, true));
    }
    substrate
        .entities
        .get_mut(owner)?
        .on_bridge
        .store(on_bridge);
    (coords != empty).then_some(coords)
}

fn parasite_can_place_at_victim(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    owner: u64,
    victim: u64,
    rules: &RuleSet,
) -> bool {
    let Some(victim_entity) = entities.get(victim) else {
        return false;
    };

    if crate::sim::movement::air_movement::is_high_flying(
        victim_entity,
        terrain,
        Some((rules, interner)),
    ) {
        return false;
    }
    let cell = (
        victim_entity.position.rx() as i16,
        victim_entity.position.ry() as i16,
    );
    let owner_entity = entities.get(owner);
    let naval = owner_entity
        .and_then(|o| interner.object_type(o.type_ref(), rules))
        .is_some_and(|o| o.naval);
    if !naval {
        if owner_entity.is_some_and(|o| o.category() == EntityCategory::Unit)
            && terrain_objects
                .cell_index()
                .contains_key(&(cell.0 as u16, cell.1 as u16))
        {
            return false;
        }
        if land_blocks_release(terrain, overlays, cell, cell) {
            return false;
        }
    }
    occupancy
        .first_building_on_layer(
            cell.0 as u16,
            cell.1 as u16,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .is_none()
}

fn land_blocks_release(
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: (i16, i16),
    bridge_reference: (i16, i16),
) -> bool {
    use crate::rules::terrain_rules::LandType;
    let land = terrain
        .and_then(|t| t.cell(cell.0 as u16, cell.1 as u16))
        .map(|c| c.land_type);
    let restricted = land.is_some_and(|land| {
        land == LandType::Water.as_index()
            || land == LandType::Beach.as_index()
            || land == LandType::Rock.as_index()
    });
    if !restricted {
        return false;
    }
    let overlay = overlays.and_then(|grid| {
        grid.cell(bridge_reference.0 as u16, bridge_reference.1 as u16)
            .overlay_id
    });
    let overlay_bridge = overlay.is_some_and(|id| {
        use crate::sim::bridge_state::{ordinary, ramp_repair::Family};
        ordinary::standing(i32::from(id), Family::Low)
            || ordinary::standing(i32::from(id), Family::High)
    });
    !(cell_has_bridge(terrain, bridge_reference) || overlay_bridge)
}

fn cell_has_bridge(resolved_terrain: Option<&ResolvedTerrainGrid>, cell: (i16, i16)) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        terrain.native_cell_flags(terrain.native_cell_identity(cell)) & 0x100 != 0
    })
}

fn cell_clear_for(
    raw_occupation: &RawCellOccupationGrid,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: (i16, i16),
    speed_type: crate::rules::locomotor_type::SpeedType,
    movement_zone: crate::rules::locomotor_type::MovementZone,
) -> bool {
    use crate::sim::cell_rect::{CellPassabilityArgs, CellRef, check_cell_passability};
    let (Some(terrain), Some(zones)) = (resolved_terrain, zone_grid) else {
        return false;
    };
    let target = (cell.0 as u16, cell.1 as u16);
    let Some(terrain_cell) = terrain.cell(target.0, target.1) else {
        return false;
    };
    check_cell_passability(
        &CellRef::Real(terrain_cell),
        CellPassabilityArgs {
            speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: zones.get_zone_id_native(terrain, target, movement_zone, false),
            movement_zone,
            level: None,
            is_bridge: true,
        },
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits()
}

impl Simulation {

    fn parasite_unlimbo_owner(
        &mut self,
        owner: u64,
        coord: DriveCoord,
        facing: u8,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::sim::world::{PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest};
        let rx = (coord.x / 256) as u16;
        let ry = (coord.y / 256) as u16;

        let ground_level = terrain_cell_level(self.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        let coord_level =
            u8::try_from(coord.z.max(0) / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
                .unwrap_or(u8::MAX);
        let requested = RevealPosition::new(
            rx,
            ry,
            ground_level.max(coord_level),
            Some(coord.z),
            crate::util::fixed_math::SimFixed::from_num(coord.x.rem_euclid(256)),
            crate::util::fixed_math::SimFixed::from_num(coord.y.rem_euclid(256)),
        );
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
            owner,
            requested,
            PlacementEvidence::EvaluateMark,
            rules,
        ) else {
            return false;
        };
        matches!(
            self.try_reveal_entity_with_context(
                owner,
                RevealRequest {
                    position,
                    placement,
                    logic_eligible: true,
                },
                UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some(facing)),
            ),
            RevealOutcome::Revealed { .. }
        )
    }

    pub(crate) fn parasite_limbo_launch(
        &mut self,
        firer: u64,
        target: super::TargetKind,
        weapon: &crate::rules::weapon_type::WeaponType,
        bullet: Option<u64>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(entity) = self.substrate.entities.get(firer) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let target_id = match target {
            super::TargetKind::Entity(id) => Some(id),
            super::TargetKind::Cell(..) => None,
        };
        let target_entity = target_id.and_then(|id| self.substrate.entities.get(id));
        let target_infantry =
            target_entity.is_some_and(|target| target.category() == EntityCategory::Infantry);

        let reselect = object.reselect_if_limboed
            && entity.seldom.selection.is_selected()
            && house_is_human_player(&self.session, &self.houses, entity.owner())
            && target_infantry;
        if reselect {
            self.substrate
                .entities
                .get_mut(firer)
                .unwrap()
                .parasite
                .limbo_reselect = true;
        }

        if object.rejoin_team_if_limboed && target_infantry {
            self.team_script_vm.remember_team_to_rejoin(firer);
        }
        self.techno_limbo_with_context(firer, UninitContext::new(rules).with_effects(effects));
        let parasite = rules
            .weapon_warhead(weapon)
            .is_some_and(|warhead| warhead.parasite);

        if parasite
            && let Some(target) = target_id.and_then(|id| self.substrate.entities.get_mut(id))
            && matches!(
                target.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            )
        {
            target.parasite.launch_lock = frame.wrapping_add(LAUNCH_LOCK_FRAMES);
        }

        if parasite && let Some(bullet) = bullet {
            let flat = self.substrate.display.layer_of(bullet)
                == Some(crate::sim::world::display_layers::DisplayLayer::SURFACE);
            if unregister_non_entity_object(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.projectiles,
                &mut self.waves,
                self.smudge_grid.as_ref(),
                bullet,
            ) {
                self.projectiles.set_owner(bullet, firer);
                Self::construct_bullet_scheme(
                    &self.interner,
                    &self.substrate,
                    &self.houses,
                    &mut self.projectiles,
                    bullet,
                    rules,
                );
                let registered = self.register_projectile(bullet, flat);
                debug_assert!(registered);
                self.unlimbo_alpha_shape(bullet, crate::sim::world::ObjectKind::Projectile, rules);
            }
        }
    }

    pub(crate) fn foot_parasite_pointer_expired(
        &mut self,
        listener: u64,
        expired: u64,
        removed: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let removed = !rules.ares() || removed;
        let Some(eater) = self
            .substrate
            .entities
            .get(listener)
            .and_then(|l| l.parasite.eater)
        else {
            return;
        };
        let eater_health = |sim: &Simulation, eater: u64| {
            sim.substrate
                .entities
                .get(eater)
                .map_or(0, |e| e.health.current())
        };

        if eater == expired && eater_health(self, eater) == 0 {
            let frame = self.session.binary_frame();
            let entity = self.substrate.entities.get_mut(listener).unwrap();
            entity.parasite.eater = None;
            if rules.npatch_fixes() {
                entity.parasite.end_paralysis(frame);
            }
        }

        if let Some(eater) = self
            .substrate
            .entities
            .get(listener)
            .and_then(|l| l.parasite.eater)
            && eater_health(self, eater) > 0
            && removed
        {
            self.parasite_pointer_expired(eater, expired, rules, effects);
        }

        if expired == listener
            && removed
            && let Some(entity) = self.substrate.entities.get_mut(listener)
        {
            entity.parasite.eater = None;
        }
    }

    pub(crate) fn foot_receive_damage_parasite_prefix(
        &mut self,
        victim: u64,
        source: Option<u64>,
        raw_damage: i32,
        warhead: crate::sim::intern::InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        let Some(eater) = self
            .substrate
            .entities
            .get(victim)
            .and_then(|v| v.parasite.eater)
        else {
            return;
        };
        let sonic = self
            .interner
            .warhead_type(warhead, rules)
            .is_some_and(|w| w.sonic);
        if sonic {
            self.parasite_exit_unit(eater, rules, effects);
            if let Some(source) = source.and_then(|id| self.substrate.entities.get_mut(id)) {
                crate::sim::mission::concrete_effects::represented_assign_target(
                    source,
                    None,
                    rules.ares_form(),
                    rules.npatch_fixes(),
                );
            }

            return;
        }
        let threshold = self
            .substrate
            .entities
            .get(eater)
            .and_then(|e| self.object_type(e.type_ref(), rules))
            .map_or(0, |o| o.suppression_threshold);
        if source != Some(eater)
            && raw_damage > threshold
            && let Some(state) = self
                .substrate
                .entities
                .get_mut(eater)
                .and_then(|e| e.parasite.class_mut())
        {
            state.suppress(frame, raw_damage.wrapping_mul(2).wrapping_sub(threshold));
        }
        if raw_damage < 0 {
            parasite_force_release(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                self.session.binary_frame(),
                eater,
                FORCED_RELEASE_SUPPRESSION_FRAMES,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }
}

pub(crate) fn parasite_force_release(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    binary_frame: u32,
    eater: u64,
    suppression: i32,
) {
    let frame = binary_frame;
    if let Some(state) = entities.get_mut(eater).and_then(|e| e.parasite.class_mut()) {
        state.suppress(frame, suppression);
    }

    call_follow_ups.push(CallFollowUp::ParasiteExit { owner: eater });
}

impl crate::sim::world::ObjectSubstrate {

    fn detach_parasite_victim(&mut self, owner: u64, victim: u64, frame: u32) {
        if let Some(entity) = self.entities.get_mut(victim) {
            if let Some(rocking) = entity.rocking.as_mut() {
                rocking.set_angle_sideways(crate::util::fixed_math::SimFixed::ZERO);
            }
            entity.parasite.end_paralysis(frame);
            if entity.parasite.eater == Some(owner) {
                entity.parasite.eater = None;
            }
        }
        if let Some(state) = self
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        {
            state.victim = None;
        }
    }
    fn clear_parasite_victim(&mut self, owner: u64) {
        if let Some(state) = self
            .entities
            .get_mut(owner)
            .and_then(|o| o.parasite.class_mut())
        {
            state.victim = None;
        }
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "parasite_tests.rs"]
mod tests;
