use super::ObjectAiCtx;
use super::target_scan::{can_fire_at, fire_error_at, select_weapon, weapon_at_index};
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::building_art::requested_damage_state;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::{self, WeaponSlot};
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::gattling::{StageCall, is_elite};
use crate::sim::combat::{BuildingShot, fire_coord};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MISSION_STUB_FRAMES, MissionId, MissionType};
use crate::sim::projectile::ProjectilePayload;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

#[path = "ares_prism_forwarding.rs"]
mod ares_prism_forwarding;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::ares_transports::ares_kick_out_hospital_armory;
use crate::sim::building_art::aim_building_turret_anim;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::combat::gattling::gattling_increase;
use crate::sim::combat::gattling::gattling_update;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::force_track;
use crate::sim::movement::scatter_cell_objects;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::gap_generator::toggle_gap_supercharge;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::planning::planning_enter_idle;
use crate::sim::world::world_spawn::building_enter_idle_mode;
pub(crate) use ares_prism_forwarding::AresPrismForwarding;
pub(crate) use ares_prism_forwarding::ares_prism_breaks_support;
pub(crate) use ares_prism_forwarding::ares_prism_change_owner;
pub(crate) use ares_prism_forwarding::ares_prism_shot_damage_add;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingBuildingFire {

    remaining_ticks: i32,
    fire: DelayedFire,
}

impl PendingBuildingFire {

    pub(crate) const fn new(remaining_ticks: i32, fire: DelayedFire) -> Self {
        Self {
            remaining_ticks,
            fire,
        }
    }

    pub const fn remaining_ticks(self) -> i32 {
        self.remaining_ticks
    }

