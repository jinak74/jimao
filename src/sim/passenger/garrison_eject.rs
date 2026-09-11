use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_garrison::ares_eval_raid_status;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_entry::{InfantryEntryArgs, InfantryEntryClass};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::leave_team;
use crate::sim::temporal::occupant_port_coord;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::infantry_can_enter;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    CallFollowUp, FrameEffects, PlacementEvidence, RevealOutcome, RevealRequest, Simulation,
    Teardown, UninitContext,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GarrisonEjectMode {

    PlayerSell,

    Release,

    Hunt,
}

fn push_nonnegative_cell(cells: &mut Vec<(u16, u16)>, x: i32, y: i32) {
    if x >= 0 && y >= 0 && x <= i32::from(u16::MAX) && y <= i32::from(u16::MAX) {
        cells.push((x as u16, y as u16));
    }
}

fn garrison_sellbuilding_exit_cells(rx: u16, ry: u16, width: u16, height: u16) -> Vec<(u16, u16)> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    // Perimeter walk visits about two widths and two heights of cells.
    let mut cells = Vec::with_capacity(
        (usize::from(width).saturating_add(1))
            .saturating_mul(2)
            .saturating_add((usize::from(height).saturating_add(1)).saturating_mul(2)),
    );

    let ox = i32::from(rx);
    let oy = i32::from(ry);
    let east = ox + i32::from(width);
    let west = ox - 1;
    let south = oy + i32::from(height);
    let north = oy - 1;

    for y in (north..=south).rev() {
        push_nonnegative_cell(&mut cells, east, y);
    }

    for x in (west..east).rev() {
        push_nonnegative_cell(&mut cells, x, south);
    }
    for x in ox..=east {
        push_nonnegative_cell(&mut cells, x, north);
    }
    for y in oy..=south {
        push_nonnegative_cell(&mut cells, west, y);
    }

    cells
}

fn choose_garrison_exit_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    rx: u16,
    ry: u16,
    width: u16,
    height: u16,
    first_occupant_id: u64,
) -> Option<(u16, u16)> {
    let cells = NativeCellQuery::canonical(terrain?);
    garrison_sellbuilding_exit_cells(rx, ry, width, height)
        .into_iter()
        .find(|&(cx, cy)| {
            matches!(
                infantry_can_enter(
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
                    terrain,
                    overlays,
                    ares_firestorm,
                    first_occupant_id,
                    cells.lookup((cx as i16, cy as i16)),
                    InfantryEntryArgs::REPAIR,
                    rules,
                ),
                Ok(InfantryEntryClass::Clear)
            )
        })
}

fn garrison_inside_foundation_fallback(rx: u16, ry: u16, width: u16, height: u16) -> (u16, u16) {
    (
        rx.saturating_add(width.saturating_sub(1)),
        ry.saturating_add(height.saturating_sub(1)),
    )
}

pub(crate) fn uninit_garrison_passenger_without_exit(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    passenger_id: u64,
) {
    if let Some(pax) = entities.get_mut(passenger_id) {
        pax.passenger_role_mut().clear_carrier_relation();
    }
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::UnInit {
        id: passenger_id,
        effects: true,
    }));
}

fn sellbuilding_direct_scatter_handoff(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    passenger_id: u64,
    building_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(pax) = sim.substrate.entities.get(passenger_id) else {
        return;
    };
    if pax.category() != EntityCategory::Infantry
        || !pax.is_alive()
        || pax.death.is_dying()
        || pax.passenger_role().is_inside_transport()
        || pax.locomotor.is_none()
    {
        return;
    }

    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(
        sim.substrate
            .entities
            .get(building_id)
            .expect("SellBuilding's building is stored"),
    );
    if let Err(cause) = sim.infantry_scatter_from(
        passenger_id,
        (x, y),
        crate::sim::movement::ScatterFlags::new(true, true),
        rules,
        registry,
        frame_effects,
    ) {
        log::debug!("ejected occupant {passenger_id} did not scatter: {cause}");
    }
}

