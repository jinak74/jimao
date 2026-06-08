use super::super::tests::{crate_cells, crate_ruleset, sim_with_grid};
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::combat::Health;
use crate::sim::combat::inviso_scatter::{RandomDirectionSnap, random_direction_coord};
use crate::sim::crates::CrateSlot;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::force_track;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::house_is_human_player;
use crate::sim::world::install_session_admission;
use crate::sim::world::map_rect;
use crate::sim::world::path_grid_snapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
use crate::sim::world::{PlacementEvidence, RevealPosition, RevealRequest, SimSoundEvent};
use crate::util::lepton::lepton_to_cell;
use crate::util::native_x87::NativeF64Bits;

const CELL: (i16, i16) = (10, 10);
const STOCK_WEIGHTS: [i32; POWERUP_COUNT] = [
    20, 20, 10, 0, 0, 0, 0, 0, 10, 10, 10, 10, 0, 0, 20, 0, 0, 0, 0,
];

fn house(sim: &mut Simulation, name: &str, player_control: bool) -> InternedId {
    let id = sim.interner.intern(name);
    let mut house = HouseState::new(id, 0, None, false, 0, 10);
    house.set_player_control_for_test(player_control);
    sim.houses.register(house);
    id
}

fn place_actor(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cell: (u16, u16),
    category: EntityCategory,
    type_name: &str,
) -> u64 {
    let type_id = sim.interner.intern(type_name);
    let id = sim.substrate.allocate_stable_id();
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        id,
        cell.0,
        cell.1,
        0,
        0,
        owner,
        Health::new(100),
        type_id,
        category,
        0,
        5,
        true,
    );
    entity.position.set_sub_x_for_test(SimFixed::from_num(128));
    entity.position.set_sub_y_for_test(SimFixed::from_num(128));
    sim.substrate.entities.insert(entity);
    sim.try_reveal_entity_with_context(
        id,
        RevealRequest {
            position: RevealPosition::new(
                cell.0,
                cell.1,
                0,
                None,
                SimFixed::from_num(128),
                SimFixed::from_num(128),
            ),
            placement: PlacementEvidence::MarkSucceeded,
            logic_eligible: true,
        },
        crate::sim::world::UninitContext::new(rules),
    );
    id
}

fn place_crate(sim: &mut Simulation, registry: &OverlayTypeRegistry, cell: (i16, i16), slot: u8) {
    let wood = registry.id_for_name("WOOD").unwrap();
    sim.overlay_grid
        .as_mut()
        .unwrap()
        .place_overlay(cell.0 as u16, cell.1 as u16, wood, slot);
}

fn place_registered_crate(
    sim: &mut Simulation,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
    slot: u8,
) {
    place_crate(sim, registry, cell, slot);
    let index = sim
        .crate_authority()
        .first_empty_index()
        .expect("a free crate slot");
    *sim.crate_authority_mut_for_test().slot_mut_for_test(index) = CrateSlot {
        start_frame: 50,
        aux: 777,
        duration: 100,
        cell_x: cell.0,
        cell_y: cell.1,
    };
}

fn overlay_at(sim: &Simulation, cell: (i16, i16)) -> Option<u8> {
    sim.overlay_grid
        .as_ref()
        .unwrap()
        .cell(cell.0 as u16, cell.1 as u16)
        .overlay_id
}

fn sounds(rules: &RuleSet, sim: &Simulation) -> Vec<(String, Option<[InternedId; 2]>)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                ..
            } => Some((sound_id.name_in(rules).to_string(), *audible_to)),
            _ => None,
        })
        .collect()
}

fn eva_events(sim: &Simulation) -> Vec<(InternedId, &'static str)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::HouseEva { owner, event } => Some((*owner, *event)),
            _ => None,
        })
        .collect()
}

fn multiplayer_fixture(
    slot: u8,
) -> (
    Simulation,
    RuleSet,
    std::sync::Arc<OverlayTypeRegistry>,
    InternedId,
    u64,
) {
    let mut sim = sim_with_grid(31);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().crates = false;

    sim.session.game_options_mut_for_test().bases = false;
    let mut rules = crate_ruleset("");
    rules.powerups.weights = STOCK_WEIGHTS;
    rules.crate_rules.radius = 768;
    sim.session.set_binary_frame_for_test(100);
    sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = 10;
    sim.set_playfield_size_height_for_test(Some(10));

    let registry = rules.retain_overlay_registry();
    place_registered_crate(&mut sim, &registry, CELL, slot);
    let owner = house(&mut sim, "H0", false);
    let actor = place_actor(
        &mut sim,
        &rules,
        owner,
        (CELL.0 as u16, CELL.1 as u16),
        EntityCategory::Infantry,
        "E1",
    );
    (sim, rules, registry, owner, actor)
}

#[test]
#[ignore = "slow; CI runs it"]
fn solo_money_pays_saved_current_house_for_foreign_controlled_collector() {
    let Some(retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("sov02smd.map")
    else {
        return;
    };
    let mut rules = retail.rules;
    assert_eq!(rules.crate_rules.solo_crate_money, 1500);
    assert_eq!(rules.crate_rules.wood_crate, POWERUP_MONEY);
    let bytes = crate::rules::retail_ini_fixture::retail_archive_bytes("MONEY.SHP").unwrap();
    let frames = crate::assets::shp_file::ShpFile::frame_count_from_bytes(&bytes).unwrap();
    rules.bind_anim_frame_count_for_test("MONEY", i32::from(frames));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    let terrain = sim.resolved_terrain.as_ref().unwrap().clone();
    let terrain_speed = sim.terrain_speed_config().clone();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);
    *sim.overlay_grid = Some(OverlayGrid::new(32, 32));
    let current = sim.intern("Americans");
    let collector = sim.intern("Russians");
    for (id, name) in [(current, "Americans"), (collector, "Russians")] {
        sim.houses
            .get_mut(&id)
            .unwrap()
            .initialize_scenario_name(name);
    }
    sim.houses
        .get_mut(&collector)
        .unwrap()
        .set_player_control_for_test(true);
    crate::sim::scenario_bootstrap::initialize_campaign_current_house(
        &mut sim.session,
        &mut sim.houses,
        &IniFile::from_str("[Basic]\nPlayer=Americans\n"),
    );
    assert!(
        super::super::place_crate(&mut sim, &rules, rules.overlay_registry(), CELL, Some(0))
            .unwrap()
    );
    let actor = sim
        .spawn_object("MTNK", "Russians", 9, 10, 0, &rules)
        .unwrap();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "solo-crate", 0);
    let mut sim = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    sim.restore_after_snapshot_load().unwrap();
    sim.rebuild_caches_after_load(terrain, terrain_speed, &rules);
    sim.restore_map_authority_after_snapshot_load(&rules, rules.overlay_registry(), None)
        .unwrap();
    assert_eq!(sim.session.current_house(), Some(current));
    assert!(house_is_human_player(&sim.session, &sim.houses, collector));
    assert!(overlay_at(&sim, CELL).is_some());
    assert_eq!(
        super::super::read_crate_mark_fields(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            CELL
        ),
        (overlay_at(&sim, CELL), 0)
    );
    let balances = [current, collector].map(|id| sim.houses[&id].economy().credits());
    let rng = sim.scenario_rng.native_state_hex();
    assert!(pickup_crate(
        &mut sim,
        &rules,
        rules.overlay_registry(),
        CELL,
        actor,
        &mut FrameEffects::default(),
    ));
    assert_eq!(sim.houses[&current].economy().credits(), balances[0] + 1500);
    assert_eq!(sim.houses[&collector].economy().credits(), balances[1]);
    assert_eq!(overlay_at(&sim, CELL), None);
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    assert_eq!(
        sounds(&rules, &sim),
        vec![("CrateMoney".into(), Some([collector, collector]))]
    );
    let animations: Vec<_> = sim.anims().map(|(_, anim)| anim).collect();
    assert_eq!(animations.len(), 1);
    assert_eq!(sim.resolve(animations[0].type_id()), "MONEY");
    assert_eq!(animations[0].owner_house(), None);
}