    pub const fn fire(self) -> DelayedFire {
        self.fire
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DelayedFire {

    Weapon(WeaponSlot),

    SupportBeam {
        to: crate::sim::projectile::ProjectileCoord,
    },
}

impl std::hash::Hash for PendingBuildingFire {

    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.remaining_ticks.hash(state);
        match self.fire {
            DelayedFire::Weapon(slot) => slot.hash(state),
            DelayedFire::SupportBeam { to } => {
                2isize.hash(state);
                to.hash(state);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct BuildingDelayedFire {
    pending: Option<PendingBuildingFire>,
}

impl BuildingDelayedFire {

    pub const fn pending(self) -> Option<PendingBuildingFire> {
        self.pending
    }

    pub(crate) fn remaining_ticks(self) -> i32 {
        self.pending.map_or(0, |pending| pending.remaining_ticks)
    }

    fn arm(&mut self, delay: i32, fire: DelayedFire) {
        self.pending = Some(PendingBuildingFire::new(delay, fire));
    }

    fn count_down(&mut self) -> Option<DelayedFire> {
        let pending = self.pending.as_mut()?;
        pending.remaining_ticks = pending.remaining_ticks.wrapping_sub(1);
        if pending.remaining_ticks > 0 {
            return None;
        }
        self.pending.take().map(|pending| pending.fire)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, pending: Option<PendingBuildingFire>) {
        self.pending = pending;
    }
}

const STUPID_GUARD_DELAY: i32 = 100;

const ACTIVE_ANIM_SLOT: u8 = 3;
const SPECIAL_ANIM_SLOT: u8 = 10;

pub(super) fn update_animation(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };

    let has_turret = entity
        .building_upgrades()
        .has_turret(object, rules, &sim.interner);
    let archive_less_sale =
        crate::sim::production::archive_less_sale(rules.into(), &object.id, entity);
    let now = sim.session.binary_frame() as i32;
    let options = sim.session.game_options();
    if let Some(entity) = sim
        .substrate
        .entities
        .get_mut_if(id, |entity| entity.building_body_advances(now, has_turret))
    {
        entity.advance_building_body(now, archive_less_sale, has_turret, options);
    }

    sim.update_super_weapon_anims(id, rules);

    aim_building_turret_anim(
        &sim.substrate.entities,
        &mut sim.substrate.anims,
        sim.session.binary_frame(),
        id,
        has_turret,
    );
}

pub(super) fn ready_commence(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
    before_techno: bool,
) {
    if before_techno
        && substrate
            .entities
            .get(id)
            .is_none_or(|entity| entity.in_construction_bstate())
    {
        return;
    }
    let _ = substrate.mission_building_ready_commence(id, session.binary_frame());
}

pub(super) fn apply_queued_body(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
) {
    if let Some(entity) = substrate
        .entities
        .get_mut_if(id, GameEntity::building_body_queued)
    {
        entity.apply_queued_building_body(session.binary_frame() as i32, session.game_options());
    }
}

pub(super) fn dispatch(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let current = entity.mission.current().known();
    let now = sim.session.binary_frame();
    if !entity.mission_handler_due(now) {
        return;
    }
    if current == Some(MissionType::Selling) {

        sim.visit_building_down(id, rules, ctx.overlay_registry, &mut ctx.effects);
        return;
    }
    let delay = match current {
        Some(MissionType::Guard | MissionType::Sticky | MissionType::AreaGuard) => {
            mission_guard(sim, id, rules, ctx)
        }
        Some(MissionType::Attack) => mission_attack(sim, id, rules, ctx, bridge_state_changed),
        Some(MissionType::Construction) => mission_construction(sim, id, rules, ctx),
        Some(MissionType::Unload) => match mission_unload(sim, id, rules, ctx) {
            Some(delay) => delay,
            None => return,
        },
        Some(MissionType::Open) => crate::sim::gate_runtime::mission_open(
            sim.object_placement_scope_depth(),
            sim.buildup_bypass_active(),
            &mut sim.substrate,
            &sim.interner,
            &mut sim.scenario_rng,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            rules,
        ),

        Some(MissionType::Repair) => match crate::sim::docking::building_dock::mission_repair(
            sim,
            rules,
            id,
            ctx.overlay_registry,
            &mut ctx.effects,
        ) {
            Some(delay) => delay,
            None => return,
        },
        Some(MissionType::Missile) => {
            super::building_missile::mission_missile(sim, id, rules, ctx, bridge_state_changed)
        }

        _ => MISSION_STUB_FRAMES,
    };
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.mission.write_dispatch_epilogue(now as i32, delay);
    }
}

fn mission_construction(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    use crate::sim::building_construction::BuildingBodyMode;
    use crate::sim::radio::{RadioMessage, transmit_to_contact};
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let status = entity.mission.handler_state();
    let now = sim.session.binary_frame();
    if status == 0 {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .begin_building_body(BuildingBodyMode::Construction, now as i32);
        transmit_to_contact(sim, id, RadioMessage::DockApproach, rules, &mut ctx.effects);
        let sound = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| sim.object_type(entity.type_ref(), rules))
            .and_then(|object| object.buildup_sound.as_deref())
            .or(rules.general.construction_sound.as_deref());
        if let Some(sound) = sound {
            let sound_id = sim.interner.intern(sound);
            if let Some(world) = anim_owner_coords(
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                id,
            ) {
                sim.sound_events
                    .emit(crate::sim::world::SimSoundEvent::ObjectSoundStarted {
                        owner: id,
                        sound_id,
                        world,
                    });
            }
        }
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.mission.set_handler_state(1);
        }
    } else if status == 1 && entity.building_ready_latch() != 0 {
        transmit_to_contact(sim, id, RadioMessage::DockArrived, rules, &mut ctx.effects);
        transmit_to_contact(sim, id, RadioMessage::Break, rules, &mut ctx.effects);
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.begin_building_body(BuildingBodyMode::Idle, now as i32);
        }
        sim.grand_opening(
            id,
            false,
            false,
            rules,
            ctx.overlay_registry,
            &mut ctx.effects,
        );
        let facing = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| sim.object_type(entity.type_ref(), rules))
            .filter(|object| !object.laser_fence)
            .map(|_| crate::rules::object_type::ObjectType::BUILDING_FACING);
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                MissionId::from_known(MissionType::Guard),
            );
            if let Some(facing) = facing {
                entity.body_facing.snap(u16::from(facing) << 8, now);
            }
        }

        sim.sound_events
            .emit(crate::sim::world::SimSoundEvent::ObjectSoundReleased { owner: id });
    }
    1
}

fn mission_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> Option<i32> {
    crate::sim::passenger::garrison_eject::sell_building_occupants(
        sim,
        rules,
        id,
        crate::sim::passenger::garrison_eject::GarrisonEjectMode::Release,
        &mut ctx.effects,
    );

    if rules.ares() {
        ares_kick_out_hospital_armory(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }

    if rules.ares()
        && let Some(delay) = crate::sim::transport_unload::ares_tunnel_mission_unload(
            sim,
            rules,
            id,
            &mut ctx.effects,
        )
    {
        return Some(delay);
    }
    let entity = sim.substrate.entities.get(id)?;
    let object = sim.object_type(entity.type_ref(), rules)?;
    let holds_passengers = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| !cargo.is_empty());
    if object.infantry_absorb && holds_passengers {
        return Some(
            crate::sim::transport_unload::building_mission_unload_absorber(
                sim,
                rules,
                id,
                &mut ctx.effects,
            ),
        );
    }
    if object.unit_absorb && holds_passengers {
        return None;
    }
    if object.weapons_factory {
        return Some(mission_factory_unload(sim, id, rules, ctx));
    }
    toggle_gap_supercharge(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &sim.houses,
        &sim.reveal_viewers,
        &sim.resolved_terrain,
        &mut sim.power_states,
        id,
        rules,
    );
    let now = sim.session.binary_frame();
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &readiness,
    );
    Some(1)
}

