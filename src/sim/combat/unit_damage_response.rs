use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::capture_manager::capture_effective_count;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush::{CrushTarget, object_is_crushable_by};
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::owner_is_human;
use crate::sim::world::{CallFollowUp, Simulation};
use crate::util::native_x87::{MaskedX87Ordering, sqrt_approx_length};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CrushCharge {

    pub(crate) crusher: bool,

    pub(crate) crushable: bool,

    pub(crate) distance: i32,

    pub(crate) reach: i32,

    pub(crate) easy: bool,

    pub(crate) iq: i32,

    pub(crate) iq_auto_crush: i32,

    pub(crate) disguised: bool,
}

impl CrushCharge {

    pub(crate) fn admits(self) -> bool {
        self.crusher
            && self.crushable
            && self.distance <= self.reach
            && !self.easy
            && self.iq >= self.iq_auto_crush
            && !self.disguised
    }
}

pub(crate) fn crush_distance(unit: [i32; 3], source: [i32; 3]) -> i32 {
    sqrt_approx_length([
        unit[0].wrapping_sub(source[0]),
        unit[2].wrapping_sub(source[2]),
        unit[1].wrapping_sub(source[1]),
    ])
}

impl Simulation {

    pub(crate) fn drop_unit_cargo_crate(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        use crate::rules::locomotor_type::{MovementZone, SpeedType};
        use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
        let Some(unit) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(object) = self.object_type(unit.type_ref(), rules) else {
            return;
        };
        if !object.carries_crate()
            || !(if object.is_train {
                self.session.train_crate()
            } else {
                self.session.truck_crate()
            })
        {
            return;
        }

        let coord = crate::sim::movement::ground_pose::position_world_coord(&unit.position);
        let cell = nearby_passable_cell(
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
                i32::from(crate::util::lepton::lepton_to_cell_packed(coord.x)),
                i32::from(crate::util::lepton::lepton_to_cell_packed(coord.y)),
            ),
            NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: SpeedType::Track,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                NearbyFootprint::SINGLE,
            ),
        );

        if let Some((x, y)) = cell.filter(|&cell| cell != (0, 0))
            && self.session.game_options().crates
            && let Some(registry) = registry
        {
            if let Err(error) = crate::sim::crates::place_crate(
                self,
                rules,
                registry,
                (x as i16, y as i16),
                Some(20),
            ) {
                log::error!("Unit cargo crate placement failed: {error}");
            }
        }
    }
}

pub(crate) fn unit_damage_response(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    source: Option<u64>,
    rules: &RuleSet,
) {
    let Some(unit) = substrate.entities.get(id) else {
        return;
    };
    let Some((source, source_owner)) = source.and_then(|source| {
        let owner = substrate.entities.get(source)?.owner();
        Some((source, owner))
    }) else {
        return;
    };
    let owner = unit.owner();
    if unit.category() != EntityCategory::Unit
        || teams.team_of(id).is_some()
        || unit.seldom.tether.partner().is_some()
        || crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            owner,
            source_owner,
        )
        || owner_is_human(session, houses, owner)
    {
        return;
    }
    let now = session.binary_frame();
    if unit_should_crush(
        &substrate.entities,
        interner,
        fog,
        alliances,
        houses,
        terrain,
        session.binary_frame(),
        id,
        source,
        rules,
    ) {
        let notes = &mut substrate.call_follow_ups;
        notes.push(CallFollowUp::UnitDestination {
            id,
            target: NavTargetRef::object(source),
            clear_queue: true,
        });
        notes.push(CallFollowUp::QueueMission {
            id,
            mission: MissionType::Move,
            commence: false,
        });
        return;
    }
    let Some(unit) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return;
    };
    if !(object.harvester || object.weeder)
        || unit.techno_pip_fill_level(
            object,
            rules,
            capture_effective_count(&substrate.entities, interner, id, rules),
        ) <= 0
        || unit
            .health
            .compare_ratio(object.strength, rules.general.condition_yellow)
            == MaskedX87Ordering::Greater
    {
        return;
    }
    let Some(dock) = object.dock.iter().find_map(|dock_type| {
        crate::sim::miner::miner_system::find_docking_bay_of_type(
            playfield_bounds,
            playfield_size_height,
            &mut *substrate,
            interner,
            production,
            terrain_objects,
            session,
            alliances,
            &mut *lifecycle_test_events,
            houses,
            zone_grid,
            terrain,
            ares_tunnels,
            rules,
            id,
            dock_type,
        )
    }) else {
        return;
    };
    if substrate
        .entities
        .get(id)
        .is_some_and(|unit| !unit.seldom.radio_contacts.contains(dock))
        && crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            dock,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger
    {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Enter),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
    }
}

fn unit_should_crush(
    entities: &EntityStore,
    interner: &StringInterner,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    source: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(unit), Some(victim)) = (entities.get(id), entities.get(source)) else {
        return false;
    };
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return false;
    };
    let Some(house) = houses.get(&unit.owner()) else {
        return false;
    };
    let terrain = resolved_terrain;
    let coords = |entity: &GameEntity| {
        let coord = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
        [coord.x, coord.y, coord.z]
    };
    CrushCharge {
        crusher: crate::sim::combat::veterancy::is_crusher(unit.veterancy.rank_kind(), object),

        crushable: object_is_crushable_by(
            object.omni_crusher,
            CrushTarget::from_entity(victim, binary_frame),
            |owner| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(alliances),
                    interner,
                    unit.owner(),
                    owner,
                )
            },
        ),
        distance: crush_distance(coords(unit), coords(victim)),
        reach: rules.combat_damage.crush,
        easy: house.difficulty() == crate::sim::house_state::HouseDifficulty::Easy,
        iq: house.current_iq(),
        iq_auto_crush: rules.general.iq_auto_crush,
        disguised: victim.is_disguised_to(unit.owner(), Some(fog), Some(alliances), interner),
    }
    .admits()
}