fn place_garrison_passenger_at_cell(
    sim: &mut Simulation,
    rules: &RuleSet,
    passenger_id: u64,
    exit: crate::sim::components::DriveCoord,
    building_id: u64,
    mode: GarrisonEjectMode,
    context: UninitContext<'_>,
) -> bool {
    let Some(requested) = sim
        .substrate
        .entities
        .get(passenger_id)
        .map(|pax| pax.position.at_location_with_level(exit))
    else {
        return false;
    };
    if let Some(pax) = sim.substrate.entities.get_mut(passenger_id) {
        pax.passenger_role_mut().clear_carrier_relation();
    }

    let mut context = context.with_unlimbo_facing(Some(0));

    let Some((position, placement)) = unlimbo_class_entry(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        passenger_id,
        requested,
        PlacementEvidence::EvaluateMark,
        rules,
    ) else {
        return false;
    };
    let reveal = sim.try_reveal_entity_with_context(
        passenger_id,
        RevealRequest {
            position,
            placement,
            logic_eligible: true,
        },
        context.reborrow(),
    );
    if !matches!(reveal, RevealOutcome::Revealed { .. }) {
        return false;
    }

    if let Some(pax) = sim.substrate.entities.get_mut(passenger_id)
        && sim
            .houses
            .get(&pax.owner())
            .is_some_and(|house| house.is_human())
    {
        pax.seldom.building_entry.clear_occupy_seeks();
    }

    sim.assign_target_represented(passenger_id, None, rules, context.effects())
        .expect("a revealed garrison occupant has a represented target setter");
    sellbuilding_direct_scatter_handoff(
        sim,
        rules,
        context.registry(),
        passenger_id,
        building_id,
        context.effects(),
    );

    if mode == GarrisonEjectMode::Hunt {

        leave_team(
            sim.object_placement_scope_depth(),
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &mut sim.team_script_vm,
            &sim.houses,
            &mut sim.trigger_runtime,
            passenger_id,
            false,
        );
        sim.apply_call_follow_ups(rules, context.effects());
        sim.mission_queue_exact(
            passenger_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        )
        .expect("a revealed garrison occupant can queue Hunt");
    }

    true
}

fn live_occupant_at(entities: &EntityStore, building_id: u64, index: usize) -> Option<u64> {
    entities
        .get(building_id)?
        .passenger_role()
        .occupants()
        .ids()
        .get(index)
        .copied()
}

fn eject_garrison_passengers_at_edges(
    sim: &mut Simulation,
    rules: &RuleSet,
    building_id: u64,
    rx: u16,
    ry: u16,
    width: u16,
    height: u16,
    mode: GarrisonEjectMode,
    mut uninit_context: UninitContext<'_>,
) -> Option<usize> {
    if width == 0 || height == 0 {
        return Some(0);
    }
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return Some(0);
    };
    let occupants = building.passenger_role().occupants();
    let Some(&first_occupant_id) = occupants.ids().first() else {
        return Some(0);
    };
    let initial_count = occupants.ids().len();

    let exit_cell = choose_garrison_exit_cell(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        rules,
        rx,
        ry,
        width,
        height,
        first_occupant_id,
    )
    .or_else(|| match mode {
        GarrisonEjectMode::PlayerSell => {
            Some(garrison_inside_foundation_fallback(rx, ry, width, height))
        }
        GarrisonEjectMode::Release | GarrisonEjectMode::Hunt => None,
    });
    let mut ejected: usize = 0;


    let Some((exit_rx, exit_ry)) = exit_cell else {

        if rules.npatch_fixes() && matches!(mode, GarrisonEjectMode::Release) {
            return Some(0);
        }

        kill_building_occupants(sim, building_id, None, uninit_context);
        return None;
    };

    let exit = {
        let cells = uninit_context
            .terrain()
            .or(sim.resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        crate::sim::movement::target_cell_coord(exit_rx, exit_ry, cells.as_ref())
    };

    sim.with_object_placement_scope(|sim| {
        for index in (0..initial_count).rev() {
            let Some(pax_id) = live_occupant_at(&sim.substrate.entities, building_id, index) else {
                continue;
            };
            if place_garrison_passenger_at_cell(
                sim,
                rules,
                pax_id,
                exit,
                building_id,
                mode,
                uninit_context.reborrow(),
            ) {
                ejected += 1;
            } else {

                uninit_garrison_passenger_without_exit(
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    pax_id,
                );
                sim.apply_call_follow_ups(rules, uninit_context.effects());
            }
        }
    });


    Some(ejected)
}