#[test]
fn money_crate_draws_once_pays_the_owner_and_sounds() {
    let (mut sim, mut rules, registry, owner, actor) = multiplayer_fixture(0);
    let other = house(&mut sim, "CURRENT", true);
    sim.session.set_current_house_for_test(Some(other));
    rules.powerups.magnitudes[POWERUP_MONEY] = NativeF64Bits::from_bits(2000.0_f64.to_bits());
    rules.general.crate_money_sound = Some("CrateMoney".into());
    let mut probe = sim.scenario_rng.clone();
    let expected = probe.next_range_i32_inclusive(2000, 2900);
    assert!((2000..=2900).contains(&expected));

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(sim.houses[&owner].economy().credits(), expected);
    assert_eq!(sim.houses[&other].economy().credits(), 0);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        probe.native_state_hex()
    );
    assert_eq!(overlay_at(&sim, CELL), None);
    assert_eq!(
        sounds(&rules, &sim),
        vec![("CrateMoney".to_string(), Some([owner, owner]))]
    );
}

#[test]
fn multiplayer_pickup_places_one_replacement_crate() {
    let (mut sim, rules, registry, _owner, actor) = multiplayer_fixture(0);
    sim.session.game_options_mut_for_test().crates = true;
    *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
        start_frame: 0,
        aux: 0,
        duration: 100,
        cell_x: CELL.0,
        cell_y: CELL.1,
    };

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let cells = crate_cells(sim.overlay_grid.as_ref(), &registry);
    assert_eq!(cells.len(), 1, "one replacement crate: {cells:?}");
    assert!(!sim.crate_authority().slots()[0].is_empty());
    let (x, y) = cells[0];
    assert_eq!(
        (
            sim.crate_authority().slots()[0].cell_x,
            sim.crate_authority().slots()[0].cell_y
        ),
        (x as i16, y as i16)
    );
}

#[test]
fn authored_crates_are_consumed_even_with_runtime_slots_enabled() {
    use crate::rules::rule_policy::AuthoredCratePolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    let mode = ScenarioGameMode::from_game_mode(5);
    for (authored_crates, remaining) in [
        (AuthoredCratePolicy::Skip, true),
        (AuthoredCratePolicy::Keep, false),
    ] {
        let (mut sim, rules, registry, _owner, actor) = multiplayer_fixture(POWERUP_SPEED as u8);
        let policy = mode.stock_rule_policy(None).with_crates(authored_crates);
        assert!(policy.uses_match_crates());
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);

        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot::default();
        let before = sim.scenario_rng.native_state_hex();

        assert!(pickup_crate(
            &mut sim,
            &rules,
            &registry,
            CELL,
            actor,
            &mut FrameEffects::default(),
        ));

        assert_eq!(overlay_at(&sim, CELL).is_some(), remaining);
        assert!(sim.crate_authority().slots()[0].is_empty());
        assert_eq!(sim.scenario_rng.native_state_hex(), before);
    }
}

fn effect_rules(extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nBaseUnit=AMCV\n[InfantryTypes]\n0=E1\n1=CIV\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [E1]\nStrength=100\nTrainable=yes\nPrimary=M1Carbine\n\
         [CIV]\nStrength=100\nTrainable=no\n\
         [CrateRules]\nCrateImg=SILVER\nWoodCrateImg=WOOD\nWaterCrateImg=WATER\nCrateRadius=3.0\n\
         [Powerups]\nArmor=10,ARMOR,yes,1.5\nFirepower=10,FIREPOWR,yes,2.0\nVeteran=20,VETERAN,yes,1\n\
         Speed=10,SPEED,yes,1.2\nReveal=10,REVEAL,yes\nMoney=20,MONEY,yes,2000\n{extra}"
    )))
    .unwrap()
}

#[test]
fn cloak_crate_grants_foot_stealth_inside_the_strict_radius_and_then_falls_back() {
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_CLOAK as u8);
    let rules = effect_rules(
        "[General]\nCloakingStages=6\n[E1]\nCloakingSpeed=1\n\
         [VehicleTypes]\n0=TNK\n[TNK]\nStrength=100\nSpeed=4\nCloakingSpeed=1\n",
    );
    let enemy = house(&mut sim, "H1", false);
    let nearby = place_actor(
        &mut sim,
        &rules,
        enemy,
        (11, 10),
        EntityCategory::Unit,
        "TNK",
    );
    let boundary = place_actor(
        &mut sim,
        &rules,
        owner,
        (13, 10),
        EntityCategory::Infantry,
        "E1",
    );
    sim.resolve_type_handles(&rules);
    let rng = sim.scenario_rng.native_state_hex();
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut Default::default()
    ));
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        rng,
        "Cloak spends no RNG"
    );
    assert!(
        sim.entities().get(actor).unwrap().cloak().is_none(),
        "the grant starts no transition"
    );
    assert!(sounds(&rules, &sim).is_empty());
    assert!(eva_events(&sim).is_empty());
    let grid = path_grid_snapshot(&sim.path_grid);
    sim.advance_tick(&[], Some(&rules), grid.as_deref(), Some(&registry), 22);
    assert_eq!(
        sim.entities().get(actor).unwrap().cloak().unwrap().state(),
        1,
        "infantry also runs Foot cloak AI"
    );
    assert_eq!(
        sim.entities().get(nearby).unwrap().cloak().unwrap().state(),
        1,
        "the gift ignores allegiance"
    );
    assert!(
        sim.entities().get(boundary).unwrap().cloak().is_none(),
        "exact radius is excluded"
    );
    place_registered_crate(&mut sim, &registry, CELL, POWERUP_CLOAK as u8);
    let credits = sim.houses[&owner].economy().credits();
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut Default::default()
    ));
    assert!(
        sim.houses[&owner].economy().credits() > credits,
        "already gifted actors receive Money"
    );
}