fn mission_factory_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    use crate::sim::door::DoorPhase;
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 0;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let status = entity.mission.handler_state();
    let now = sim.session.binary_frame();
    let ticks = object.deploy_time_ticks;
    let naval = object.naval;
    let phase = entity.door_phase();
    let contact = entity.seldom.radio_contacts.slot(0);
    let tethered = entity.seldom.tether.partner().is_some();
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let track = crate::sim::movement::factory_exit_track_coordinate(location, object);
    let damaged = requested_damage_state(
        entity.health,
        object.strength,
        rules.general.condition_yellow,
    );
    match status {
        0 => {

            if let Some(product) = contact {
                queue_and_commence(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    product,
                    MissionType::Guard,
                    rules,
                );
            }

            let roof = contact
                .and_then(|product| sim.substrate.entities.get(product))
                .and_then(|product| sim.object_type(product.type_ref(), rules))
                .is_some_and(|product| product.jumpjet || product.balloon_hover);
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.building_art.set_factory_unload_roof(roof);
            entity.open_door(ticks, now);
            entity.mission.set_handler_state(if naval { 4 } else { 1 });

            clear_building_anim_slot(
                &mut sim.substrate,
                &mut sim.terrain_objects,
                &mut sim.fog,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                sim.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                id,
                18,
            );
            let _ = set_building_anim_slot(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                8,
                damaged,
                false,
                0,
                rules,
            );

        }
        1 => {
            if !clear_factory_exit_bib(sim, id, track, rules, ctx) {

                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .mission
                    .set_handler_state(2);
            }
        }
        2 if phase == DoorPhase::OpenStable => {
            if let Some(product) = contact {
                let _ = mission_queue_exact(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    product,
                    MissionId::from_known(MissionType::Move),
                    0,
                    now,
                    &LiveReadyInputProvider { rules },
                );
                use crate::rules::locomotor_type::LocomotorKind;
                let active = sim
                    .substrate
                    .entities
                    .get(product)
                    .and_then(|unit| unit.locomotor.as_ref())
                    .map(|loco| loco.active_kind());

                if let Some(unit) = sim.substrate.entities.get_mut(product) {
                    match active {
                        Some(LocomotorKind::Teleport) => {
                            crate::sim::movement::locomotor_owner::begin_drive_for_teleporter(
                                unit, now,
                            );
                        }
                        Some(LocomotorKind::Tunnel) => {
                            if let Some(locomotor) = unit.locomotor.as_mut() {
                                locomotor.begin_piggyback(LocomotorKind::Drive, now);
                            }
                        }
                        _ => {}
                    }
                }
                let drive = sim
                    .substrate
                    .entities
                    .get(product)
                    .and_then(|unit| unit.locomotor.as_ref())
                    .is_some_and(|loco| loco.active_kind() == LocomotorKind::Drive);
                if drive {
                    force_track(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        &mut sim.substrate,
                        &sim.path_grid,
                        &sim.resolved_terrain,
                        &sim.shared_cell_dummy,
                        sim.overlay_grid.as_ref(),
                        product,
                        0x42,
                        track,
                        rules,
                        ctx.overlay_registry,
                    );
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                } else {

                    let cell = crate::sim::movement::war_factory_exit_cell(location);
                    sim.set_unit_destination(
                        product,
                        crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                        rules,
                        true,
                        &mut ctx.effects,
                    );
                }
                if let Some(product) = sim.substrate.entities.get_mut(product) {

                    product
                        .foot_speed
                        .set_speed_fraction(crate::util::fixed_math::SIM_HALF);
                }
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .mission
                    .set_handler_state(3);
            } else {
                let entity = sim.substrate.entities.get_mut(id).unwrap();
                entity.close_door(ticks, now);
                entity.mission.set_handler_state(4);
            }
        }
        3 if !tethered => {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.close_door(ticks, now);
            entity.mission.set_handler_state(4);
        }
        4 if phase == DoorPhase::ClosedStable || naval => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.building_art.clear_factory_unload_roof();
            }
            building_enter_idle_mode(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                *sim.object_placement_scope_depth,
                *sim.buildup_bypass,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                false,
                rules,
            );
        }
        _ => {}
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Unload,
    )
}