pub(crate) fn kill_building_occupants(
    sim: &mut Simulation,
    building_id: u64,
    assaulter: Option<u64>,
    mut context: UninitContext<'_>,
) {
    let ares = context.rules().ares_form();
    let Some(building) = sim.substrate.entities.get_mut(building_id) else {
        return;
    };
    let occupants = &mut building.passenger_role_mut().occupants;
    occupants.reset_fire_index();
    let initial_count = occupants.ids().len();
    for index in (0..initial_count).rev() {
        let Some(id) = live_occupant_at(&sim.substrate.entities, building_id, index) else {
            continue;
        };
        if let Some(assaulter) = assaulter {
            let anim = crate::sim::world::weapon_at_index(
                &sim.substrate.entities,
                &sim.interner,
                context.rules(),
                assaulter,
                0,
            )
            .and_then(|weapon| weapon.assault_anim.clone());
            if let Some(anim) = anim
                && let Some(coord) = occupant_port_coord(
                    &sim.substrate.entities,
                    &sim.interner,
                    building_id,
                    index,
                    context.rules(),
                )
            {
                sim.spawn_once_anim(
                    &anim,
                    coord,
                    Some(crate::sim::temporal::PORT_ANIM_Z_ADJUST),
                    context.rules(),
                );
            }
            if ares {

                ares_eval_raid_status(
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.houses,
                    building_id,
                );
                sim.apply_call_follow_ups(context.rules(), context.effects());

                sim.record_the_kill(
                    id,
                    crate::sim::combat::KillSource::Techno(Some(assaulter)),
                    crate::sim::combat::KillCallback::Terminal,
                    context.reborrow(),
                );
            } else {

                sim.record_the_kill(
                    assaulter,
                    crate::sim::combat::KillSource::Techno(Some(id)),
                    crate::sim::combat::KillCallback::OwnerChange,
                    context.reborrow(),
                );
            }
        }

        uninit_garrison_passenger_without_exit(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            id,
        );
        sim.apply_call_follow_ups(context.rules(), context.effects());
    }
    if let Some(building) = sim.substrate.entities.get_mut(building_id) {
        building.passenger_role_mut().occupants.clear();
    }

    if ares {
        ares_eval_raid_status(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.houses,
            building_id,
        );
        sim.apply_call_follow_ups(context.rules(), context.effects());
    }
    refresh_spatial_threat(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        building_id,
        context.rules(),
        context.terrain(),
    );
}

