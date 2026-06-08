#[cfg(all(test, tests_sim_superweapon))]
#[path = "ai_fire_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::capture_manager::can_be_perma_mind_controlled;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::team_leader;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::building_operational_state;
use crate::sim::world::cell_objects;
use crate::sim::world::entity_display_layer;
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::house_random_cell_in_zone;
use crate::util::lepton::lepton_to_cell_packed;

const NO_CELL: (i16, i16) = (0, 0);

const GENETIC_MUTATOR_SPREAD_BAND: usize = 1;

const PSYCHIC_DOMINATOR_SPREAD_BAND: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AiFireArm {

    MultiMissile,

    LightningStorm,

    GroundRallyPoint,

    PsychicDominator,

    GeneticMutator,

    ForceShield,

    IonCannon,

    None,
}

impl AiFireArm {

    const fn of(kind: SuperWeaponKind, ares: bool) -> Self {
        match kind {
            SuperWeaponKind::MultiMissile => Self::MultiMissile,
            SuperWeaponKind::LightningStorm => Self::LightningStorm,
            SuperWeaponKind::ParaDrop
            | SuperWeaponKind::AmerParaDrop
            | SuperWeaponKind::SpyPlane
            | SuperWeaponKind::PsychicReveal => Self::GroundRallyPoint,
            SuperWeaponKind::UnitDelivery => {
                if ares {
                    Self::GroundRallyPoint
                } else {
                    Self::None
                }
            }
            SuperWeaponKind::PsychicDominator => Self::PsychicDominator,
            SuperWeaponKind::GeneticConverter => Self::GeneticMutator,
            SuperWeaponKind::ForceShield => Self::ForceShield,
            SuperWeaponKind::IonCannon => Self::IonCannon,
            SuperWeaponKind::GenericWarhead => Self::None,
            SuperWeaponKind::IronCurtain
            | SuperWeaponKind::ChronoSphere
            | SuperWeaponKind::ChronoWarp
            | SuperWeaponKind::NoEffect
            | SuperWeaponKind::HunterSeeker
            | SuperWeaponKind::Protect
            | SuperWeaponKind::Battery
            | SuperWeaponKind::SonarPulse
            | SuperWeaponKind::EMPulse
            | SuperWeaponKind::Firestorm
            | SuperWeaponKind::DropPod => Self::None,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AiFireEvent {

    TryFire,

    BestRallyTarget,

    TailArm(AiFireArm, InternedId),

    Fire(InternedId, (u16, u16)),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    pub(crate) static AI_FIRE_LOG: std::cell::RefCell<Option<Vec<AiFireEvent>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn observe(event: AiFireEvent) {
    AI_FIRE_LOG.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(event);
        }
    });
}

pub(crate) fn try_fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    #[cfg(any(test, feature = "test-support"))]
    observe(AiFireEvent::TryFire);
    let ares = rules.ares_form();
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    let human = house.is_controlled_by_human(sim.session.rule_policy());
    if !ares && human {
        return;
    }