fn clear_factory_exit_bib(
    sim: &mut Simulation,
    producer: u64,
    track: crate::sim::components::DriveCoord,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    use crate::sim::movement::locomotor::MovementLayer;
    let head = ((track.x / 256) as i16, (track.y / 256) as i16);
    let busy = |sim: &Simulation, (x, y): (i16, i16)| {

        let cell = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
        nearest_cell_object(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            cell,
            MovementLayer::Ground,
            Some(producer),
        )
        .map(|_| cell)
    };
    let Some(cell) = busy(sim, head) else {
        return false;
    };
    let flags = crate::sim::movement::ScatterFlags::new(true, true);

    let centre = crate::sim::components::DriveCoord::cell(cell.0, cell.1, 0);
    scatter_cell_objects(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.houses,
        cell,
        MovementLayer::Ground,
        None,
        flags,
        rules,
    );
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
        let Some(neighbour) = busy(
            sim,
            (
                head.0.wrapping_add(dx as i16),
                head.1.wrapping_add(dy as i16),
            ),
        ) else {
            continue;
        };
        scatter_cell_objects(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.houses,
            neighbour,
            MovementLayer::Ground,
            Some(centre),
            flags,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }
    true
}

pub(crate) fn queue_and_commence(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        now,
        &readiness,
    );
    let _ = substrate.mission_commence_exact(id, now);
}

fn rate_delay(scenario_rng: &mut SimRng, frames: i32, multiplier: i32) -> i32 {
    let base = frames;
    let jitter = scenario_rng.next_range_u32_inclusive(0, 2) as i32;
    base.wrapping_mul(multiplier).wrapping_add(jitter)
}

fn mission_guard(sim: &mut Simulation, id: u64, rules: &RuleSet, ctx: &mut ObjectAiCtx<'_>) -> i32 {

    gattling_step(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.main_rng,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.super_weapons,
        id,
        rules,
        StageCall::Update,
        &mut ctx.effects,
    );
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 0;
    };
    let Some(obj) = sim.interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let current = entity
        .mission
        .current()
        .known()
        .unwrap_or(MissionType::Guard);

    if combat_weapon::is_armed(entity, obj, &sim.substrate.entities, rules, &sim.interner) {
        let empty_garrison = obj.can_be_occupied && entity.passenger_role().occupants().is_empty();
        let has_target = entity.attack_target.target().is_some();
        if let Some(entity) = sim.substrate.entities.get_mut(id) {

            entity.mission_leaf.set_building_ready_latch(1);
        }
        if !obj.emp_pulse_cannon && !empty_garrison && has_target {
            queue_and_commence(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                MissionType::Attack,
                rules,
            );
            return 1;
        }

        let frames = rules.mission_control.aa_rate_frames(current);
        return rate_delay(&mut sim.scenario_rng, frames, 1);
    }
    if obj.has_stupid_guard_mode {
        return STUPID_GUARD_DELAY;
    }
    let status = entity.mission.handler_state();
    if status == 0
        && let Some(entity) = sim.substrate.entities.get_mut(id)
    {

        entity.begin_building_body(
            crate::sim::building_construction::BuildingBodyMode::Idle,
            sim.session.binary_frame() as i32,
        );
        entity.mission.set_handler_state(1);
    }

    if status == 1
        && (obj.unit_repair || obj.unit_reload || obj.bunker)
        && let Some(depot) = sim.substrate.entities.get(id)
    {

        let contacts: Vec<_> = depot.seldom.radio_contacts.iter_live().collect();
        for contact in contacts {
            let Some(unit) = sim.substrate.entities.get(contact) else {
                continue;
            };
            if unit.mission.effective() != MissionId::from_known(MissionType::Enter) {
                continue;
            }
            let Some(depot) = sim.substrate.entities.get(id) else {
                break;
            };
            let center = crate::sim::movement::ground_pose::object_get_coords(
                depot,
                sim.resolved_terrain.as_ref(),
            );
            let position = crate::sim::movement::ground_pose::object_get_coords(
                unit,
                sim.resolved_terrain.as_ref(),
            );
            if crate::util::native_x87::distance_3d_leptons(
                [center.x, center.z, center.y],
                [position.x, position.z, position.y],
            ) >= 64
            {
                continue;
            }
            if crate::sim::radio::transmit_object_message(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                id,
                contact,
                crate::sim::radio::RadioMessage::NeedToMove,
                crate::sim::radio::RadioPayload::default(),
                rules,
            ) == crate::sim::radio::RadioResponse::Roger
            {
                let _ = sim.mission_queue_exact(
                    id,
                    MissionId::from_known(MissionType::Repair),
                    0,
                    sim.session.binary_frame(),
                    &LiveReadyInputProvider { rules },
                );
                return 1;
            }
        }
    }

    if status == 1
        && let Some(entity) = sim.substrate.entities.get(id)
        && let Some(object) = sim.object_type(entity.type_ref(), rules)
        && object.weapons_factory
    {
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let track = crate::sim::movement::factory_exit_track_coordinate(location, object);
        clear_factory_exit_bib(sim, id, track, rules, ctx);
    }

    if obj.unit_reload
        && sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| !entity.seldom.radio_contacts.is_empty())
    {
        use crate::sim::radio::{RadioMessage, RadioResponse};
        if crate::sim::radio::transmit_object_message_to_contact(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            id,
            RadioMessage::QueryReloaded,
            rules,
        ) != RadioResponse::Roger
            && crate::sim::radio::transmit_object_message_to_contact(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                id,
                RadioMessage::NeedToMove,
                rules,
            ) == RadioResponse::Roger
        {
            let _ = sim.mission_queue_exact(
                id,
                MissionId::from_known(MissionType::Repair),
                0,
                sim.session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
        }
    }

    let frames = rules.mission_control.rate_frames(current);
    rate_delay(
        &mut sim.scenario_rng,
        frames,
        if obj.unit_repair { 1 } else { 3 },
    )
}