#[test]
fn cloak_crate_ability_survives_save_load_and_does_not_edit_the_type() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_CLOAK as u8);
    let rules = effect_rules("");
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut Default::default()
    ));
    let untouched = place_actor(
        &mut sim,
        &rules,
        owner,
        (12, 10),
        EntityCategory::Infantry,
        "E1",
    );
    let no_grant = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(untouched)
        .unwrap()
        .stealth_ability
        .grant();
    assert_ne!(
        sim.state_hash(),
        no_grant,
        "the ability participates in deterministic state"
    );

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let expected = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "cloak-crate", 0);
    let restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(restored.state_hash(), expected);
    assert!(
        restored
            .entities()
            .get(actor)
            .unwrap()
            .stealth_ability
            .active(false)
    );
    assert!(
        !rules.object("E1").unwrap().cloakable,
        "a permanent gift belongs to the instance"
    );
}

#[test]
fn veteran_crate_promotes_trainable_technos_within_the_radius() {
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_VETERAN as u8);
    let rules = effect_rules("[AudioVisual]\nCratePromoteSound=CratePromoted\n");
    let civilian = place_actor(
        &mut sim,
        &rules,
        owner,
        (10, 10),
        EntityCategory::Infantry,
        "CIV",
    );
    let distant = place_actor(
        &mut sim,
        &rules,
        owner,
        (20, 20),
        EntityCategory::Infantry,
        "E1",
    );

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let raw = |id: u64| {
        f32::from_bits(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .veterancy
                .raw()
                .bits(),
        )
    };
    assert_eq!(raw(actor), 1.0, "the actor on the crate is a veteran");
    assert_eq!(raw(civilian), 0.0, "not Trainable=");
    assert_eq!(raw(distant), 0.0, "outside CrateRadius");
    assert_eq!(
        sounds(&rules, &sim),
        vec![("CratePromoted".to_string(), Some([owner, owner]))]
    );
}

#[test]
fn armor_and_firepower_crates_multiply_once_and_announce() {
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_ARMOR as u8);
    let rules =
        effect_rules("[AudioVisual]\nCrateArmourSound=CrateArmor\nCrateFireSound=CrateFirePower\n");
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_player_control_for_test(true);
    let distant = place_actor(
        &mut sim,
        &rules,
        owner,
        (20, 20),
        EntityCategory::Infantry,
        "E1",
    );

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let armor =
        |sim: &Simulation, id: u64| sim.substrate.entities.get(id).unwrap().armor_multiplier();
    assert_eq!(armor(&sim, actor).bits(), 1.5_f64.to_bits());
    assert_eq!(armor(&sim, distant), NativeF64Bits::ONE);
    assert_eq!(eva_events(&sim), vec![(owner, "EVA_UnitArmorUpgraded")]);
    assert_eq!(
        sounds(&rules, &sim),
        vec![("CrateArmor".to_string(), Some([owner, owner]))]
    );

    place_registered_crate(&mut sim, &registry, CELL, POWERUP_ARMOR as u8);
    let credits = sim.houses[&owner].economy().credits();
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(armor(&sim, actor).bits(), 1.5_f64.to_bits());
    assert!(
        sim.houses[&owner].economy().credits() > credits,
        "Money fallback"
    );

    place_registered_crate(&mut sim, &registry, CELL, POWERUP_FIREPOWER as u8);
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let firepower = sim
        .substrate
        .entities
        .get(actor)
        .unwrap()
        .firepower_multiplier();
    assert_eq!(firepower.bits(), 2.0_f64.to_bits());
    assert_eq!(
        sim.substrate
            .entities
            .get(distant)
            .unwrap()
            .firepower_multiplier(),
        NativeF64Bits::ONE
    );
    assert!(eva_events(&sim).contains(&(owner, "EVA_UnitFirePowerUpgraded")));
}

#[test]
fn reveal_crate_reveals_the_whole_map_for_the_owner() {
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_REVEAL as u8);

    sim.session.set_current_house_for_test(Some(owner));
    let rules = effect_rules("[AudioVisual]\nCrateRevealSound=CrateReveal\n");
    sim.fog.set_width_for_test(sim.session.map_width());
    sim.fog.set_height_for_test(sim.session.map_height());
    assert!(!sim.fog.whole_map_revealed_for_owner(owner));
    assert!(!sim.houses[&owner].map_is_clear());

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert!(sim.fog.whole_map_revealed_for_owner(owner));
    assert!(sim.houses[&owner].map_is_clear());

    assert_eq!(
        sounds(&rules, &sim),
        vec![("CrateReveal".to_string(), None)]
    );
}

#[test]
fn guards_leave_the_crate_and_the_rng_alone() {
    let (mut sim, rules, registry, owner, actor) = multiplayer_fixture(10);
    let before = sim.scenario_rng.native_state_hex();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(overlay_at(&sim, CELL).is_some());
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_multiplay_passive_for_test(false);
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        99,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(overlay_at(&sim, CELL).is_some());
    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        (11, 11),
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(sim.scenario_rng.native_state_hex(), before);
    assert!(sim.sound_events.is_empty());
}

const ARENA_RULES: &str = "[Countries]\n0=Americans\n1=Russians\n[Sides]\nAllied=Americans\nSoviet=Russians\n\
             [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
             [General]\nBaseUnit=AMCV\nHarvesterUnit=HARV\n[AI]\nBuildConst=YARD\n\
             [CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
             [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [InfantryTypes]\n0=E1\n[AircraftTypes]\n0=PLANE\n[VehicleTypes]\n0=TNK\n1=AMCV\n2=HARV\n[BuildingTypes]\n0=YARD\n\
             [E1]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Normal\nOwner=Americans,Russians\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [PLANE]\nStrength=150\n\
             [TNK]\nStrength=300\nCloakingSpeed=4\nSpeed=5\nROT=5\nOwner=Americans,Russians\nCrateGoodie=yes\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [AMCV]\nStrength=1000\nSpeed=4\nROT=5\nOwner=Americans,Russians\nDeploysInto=YARD\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [HARV]\nStrength=1000\nSpeed=4\nROT=5\nOwner=Americans,Russians\nHarvester=yes\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [YARD]\nStrength=1000\nConstructionYard=yes\n[Unload]\nRate=0.016\n\
             [Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\nAmphibious=80%\nHover=50%\nBuildable=yes\n\
             [CrateRules]\nCrateImg=WOOD\nWoodCrateImg=WOOD\nWaterCrateImg=WOOD\nCrateRadius=3.0\n\
             HealCrateSound=HealCrate\n\
             [AudioVisual]\nCrateMoneySound=CrateMoney\nCrateUnitSound=CrateFreeUnit\n\
             [Powerups]\nMoney=20,MONEY,yes,2000\nUnit=20,<none>,no\nHealBase=10,HEALALL,yes\n";

fn arena() -> (Simulation, RuleSet, OverlayTypeRegistry, InternedId, u64) {

    let rules_ini = format!(
        "{ARENA_RULES}[OverlayTypes]\n0=WOOD\n[WOOD]\nCrate=yes\nCrateTrigger=yes\nLand=Clear\n"
    );
    let rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(&rules_ini),
        &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
        &["HealCrate"],
    )
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.overlay_grid = Some(OverlayGrid::new(32, 32));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().crates = false;

    sim.session.game_options_mut_for_test().bases = false;

    sim.session.game_options_mut_for_test().short_game = false;
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, 5000, 10));
    let actor = sim
        .spawn_object("TNK", "Americans", 20, 22, 0, &rules)
        .expect("the tank spawns");
    let registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&rules_ini), None);
    (sim, rules, registry, owner, actor)
}

