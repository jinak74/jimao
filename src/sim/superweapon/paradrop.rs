#[cfg(all(test, tests_sim_superweapon))]
#[path = "paradrop_tests.rs"]
mod tests;

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::{AresParaDropOwner, SuperWeaponType, TechnoTypeReference};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameEffects;
use crate::sim::world::edge_cell::{Edge, find_paradrop_edge_cell};
use crate::sim::world::{PlacementEvidence, SimSoundEvent, Simulation};

pub(crate) const PDPLANE: &str = "PDPLANE";

#[derive(Debug, Clone, Copy)]
pub enum ParaDropKind {

    Generic,

    American,
}

pub(crate) fn house_paradrop_plane<'r>(
    interner: &StringInterner,
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
) -> &'r str {
    let house = houses.get(&owner);
    let side = house.map(|house| house.side_index());
    let country = house
        .and_then(|house| house.country())
        .map(|country| interner.resolve(country));
    country
        .and_then(|country| rules.country_paradrop_aircraft(country))
        .or_else(|| rules.side_paradrop_aircraft(side.unwrap_or(-1)))
        .unwrap_or(PDPLANE)
}

pub(crate) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    kind: ParaDropKind,
    sw_type: InternedId,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if !super::is_charged(&sim.super_weapons, owner, sw_type) {
        return false;
    }

    let world = crate::sim::components::DriveCoord::cell(target_rx, target_ry, 0).into();
    sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
    let Some(cell) = drop_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        (target_rx, target_ry),
    ) else {
        return true;
    };
    let general = &rules.general;
    let (lists, pairs_checked) = match kind {
        ParaDropKind::American => (&general.amer_paradrop, true),
        ParaDropKind::Generic => match sim.houses.get(&owner).map(|house| house.side_index()) {
            Some(0) => (&general.ally_paradrop, true),
            Some(2) => (&general.yuri_paradrop, true),
            _ => (&general.sov_paradrop, false),
        },
    };
    if pairs_checked && lists.infantry.len() != lists.counts.len() {
        return true;
    }
    let plane_known = rules
        .aircraft_ids
        .iter()
        .any(|id| id.eq_ignore_ascii_case(PDPLANE));
    if !plane_known {
        return true;
    }
    for (index, infantry) in lists.infantry.iter().enumerate() {

        let count = lists.counts.get(index).copied().unwrap_or(0).max(0) as u32;
        send_planes(
            sim,
            rules,
            owner,
            PDPLANE,
            MissionType::ParadropApproach,
            cell,
            Payload::Infantry(infantry, count),
            frame_effects,
        );
    }
    true
}

pub(super) fn ares_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
    target: (u16, u16),
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if !super::is_charged(&sim.super_weapons, owner, sw_type) {
        return false;
    }
    let Some(cell) = drop_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        target,
    ) else {
        return false;
    };
    send_paradrop(sim, rules, owner, sw, cell, frame_effects);
    true
}

fn send_paradrop(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    frame_effects: &mut FrameEffects<'_>,
) {
    let house = sim.houses.get(&owner);
    let side = house.map_or(-1, |house| house.side_index());
    let country = house
        .and_then(|house| house.country())
        .map(|country| sim.interner().resolve(country).to_owned());
    let (types, counts) = country
        .as_deref()
        .and_then(|country| rules.country_paradrop_lists(country))
        .or_else(|| rules.side_paradrop(side))
        .unwrap_or_default();
    let fallback_types: Vec<TechnoTypeReference> =
        types.iter().map(|name| listed_type(rules, name)).collect();
    let fallback_plane = Some(house_paradrop_plane(
        &sim.interner,
        &sim.houses,
        rules,
        owner,
    ))
    .filter(|plane| {
        rules
            .aircraft_ids
            .iter()
            .any(|id| id.eq_ignore_ascii_case(plane))
    });
    let paradrop = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch().paradrop());
    let list = |owner: AresParaDropOwner| paradrop.and_then(|paradrop| paradrop.planes(&owner));
    let drops = [
        list(AresParaDropOwner::Default),
        list(AresParaDropOwner::Side(side)),
        country.and_then(|country| list(AresParaDropOwner::Country(country))),
    ];
    let count = drops
        .iter()
        .rev()
        .flatten()
        .next()
        .map_or(0, |planes| planes.len());
    for plane_index in 0..count {
        let (mut types, mut counts, mut plane) =
            (fallback_types.as_slice(), counts, fallback_plane);
        for index in [0, plane_index] {
            for entry in drops
                .iter()
                .flatten()
                .filter_map(|planes| planes.get(index))
            {
                if !entry.types.is_empty() && !entry.counts.is_empty() {
                    types = entry.types.as_slice();
                    counts = entry.counts.as_slice();
                }
                if let Some(aircraft) = entry.aircraft.as_deref() {
                    plane = Some(aircraft);
                }
            }
        }

        let Some(plane) = plane else {
            continue;
        };
        send_planes(
            sim,
            rules,
            owner,
            plane,
            MissionType::ParadropApproach,
            cell,
            Payload::Ares(types, counts),
            frame_effects,
        );
    }
}

fn listed_type(rules: &RuleSet, name: &str) -> TechnoTypeReference {
    let category = if rules
        .object_in_category(ObjectCategory::Infantry, name)
        .is_none()
        && rules
            .object_in_category(ObjectCategory::Vehicle, name)
            .is_some()
    {
        ObjectCategory::Vehicle
    } else {
        ObjectCategory::Infantry
    };
    TechnoTypeReference {
        category,
        id: name.to_owned(),
    }
}