fn mission_attack(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) -> i32 {
    let Some((target, weapon)) = attack_prelude(sim, id, rules) else {
        return 1;
    };
    let mut code = fire_error_at(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        id,
        Some(target),
        weapon,
        true,
    );
    if code == FireError::Facing
        && voxel_turret_snaps(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            rules,
            target,
        )
    {
        code = fire_error_at(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.power_states,
            rules,
            id,
            Some(target),
            weapon,
            true,
        );
    }
    attack_arm(
        sim,
        id,
        rules,
        target,
        weapon,
        code,
        ctx,
        bridge_state_changed,
    )
}

fn attack_prelude(sim: &mut Simulation, id: u64, rules: &RuleSet) -> Option<(TargetKind, i32)> {
    let entity = sim.substrate.entities.get(id)?;
    let Some(target) = entity.attack_target.target() else {
        let _ = sim.assign_target_represented(
            id,
            None,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        clear_support_count(&mut sim.substrate, id);

        planning_enter_idle(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.planning,
            id,
            rules,
            true,
        );
        if !waits(&sim.substrate.entities, id) {
            queue_and_commence(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                MissionType::Guard,
                rules,
            );
        }
        return None;
    };
    let weapon = select_weapon(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        rules,
        id,
        Some(target),
    );
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.mission_leaf.set_building_ready_latch(1);
    }
    Some((target, weapon))
}

fn attack_arm(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
    weapon: i32,
    code: FireError,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) -> i32 {
    match code {
        FireError::Ok => {
            fire_arm(sim, id, rules, target, weapon, ctx, bridge_state_changed);

            if !gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Increase,
                &mut ctx.effects,
            ) {
                advance_turret_anim(&mut sim.substrate, id);
            }
            1
        }

        FireError::Ammo | FireError::Illegal | FireError::Cant | FireError::Range => {
            let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
            clear_support_count(&mut sim.substrate, id);

            planning_enter_idle(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.planning,
                id,
                rules,
                true,
            );
            if waits(&sim.substrate.entities, id) {
                return 1;
            }

            gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Update,
                &mut ctx.effects,
            );
            queue_and_commence(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                MissionType::Guard,
                rules,
            );
            clear_ai_counter(&mut sim.substrate, id);
            1
        }

        FireError::Facing | FireError::Rearm => {
            aim_turret(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
                target,
            );
            if !gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Increase,
                &mut ctx.effects,
            ) && code == FireError::Rearm
            {
                advance_turret_anim(&mut sim.substrate, id);
            }
            2
        }

        FireError::Cloaked => {
            crate::sim::combat::world_fire::start_uncloaking_to_fire(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.receiver_fixture,
                &mut sim.sound_events,
                rules,
                id,
            );
            gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Update,
                &mut ctx.effects,
            );
            aim_turret(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
                target,
            );
            clear_ai_counter(&mut sim.substrate, id);
            1
        }

        FireError::Busy => {
            gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Update,
                &mut ctx.effects,
            );
            1
        }

        FireError::Rotating | FireError::Moving | FireError::MustDeploy => {
            aim_turret(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
                target,
            );
            clear_ai_counter(&mut sim.substrate, id);
            1
        }
    }
}

fn waits(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.mission.effective() == MissionId::from_known(MissionType::Deliberate)
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PrismSupport {
    count: i32,
}

impl PrismSupport {

    pub(crate) const fn count(self) -> i32 {
        self.count
    }

    fn recruit(&mut self) {
        self.count = self.count.wrapping_add(1);
    }

    fn reset(&mut self) {
        self.count = 0;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, count: i32) {
        self.count = count;
    }
}

fn clear_support_count(substrate: &mut ObjectSubstrate, id: u64) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.building.prism_support_count.reset();
    }
}