#[test]
fn unit_crate_places_a_goodie_vehicle_and_returns_false() {
    let (mut sim, rules, registry, owner, actor) = arena();
    place_registered_crate(&mut sim, &registry, (21, 22), POWERUP_UNIT as u8);
    let tanks = |sim: &Simulation| {
        sim.substrate
            .entities
            .values()
            .filter(|entity| sim.interner.resolve(entity.type_ref()) == "TNK")
            .count()
    };
    assert_eq!(tanks(&sim), 1);

    assert!(!pickup_crate(
        &mut sim,
        &rules,
        &registry,
        (21, 22),
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(tanks(&sim), 2);
    let free = sim
        .substrate
        .entities
        .values()
        .find(|entity| {
            entity.stable_id() != actor && sim.interner.resolve(entity.type_ref()) == "TNK"
        })
        .expect("the free tank");
    assert_eq!((free.position.rx(), free.position.ry()), (21, 22));
    assert!(free.lifecycle.cell_marked() && !free.lifecycle.in_limbo());
    assert_eq!(free.owner(), owner);
    assert_eq!(overlay_at(&sim, (21, 22)), None);
    assert_eq!(
        sounds(&rules, &sim),
        vec![("CrateFreeUnit".to_string(), Some([owner, owner]))]
    );
}

#[test]
fn unit_crate_under_its_picker_lands_the_goodie_on_the_first_ring_at_any_level() {
    let (mut sim, rules, registry, owner, actor) = arena();
    let at = (20u16, 22u16);
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    for y in 0..32 {
        for x in 0..32 {
            if (x, y) != at {
                terrain.cell_mut_for_test(x, y).unwrap().level = 2;
            }
        }
    }
    place_registered_crate(&mut sim, &registry, (20, 22), POWERUP_UNIT as u8);

    assert!(!pickup_crate(
        &mut sim,
        &rules,
        &registry,
        (20, 22),
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let free = sim
        .substrate
        .entities
        .values()
        .find(|entity| {
            entity.stable_id() != actor && sim.interner.resolve(entity.type_ref()) == "TNK"
        })
        .expect("the goodie was placed");
    let cell = (free.position.rx(), free.position.ry());
    assert_eq!(
        cell.0.abs_diff(at.0).max(cell.1.abs_diff(at.1)),
        1,
        "the first ring, two levels up: {cell:?}"
    );
    assert!(free.lifecycle.cell_marked() && !free.lifecycle.in_limbo());
    assert_eq!(free.owner(), owner);
}

#[test]
fn mcv_preempt_grants_the_base_unit_with_bases_on() {
    let (mut sim, rules, registry, owner, actor) = arena();
    sim.session.game_options_mut_for_test().bases = true;
    place_registered_crate(&mut sim, &registry, (21, 22), POWERUP_MONEY as u8);

    assert!(!pickup_crate(
        &mut sim,
        &rules,
        &registry,
        (21, 22),
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let mcv = sim
        .substrate
        .entities
        .values()
        .find(|entity| sim.interner.resolve(entity.type_ref()) == "AMCV")
        .expect("the free MCV");
    assert_eq!((mcv.position.rx(), mcv.position.ry()), (21, 22));
    assert_eq!(mcv.owner(), owner);
}

#[test]
fn heal_base_crate_restores_the_owners_buildings() {
    use crate::sim::world::{ClientWorld, FrameEffects, SoundBoundary};
    use std::cell::{Cell, RefCell};

    struct Heard {
        actor: u64,
        building: u64,
        delivered: Cell<usize>,
        health_at_sound: RefCell<Vec<(i32, i32)>>,
    }
    impl SoundBoundary for Heard {
        fn consume(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, events: &[SimSoundEvent]) {
            for event in &events[self.delivered.get()..] {
                if matches!(event, SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(rules).eq_ignore_ascii_case("HealCrate"))
                {
                    self.health_at_sound.borrow_mut().push((
                        sim.entities().get(self.actor).unwrap().health.current(),
                        sim.entities().get(self.building).unwrap().health.current(),
                    ));
                }
            }
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
    }
    let (mut sim, rules, registry, owner, actor) = arena();
    let rival = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(rival, 1, Some(rival), false, 5000, 10));
    let own = sim
        .spawn_object("YARD", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let theirs = sim
        .spawn_object("YARD", "Russians", 8, 20, 0, &rules)
        .unwrap();
    for id in [own, theirs] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(400);
    }
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .health
        .set_for_test(180);
    let mut heard = Heard {
        actor,
        building: own,
        delivered: Cell::new(0),
        health_at_sound: RefCell::default(),
    };
    place_registered_crate(&mut sim, &registry, (21, 22), POWERUP_HEAL_BASE as u8);

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        (21, 22),
        actor,
        &mut FrameEffects::for_sound(&mut heard)
    ));

    assert_eq!(
        *heard.health_at_sound.borrow(),
        vec![(180, 400)],
        "native HealCrate playback precedes every healing receiver"
    );
    assert_eq!(
        sim.substrate.entities.get(own).unwrap().health.current(),
        1000
    );
    assert_eq!(
        sim.substrate.entities.get(theirs).unwrap().health.current(),
        400
    );

    assert_eq!(
        sounds(&rules, &sim),
        vec![("HealCrate".to_string(), Some([owner, owner]))]
    );
}

#[test]
fn heal_base_reaches_mobile_logic_members_and_the_zero_damage_receiver() {
    let (mut sim, mut rules, registry, owner, tank) = arena();
    rules.general.cloaking_stages = 10;
    sim.session.set_binary_frame_for_test(100);
    let rival = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(rival, 1, Some(rival), false, 5000, 10));
    let infantry = sim
        .spawn_object("E1", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let enemy = sim
        .spawn_object("TNK", "Russians", 8, 20, 0, &rules)
        .unwrap();
    let aircraft = place_actor(
        &mut sim,
        &rules,
        owner,
        (10, 10),
        EntityCategory::Aircraft,
        "PLANE",
    );
    let outside_logic = place_actor(
        &mut sim,
        &rules,
        owner,
        (12, 10),
        EntityCategory::Aircraft,
        "PLANE",
    );
    for (id, health) in [
        (infantry, 50),
        (enemy, 100),
        (aircraft, 75),
        (outside_logic, 75),
    ] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(health);
    }
    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .install_cloak(Some(Box::new(cloak)));
    let logic = vec![aircraft, 0, enemy, infantry, tank];
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.smudge_grid.as_ref(),
        logic.clone(),
    );
    place_registered_crate(&mut sim, &registry, (21, 22), POWERUP_HEAL_BASE as u8);

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        (21, 22),
        tank,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let health = |id| sim.substrate.entities.get(id).unwrap().health.current();
    assert_eq!(
        [
            health(tank),
            health(infantry),
            health(enemy),
            health(aircraft),
            health(outside_logic)
        ],
        [300, 100, 100, 150, 75]
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),

        if rules.ares() { 2 } else { 3 }
    );
    assert_eq!(sim.logic_order(), logic);
    assert_eq!(overlay_at(&sim, (21, 22)), None);
}

#[test]
fn a_moving_tank_picks_up_the_crate_on_its_path() {
    use crate::sim::command::{Command, CommandEnvelope};
    let (mut sim, rules, registry, owner, actor) = arena();
    place_registered_crate(&mut sim, &registry, (22, 22), POWERUP_MONEY as u8);
    let credits = sim.houses[&owner].economy().credits();
    let grid = path_grid_snapshot(&sim.path_grid);
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: actor,
            target_rx: 25,
            target_ry: 22,
        },
    );
    sim.advance_tick(&[order], Some(&rules), grid.as_deref(), Some(&registry), 22);
    for _ in 0..400 {
        if overlay_at(&sim, (22, 22)).is_none() {
            break;
        }
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), Some(&registry), 22);
    }
    assert_eq!(
        overlay_at(&sim, (22, 22)),
        None,
        "the tank crossed the crate"
    );
    assert!(sim.houses[&owner].economy().credits() > credits);
}