    for name in &rules.super_weapon_order {
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        let Some(sw_type_id) = sim.interner.get(name) else {
            continue;
        };
        if ares
            && human
            && rules
                .super_weapon_target_policy(name)
                .is_none_or(|policy| !policy.auto_fire())
        {
            continue;
        }
        if !super::is_charged(&sim.super_weapons, owner, sw_type_id) {
            continue;
        }

        if (ares || cfg!(feature = "phobos"))
            && !super::super_weapon_available(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                &sim.super_weapons,
                rules,
                owner,
                &sw.id,
            )
        {
            continue;
        }
        if ares
            && sw.kind == SuperWeaponKind::UnitDelivery
            && !super::unit_delivery::configured(&sim.interner, &sim.houses, rules, owner, sw)
        {
            continue;
        }

        if ares
            && (!super::money::configuration_supported(sw)
                || !super::money::can_afford(&sim.houses, owner, sw))
        {
            continue;
        }
        if ares && rules.super_weapon_target_policy(name).is_some() {

            if sim.super_weapons[&owner][&sw_type_id].charge_drain_state() != 2 {
                fire_extension_automatic(
                    sim,
                    rules,
                    owner,
                    sw_type_id,
                    registry,
                    frame_effects,
                    false,
                );
            }
            continue;
        }
        let arm = AiFireArm::of(sw.kind, ares);
        #[cfg(any(test, feature = "test-support"))]
        if matches!(
            arm,
            AiFireArm::GroundRallyPoint | AiFireArm::PsychicDominator | AiFireArm::GeneticMutator
        ) {
            observe(AiFireEvent::TailArm(arm, sw_type_id));
        }
        let cell = match arm {
            AiFireArm::MultiMissile => rally_target(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                owner,
                registry,
            ),
            AiFireArm::LightningStorm if !super::lightning_storm::raging(&sim.lightning_storm) => {
                rally_target(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.terrain_objects,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &sim.team_script_vm,
                    &sim.houses,
                    sim.zone_grid.as_ref(),
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.power_states,
                    rules,
                    owner,
                    registry,
                )
            }
            AiFireArm::GroundRallyPoint => ground_rally_point(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                owner,
                registry,
            ),
            AiFireArm::PsychicDominator => psychic_dominator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.psychic_dominator,
                sim.session.binary_frame(),
                rules,
                owner,
            ),
            AiFireArm::GeneticMutator => genetic_mutator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                rules,
                owner,
            ),
            AiFireArm::ForceShield => sim.houses.get(&owner).and_then(|house| {
                force_shield_target(house, rules, sim.session.binary_frame() as i32)
            }),
            AiFireArm::IonCannon => ion_cannon_target(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &mut sim.scenario_rng,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                rules,
                owner,
            ),
            AiFireArm::LightningStorm | AiFireArm::None => None,
        };
        if let Some(cell) = cell {
            sim.fire_super_weapon(
                rules,
                owner,
                sw_type_id,
                cell,
                registry,
                frame_effects,
                true,
            );
        }
    }
}

fn extension_constraints(
    houses: &crate::sim::houses::Houses,
    power_states: &PowerStates,
    lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    binary_frame: u32,
    owner: InternedId,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    manual: bool,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let constraints = policy.constraints();
    let observations = house.target_constraints_observations();
    if manual {
        return constraints.allows_manual_fire(observations);
    }
    let power = power_states.get(&owner);
    constraints.allows_automatic_fire(
        observations,
        crate::rules::superweapon_targeting::AutomaticConstraintObservations {
            lightning_storm_active: super::lightning_storm::raging(lightning_storm),
            dominator_active: super::psychic_dominator::active(psychic_dominator),
            last_building_attack_frame: house.strategy_emergency().last_building_attack_frame(),
            frame: binary_frame as i32,
            power_output: power.map_or(0, |power| power.total_output()),
            power_drain: power.map_or(0, |power| power.total_drain()),
        },
    )
}

pub(super) fn manual_cameo_refusal(
    rules: &RuleSet,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    native_can_fire: bool,
    can_afford: bool,
    constraints_blocked: bool,
    unstoppable: bool,
) -> Option<super::AresCameoRefusal> {
    use super::AresCameoRefusal as R;
    let manual_disabled = rules
        .super_weapon_target_policy(&sw.id)
        .is_some_and(|policy| policy.auto_fire() && !policy.manual_fire());
    if !native_can_fire && !manual_disabled {
        Some(R::NotReady)
    } else if !can_afford {
        Some(R::InsufficientFunds)
    } else if constraints_blocked {
        Some(R::CannotFire)
    } else if manual_disabled {
        Some(R::ManualFireDisabled)
    } else {
        unstoppable.then_some(R::Unstoppable)
    }
}

pub(super) fn fire_extension_automatic(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_id: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    manual: bool,
) -> bool {
    let Some(sw) = rules.super_weapon(sim.interner.resolve(sw_id)) else {
        return false;
    };
    let Some(policy) = rules.super_weapon_target_policy(&sw.id) else {
        return false;
    };
    if !super::money::can_afford(&sim.houses, owner, sw) {
        return false;
    }
    if !super::super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        owner,
        &sw.id,
    ) {
        return false;
    }
    if !extension_constraints(
        &sim.houses,
        &sim.power_states,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        sim.session.binary_frame(),
        owner,
        policy,
        manual,
    ) {
        return false;
    }
    let Some(cell) = extension_target(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.super_weapons,
        rules,
        owner,
        sw,
        policy,
        registry,
    ) else {
        return false;
    };
    let _ = sim.fire_super_weapon_selected(
        rules,
        owner,
        sw_id,
        cell,
        registry,
        effects,
        super::SuperWeaponTargetSource::SelectedAutomatic,
        None,
    );

    true
}

