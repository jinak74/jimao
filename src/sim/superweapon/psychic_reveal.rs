#[cfg(all(test, tests_sim_superweapon))]
#[path = "psychic_reveal_tests.rs"]
mod tests;

use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::allocated_map_cells;
use crate::sim::world::apply_reveal_map_cell;
use crate::sim::world::fog_viewers;
use crate::sim::world::map_size_diamond;
use crate::sim::world::next_allocated_map_cell_of;
use crate::sim::world::reveal_area;
use crate::sim::world::reveal_notifies_viewer;
use crate::sim::world::sight_reveal_config;

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Observed {

    RevealArea([i32; 3], u16),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static OBSERVED: std::cell::RefCell<Option<Vec<Observed>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn observe(call: Observed) {
    OBSERVED.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(call);
        }
    });
}

pub(crate) fn launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    let ground = crate::sim::projectile::cell_ground_coord(terrain, target_rx, target_ry);
    let coord = [ground.x, ground.y, ground.z];
    let radius = rules
        .general
        .psychic_reveal_radius
        .clamp(0, i32::from(u16::MAX)) as u16;
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::RevealArea(coord, radius));
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let viewers = vision::direct_reveal_viewers(
        alliances.as_map(),
        owner,
        &config,
        interner,
        &fog_viewers(session, &*houses, reveal_viewers),
    );
    for final_pass in [false, true] {
        let _ = reveal_area(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            &viewers,
            (target_rx, target_ry),
            coord[2],
            radius,
            None,
            final_pass,
            &config,
            crate::sim::world::UninitContext::new(rules),
            crate::sim::vision::MapRevealProjection::Transient,
            session.current_house(),
        );
    }

    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world: ground.into(),
    });
    true
}

pub(super) fn ares_launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    target: (u16, u16),
) {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return;
    }
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return;
    };
    let (width, height) = metadata
        .launch()
        .range_or_radius(rules.general.psychic_reveal_radius.min(10));
    let center = vision::conceal_area_centre(super::deck_coords(resolved_terrain, target));

    let local = session.current_house();
    let viewers: Vec<_> = vision::direct_reveal_viewers(
        alliances.as_map(),
        owner,
        &sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules),
        interner,
        &fog_viewers(session, &*houses, reveal_viewers),
    )
    .into_iter()
    .map(|viewer| {
        (
            viewer,
            reveal_notifies_viewer(session, &*houses, viewer, local),
        )
    })
    .collect();
    if viewers.is_empty() {
        return;
    }

    let size = map_size_diamond(playfield_bounds, playfield_size_height);
    let excluded = size
        .filter(|_| {
            session.execution_topology().is_lockstep()
                && session.rule_policy().ares_psychic_reveal_exclusions()
        })
        .map(|(w, h)| [(7, w + 5), (13, w + 11), (h + 13, w + h - 15)]);
    let mut context = crate::sim::world::UninitContext::new(rules);
    for final_pass in [false, true] {
        if width < 0.0 {

            let mut cells = allocated_map_cells(
                playfield_bounds,
                playfield_size_height,
                &*fog,
                resolved_terrain,
                &mut *native_allocated_cell_cursor_slot,
                &context,
            );
            while let Some(cell) = next_allocated_map_cell_of(
                playfield_bounds,
                playfield_size_height,
                resolved_terrain,
                &mut *native_allocated_cell_cursor_slot,
                &mut cells,
                &context,
            ) {
                ares_reveal_cell(
                    object_placement_scope_depth,
                    occupancy,
                    &mut *entities,
                    &mut *discovery_follow_ups,
                    interner,
                    session,
                    &mut *fog,
                    &mut *houses,
                    resolved_terrain,
                    &mut *dirty_cells,
                    &mut *power_states,
                    triggers,
                    cell,
                    &mut context,
                    size,
                    excluded,
                    &viewers,
                    final_pass,
                );
            }
        } else {
            let (cx, cy) = (i32::from(center.0), i32::from(center.1));

            let (left, top, right, bottom) = if height > 0 {
                if !(1.0..2147483648.0).contains(&width) {
                    return;
                }
                let w = width as i32;
                let left = cx - w / 2;
                let top = cy - height / 2;
                (left, top, left + w, top + height)
            } else {
                let radius = width.ceil() as i32;
                (
                    cx.saturating_sub(radius),
                    cy.saturating_sub(radius),
                    cx.saturating_add(radius).saturating_add(1),
                    cy.saturating_add(radius).saturating_add(1),
                )
            };
            let radius_sq = f64::from(width) * f64::from(width);
            for y in top.max(0)..bottom.min(i32::from(fog.height())) {
                for x in left.max(0)..right.min(i32::from(fog.width())) {
                    let Some(terrain) = resolved_terrain else {
                        return;
                    };
                    let Some(index) = terrain.native_fixed_cell_index(x as i16, y as i16) else {
                        continue;
                    };
                    let (x, y) = terrain
                        .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                    let dx = f64::from(i32::from(x) - cx);
                    let dy = f64::from(i32::from(y) - cy);
                    if height > 0 || dx * dx + dy * dy < radius_sq {
                        ares_reveal_cell(
                            object_placement_scope_depth,
                            occupancy,
                            &mut *entities,
                            &mut *discovery_follow_ups,
                            interner,
                            session,
                            &mut *fog,
                            &mut *houses,
                            resolved_terrain,
                            &mut *dirty_cells,
                            &mut *power_states,
                            triggers,
                            (x as u16, y as u16),
                            &mut context,
                            size,
                            excluded,
                            &viewers,
                            final_pass,
                        );
                    }
                }
            }
        }
    }
}

fn ares_reveal_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (u16, u16),
    context: &mut crate::sim::world::UninitContext<'_>,
    size: Option<(i32, i32)>,
    excluded: Option<[(i32, i32); 3]>,
    viewers: &[(InternedId, bool)],
    final_pass: bool,
) {
    let (x, y) = (i32::from(cell.0), i32::from(cell.1));
    if size.is_some_and(|(w, h)| {
        !crate::map::playfield::size_diamond_contains(w, h, (cell.0 as i16, cell.1 as i16))
    }) || excluded.is_some_and(|cells| cells.contains(&(x, y)))
    {
        return;
    }
    for &(viewer, notify) in viewers {
        apply_reveal_map_cell(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            viewer,
            cell,
            final_pass,
            vision::MapRevealProjection::Transient,
            notify,
            context.reborrow(),
        );
    }
}