#[test]
fn a_moving_tank_collects_heal_base_for_its_house() {
    use crate::sim::command::{Command, CommandEnvelope};
    let (mut sim, rules, registry, owner, tank) = arena();
    let rival = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(rival, 1, Some(rival), false, 5000, 10));
    let own = sim
        .spawn_object("E1", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let theirs = sim
        .spawn_object("E1", "Russians", 8, 20, 0, &rules)
        .unwrap();
    for id in [tank, own, theirs] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(25);
    }
    place_registered_crate(&mut sim, &registry, (22, 22), POWERUP_HEAL_BASE as u8);
    let grid = path_grid_snapshot(&sim.path_grid);
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: tank,
            target_rx: 25,
            target_ry: 22,
        },
    );
    sim.advance_tick(&[order], Some(&rules), grid.as_deref(), Some(&registry), 22);
    for _ in 0..400 {
        if overlay_at(&sim, (22, 22)).is_none() {
            break;
        }
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), Some(&registry), 22);
    }
    assert_eq!(
        overlay_at(&sim, (22, 22)),
        None,
        "the tank crossed the crate"
    );
    let health = |id| sim.substrate.entities.get(id).unwrap().health.current();
    assert_eq!([health(tank), health(own), health(theirs)], [300, 100, 25]);
}

#[test]
fn force_track_onto_a_unit_crate_keeps_the_head() {
    let (mut sim, rules, registry, owner, actor) = arena();
    place_registered_crate(&mut sim, &registry, (21, 22), POWERUP_UNIT as u8);

    assert!(force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        actor,
        -1,
        DriveCoord::cell(21, 22, 0),
        &rules,
        Some(&registry)
    ));
    assert!(
        overlay_at(&sim, (21, 22)).is_some(),
        "the crate waits for the world"
    );
    sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());

    let tank = sim.substrate.entities.get(actor).unwrap();
    let drive = tank
        .locomotor
        .as_ref()
        .and_then(|loco| loco.selected_drive_runtime())
        .and_then(|runtime| runtime.retained())
        .expect("Drive runtime");
    assert_eq!(
        drive.head_to(),
        Some(DriveCoord::cell(21, 22, 0)),
        "the head stays"
    );
    assert!(drive.track_valid());
    let free: Vec<_> = sim
        .substrate
        .entities
        .values()
        .filter(|entity| entity.owner() == owner && entity.stable_id() != actor)
        .map(|entity| (entity.position.rx(), entity.position.ry()))
        .collect();
    assert_eq!(free.len(), 1, "the free vehicle");
    assert_ne!(free[0], (21, 22), "beside the cell the tank claimed");
    assert_eq!(overlay_at(&sim, (21, 22)), None);
}

#[test]
fn a_walking_soldier_picks_up_the_crate_on_his_path() {
    use crate::sim::command::{Command, CommandEnvelope};
    let (mut sim, rules, registry, owner, _tank) = arena();
    let soldier = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .expect("the soldier spawns");
    place_registered_crate(&mut sim, &registry, (12, 10), POWERUP_MONEY as u8);
    let credits = sim.houses[&owner].economy().credits();
    let grid = path_grid_snapshot(&sim.path_grid);
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: soldier,
            target_rx: 15,
            target_ry: 10,
        },
    );
    sim.advance_tick(&[order], Some(&rules), grid.as_deref(), Some(&registry), 22);
    for _ in 0..600 {
        if overlay_at(&sim, (12, 10)).is_none() {
            break;
        }
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), Some(&registry), 22);
    }
    assert_eq!(
        overlay_at(&sim, (12, 10)),
        None,
        "the soldier crossed the crate"
    );
    assert!(sim.houses[&owner].economy().credits() > credits);
}

#[test]
fn unit_crate_gives_a_miner_to_a_house_with_a_refinery_and_no_miner() {
    for (ai_lists, expected) in [
        ("BuildRefinery=YARD\n", "HARV"),
        ("BuildConst=YARD\nBuildRefinery=REF\n", "TNK"),
    ] {
        let (mut sim, arena_rules, _, owner, _) = arena();
        sim.spawn_object("YARD", "Americans", 8, 8, 0, &arena_rules)
            .expect("the building spawns");
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n\
             [General]\nHarvesterUnit=HARV\n[AI]\n{ai_lists}\
             [VehicleTypes]\n0=TNK\n1=HARV\n[BuildingTypes]\n0=YARD\n1=REF\n\
             [TNK]\nStrength=300\nCrateGoodie=yes\n\
             [HARV]\nStrength=1000\nOwner=Americans\nHarvester=yes\n\
             [YARD]\nStrength=1000\n[REF]\nStrength=1000\n"
        )))
        .unwrap();
        assert_eq!(
            effects::choose_unit_crate_type(
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.houses,
                &rules,
                owner,
                false
            )
            .map(|object| object.id.as_str()),
            Some(expected),
            "with [AI] {ai_lists:?}"
        );
    }
}

#[test]
fn random_unit_crate_with_only_forbidden_mcvs_returns_without_rng() {
    for (bases, human) in [(false, true), (true, false)] {
        let (mut sim, _, _, owner, _) = arena();
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nBaseUnit=AMCV\n[VehicleTypes]\n0=AMCV\n\
             [AMCV]\nStrength=1000\nCrateGoodie=yes\n",
        ))
        .unwrap();
        sim.session.game_options_mut_for_test().bases = bases;
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(human);
        let before = sim.scenario_rng.native_state_hex();
        assert!(
            effects::choose_unit_crate_type(
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.houses,
                &rules,
                owner,
                false
            )
            .is_none(),
            "no vehicle is eligible with bases={bases}, human={human}"
        );
        assert_eq!(sim.scenario_rng.native_state_hex(), before);
    }
}

#[test]
fn random_unit_crate_still_allows_a_human_mcv_with_bases() {
    let (mut sim, _, _, owner, _) = arena();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseUnit=AMCV\n[VehicleTypes]\n0=AMCV\n\
         [AMCV]\nStrength=1000\nCrateGoodie=yes\n",
    ))
    .unwrap();
    sim.session.game_options_mut_for_test().bases = true;
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);
    assert_eq!(
        effects::choose_unit_crate_type(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.houses,
            &rules,
            owner,
            false
        )
        .map(|object| object.id.as_str()),
        Some("AMCV")
    );
}