pub(crate) fn sell_building_occupants(
    sim: &mut Simulation,
    rules: &RuleSet,
    building_id: u64,
    mode: GarrisonEjectMode,
    frame_effects: &mut FrameEffects<'_>,
) -> usize {
    let (rx, ry, width, height) = {
        let Some(entity) = sim.substrate.entities.get(building_id) else {
            return 0;
        };
        let Some(obj) = sim.object_type(entity.type_ref(), rules) else {
            return 0;
        };
        let (fw, fh) = obj.foundation.dimensions();
        (entity.position.rx(), entity.position.ry(), fw, fh)
    };

    if let Some(building) = sim.substrate.entities.get_mut(building_id) {
        building.passenger_role_mut().occupants.reset_fire_index();
        if building.passenger_role().occupants().is_empty() {
            return 0;
        }
    }
    let Some(ejected) = eject_garrison_passengers_at_edges(
        sim,
        rules,
        building_id,
        rx,
        ry,
        width,
        height,
        mode,
        UninitContext::new(rules).with_effects(frame_effects),
    ) else {
        return 0;
    };

    if rules.npatch_fixes() && matches!(mode, GarrisonEjectMode::Release) && ejected == 0 {
        return 0;
    }
    if let Some(building) = sim.substrate.entities.get_mut(building_id) {
        building.passenger_role_mut().occupants.clear();
    }

    if rules.ares_form() {
        ares_eval_raid_status(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.houses,
            building_id,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }

    refresh_spatial_threat(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        building_id,
        rules,
        None,
    );

    ejected
}

#[cfg(all(test, tests_sim_p_s))]
pub(crate) mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::util::lepton;

    pub(crate) fn garrison_map(rules: &RuleSet) -> Simulation {
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, rules);
        sim
    }

    fn garrison_edge_rules() -> RuleSet {
        garrison_edge_rules_with_strength(400)
    }

    fn garrison_edge_rules_with_strength(strength: i32) -> RuleSet {
        garrison_rules("CAGAS01", strength)
    }

    pub(crate) fn garrison_rules(type_id: &str, strength: i32) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[InfantryTypes]\n\
             0=E1\n\
             [VehicleTypes]\n\
             0=BLOCKER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             0={type_id}\n\
             [E1]\n\
             Name=GI\n\
             Cost=200\n\
             Strength=100\n\
             Armor=flak\n\
             Speed=4\n\
             Sight=5\n\
             TechLevel=1\n\
             Owner=Americans,Neutral\n\
             Occupier=yes\n\
             Size=1\n\
             [BLOCKER]\n\
             Strength=100\n\
             Armor=heavy\n\
             Speed=4\n\
             Owner=Neutral\n\
             [{type_id}]\n\
             Cost=400\n\
             Strength={strength}\n\
             Armor=wood\n\
             Foundation=2x2\n\
             CanBeOccupied=yes\n\
             CanOccupyFire=yes\n\
             MaxNumberOccupants=5\n",
        ));
        let art = IniFile::from_str(&format!("[{type_id}]\nFoundation=2x2\n"));
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
            .expect("garrison edge rules and ART should parse")
    }

    fn insert_garrison_building(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        building_id: u64,
    ) {
        let mut building = GameEntity::test_default_of_category(
            building_id,
            "CAGAS01",
            "Neutral",
            10,
            10,
            EntityCategory::Structure,
        );
        building
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        building.set_type_ref_for_test(interner.intern("CAGAS01"));
        entities.insert(building);
    }

    fn insert_hidden_passenger_with_subcell(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        stable_id: u64,
        transport_id: u64,
        owner: &str,
        sub_cell: Option<u8>,
    ) -> u64 {
        let mut pax = GameEntity::test_default_of_category(
            stable_id,
            "E1",
            owner,
            0,
            0,
            EntityCategory::Infantry,
        );
        pax.set_sub_cell(sub_cell);
        pax.set_owner_for_test(interner.intern(owner));
        pax.set_type_ref_for_test(interner.intern("E1"));
        pax.passenger_role_mut_for_test()
            .set_inside_transport(transport_id, false);
        entities.insert(pax);
        if let Some(building) = entities.get_mut(transport_id)
            && !building
                .passenger_role()
                .occupants()
                .ids()
                .contains(&stable_id)
        {
            building
                .passenger_role_mut_for_test()
                .occupants_mut()
                .add_for_test(stable_id);
        }
        stable_id
    }

    fn insert_hidden_passenger(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        stable_id: u64,
        transport_id: u64,
        owner: &str,
    ) -> u64 {
        insert_hidden_passenger_with_subcell(
            entities,
            interner,
            stable_id,
            transport_id,
            owner,
            Some(2),
        )
    }

    fn insert_live_blocker(sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16) {
        sim.spawn_object("BLOCKER", "Neutral", rx, ry, 0, rules)
            .expect("blocker vehicle spawns");
    }

    fn insert_map_infantry(sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16) {
        sim.spawn_object("E1", "Neutral", rx, ry, 0, rules)
            .expect("map infantry spawns");
    }

    fn give_walk_locomotor(entities: &mut EntityStore, stable_id: u64) {
        entities
            .get_mut(stable_id)
            .expect("test entity should exist")
            .locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    }

    fn block_all_garrison_exit_cells(
        sim: &mut Simulation,
        rules: &RuleSet,
        rx: u16,
        ry: u16,
        w: u16,
        h: u16,
    ) {
        let mut cells = garrison_sellbuilding_exit_cells(rx, ry, w, h);
        cells.sort_unstable();
        cells.dedup();
        for (block_rx, block_ry) in cells {
            insert_live_blocker(sim, rules, block_rx, block_ry);
        }
    }

    fn insert_captured_player_owned_garrison(
        sim: &mut Simulation,
        rules: &RuleSet,
        building_id: u64,
        passenger_id: u64,
    ) {
        insert_player_owned_garrison(sim, rules, "CAGAS01", building_id, passenger_id);
    }

    pub(crate) fn insert_player_owned_garrison(
        sim: &mut Simulation,
        rules: &RuleSet,
        type_id: &str,
        building_id: u64,
        passenger_id: u64,
    ) {
        let americans = sim.interner.intern("Americans");

        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                americans, 0, None, true, 0, 10,
            ));

        let mut building = GameEntity::test_default_of_category(
            building_id,
            type_id,
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        );
        building
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        building.set_owner_for_test(americans);
        building.set_type_ref_for_test(sim.interner.intern(type_id));
        building
            .passenger_role_mut_for_test()
            .occupants_mut()
            .add_for_test(passenger_id);
        sim.substrate.entities.insert(building);
        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, rules),
            RevealOutcome::Revealed { .. }
        ));
        if sim.resolved_terrain.is_some() {
            assert!(
                sim.substrate
                    .entities
                    .get(building_id)
                    .unwrap()
                    .cached_spatial_threat()
                    .is_some()
            );
        }
        sim.add_entity_occupancy(building_id);

        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            passenger_id,
            building_id,
            "Americans",
        );
    }

    #[test]
    fn all_to_hunt_releases_garrison_through_target_scatter_team_and_mission_owners() {
        use crate::sim::combat::TargetKind;
        use crate::sim::house_state::HouseState;
        use crate::sim::mission::MissionType;
        use crate::sim::team_script_vm::TeamScriptDefinition;
        for mode in [GarrisonEjectMode::Hunt, GarrisonEjectMode::Release] {
            let rules = garrison_edge_rules();
            let mut sim = garrison_map(&rules);
            insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
            let owner = sim.interner.get("Americans").unwrap();
            let other = sim.interner.intern("Neutral");
            sim.houses
                .register(HouseState::new(other, 1, None, false, 0, 10));
            insert_hidden_passenger(
                &mut sim.substrate.entities,
                &mut sim.interner,
                22,
                20,
                "Neutral",
            );
            {
                let cargo = sim
                    .substrate
                    .entities
                    .get_mut(20)
                    .unwrap()
                    .passenger_role_mut_for_test()
                    .occupants_mut();

                cargo.set_ids_for_test(vec![22, 21]);
                cargo.set_fire_index_for_test(4);
            }
            for id in [21, 22] {
                give_walk_locomotor(&mut sim.substrate.entities, id);
                let pax = sim.substrate.entities.get_mut(id).unwrap();
                pax.attack_target.set_for_test(Some(TargetKind::Entity(20)));
                pax.navigation
                    .path_replay_mut()
                    .set_directions_for_test(vec![9, 2, 3]);
                crate::sim::building_entry::set_should_enter_occupiable_for_test(pax, true);
                crate::sim::building_entry::set_should_enter_nearest_occupiable_for_test(pax, true);
            }
            let script = sim.interner.intern("Supplied team prior");
            sim.team_script_vm.register_script(TeamScriptDefinition {
                id: script,
                source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
                actions: vec![],
            });
            sim.team_script_vm.create_team(other, script, vec![22], 0);
            if mode == GarrisonEjectMode::Hunt {

                crate::sim::house_strategy::all_to_hunt(
                    &mut sim,
                    &rules,
                    owner,
                    None,
                    &mut FrameEffects::default(),
                );
            } else {
                assert_eq!(
                    sell_building_occupants(
                        &mut sim,
                        &rules,
                        20,
                        mode,
                        &mut FrameEffects::default()
                    ),
                    2
                );
            }
            for (id, expected_owner, human) in [(21, owner, true), (22, other, false)] {
                let pax = sim.substrate.entities.get(id).unwrap();
                assert_eq!(
                    pax.owner(),
                    expected_owner,
                    "{mode:?}: SellBuilding never transfers House"
                );
                assert!(!pax.lifecycle.in_limbo());
                assert!(pax.lifecycle.cell_marked());
                assert!(pax.passenger_role().is_none());
                assert!(pax.attack_target.target().is_none());
                assert!(
                    pax.navigation
                        .path_replay()
                        .remaining_directions()
                        .is_empty()
                );
                assert_eq!(pax.seldom.building_entry.should_enter_occupiable(), !human);
                assert_eq!(
                    pax.seldom.building_entry.should_enter_nearest_occupiable(),
                    !human
                );
                assert_eq!(
                    pax.mission.queued().known() == Some(MissionType::Hunt),
                    mode == GarrisonEjectMode::Hunt
                );
            }
            assert_eq!(
                sim.team_script_vm.team_for_member(22).is_none(),
                mode == GarrisonEjectMode::Hunt
            );
            let cargo = sim
                .substrate
                .entities
                .get(20)
                .unwrap()
                .passenger_role()
                .occupants();
            assert!(cargo.is_empty());
            assert_eq!(cargo.fire_index(), 0);
            assert!(!sim.object_placement_scope_active());
        }
    }

    #[test]
    fn all_to_hunt_garrison_without_exit_uninits_instead_of_using_sale_fallback() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
        block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
        let owner = sim.interner.get("Americans").unwrap();
        crate::sim::house_strategy::all_to_hunt(
            &mut sim,
            &rules,
            owner,
            None,
            &mut FrameEffects::default(),
        );
        let pax = sim.substrate.entities.get(21).unwrap();
        assert!(!pax.lifecycle.object_alive());
        assert!(pax.passenger_role().is_none());
        assert!(sim.substrate.pending_delete.contains_object(&21));
        assert!(
            sim.substrate
                .entities
                .get(20)
                .unwrap()
                .passenger_role()
                .occupants()
                .is_empty()
        );
        sim.flush_pending_delete();
        assert!(sim.substrate.entities.get(21).is_none());
    }

    #[test]
    fn npatch_release_without_exit_leaves_the_garrison_inside() {
        let mut rules = garrison_edge_rules();
        rules.set_npatch_for_test(true);
        let mut sim = garrison_map(&rules);
        insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
        block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                20,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            0
        );
        let pax = sim.substrate.entities.get(21).unwrap();
        assert!(pax.lifecycle.object_alive());
        assert!(!pax.passenger_role().is_none());
        assert!(
            sim.substrate
                .entities
                .get(20)
                .unwrap()
                .passenger_role()
                .occupants()
                .ids()
                .contains(&21)
        );
    }

    #[test]
    fn garrison_failed_reveal_uninits_that_occupant_and_continues_the_loop() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            22,
            20,
            "Neutral",
        );
        sim.substrate
            .entities
            .get_mut(20)
            .unwrap()
            .passenger_role_mut_for_test()
            .occupants_mut()
            .set_ids_for_test(vec![22, 21]);

        sim.substrate
            .entities
            .get_mut(22)
            .unwrap()
            .lifecycle
            .set_cell_marked_for_test(true);
        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                20,
                GarrisonEjectMode::Hunt,
                &mut FrameEffects::default()
            ),
            1
        );
        assert!(!sim.substrate.entities.get(21).unwrap().lifecycle.in_limbo());
        assert!(
            !sim.substrate
                .entities
                .get(22)
                .unwrap()
                .lifecycle
                .object_alive()
        );
        assert!(sim.substrate.pending_delete.contains_object(&22));
        assert!(
            sim.substrate
                .entities
                .get(20)
                .unwrap()
                .passenger_role()
                .occupants()
                .is_empty()
        );
        assert!(!sim.object_placement_scope_active());
    }

    #[test]
    fn garrison_exit_probe_uses_first_occupant_only() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            12,
            10,
            "Neutral",
        );

        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            None,
            "slot 0 drives the scan; a later valid passenger must not be probed"
        );

        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            11,
            10,
            "Neutral",
        );
        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            Some((12, 12))
        );
    }

    #[test]
    fn garrison_exit_probe_uses_infantry_subcell_entry_predicate() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            11,
            10,
            "Neutral",
        );
        insert_map_infantry(&mut sim, &rules, 12, 12);

        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            Some((12, 12)),
            "one exterior infantry leaves a free sub-cell, so slot-0 Can_Enter_Cell accepts"
        );

        insert_map_infantry(&mut sim, &rules, 12, 12);
        insert_map_infantry(&mut sim, &rules, 12, 12);

        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            Some((12, 11)),
            "full exterior infantry sub-cells reject the selected cell and continue the scan"
        );
    }

    #[test]
    fn garrison_sellbuilding_reuses_single_exit_coord_for_all_lifo_occupants() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 10;
        insert_garrison_building(&mut sim.substrate.entities, &mut sim.interner, building_id);
        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, &rules),
            RevealOutcome::Revealed { .. }
        ));
        let pax1 = insert_hidden_passenger_with_subcell(
            &mut sim.substrate.entities,
            &mut sim.interner,
            11,
            building_id,
            "Neutral",
            Some(4),
        );
        let pax2 = insert_hidden_passenger_with_subcell(
            &mut sim.substrate.entities,
            &mut sim.interner,
            12,
            building_id,
            "Neutral",
            Some(3),
        );
        let pax3 = insert_hidden_passenger_with_subcell(
            &mut sim.substrate.entities,
            &mut sim.interner,
            13,
            building_id,
            "Neutral",
            Some(2),
        );
        let rng_before = sim.scenario_rng.state();

        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            3
        );
        assert_eq!(
            sim.scenario_rng.state(),
            rng_before,
            "test passengers have no locomotor, so Scatter gates must reject before RNG"
        );

        let checks = [(pax3, (12, 12)), (pax2, (12, 12)), (pax1, (12, 12))];

        for (pax_id, expected_cell) in checks {
            let pax = sim
                .substrate
                .entities
                .get(pax_id)
                .expect("passenger should remain");
            assert_eq!(
                (pax.position.rx(), pax.position.ry()),
                expected_cell,
                "destroyed garrison should reuse the one chosen SellBuilding exit coordinate"
            );
            assert!(
                pax.position.rx() < 10
                    || pax.position.rx() > 11
                    || pax.position.ry() < 10
                    || pax.position.ry() > 11,
                "destroyed garrison should not place passengers inside the foundation"
            );
            assert_eq!(
                pax.owner(),
                sim.interner.get("Neutral").unwrap(),
                "destruction preserves the passenger House"
            );
            assert!(pax.passenger_role().is_none());
            assert!(!pax.death.is_dying());
            assert!(!pax.lifecycle.in_limbo());
            assert!(pax.lifecycle.cell_marked());
            assert!(pax.seldom.in_logic_vector.is_member());
        }

        let occupancy_ids: Vec<u64> = sim
            .substrate
            .occupancy
            .get(12, 12)
            .expect("chosen exit cell should be occupied")
            .iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
            .map(|occupant| occupant.entity_id)
            .collect();
        assert_eq!(
            occupancy_ids,
            vec![pax1, pax2, pax3],
            "prepend insertion makes the final list expose LIFO placement order"
        );
    }

    #[test]
    fn garrison_occupants_unlimbo_at_the_exit_cells_coords() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 10;
        insert_garrison_building(&mut sim.substrate.entities, &mut sim.interner, building_id);
        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, &rules),
            RevealOutcome::Revealed { .. }
        ));
        let ids: Vec<u64> = (11..)
            .zip([4, 3, 2])
            .map(|(id, sub)| {
                insert_hidden_passenger_with_subcell(
                    &mut sim.substrate.entities,
                    &mut sim.interner,
                    id,
                    building_id,
                    "Neutral",
                    Some(sub),
                )
            })
            .collect();
        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            3
        );
        for id in ids {
            let position = sim.substrate.entities.get(id).unwrap().position;
            assert_eq!(
                crate::sim::movement::ground_pose::position_world_coord(&position),
                crate::sim::components::DriveCoord {
                    x: 3200,
                    y: 3200,
                    z: 0
                },
                "occupant {id}"
            );
        }
    }

    #[test]
    fn garrison_destruction_detaches_occupants_before_building_uninit() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 60;
        let passenger_id = 61;
        insert_captured_player_owned_garrison(&mut sim, &rules, building_id, passenger_id);
        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            1
        );
        assert!(
            sim.substrate
                .entities
                .get(building_id)
                .is_some_and(|building| building.passenger_role().occupants().is_empty()),
            "destroyed-garrison helper must detach occupants before building UnInit"
        );

        sim.uninit(building_id);
        let passenger = sim
            .substrate
            .entities
            .get(passenger_id)
            .expect("detached occupant must survive the building UnInit");
        assert!(passenger.lifecycle.object_alive());
        assert!(passenger.is_alive());
        assert!(!passenger.lifecycle.in_limbo());
    }

    #[test]
    fn garrison_player_sell_no_exit_uses_inside_foundation_fallback() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 30;
        let passenger_id = 31;
        insert_captured_player_owned_garrison(&mut sim, &rules, building_id, passenger_id);
        block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
        sim.substrate
            .entities
            .get_mut(building_id)
            .unwrap()
            .passenger_role_mut_for_test()
            .occupants_mut()
            .set_fire_index_for_test(4);
        let rng_before = sim.scenario_rng.state();

        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::PlayerSell,
                &mut crate::sim::world::FrameEffects::default()
            ),
            1
        );

        let passenger = sim
            .substrate
            .entities
            .get(passenger_id)
            .expect("player-sell no-exit passenger should remain");
        assert_eq!((passenger.position.rx(), passenger.position.ry()), (11, 11));
        assert!(!passenger.death.is_dying());
        assert!(passenger.passenger_role().is_none());
        assert_eq!(sim.scenario_rng.state(), rng_before);

        let cargo = sim
            .substrate
            .entities
            .get(building_id)
            .map(|building| building.passenger_role().occupants())
            .expect("building occupants remain present");
        assert!(cargo.is_empty());
        assert_eq!(cargo.fire_index(), 0);
    }

    #[test]
    fn garrison_direct_scatter_uses_random_ranged_0_4_and_sets_destination() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 50;
        insert_garrison_building(&mut sim.substrate.entities, &mut sim.interner, building_id);

        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, &rules),
            RevealOutcome::Revealed { .. }
        ));
        let passenger_id = insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            51,
            building_id,
            "Neutral",
        );
        give_walk_locomotor(&mut sim.substrate.entities, passenger_id);
        let mut expected_rng = sim.scenario_rng.clone();
        let _ = expected_rng.next_range_u32_inclusive(0, 4);

        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            1
        );
        assert_eq!(
            sim.scenario_rng.state(),
            expected_rng.state(),
            "direct Scatter must use scenario RandomRanged(0,4), not raw %8"
        );

        let passenger = sim.substrate.entities.get(passenger_id).unwrap();

        assert!(
            matches!(
                passenger.navigation.nav_com(),
                Some(crate::sim::components::NavTargetRef::Cell { .. })
            ),
            "successful Scatter should set a cell NavCom after its RNG draw: {:?}",
            passenger.navigation.nav_com()
        );
    }

    #[test]
    fn garrison_destruction_no_exit_removes_without_rng_or_scatter() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 40;
        insert_garrison_building(&mut sim.substrate.entities, &mut sim.interner, building_id);
        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, &rules),
            RevealOutcome::Revealed { .. }
        ));
        let passenger_id = insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            41,
            building_id,
            "Neutral",
        );
        block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
        let rng_before = sim.scenario_rng.state();

        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            0
        );
        assert_eq!(sim.scenario_rng.state(), rng_before);

        let passenger = sim
            .substrate
            .entities
            .get(passenger_id)
            .expect("UnInit keeps the no-exit occupant resolvable until the drain");
        assert_eq!(
            passenger.health.current(),
            100,
            "KillOccupants(NULL) stores no Health"
        );
        assert!(passenger.death.is_dying());
        assert!(passenger.passenger_role().is_none());
        assert!(!passenger.lifecycle.object_alive());
        assert!(passenger.lifecycle.in_limbo());
        assert!(sim.substrate.pending_delete.contains_object(&passenger_id));

        sim.flush_pending_delete();
        assert!(sim.substrate.entities.get(passenger_id).is_none());
    }
}