fn drop_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    cell: (u16, u16),
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain?;
    let cells = NativeCellQuery::canonical(terrain);
    let identity = cells.lookup((cell.0 as i16, cell.1 as i16));
    if identity == NativeCellIdentity::Dummy {
        return None;
    }
    if !terrain.native_cell_is_water_set_tile(identity) {
        return Some(cell);
    }
    let nearby = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(cell.0), i32::from(cell.1)),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Foot,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    );
    Some(retarget(&cells, cell, nearby))
}

fn retarget(
    cells: &NativeCellQuery<'_>,
    cell: (u16, u16),
    nearby: Option<(u16, u16)>,
) -> (u16, u16) {
    nearby
        .filter(|&nearby| nearby != (0, 0))
        .filter(|&(x, y)| {
            let identity = cells.lookup((x as i16, y as i16));
            identity != NativeCellIdentity::Dummy
                && !cells.terrain().native_cell_is_water_set_tile(identity)
        })
        .unwrap_or(cell)
}

#[derive(Clone, Copy)]
pub(super) enum Payload<'a> {

    None,

    Infantry(&'a str, u32),

    Ares(&'a [TechnoTypeReference], &'a [i32]),
}

impl Payload<'_> {
    fn is_ares(self) -> bool {
        matches!(self, Self::Ares(..))
    }
}

pub(super) fn send_planes(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    plane_type: &str,
    mission: MissionType,
    target: (u16, u16),
    payload: Payload<'_>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if let Payload::Ares(types, counts) = payload
        && (counts.len() != types.len() || counts.is_empty())
    {
        return false;
    }
    let plane = sim.with_object_placement_scope(|sim| {
        sim.construct_object_limbo_at_height(plane_type, owner, 0, 0, 0, 0, rules, frame_effects)
    });
    let Some(plane) = plane else {
        return false;
    };
    let entity = sim
        .substrate
        .entities
        .get_mut(plane)
        .expect("constructed plane");
    entity.seldom.mission_only.mark();
    let (authored, waypoint) = sim.houses.get(&owner).map_or((-1, 0), |house| {
        (house.authored_edge(), house.waypoint_edge())
    });
    let edge = Edge::authored_or_waypoint(authored, waypoint);
    let Some(cell) = find_paradrop_edge_cell(
        sim.playfield_bounds(),
        sim.resolved_terrain.as_ref(),
        edge,
        &mut sim.scenario_rng,
    ) else {

        let _ = sim.discard_constructed_limbo(plane, rules, frame_effects);
        return false;
    };
    let entity = sim
        .substrate
        .entities
        .get_mut(plane)
        .expect("constructed plane");
    crate::sim::mission::authority::queue_entity_mission_deferred(
        entity,
        MissionId::from_known(mission),
    );
    crate::sim::mission::concrete_effects::represented_assign_target(
        entity,
        Some(TargetKind::Cell(target.0, target.1)),
        rules.ares_form(),
        rules.npatch_fixes(),
    );
    let facing = if payload.is_ares() {
        (((edge as i32) - 2) & 3) << 6
    } else {
        0
    };
    let placed = sim.with_object_placement_scope(|sim| {
        sim.reveal_constructed_object_at_height(
            plane,
            cell.0,
            cell.1,
            facing as u8,
            0,
            PlacementEvidence::MarkSucceeded,
            rules,
            frame_effects,
        )
    });
    if placed.is_none() && !payload.is_ares() {
        let _ = sim.discard_constructed_limbo(plane, rules, frame_effects);
        return false;
    }
    match payload {
        Payload::None => {}
        Payload::Infantry(infantry, count) => board_passengers(
            sim,
            rules,
            plane,
            owner,
            ObjectCategory::Infantry,
            infantry,
            count,
            frame_effects,
        ),

        Payload::Ares(types, counts) => {
            for (ty, &count) in types.iter().zip(counts) {
                if matches!(
                    ty.category,
                    ObjectCategory::Infantry | ObjectCategory::Vehicle
                ) {
                    board_passengers(
                        sim,
                        rules,
                        plane,
                        owner,
                        ty.category,
                        &ty.id,
                        count.max(0) as u32,
                        frame_effects,
                    );
                }
            }
        }
    }
    let now = sim.session.binary_frame();
    if let Some(entity) = sim.substrate.entities.get_mut(plane) {
        crate::sim::mission::authority::commence_entity_mission(entity, now);
    }
    placed.is_some()
}

const PARADROP_PASSENGER_LIMIT: u32 = 256;

fn board_passengers<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    plane: u64,
    owner: impl Into<InternKey<'k>>,
    category: ObjectCategory,
    type_id: &str,
    count: u32,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(object) = rules.object_in_category(category, type_id) else {
        return;
    };
    let owner = owner.into();
    for _ in 0..count.min(PARADROP_PASSENGER_LIMIT) {
        let Some(passenger) = sim.construct_resolved_object_limbo_at_height(
            object,
            owner,
            0,
            0,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            continue;
        };
        if !sim.substrate.entities.contains(plane) {
            return;
        }
        let _ = sim.add_cargo_members(
            plane,
            &[(passenger, object.size)],
            crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
        );
    }
}