#[test]
fn random_unit_crate_keeps_rejected_draws_before_an_eligible_vehicle() {
    let (mut sim, _, _, owner, _) = arena();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseUnit=AMCV\n[VehicleTypes]\n0=AMCV\n1=TNK\n\
         [AMCV]\nStrength=1000\nCrateGoodie=yes\n\
         [TNK]\nStrength=300\nCrateGoodie=yes\n",
    ))
    .unwrap();
    sim.session.game_options_mut_for_test().bases = false;

    let expected = (0..100)
        .find_map(|_| {
            let mut probe = sim.scenario_rng.clone();
            if probe.next_range_i32_inclusive(0, 1) == 0
                && probe.next_range_i32_inclusive(0, 1) == 1
            {
                Some(probe)
            } else {
                sim.scenario_rng.next_range_i32_inclusive(0, 1);
                None
            }
        })
        .expect("a deterministic rejected-MCV then accepted-tank draw pair");
    assert_eq!(
        effects::choose_unit_crate_type(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.houses,
            &rules,
            owner,
            false
        )
        .map(|object| object.id.as_str()),
        Some("TNK")
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected.native_state_hex()
    );
}

#[test]
fn retained_powerup_ordinal_keeps_a_late_duplicate_anim_constructor() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    let first = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=OLD\n1=MONEY\n[Powerups]\nMoney=20,MONEY,yes,2000\n",
    ))
    .process()
    .unwrap();
    let (_, trace) = first.into_ini_and_native_type_construction_trace();
    let mut layers = RulesLayerStack::new(IniFile::empty());

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[Animations]\n0=ABCDEFGHIJKLMNOPQRSTUVWXY\n\
             [VehicleTypes]\n0=U\n[U]\nPrimary=W\n\
             [W]\nAssaultAnim=ABCDEFGHIJKLMNOPQRSTUVWXY\n",
        ),
    );
    let art = IniFile::from_str("[ABCDEFGHIJKLMNOPQRSTUVWX]\nRandomRate=900,300\n");
    let processed = layers
        .process_with_fixed_art_and_registry_state(
            &art,
            trace
                .into_registry_state_discarding_events()
                .destructive_reset(),
        )
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert_eq!(
        rules.anim_type_art_read_states(),
        &[
            ("ABCDEFGHIJKLMNOPQRSTUVWX".into(), true),
            ("ABCDEFGHIJKLMNOPQRSTUVWX".into(), false)
        ]
    );
    assert_eq!(rules.powerups.animation_index(POWERUP_MONEY), 1);
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules.bind_anim_frame_count_for_test("ABCDEFGHIJKLMNOPQRSTUVWX", 2);
    let mut sim = sim_with_grid(31);
    let rng = sim.scenario_rng.native_state_hex();
    assert!(spawn_pickup_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        POWERUP_MONEY,
        CELL,
        None
    ));
    assert_eq!(sim.anims().count(), 1);

    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    let bytes = crate::util::save_codec::serialize(&sim).unwrap();
    let mut sim: Simulation = crate::util::save_codec::deserialize(&bytes).unwrap();

    let rng = sim.scenario_rng.native_state_hex();
    let id = *sim.anims().next().unwrap().0;
    let key = sim.interner.resolve(sim.anim(id).unwrap().type_id());
    assert!(!rules.art().anim_runtime_config(key).unwrap().art_body_read);
    assert!(
        crate::rules::art_data::effect_shp_candidates(
            crate::rules::art_data::EffectImageKind::Animation,
            Some(rules.art()),
            key,
            key,
            ".TEM",
            "TEMPERATE",
        )
        .is_empty()
    );
    sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(sim.anim(id).is_some());
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_cash_pickup_does_not_rebind_a_failed_animation_until_reread() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    let Some((mut root, mut art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let money = root
        .section_or_empty("Powerups")
        .read_string("Money", "", 128);
    assert!(money.contains(",MONEY,"));

    let only_money = IniFile::from_str(&format!(
        "[Powerups]\nMoney={}\n",
        money.replace(",MONEY,", ",LATE,")
    ));
    root.remove_section("Powerups");
    root.merge(&only_money);
    art.merge(&IniFile::from_str("[LATE]\nImage=MONEY\nStart=0\n"));
    let mut layers = RulesLayerStack::new(root);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Animations]\nLATE=LATE\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let count = crate::assets::shp_file::ShpFile::frame_count_from_bytes(
        &crate::rules::retail_ini_fixture::retail_archive_bytes("MONEY.SHP").unwrap(),
    )
    .unwrap();
    let bind = |rules: &mut RuleSet| {
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules.bind_anim_frame_count_for_test("LATE", i32::from(count));
    };
    bind(&mut rules);
    let pickup = |rules: &RuleSet| {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 31);
        *sim.overlay_grid = Some(OverlayGrid::new(32, 32));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.game_options_mut_for_test().crates = false;
        sim.session.game_options_mut_for_test().bases = false;
        let actor = sim
            .spawn_object("MTNK", "Americans", 20, 22, 0, rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        assert!(
            super::super::place_crate(&mut sim, rules, rules.overlay_registry(), (21, 22), Some(0))
                .unwrap()
        );
        assert!(pickup_crate(
            &mut sim,
            rules,
            rules.overlay_registry(),
            (21, 22),
            actor,
            &mut FrameEffects::default()
        ));
        (sim.houses[&owner].economy().credits(), anim_briefs(&sim))
    };
    assert!(!crate::rules::effect_asset_catalog::anim_class_roots(&rules).contains(&"LATE".into()));
    let (credits, animations) = pickup(&rules);
    let reward = credits;
    assert!(reward > 0);
    assert!(animations.is_empty());

    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let reread = RulesLayerStack::new(only_money)
        .process_with_fixed_art_and_registry_state(
            &art,
            trace.into_registry_state_discarding_events(),
        )
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&reread).unwrap();
    bind(&mut rules);
    assert!(crate::rules::effect_asset_catalog::anim_class_roots(&rules).contains(&"LATE".into()));
    let (credits, animations) = pickup(&rules);
    assert_eq!(
        credits, reward,
        "animation admission does not change the reward"
    );
    assert_eq!(animations.len(), 1);
    assert_eq!(animations[0].0, "LATE");
    assert_eq!(animations[0].2, 0x600);
}