fn extension_target(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(u16, u16)> {
    use crate::rules::superweapon_targeting::{AiTargetPreference as P, AiTargetingMode as M};

    let data = super::targeting::prepare(
        &substrate.entities,
        interner,
        session,
        alliances,
        houses,
        terrain,
        power_states,
        super_weapons,
        rules,
        owner,
        sw,
    );
    let house = houses.get(&owner)?;
    if policy.preference() == P::Offensive && house.preferred_super_weapon_target() != (0, 0) {
        return Some(house.preferred_super_weapon_target());
    }

    let kind = house.preferred_super_weapon_target_kind();
    match policy.mode() {
        M::None | M::IronCurtain => None,
        M::NoTarget | M::HunterSeeker | M::Attack | M::LowPower | M::LowPowerAttack => Some((0, 0)),
        M::PsychicDominator => ares_spread_target(
            &substrate.occupancy,
            &substrate.entities,
            interner,
            terrain_objects,
            fog,
            alliances,
            terrain,
            session.binary_frame(),
            rules,
            owner,
            sw,
            policy,
            &data,
            false,
        ),
        M::GeneticMutator => ares_spread_target(
            &substrate.occupancy,
            &substrate.entities,
            interner,
            terrain_objects,
            fog,
            alliances,
            terrain,
            session.binary_frame(),
            rules,
            owner,
            sw,
            policy,
            &data,
            true,
        ),
        M::Offensive => offensive_target(
            playfield_bounds,
            &substrate.occupancy,
            &substrate.entities,
            interner,
            production,
            &mut *rng,
            fog,
            alliances,
            houses,
            terrain,
            rules,
            owner,
            sw,
            policy,
            &data,
        ),
        M::Nuke | M::LightningStorm => {

            if kind == 1 {
                offensive_target(
                    playfield_bounds,
                    &substrate.occupancy,
                    &substrate.entities,
                    interner,
                    production,
                    &mut *rng,
                    fog,
                    alliances,
                    houses,
                    terrain,
                    rules,
                    owner,
                    sw,
                    policy,
                    &data,
                )
            } else {
                let cell = find_team_target(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    session,
                    rng,
                    fog,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    zone_grid,
                    path_grid,
                    terrain,
                    overlays,
                    power_states,
                    rules,
                    owner,
                    kind,
                    registry,
                );
                (cell != NO_CELL).then_some((cell.0 as u16, cell.1 as u16))
            }
        }
        M::ParaDrop => {
            let cell = ground_rally_point(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                type_tech_levels,
                terrain_objects,
                session,
                rng,
                fog,
                alliances,
                active_wave_links,
                teams,
                houses,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                power_states,
                rules,
                owner,
                registry,
            )?;
            super::targeting::check_with_data(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                fog,
                alliances,
                terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                &data,
            )
            .is_ok()
            .then_some(cell)
        }
        M::ForceShield => {
            let cell =
                force_shield_target(houses.get(&owner)?, rules, session.binary_frame() as i32)?;
            super::targeting::check_with_data(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                fog,
                alliances,
                terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                &data,
            )
            .is_ok()
            .then_some(cell)
        }

        M::DropPod => {
            let zone = rng.next_range_i32_inclusive(1, 4);
            let seed = house_random_cell_in_zone(
                playfield_bounds,
                playfield_size_height,
                &mut *rng,
                houses,
                terrain,
                owner,
                zone,
            )?;
            let cell = nearby_passable_cell(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                terrain_objects,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                session.binary_frame(),
                seed,
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: SpeedType::Foot,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .filter(|&cell| cell != (0, 0))?;
            super::targeting::check_with_data(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                fog,
                alliances,
                terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                &data,
            )
            .is_ok()
            .then_some(cell)
        }

        M::SelfTarget => houses
            .get(&owner)?
            .base_projection()
            .buildings()
            .iter()
            .find_map(|&id| {
                let building = substrate.entities.get(id)?;
                if !super::building_has_super_weapon(
                    &substrate.entities,
                    interner,
                    session,
                    houses,
                    super_weapons,
                    rules,
                    building,
                    &sw.id,
                ) || building_operational_state(
                    &substrate.entities,
                    interner,
                    power_states,
                    session.binary_frame(),
                    id,
                    rules,
                ) != Some(true)
                {
                    return None;
                }
                let coord = crate::sim::movement::ground_pose::object_get_coords(building, terrain);
                let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
                super::targeting::check_with_data(
                    &substrate.occupancy,
                    &substrate.entities,
                    interner,
                    fog,
                    alliances,
                    terrain,
                    rules,
                    owner,
                    sw,
                    cell,
                    true,
                    &data,
                )
                .is_ok()
                .then_some(cell)
            }),

        M::Stealth | M::Base | M::MultiMissile | M::EnemyBase | M::LightningRandom => None,
    }
}

fn potential_targets(
    entity_store: &EntityStore,
    mask: crate::rules::superweapon_targeting::TargetMask,
) -> impl Iterator<Item = &GameEntity> {
    use crate::rules::superweapon_targeting::TargetMask as T;
    let entities = entity_store;
    let buildings = mask.intersects(T::BUILDING);
    let feet = mask.intersects(T::INFANTRY) || mask.intersects(T::UNIT);
    let array = if buildings && !feet {
        1
    } else if buildings || !feet {
        0
    } else if mask.intersects(T::INFANTRY) && !mask.intersects(T::UNIT) {
        2
    } else {
        3
    };
    let count = match array {
        1 => entities.building_registry_len(),
        2 => entities.infantry_registry_len(),
        3 => entities.foot_registry_len(),
        _ => entities.techno_registry_len(),
    };
    (0..count)
        .filter_map(move |index| match array {
            1 => entities.building_registry_at(index),
            2 => entities.infantry_registry_at(index),
            3 => entities.foot_registry_at(index),
            _ => entities.techno_registry_at(index),
        })
        .filter_map(move |id| entities.get(id))
}

fn rally_target(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(u16, u16)> {
    let house = houses.get(&owner)?;
    let enemy = house.enemy_house()?;
    let preferred = house.preferred_super_weapon_target();
    let kind = house.preferred_super_weapon_target_kind();

    if preferred != (0, 0) {
        return Some(preferred);
    }
    let (x, y) = if kind == 1 {
        #[cfg(any(test, feature = "test-support"))]
        observe(AiFireEvent::BestRallyTarget);
        find_best_rally_target(
            playfield_bounds,
            &substrate.entities,
            interner,
            production,
            &mut *rng,
            houses,
            terrain,
            rules,
            owner,
            enemy,
            RallyLadder::BestRally,
        )
    } else {
        find_team_target(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            rules,
            owner,
            kind,
            registry,
        )
    };

    ((x, y) != NO_CELL).then_some((x as u16, y as u16))
}

fn find_team_target(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    quarry: i32,
    registry: Option<&OverlayTypeRegistry>,
) -> (i16, i16) {
    let Some(team) = teams
        .teams_in_order()
        .find(|team| team.owner() == owner)
        .map(|team| team.id())
    else {
        return NO_CELL;
    };
    let Some(leader) = team_leader(
        object_placement_scope_depth,
        &substrate.entities,
        interner,
        teams,
        team,
        rules,
    ) else {
        return NO_CELL;
    };
    let Some(entity) = substrate.entities.get(leader) else {
        return NO_CELL;
    };
    let origin = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    let Some(target) = greatest_threat_represented(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        rules,
        registry,
        leader,
        crate::sim::combat::ScanMission::Quarry {
            mask: crate::sim::combat::quarry_mask(quarry),
            only_target_house_enemy: true,
        },
        Some([origin.x, origin.y, origin.z]),
    ) else {
        return NO_CELL;
    };

    let target = match target {
        crate::sim::combat::TargetKind::Entity(target) => target,
        crate::sim::combat::TargetKind::Cell(x, y) => return (x as i16, y as i16),
    };
    let Some(entity) = substrate.entities.get(target) else {
        return NO_CELL;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    (
        crate::util::lepton::lepton_to_cell_packed(coord.x),
        crate::util::lepton::lepton_to_cell_packed(coord.y),
    )
}

fn find_best_rally_target(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rng: &mut SimRng,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
    enemy: InternedId,
    ladder: RallyLadder,
) -> (i16, i16) {
    let Some(house) = houses.get(&owner) else {
        return NO_CELL;
    };
    let entries: Vec<RallyEntry> = entities
        .values()
        .map(|entity| {
            rally_entry(
                playfield_bounds,
                entities,
                interner,
                production,
                terrain,
                rules,
                house,
                Some(enemy),
                entity,
                ladder,
            )
        })
        .collect();
    let ares = ladder == RallyLadder::BestRally && rules.ares_form();
    pick_best_rally_target(&entries, &mut *rng, ares, rules.npatch_fixes())
}

fn ion_cannon_target(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rng: &mut SimRng,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    let enemy = houses.get(&owner)?.enemy_house()?;
    let (x, y) = find_best_rally_target(
        playfield_bounds,
        entities,
        interner,
        production,
        rng,
        houses,
        terrain,
        rules,
        owner,
        enemy,
        RallyLadder::IonCannon,
    );
    ((x, y) != NO_CELL).then_some((x as u16, y as u16))
}

fn offensive_target(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    data: &super::targeting::TargetingData,
) -> Option<(u16, u16)> {
    let house = houses.get(&owner)?;
    let enemy = house.enemy_house();
    let mut best = 0;
    let mut picks = Vec::new();
    let mask = policy.automatic().target;
    for entity in potential_targets(entities, mask) {
        if enemy.is_some_and(|enemy| entity.owner() != enemy) {
            continue;
        }
        let entry = rally_entry(
            playfield_bounds,
            entities,
            interner,
            production,
            terrain,
            rules,
            house,
            enemy,
            entity,
            RallyLadder::BestRally,
        );
        let cell = (entry.cell.0 as u16, entry.cell.1 as u16);
        if !entry.candidate
            || !entry.in_playfield
            || entry.cloaked
            || entry.value < best
            || super::targeting::check_with_data(
                occupancy, entities, interner, fog, alliances, terrain, rules, owner, sw, cell,
                true, data,
            )
            .is_err()
        {
            continue;
        }
        if entry.value > best {
            best = entry.value;
            picks.clear();
        }
        picks.push(cell);
    }
    if picks.is_empty() {
        return None;
    }
    let last = i32::try_from(picks.len() - 1).unwrap_or(i32::MAX);
    let cell = picks[rng.next_range_i32_inclusive(0, last) as usize];
    (cell != (0, 0)).then_some(cell)
}

fn ares_spread_target(
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    fog: &FogState,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    data: &super::targeting::TargetingData,
    genetic: bool,
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain?;
    let entities = entity_store;
    let infantry = |member: &CellObjectMember| {
        counted(entity_store, member, |entity| {
            entity.category() == EntityCategory::Infantry
        })
    };
    let foot = |member: &CellObjectMember| {
        counted(entity_store, member, |entity| {
            entity.category() != EntityCategory::Structure
        })
    };
    let mask = policy.automatic().target;
    let (id, _) = best_spread_center(
        terrain,
        potential_targets(entity_store, mask),
        crate::sim::combat::cell_spread::sweep(if genetic { 1 } else { 3 }),
        |entity| {
            if genetic && entity.on_bridge() {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            }
        },
        |cell, layer| {
            cell_objects(occupancy, terrain_objects, cell, layer)
                .skip_while(|member| genetic && !infantry(member))
                .take_while(|member| {
                    if genetic {
                        infantry(member)
                    } else {
                        foot(member)
                    }
                })
                .filter(|member| {
                    counted(entity_store, member, |entity| {
                        hostile_and_low(interner, alliances, rules, terrain, owner, entity)
                            && !entity.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
                            && (genetic
                                || can_be_perma_mind_controlled(
                                    entity_store,
                                    interner,
                                    resolved_terrain,
                                    binary_frame,
                                    entity.stable_id(),
                                    rules,
                                ))
                    })
                })
                .count()
        },
        |cell| {
            super::targeting::check_with_data(
                occupancy,
                entity_store,
                interner,
                fog,
                alliances,
                resolved_terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                data,
            )
            .is_ok()
        },
    )?;

    let at = crate::sim::movement::ground_pose::object_get_coords(entities.get(id)?, Some(terrain));
    Some(((at.x / 256) as u16, (at.y / 256) as u16))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RallyEntry {

    candidate: bool,

    value: i32,

    cell: (i16, i16),

    in_playfield: bool,

    cloaked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RallyLadder {

    BestRally,

    IonCannon,
}

fn rally_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    house: &HouseState,
    enemy: Option<InternedId>,
    entity: &crate::sim::game_entity::GameEntity,
    ladder: RallyLadder,
) -> RallyEntry {
    let id = entity.stable_id();
    let (candidate, value) = if enemy.is_none_or(|enemy| entity.owner() == enemy) {
        let standing = entity_display_layer(entities, interner, terrain, id, rules)
            == Some(crate::sim::world::display_layers::DisplayLayer::GROUND)
            && entity.is_object_alive()
            && !entity.lifecycle.in_limbo();
        let candidate = standing
            || (house.difficulty() == HouseDifficulty::Hard
                && production.factories().is_building(id));
        let ty = interner.object_type(entity.type_ref(), rules);
        let value = match ladder {
            RallyLadder::BestRally => rally_value(entity.category(), ty, rules, house),
            RallyLadder::IonCannon => {
                ion_cannon_value(entity.category(), ty, entity.health.current(), rules, house)
            }
        };
        (candidate, value)
    } else {
        (false, 0)
    };
    let coords = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    let cell = (
        lepton_to_cell_packed(coords.x),
        lepton_to_cell_packed(coords.y),
    );
    RallyEntry {
        candidate,
        value,
        cell,
        in_playfield: ladder == RallyLadder::IonCannon
            || crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                terrain,
                None,
            ),
        cloaked: entity.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
            || entity.building_cloak_stage() == 15,
    }
}

fn rally_value(
    category: EntityCategory,
    ty: Option<&ObjectType>,
    rules: &RuleSet,
    house: &HouseState,
) -> i32 {
    let values = &rules.general.ai_ion_cannon_values;
    let value = |list: &[i32]| house.difficulty_value(list);

    let Some(ty) = ty.filter(|_| category != EntityCategory::Aircraft) else {
        return 1;
    };
    match category {
        EntityCategory::Unit if ty.harvester => value(&values.harvester),
        EntityCategory::Unit
            if ty
                .deploys_into
                .as_deref()
                .and_then(|name| rules.object(name))
                .is_some_and(|building| building.build_const_eligible()) =>
        {
            value(&values.mcv)
        }
        EntityCategory::Unit if ty.passengers > 0 => value(&values.apc),
        EntityCategory::Unit => 2,
        EntityCategory::Structure => match ty.factory_type() {
            Some(FactoryType::BuildingType) => value(&values.con_yard),
            Some(FactoryType::UnitType) if !ty.naval => value(&values.war_factory),

            _ if ty.power.max(0) > ty.power_drain() => value(&values.power),
            _ if ty.is_base_defense => value(&values.base_defense),
            _ if ty.is_plug => value(&values.plug),
            _ if ty.is_temple => value(&values.temple),
            _ if ty.hover_pad => value(&values.helipad),
            _ if rules.is_build_tech(&ty.id) => value(&values.tech_center),
            _ => 4,
        },
        EntityCategory::Infantry if ty.engineer => value(&values.engineer),
        EntityCategory::Infantry if ty.vehicle_thief => value(&values.thief),
        EntityCategory::Infantry => 2,
        EntityCategory::Aircraft => 1,
    }
}

fn ion_cannon_value(
    category: EntityCategory,
    ty: Option<&ObjectType>,
    strength: i32,
    rules: &RuleSet,
    house: &HouseState,
) -> i32 {
    let values = &rules.general.ai_ion_cannon_values;
    let value = |list: &[i32]| house.difficulty_value(list);
    let Some(ty) = ty.filter(|_| category != EntityCategory::Aircraft) else {
        return 1;
    };
    if strength > rules.general.ion_cannon_damage {
        return if category == EntityCategory::Structure {
            3
        } else {
            1
        };
    }
    let first_build_const = rules
        .build_const_types()
        .first()
        .and_then(|id| rules.object(id));
    match category {
        EntityCategory::Unit if ty.harvester => value(&values.harvester),
        EntityCategory::Unit
            if ty
                .deploys_into
                .as_deref()
                .and_then(|name| rules.object(name))
                .zip(first_build_const)
                .is_some_and(|(building, yard)| building.id == yard.id) =>
        {
            value(&values.mcv)
        }
        EntityCategory::Unit if ty.passengers > 0 => value(&values.apc),
        EntityCategory::Unit => 2,
        EntityCategory::Structure => match ty.factory_type() {
            Some(FactoryType::BuildingType) => value(&values.con_yard),
            Some(FactoryType::UnitType) => value(&values.war_factory),
            _ if ty.power.max(0) > ty.power_drain() => value(&values.power),
            _ if ty.is_base_defense => value(&values.base_defense),
            _ if ty.is_plug => value(&values.plug),
            _ if ty.is_temple => value(&values.temple),
            _ if ty.hover_pad => value(&values.helipad),
            _ => 4,
        },
        EntityCategory::Infantry if ty.engineer => value(&values.engineer),
        EntityCategory::Infantry if ty.vehicle_thief => value(&values.thief),
        EntityCategory::Infantry => 2,
        EntityCategory::Aircraft => 1,
    }
}

fn pick_best_rally_target(
    entries: &[RallyEntry],
    rng: &mut SimRng,
    ares: bool,
    npatch: bool,
) -> (i16, i16) {
    let mut best = 0i32;
    let mut picks: Vec<(i16, i16)> = Vec::new();
    for entry in entries {
        let mut value = if entry.in_playfield { entry.value } else { 0 };

        if (ares || npatch) && entry.cloaked {
            continue;
        }
        if entry.cloaked {
            value = rng.next_range_i32_inclusive(0, best.wrapping_add(10));
        }
        if !entry.candidate {
            continue;
        }
        if value > best {
            picks.clear();
            best = value;
            picks.push(entry.cell);
        } else if value == best {
            picks.push(entry.cell);
        }
    }
    if picks.is_empty() {
        return NO_CELL;
    }
    let last = i32::try_from(picks.len() - 1).unwrap_or(i32::MAX);
    picks[rng.next_range_i32_inclusive(0, last) as usize]
}

fn ground_rally_point(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(u16, u16)> {
    if let Some(preferred) = houses
        .get(&owner)
        .map(HouseState::preferred_super_weapon_target)
        .filter(|&cell| cell != (0, 0))
    {

        return Some(preferred);
    }
    let kind = houses.get(&owner)?.preferred_super_weapon_target_kind();
    if kind != 1 {
        let cell = find_team_target(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            rules,
            owner,
            kind,
            registry,
        );

        return (cell != NO_CELL).then_some((cell.0 as u16, cell.1 as u16));
    }
    let (x, y) = ground_rally_seed(houses, owner);
    let found = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        (i32::from(x as i16), i32::from(y as i16)),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Foot,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(5, 5),
        ),
    )
    .unwrap_or((0, 0));
    ground_rally_cell(found)
}

fn ground_rally_seed(houses: &crate::sim::houses::Houses, owner: InternedId) -> (u16, u16) {
    let Some(house) = houses.get(&owner) else {
        return (0, 0);
    };
    house
        .enemy_house()
        .and_then(|enemy| houses.get(&enemy))
        .unwrap_or(house)
        .base_origin()
}

fn ground_rally_cell((x, y): (u16, u16)) -> Option<(u16, u16)> {
    let cell = (x.wrapping_add(2), y.wrapping_add(2));
    (cell != (0, 0)).then_some(cell)
}

fn genetic_mutator_target(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    if houses.get(&owner)?.preferred_super_weapon_target() != (0, 0) {
        return None;
    }
    let terrain = resolved_terrain?;
    let entities = entity_store;
    let is_infantry = |member: &CellObjectMember| match member {
        CellObjectMember::Entity(id) => entities
            .get(*id)
            .is_some_and(|object| object.category() == EntityCategory::Infantry),
        CellObjectMember::Terrain(_) => false,
    };
    let centres = (0..entities.infantry_registry_len())
        .rev()
        .filter_map(|index| entities.infantry_registry_at(index))
        .filter_map(|id| entities.get(id));
    densest_spread_cell(
        playfield_bounds,
        terrain,
        centres,
        GENETIC_MUTATOR_SPREAD_BAND,
        |infantry| {
            if infantry.on_bridge() {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            }
        },
        |cell, layer| {
            cell_objects(occupancy, terrain_objects, cell, layer)
                .skip_while(|member| !is_infantry(member))
                .take_while(is_infantry)
                .filter(|member| {
                    counted(entity_store, member, |object| {
                        hostile_and_low(interner, alliances, rules, terrain, owner, object)
                    })
                })
                .count()
        },
    )
}

fn psychic_dominator_target(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    psychic_dominator: &PsychicDominatorState,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    if super::psychic_dominator::active(psychic_dominator) {
        return None;
    }
    houses.get(&owner)?.enemy_house()?;
    if houses.get(&owner)?.preferred_super_weapon_target() != (0, 0) {
        return None;
    }
    let terrain = resolved_terrain?;
    let entities = entity_store;
    let is_foot = |member: &CellObjectMember| match member {
        CellObjectMember::Entity(id) => entities
            .get(*id)
            .is_some_and(|object| object.category() != EntityCategory::Structure),
        CellObjectMember::Terrain(_) => false,
    };
    let feet: Vec<&GameEntity> = entities
        .values()
        .filter(|object| object.category() != EntityCategory::Structure)
        .collect();
    densest_spread_cell(
        playfield_bounds,
        terrain,
        feet.into_iter().rev(),
        PSYCHIC_DOMINATOR_SPREAD_BAND,
        |_| MovementLayer::Ground,
        |cell, layer| {
            cell_objects(occupancy, terrain_objects, cell, layer)
                .take_while(is_foot)
                .filter(|member| {
                    counted(entity_store, member, |object| {
                        hostile_and_low(interner, alliances, rules, terrain, owner, object)
                            && can_be_perma_mind_controlled(
                                entity_store,
                                interner,
                                resolved_terrain,
                                binary_frame,
                                object.stable_id(),
                                rules,
                            )
                    })
                })
                .count()
        },
    )
}

fn densest_spread_cell<'a>(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: &ResolvedTerrainGrid,
    centres: impl Iterator<Item = &'a GameEntity>,
    band: usize,
    list: impl Fn(&GameEntity) -> MovementLayer,
    count: impl FnMut((u16, u16), MovementLayer) -> usize,
) -> Option<(u16, u16)> {
    let (_, at) = best_spread_center(
        terrain,
        centres,
        crate::sim::combat::cell_spread::inclusive_sweep(band),
        list,
        count,
        |_| true,
    )?;
    (at != NO_CELL
        && crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
            (i32::from(at.0), i32::from(at.1)),
            playfield_bounds,
            Some(terrain),
            None,
        ))
    .then_some((at.0 as u16, at.1 as u16))
}

fn best_spread_center<'a>(
    terrain: &ResolvedTerrainGrid,
    centres: impl Iterator<Item = &'a GameEntity>,
    offsets: &[(i16, i16)],
    list: impl Fn(&GameEntity) -> MovementLayer,
    mut count: impl FnMut((u16, u16), MovementLayer) -> usize,
    accept: impl Fn((u16, u16)) -> bool,
) -> Option<(u64, (i16, i16))> {
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);

    let mut counts = vec![[None; 2]; terrain.cells().len()];
    let mut best = 0usize;
    let mut best_cell = NO_CELL;
    let mut best_id = None;
    for centre in centres {
        if centre.lifecycle.in_limbo() {
            continue;
        }
        let layer = list(centre);
        let at = (centre.position.rx() as i16, centre.position.ry() as i16);
        let mut total = 0usize;
        for &(dx, dy) in offsets {
            let looked = cells.lookup((at.0.wrapping_add(dx), at.1.wrapping_add(dy)));
            let crate::map::cell_index::NativeCellIdentity::Real(index) = looked else {
                continue;
            };
            let slot = &mut counts[index][usize::from(layer == MovementLayer::Bridge)];
            total += *slot.get_or_insert_with(|| {
                let (x, y) = cells.coord(looked);
                count((x as u16, y as u16), layer)
            });
        }
        if total > best && accept((at.0 as u16, at.1 as u16)) {
            best = total;
            best_cell = at;
            best_id = Some(centre.stable_id());
        }
    }
    best_id.map(|id| (id, best_cell))
}

fn counted(
    entities: &EntityStore,
    member: &CellObjectMember,
    test: impl FnOnce(&GameEntity) -> bool,
) -> bool {
    match member {
        CellObjectMember::Entity(id) => entities.get(*id).is_some_and(test),
        CellObjectMember::Terrain(_) => false,
    }
}

fn hostile_and_low(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    owner: InternedId,
    object: &GameEntity,
) -> bool {
    object.owner() != owner
        && !alliances.is_allied(interner, owner, object.owner())
        && !crate::sim::movement::air_movement::is_high_flying(
            object,
            Some(terrain),
            Some((rules, interner)),
        )
}

fn force_shield_target(house: &HouseState, rules: &RuleSet, frame: i32) -> Option<(u16, u16)> {
    let (cell, alerted) = house.super_weapon_defense();
    (cell != (0, 0) && alerted.wrapping_add(rules.general.ai_super_defense_frames) > frame)
        .then_some(cell)
}