fn clear_ai_counter(substrate: &mut ObjectSubstrate, id: u64) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.mission.clear_ai_counter();
    }
}

fn is_gattling(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|obj| obj.is_gattling)
    })
}

fn gattling_step(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    call: StageCall,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> bool {
    if !is_gattling(&substrate.entities, interner, id, rules) {
        return false;
    }
    let Some(ticks) = substrate
        .entities
        .get(id)
        .map(|entity| entity.mission.ai_counter() as i32)
    else {
        return false;
    };
    match call {
        StageCall::Increase => gattling_increase(
            &mut substrate.entities,
            interner,
            session,
            main_rng,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            id,
            rules,
            ticks,
            effects,
        ),
        StageCall::Update => gattling_update(
            &mut substrate.entities,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            id,
            rules,
            ticks,
            effects,
        ),
    }
    clear_ai_counter(&mut *substrate, id);
    true
}

fn advance_turret_anim(substrate: &mut ObjectSubstrate, id: u64) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.turret_anim_frame.advance();
    }
}

pub(super) fn gattling_idle(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
    rules: &RuleSet,
) {
    if !super::ai_alive(&*substrate, id) {
        return;
    }
    let Some(obj) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    let now = session.binary_frame() as i32;
    let refills = !obj.hospital && !obj.armory();

    let Some(entity) = substrate.entities.get_mut_if(id, |entity| {
        obj.is_gattling
            || (refills && (rules.ares() || entity.ammo().is_some_and(TechnoAmmo::is_empty)))
    }) else {
        return;
    };
    if obj.is_gattling && entity.gattling.value() > 0 {
        entity.turret_anim_frame.advance();
    }

    if refills {
        if rules.ares() {
            entity.reload_techno_ammo(obj, now, rules.ares());
        } else if let Some(ammo) = entity.ammo_mut() {
            ammo.refill_empty_from_type(obj.ammo);
        }
    }
    if !obj.is_gattling {
        return;
    }
    if entity.mission.effective() == MissionId::from_known(MissionType::Attack) {
        return;
    }
    let since = now.wrapping_sub(entity.last_fire_frame.frame() as i32);
    if since > rules.general.guard_area_targeting_delay.wrapping_add(5) {
        let elite = is_elite(entity);
        entity.gattling.idle_decay(&obj.gattling_stages, elite);
    }
    if entity.gattling.value() > 0 {
        entity.turret_anim_frame.advance();
    }
}

fn fire_arm(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
    weapon: i32,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) {

    let first_upgrade = sim.substrate.entities.get(id).and_then(|entity| {
        let upgrades = entity.building_upgrades();
        (upgrades.count() != 0)
            .then(|| upgrades.types()[0])
            .flatten()
            .and_then(|type_ref| sim.interner.object_type(type_ref, rules))
    });
    if let Some(upgrade) = first_upgrade {
        if combat_weapon::has_shared_or_bursting_weapons(upgrade, rules) {
            for weapon in [0, 1] {

                if let Some(target) = sim
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| entity.attack_target.target())
                {
                    *bridge_state_changed |= sim
                        .commit_fire_visit(
                            crate::sim::combat::world_fire::FireVisit::Building {
                                id,
                                shot: BuildingShot::Mission { weapon, target },
                            },
                            rules,
                            ctx.overlay_registry,
                            &mut ctx.effects,
                        )
                        .bridge_state_changed;
                }
            }
        }
        return;
    }
    let Some(obj) = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| sim.interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    if rules.ares() {

        if ares_prism_forwarding::mission_attack_prism(sim, id, rules, obj) {
            return;
        }
    } else if rules.is_prism_type(obj) {
        prism_arm(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            id,
            rules,
            obj,
        );
        return;
    }
    match rules
        .art()
        .resolve_metadata_entry(&obj.id, &obj.image)
        .filter(|art| art.is_anim_delayed_fire)
    {
        Some(art) => {
            let slot = if weapon == 1 {
                WeaponSlot::Secondary
            } else {
                WeaponSlot::Primary
            };
            arm_delayed_fire(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                rules,
                obj,
                art.delayed_fire_delay,
                DelayedFire::Weapon(slot),
            );
        }
        None => {
            *bridge_state_changed |= sim
                .commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::Building {
                        id,
                        shot: BuildingShot::Mission { weapon, target },
                    },
                    rules,
                    ctx.overlay_registry,
                    &mut ctx.effects,
                )
                .bridge_state_changed;
        }
    }
}