fn residual_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[AircraftTypes]\n[VehicleTypes]\n[BuildingTypes]\n\
         [E1]\nStrength=100\n\
         [Warheads]\n0=Super\n1=Gas\n2=Flame\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nAnimList=BOOM\n\
         [Gas]\nVerses=50%,50%,50%,50%,50%,50%,50%,50%,50%,50%,50%\n\
         [Flame]\nVerses=50%,50%,50%,50%,50%,50%,50%,50%,50%,50%,50%\n\
         [CombatDamage]\nC4Warhead=Super\nFlameDamage=Flame\n\
         [Animations]\n0=FIRE1\n1=BOOM\n\
         [CrateRules]\nCrateImg=SILVER\nWoodCrateImg=WOOD\nWaterCrateImg=WATER\nCrateRadius=3.0\n\
         [Powerups]\nExplosion=0,<none>,yes,500\nNapalm=0,<none>,no,600\n\
         ICBM=0,CHEMISLE,yes\nGas=0,<none>,yes,100\nTiberium=0,<none>,no\n",
    );
    let art = IniFile::from_str("[FIRE1]\nStart=0\n[BOOM]\nStart=0\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut art_registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    art_registry.bind_anim_frame_count_for_test("FIRE1", 2);
    art_registry.bind_anim_frame_count_for_test("BOOM", 2);
    rules.install_art_fixture(art_registry);
    rules
}

fn anim_briefs(
    sim: &Simulation,
) -> Vec<(String, crate::sim::anim_class::AnimWorldCoord, u32, i32)> {
    sim.substrate
        .anims
        .iter()
        .map(|(_, anim)| {
            (
                sim.interner.resolve(anim.type_id()).to_ascii_uppercase(),
                anim.world_coord(),
                anim.draw_flags(),
                anim.z_adjust(),
            )
        })
        .collect()
}

fn health_of(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.get(id).unwrap().health.current()
}

#[test]
fn gas_crate_hits_the_nine_cells_with_the_gas_warhead_without_rng() {
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_GAS as u8);
    let rules = residual_rules();
    let victim = place_actor(
        &mut sim,
        &rules,
        owner,
        (11, 10),
        EntityCategory::Infantry,
        "E1",
    );
    let corner = place_actor(
        &mut sim,
        &rules,
        owner,
        (9, 9),
        EntityCategory::Infantry,
        "E1",
    );
    let far = place_actor(
        &mut sim,
        &rules,
        owner,
        (20, 20),
        EntityCategory::Infantry,
        "E1",
    );
    let rng = sim.scenario_rng.native_state_hex();

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        rng,
        "Gas spends no draw"
    );

    assert_eq!(health_of(&sim, actor), 50, "the centre cell");
    assert_eq!(health_of(&sim, victim), 50, "the E neighbour");
    assert_eq!(health_of(&sim, corner), 50, "the NW neighbour");
    assert_eq!(health_of(&sim, far), 100, "outside the nine cells");
    assert!(
        sounds(&rules, &sim).is_empty(),
        "the arm skips the pickup sound"
    );
}

#[test]
fn gas_crate_without_a_gas_warhead_leaves_the_nine_cells_unharmed() {
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_GAS as u8);
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[AircraftTypes]\n[VehicleTypes]\n[BuildingTypes]\n\
         [E1]\nStrength=100\n\
         [Warheads]\n0=Super\n\
         [Animations]\n0=FIRE1\n1=BOOM\n\
         [CrateRules]\nCrateImg=SILVER\nWoodCrateImg=WOOD\nWaterCrateImg=WATER\nCrateRadius=3.0\n\
         [Powerups]\nGas=0,BOOM,yes,100\n",
    );
    let art = IniFile::from_str("[FIRE1]\nStart=0\n[BOOM]\nStart=0\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut art_registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    art_registry.bind_anim_frame_count_for_test("BOOM", 2);
    rules.install_art_fixture(art_registry);
    let victim = place_actor(
        &mut sim,
        &rules,
        owner,
        (11, 10),
        EntityCategory::Infantry,
        "E1",
    );
    let corner = place_actor(
        &mut sim,
        &rules,
        owner,
        (9, 9),
        EntityCategory::Infantry,
        "E1",
    );
    let rng = sim.scenario_rng.native_state_hex();

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        rng,
        "the arm still spends no draw"
    );
    assert_eq!(health_of(&sim, actor), 100, "the centre cell");
    assert_eq!(health_of(&sim, victim), 100, "the E neighbour");
    assert_eq!(health_of(&sim, corner), 100, "the NW neighbour");
    let briefs = anim_briefs(&sim);
    assert_eq!(briefs.len(), 1, "the anim tail still runs");
    assert_eq!(briefs[0].0, "BOOM");
    assert!(
        sounds(&rules, &sim).is_empty(),
        "the arm skips the pickup sound"
    );
}

#[test]
fn tiberium_crate_with_the_drawn_type_one_clamps_to_type_zero_and_places_anyway() {
    let (mut sim, rules, registry, _owner, actor) = tiberium_fixture();

    let seed = (0..1000)
        .find(|&seed| {
            let mut probe = crate::sim::rng::SimRng::new(seed);
            probe.next_range_i32_inclusive(0, 1) == 1
        })
        .expect("a seed whose first draw is 1");
    *sim.scenario_rng = crate::sim::rng::SimRng::new(seed);
    let receiver = sim.resolved_terrain.as_ref().map(|terrain| {
        crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup(CELL)
    });
    let base = crate_center(sim.resolved_terrain.as_ref(), CELL, receiver);

    let mut probe = sim.scenario_rng.clone();
    assert_eq!(probe.next_range_i32_inclusive(0, 1), 1);
    probe.next_range_u32(12);
    probe.next_u32();
    let count = probe.next_range_i32_inclusive(10, 20);
    let mut expected_cells = std::collections::BTreeSet::from([CELL]);
    for _ in 0..count {
        let distance = probe.next_range_i32_inclusive(0, 0x300);
        let (x, y) = random_direction_coord(
            crate::map::cell_index::CellGrid::Retail,
            &mut probe,
            base.x,
            base.y,
            distance,
            RandomDirectionSnap::CellCenter,
        );
        let cell = (
            u16::try_from(lepton_to_cell(x)).unwrap_or(u16::MAX),
            u16::try_from(lepton_to_cell(y)).unwrap_or(u16::MAX),
        );
        if expected_cells.insert((cell.0 as i16, cell.1 as i16)) {
            probe.next_range_u32(12);
            probe.next_u32();
        }
    }

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        probe.native_state_hex(),
        "the clamp spends nothing; the arm runs its full draw order"
    );
    assert_eq!(
        total_bales(&sim, &registry),
        u32::try_from(expected_cells.len()).unwrap(),
        "{count} jitter passes over {expected_cells:?}"
    );
    let pickup = sim
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(CELL.0 as u16, CELL.1 as u16);
    assert_eq!(
        pickup
            .overlay_id
            .and_then(|id| registry
                .tiberium_type_for_overlay(&rules.tiberium_types, id)
                .unwrap())
            .map(|type_id| type_id.0),
        Some(0),
        "the drawn 1 plants the first registered type"
    );
}

#[test]
fn explosion_crate_hurts_the_picker_then_blasts_five_scattered_cells() {
    let (mut sim, _, registry, _, actor) = multiplayer_fixture(POWERUP_EXPLOSION as u8);
    let rules = residual_rules();
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .health
        .set_for_test(10000);
    let mut probe = sim.scenario_rng.clone();
    for _ in 0..5 {
        probe.next_range_i32_inclusive(0, 0x200);
        probe.next_u32();
    }

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        probe.native_state_hex(),
        "exactly two draws per blast"
    );

    let health = health_of(&sim, actor);
    assert!(
        (7000..=9500).contains(&health),
        "9500 less the blasts: {health}"
    );
    let blasts = anim_briefs(&sim);
    assert_eq!(blasts.len(), 5, "one SelectAnim construction per blast");
    for (name, _, flags, z_adjust) in &blasts {
        assert_eq!(name, "BOOM");
        assert_eq!(*flags, 0x2600);
        assert_eq!(*z_adjust, -15);
    }
    let flashes: Vec<i32> = sim
        .combat_light_requests
        .iter()
        .filter_map(|event| match event {
            crate::sim::combat::CombatLightRequest::Impact { damage, .. } => Some(*damage),
            _ => None,
        })
        .collect();
    assert_eq!(flashes, vec![500; 5], "one Flash per blast");
    assert!(
        sounds(&rules, &sim).is_empty(),
        "the arm skips the pickup sound"
    );
}

#[test]
fn napalm_crate_burns_at_the_midpoint_with_the_flame_warhead_without_rng() {
    let (mut sim, _, registry, _, bystander) = multiplayer_fixture(POWERUP_NAPALM as u8);
    let rules = residual_rules();
    let owner = sim.interner.intern("H0");
    let picker = place_actor(
        &mut sim,
        &rules,
        owner,
        (11, 10),
        EntityCategory::Infantry,
        "E1",
    );
    for id in [bystander, picker] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(10000);
    }
    let rng = sim.scenario_rng.native_state_hex();

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        picker,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        rng,
        "Napalm spends no draw"
    );
    let centre = crate_center(
        sim.resolved_terrain.as_ref(),
        CELL,
        sim.resolved_terrain.as_ref().map(|terrain| {
            crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup(CELL)
        }),
    );
    let picker_coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(picker).unwrap().position,
    );
    let expected_mid = crate::sim::anim_class::AnimWorldCoord {
        x: (centre.x + picker_coord.x) / 2,
        y: (centre.y + picker_coord.y) / 2,
        z: (centre.z + picker_coord.z) / 2,
    };
    assert_eq!(
        anim_briefs(&sim),
        vec![("FIRE1".to_owned(), expected_mid, 0x600, 0)],
        "one fire animation at the midpoint"
    );
    assert_eq!(health_of(&sim, picker), 9400, "two 300 Flame hits");
    assert_eq!(
        health_of(&sim, bystander),
        10000,
        "the area misses the crate cell"
    );
    assert!(
        sounds(&rules, &sim).is_empty(),
        "the arm skips the pickup sound"
    );
}

#[test]
fn retail_icbm_crate_grants_the_owner_a_one_time_nuke() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let (mut sim, _, registry, owner, actor) = multiplayer_fixture(POWERUP_ICBM as u8);
    crate::sim::superweapon::construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        owner,
        false,
    );
    let rng = sim.scenario_rng.native_state_hex();

    assert!(pickup_crate(
        &mut sim,
        &rules,
        &registry,
        CELL,
        actor,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        rng,
        "ICBM spends no draw"
    );
    let nuke = sim.interner.get("NukeSpecial").unwrap();
    let granted: Vec<_> = sim.super_weapons[&owner]
        .iter()
        .filter(|(_, instance)| instance.is_active())
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(granted, vec![nuke], "only the first Action=Nuke type");
    let instance = &sim.super_weapons[&owner][&nuke];
    assert!(instance.is_ready(), "a one-time grant is charged at once");
    assert_eq!(
        serde_json::to_value(instance).unwrap()["one_time"],
        serde_json::json!(true)
    );
}

fn tiberium_fixture() -> (Simulation, RuleSet, OverlayTypeRegistry, InternedId, u64) {
    let mut sim = sim_with_grid(31);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().crates = false;
    sim.session.game_options_mut_for_test().bases = false;

    let mut terrain = crate::map::resolved_terrain::test_grid(40, 40, |rx, ry| {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            allows_tiberium: true,
            ..crate::map::resolved_terrain::test_retail_clear_cell(rx, ry)
        }
    });
    terrain.set_land_speed_rules_for_test(&crate::map::resolved_terrain::test_retail_clear_rules());
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.session.set_binary_frame_for_test(100);
    sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = 10;
    sim.set_playfield_size_height_for_test(Some(10));
    let mut ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[AircraftTypes]\n[VehicleTypes]\n[BuildingTypes]\n\
         [E1]\nStrength=100\n\
         [Tiberiums]\n0=Riparius\n1=Cruentus\n\
         [Riparius]\nImage=1\nValue=25\nGrowth=2200\nGrowthPercentage=0\nSpread=2200\nSpreadPercentage=0\n\
         [Cruentus]\nImage=2\nValue=50\nGrowth=10000\nGrowthPercentage=0\nSpread=10000\nSpreadPercentage=0\n\
         [CrateRules]\nCrateImg=SILVER\nWoodCrateImg=WOOD\nWaterCrateImg=WATER\nCrateRadius=3.0\n\
         [Powerups]\nTiberium=0,<none>,no\n",
    );
    ini.merge(&IniFile::from_str(
        &crate::sim::tiberium::test_support::tiberium_rules_text(),
    ));

    ini.merge(&IniFile::from_str(
        "[OverlayTypes]\n1=WOOD\n[WOOD]\nCrate=yes\nLand=Clear\n",
    ));
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
    let rules = RuleSet::from_ini(&ini).unwrap();
    sim.ore_growth_state.reset_native_tiberium_classes_for_rect(
        (8, 8),
        rules.tiberium_types.len(),
        100,
    );
    let registry = rules.overlay_registry().clone();
    place_registered_crate(&mut sim, &registry, CELL, POWERUP_TIBERIUM as u8);
    let owner = house(&mut sim, "H0", false);
    let actor = place_actor(
        &mut sim,
        &rules,
        owner,
        (CELL.0 as u16, CELL.1 as u16),
        EntityCategory::Infantry,
        "E1",
    );
    (sim, rules, registry, owner, actor)
}

fn total_bales(sim: &Simulation, registry: &OverlayTypeRegistry) -> u32 {
    let grid = sim.overlay_grid.as_ref().unwrap();
    let mut total = 0;
    for ry in 0..grid.height() {
        for rx in 0..grid.width() {
            let cell = grid.cell(rx, ry);
            if cell
                .overlay_id
                .is_some_and(|id| registry.flags(id).is_some_and(|flags| flags.tiberium))
            {
                total += u32::from(cell.overlay_data);
            }
        }
    }
    total
}

#[test]
fn ares_random_crate_money_bounds_the_top_up() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules =
        RuleSet::from_ini(&IniFile::from_str("[CrateRules]\nRandomCrateMoney=0\n")).unwrap();
    let mut rng = crate::sim::rng::SimRng::new(7);
    let before = rng.clone();
    let base = NativeF64Bits::from_bits(2000.0_f64.to_bits());
    assert_eq!(effects::money_crate_amount(&mut rng, &rules, 0, base), 2000);
    assert_eq!(rng.next_u32(), before.clone().next_u32(), "no draw");
}