fn arm_delayed_fire(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
    delay: i32,
    fire: DelayedFire,
) {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    entity.building.pending_building_fire.arm(delay, fire);
    let damaged =
        requested_damage_state(entity.health, obj.strength, rules.general.condition_yellow);
    clear_building_anim_slot(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *fog,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *expiry_listeners,
        smudge_grid_slot.as_ref(),
        &mut *alpha_shapes,
        id,
        ACTIVE_ANIM_SLOT,
    );
    let _ = set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        SPECIAL_ANIM_SLOT,
        damaged,
        false,
        0,
        rules,
    );
}

fn prism_arm(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
) {
    let delay = rules
        .art()
        .resolve_metadata_entry(&obj.id, &obj.image)
        .map_or(0, |art| art.delayed_fire_delay);
    let Some(master) = substrate.entities.get(id) else {
        return;
    };
    let supporter = (master.building.prism_support_count.count() < rules.general.prism_support.max)
        .then(|| {
            prism_supporter(
                &substrate.entities,
                &*interner,
                houses,
                session.binary_frame(),
                id,
                rules,
                obj,
            )
        })
        .flatten();
    let Some(supporter) = supporter else {
        arm_delayed_fire(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
            obj,
            delay,
            DelayedFire::Weapon(WeaponSlot::Primary),
        );
        return;
    };
    if let Some(master) = substrate.entities.get_mut(id) {
        master.building.prism_support_count.recruit();
    }

    let Some(master) = substrate.entities.get(id) else {
        return;
    };
    let to = fire_coord::fire_coordinate(
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        session.binary_frame(),
        rules,
        &fire_coord::FireSource::of_entity(master),
        obj,
        0,
        (master.seldom.weapon_burst.index() & 1) as u8,
        crate::rules::flh::Flh::default(),
    )
    .coord;
    arm_delayed_fire(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        supporter,
        rules,
        obj,
        delay,
        DelayedFire::SupportBeam { to },
    );
}

fn prism_supporter(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
) -> Option<u64> {
    let master = entities.get(id)?;
    let house = houses.get(&master.owner())?;
    let now = binary_frame as i32;
    let location = |entity: &crate::sim::game_entity::GameEntity| {
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        [coord.x, coord.y, coord.z]
    };
    let origin = location(master);
    let attack = MissionId::from_known(MissionType::Attack);
    let mut best: Option<(u64, i32)> = None;
    for &candidate_id in house.base_projection().buildings() {
        let Some(candidate) = entities.get(candidate_id) else {
            continue;
        };

        let admitted = candidate.lifecycle.object_alive()
            && candidate.type_ref() == master.type_ref()
            && candidate.seldom.rearm_timer.remaining(now) == 0
            && candidate.building.pending_building_fire.remaining_ticks() == 0
            && candidate.drain.draining_me().is_none()
            && candidate.mission.effective() != attack
            && candidate_id != id
            && !(rules.npatch_fixes() && candidate.in_construction_bstate());
        if !admitted {
            continue;
        }
        let distance = crate::util::native_x87::distance_3d_leptons(origin, location(candidate));
        let range = combat_weapon::weapon_range(master, obj, 1, entities, rules, interner);
        if distance > range {
            continue;
        }
        if best.is_none_or(|(_, nearest)| distance < nearest) {
            best = Some((candidate_id, distance));
        }
    }
    best.map(|(supporter, _)| supporter)
}

pub(super) fn process_delayed_fire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };

    if entity.death.is_dying() || entity.health.current() == 0 {
        return;
    }
    if rules.ares() {
        ares_prism_forwarding::update_prism(sim, id, rules, ctx, bridge_state_changed);
    } else {
        stock_delayed_fire(sim, id, rules, ctx, bridge_state_changed);
    }
}

fn stock_delayed_fire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) {
    let now = sim.session.binary_frame() as i32;

    let Some(entity) = sim.substrate.entities.get_mut_if(id, |entity| {
        !entity.death.is_dying()
            && entity.health.current() != 0
            && entity.building.pending_building_fire.pending().is_some()
    }) else {
        return;
    };
    let Some(fire) = entity.building.pending_building_fire.count_down() else {
        return;
    };
    match fire {
        DelayedFire::Weapon(slot) => {
            let Some(target) = entity.attack_target.target() else {
                return;
            };
            let weapon = match slot {
                WeaponSlot::Primary => 0,
                WeaponSlot::Secondary => 1,
            };
            if fire_error_at(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                id,
                Some(target),
                weapon,
                true,
            ) == FireError::Ok
            {
                *bridge_state_changed |= sim
                    .commit_fire_visit(
                        crate::sim::combat::world_fire::FireVisit::Building {
                            id,
                            shot: BuildingShot::Delayed { slot, target },
                        },
                        rules,
                        ctx.overlay_registry,
                        &mut ctx.effects,
                    )
                    .bridge_state_changed;
            }
        }
        DelayedFire::SupportBeam { to } => {
            crate::sim::combat::laser::support(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.lifecycle_outputs,
                sim.resolved_terrain.as_ref(),
                rules,
                id,
                to,
            );
            let entity = sim
                .substrate
                .entities
                .get_mut(id)
                .expect("live support source");
            entity.building.prism_support_count.reset();
            entity
                .seldom
                .rearm_timer
                .start(now, rules.general.prism_support.delay);
        }
    }
}

fn support_multiplier(modifier: i32, count: i32) -> i32 {
    let scaled = (modifier.wrapping_mul(count).wrapping_add(100) as u32) << 8;
    (scaled / 100) as i32
}

pub(super) fn building_weapon0_aims(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    weapon_at_index(entities, interner, rules, id, 0).is_some_and(|weapon| {
        !rules
            .weapon_projectile(weapon)
            .is_some_and(|projectile| projectile.aa)
    })
}

fn voxel_turret_snaps(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
) -> bool {
    let now = binary_frame;
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !(entity.building_upgrades().has_turret(obj, rules, interner) && obj.turret_anim_is_voxel) {
        return false;
    }
    let Some(direction) = fire_coord::building_direction_to(
        &*entities,
        interner,
        terrain_objects,
        terrain,
        rules,
        entity,
        target,
    ) else {
        return false;
    };
    let delta = i32::from(entity.body_facing_current(now).wrapping_sub(direction) as i16);
    let rot_step = i32::from(((obj.turret_rot as u8 as u16) << 8) as i16).abs();
    if obj.turret_rot != 0 && delta.abs() > rot_step {
        return false;
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.body_facing.snap(direction, now);
    }
    true
}

fn aim_turret(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
) {
    let now = binary_frame;
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(desired) = fire_coord::building_direction_to(
        &*entities,
        interner,
        terrain_objects,
        terrain,
        rules,
        entity,
        target,
    ) else {
        return;
    };
    if let Some(entity) = entities.get_mut(id) {
        entity.body_facing.set(desired, now);
    }
}

pub(super) fn range_drop(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };

    if entity.death.is_dying() || entity.health.current() == 0 {
        return;
    }
    let Some(target) = entity.attack_target.target() else {
        return;
    };
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
    );
    if can_fire_at(
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        target,
        weapon,
    ) {
        return;
    }
    if let TargetKind::Entity(target_id) = target
        && entities.get(target_id).is_some_and(|target| {
            target.category() == EntityCategory::Aircraft
                && !crate::sim::movement::air_movement::is_low_flying(
                    target,
                    terrain,
                    Some((rules, interner)),
                )
        })
    {
        return;
    }
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
}

pub(crate) fn building_admits_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    requested: Option<TargetKind>,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    if entity.category() != EntityCategory::Structure {
        return true;
    }
    if entity.mission.current().known() == Some(MissionType::Selling)
        || building_operational_state(
            entities,
            interner,
            power_states,
            session.binary_frame(),
            id,
            rules,
        ) == Some(false)
    {
        return false;
    }
    let Some(target) = requested else {
        return true;
    };
    if !building_weapon0_aims(entities, interner, rules, id) {
        return true;
    }
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
    );
    can_fire_at(
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        target,
        weapon,
    )
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fixture_building_visit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        let mut ctx = ObjectAiCtx {
            overlay_registry,
            ..Default::default()
        };
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.attack_target.target().is_some())
        {
            let _ = mission_attack(self, id, rules, &mut ctx, &mut false);
        }
        process_delayed_fire(self, id, rules, &mut ctx, &mut false);
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn take_support_bonus(&mut self, id: u64, rules: &RuleSet) -> i32 {
        if rules.ares() {
            self.ares_prism_shot_multiplier(id)
        } else {
            self.stock_support_bonus(id, rules)
        }
    }

    fn stock_support_bonus(&mut self, id: u64, rules: &RuleSet) -> i32 {
        let Some(entity) = self.entities.get_mut(id) else {
            return ProjectilePayload::UNSCALED;
        };
        let count = entity.building.prism_support_count.count();
        if count == 0 {
            return ProjectilePayload::UNSCALED;
        }
        entity.building.prism_support_count.reset();
        support_multiplier(rules.prism_support_modifier(), count)
    }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_missions_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "prism_support_tests.rs"]
mod prism_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_gattling_tests.rs"]
mod gattling_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_construction_tests.rs"]
mod construction_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_opening_oracle_tests.rs"]
mod opening_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "factory_unload_tests.rs"]
mod factory_unload_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "../../docking/building_repair_service_oracle_tests.rs"]
mod repair_service_oracle_tests;
