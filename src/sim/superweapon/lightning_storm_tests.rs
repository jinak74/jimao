use super::chronosphere_tests::{charge_super, click, retail_rules_binding, step, world_with};
use super::lightning_storm::{self, LightningStorm, StrikeCell, debris_due};
use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, test_grid};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::anim_class::AnimId;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::LightingEvent;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioLightingProfile;
use crate::sim::superweapon::cell_receiver_tests::test_terrain_cell;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const STORM: &str = "LightningStormSpecial";

const FIXTURE_ANIMS: [(&str, i32, i32); 9] = [
    ("WCCLOUD1", 80, 20),
    ("WCCLOUD2", 80, 21),
    ("WCLBOLT1", 381, 10),
    ("WCLBOLT2", 381, 11),
    ("WCLBOLT3", 381, 12),
    ("DBRIS1SM", 0, 9),
    ("DBRIS2SM", 0, 9),
    ("DBRIS3SM", 0, 9),
    ("WCBOLTX", 0, 9),
];

const FIXTURE_MAP: u16 = 128;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn triple(value: &Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

fn cell_of(value: &Value) -> (i16, i16) {
    (int(&value[0]) as i16, int(&value[1]) as i16)
}

fn sound_name(index: &Value) -> String {
    format!("Sound{}", int(index))
}

fn fixture_rules() -> RuleSet {

    let anims: String = FIXTURE_ANIMS
        .iter()
        .enumerate()
        .map(|(index, (name, ..))| format!("{index}={name}\n"))
        .collect();
    fixture_rules_with(&format!(
        "[Animations]\n{anims}[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n"
    ))
}

fn fixture_rules_with(extra: &str) -> RuleSet {
    let rules_ini = IniFile::from_str(&format!(
        "[General]\n\
         LightningDeferment=250\nLightningDamage=250\nLightningStormDuration=180\n\
         LightningHitDelay=10\nLightningScatterDelay=5\nLightningCellSpread=10\n\
         LightningSeparation=3\nLightningWarhead=IonWH\nWeatherConBoltExplosion=WCBOLTX\n\
         WeatherConClouds=WCCLOUD1,WCCLOUD2\nWeatherConBolts=WCLBOLT1,WCLBOLT2,WCLBOLT3\n\
         MetallicDebris=DBRIS1SM,DBRIS2SM,DBRIS3SM\n\
         [AudioVisual]\nLightningSounds=Sound17\nStormSound=WeatherIntro\n\
         [Warheads]\n0=IonWH\n\
         [IonWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{extra}"
    ));
    let art_ini = IniFile::from_str(
        &FIXTURE_ANIMS
            .iter()
            .map(|(name, ..)| format!("[{name}]\nRate=900\n"))
            .collect::<String>(),
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    for (name, height, frames) in FIXTURE_ANIMS {
        rules.bind_anim_frame_count_for_test(name, frames);
        rules.bind_anim_shp_height_for_test(name, height);
    }
    rules
}

fn fixture_cell(x: u16, y: u16, spec: Option<&Value>) -> ResolvedTerrainCell {
    let mut cell = test_terrain_cell(x, y);
    let Some(spec) = spec else {
        return cell;
    };
    if let Some(level) = spec.get("level").and_then(Value::as_i64) {
        cell.level = level as i8 as u8;
    }
    if spec.get("bridge").and_then(Value::as_bool) == Some(true) {
        cell.bridge_facts = BridgeCellFacts {
            raw_flags: BRIDGE_FLAG_STRUCTURAL,
            ..BridgeCellFacts::default()
        };
    }
    if let Some(land) = spec.get("land").and_then(Value::as_i64) {
        cell.land_type = land as u8;
    }
    cell
}

fn fixture_world(
    rules: &RuleSet,
    seed: i32,
    frame: i32,
    size: (i32, i32),
    specs: &[((u16, u16), &Value)],
    houses: &[Value],
    player: Option<usize>,
) -> (Simulation, Vec<InternedId>) {
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.resolve_rule_animation_lists(rules);
    *sim.scenario_rng = SimRng::new(seed as u64);
    sim.session.set_binary_frame_for_test(frame as u32);
    sim.session.set_map_width_for_test(FIXTURE_MAP);
    sim.session.set_map_height_for_test(FIXTURE_MAP);
    *sim.resolved_terrain = Some(test_grid(FIXTURE_MAP, FIXTURE_MAP, |x, y| {
        fixture_cell(
            x,
            y,
            specs
                .iter()
                .find(|(at, _)| *at == (x, y))
                .map(|(_, spec)| *spec),
        )
    }));
    let span = i32::from(FIXTURE_MAP);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: size.0,
        off_fc: -span,
        off_100: -span,
        off_104: span * 2,
        off_108: span * 2,
    }));
    sim.set_playfield_size_height_for_test(Some(size.1));
    let terrain_key: Vec<_> = specs
        .iter()
        .map(|(at, spec)| (*at, spec.to_string()))
        .collect();
    crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, terrain_key);
    let mut ids = Vec::new();
    for (index, house) in houses.iter().enumerate() {
        let name = format!("H{index}");
        let id = sim.interner.intern(&name);
        let mut state = HouseState::new(id, 0, None, Some(index) == player, 0, 10);
        state.set_is_defeated_for_test(flag(&house[1]));
        sim.houses.register(state);
        sim.power_states
            .map_mut_for_test()
            .insert(id, PowerState::settled_for_test());
        let bits = int(&house[0]);
        let allies = sim.house_alliances_mut_for_test().entry(name).or_default();
        for other in (0..31).filter(|other| bits & (1 << other) != 0) {
            allies.insert(format!("H{other}"));
        }
        ids.push(id);
    }
    sim.session
        .set_current_house_for_test(player.map(|index| ids[index]));
    (sim, ids)
}

pub(crate) fn trigger_control_fixture(
    seed: i32,
    size: (i32, i32),
) -> (RuleSet, Simulation, Vec<InternedId>) {
    let rules = fixture_rules();
    let houses = [
        serde_json::json!([3, false]),
        serde_json::json!([3, false]),
        serde_json::json!([4, true]),
    ];
    let (sim, ids) = fixture_world(&rules, seed, 1000, size, &[], &houses, Some(0));
    (rules, sim, ids)
}

fn house_index(houses: &[InternedId], owner: Option<InternedId>) -> Option<usize> {
    owner.map(|owner| houses.iter().position(|&house| house == owner).unwrap())
}

fn house_ref(houses: &[InternedId], index: &Value) -> Option<InternedId> {
    index.as_u64().map(|index| houses[index as usize])
}

fn house_states(sim: &Simulation, houses: &[InternedId]) -> Vec<[i32; 3]> {
    houses
        .iter()
        .map(|house| {
            let state = &sim.power_states[house];
            let outage = state.radar_outage_for_test();
            [
                outage.start_frame(),
                outage.duration(),
                i32::from(state.radar_recheck_for_test()),
            ]
        })
        .collect()
}

fn expected_house_states(row: &Value) -> Vec<[i32; 3]> {
    row["house_states"]
        .as_array()
        .unwrap()
        .iter()
        .map(triple)
        .collect()
}

fn assert_globals(sim: &Simulation, houses: &[InternedId], storm: &Value, row: &Value) {
    let (active, time_to_end, deferment, duration, start, cell, owner) =
        sim.lightning_storm.globals_for_test();
    assert_eq!(
        (
            active,
            time_to_end,
            deferment,
            duration,
            start,
            cell,
            house_index(houses, owner)
        ),
        (
            flag(&storm["active"]),
            flag(&storm["time_to_end"]),
            int(&storm["deferment"]),
            int(&storm["duration"]),
            int(&storm["start"]),
            cell_of(&storm["coords"]),
            storm["owner"].as_u64().map(|owner| owner as usize),
        ),
        "{row}"
    );
}

fn lists(sim: &Simulation, anims: &[AnimId]) -> (Vec<usize>, Vec<usize>) {
    let index = |id: &AnimId| anims.iter().position(|anim| anim == id).unwrap();
    let (present, manifesting) = sim.lightning_storm.clouds_for_test();
    (
        present.iter().map(index).collect(),
        manifesting.iter().map(index).collect(),
    )
}

fn expected_lists(storm: &Value) -> (Vec<usize>, Vec<usize>) {
    let ids = |key: &str| {
        storm["lists"][key]
            .as_array()
            .unwrap()
            .iter()
            .map(|index| int(index) as usize)
            .collect()
    };
    (ids("present"), ids("manifesting"))
}

#[derive(Debug, Default, PartialEq)]
struct Calls {

    sounds: Vec<Sound>,

    lighting: usize,

    flashes: Vec<(i32, [i32; 3])>,

    anims: Vec<(String, [i32; 3], u32, i32)>,
}

#[derive(Debug, PartialEq)]
enum Sound {

    Radar(i32, (i16, i16)),
    Began,
    Approaching,
    At(String, [i32; 3]),
}

impl Calls {
    fn of(sim: &Simulation, rules: &RuleSet, anims_before: usize) -> Self {
        let sounds = sim
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::RadarEvent { radar } => Some(Sound::Radar(
                    radar.event_type as i32,
                    (radar.rx as i16, radar.ry as i16),
                )),
                SimSoundEvent::LightningStormBegan => Some(Sound::Began),
                SimSoundEvent::LightningStormApproaching => Some(Sound::Approaching),
                SimSoundEvent::VocAt {
                    sound_id,
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                    ..
                } => Some(Sound::At(
                    sound_id.name_in(rules).to_string(),
                    [
                        i32::from(*rx) * 256 + sub_x.to_num::<i32>(),
                        i32::from(*ry) * 256 + sub_y.to_num::<i32>(),
                        *world_z_leptons,
                    ],
                )),
                _ => None,
            })
            .collect();
        let lighting = sim
            .lighting_sources
            .pending()
            .iter()
            .filter(|event| matches!(event, LightingEvent::Global { .. }))
            .count();
        let flashes = sim
            .combat_light_requests
            .iter()
            .map(|request| {
                let crate::sim::combat::CombatLightRequest::Impact {
                    force_create,
                    flags,
                    damage,
                    coord,
                    ..
                } = request
                else {
                    panic!("storm impact light");
                };
                assert!(!force_create && *flags == 0);
                (*damage, [coord.x, coord.y, coord.z])
            })
            .collect();
        let anims = sim
            .anims()
            .skip(anims_before)
            .map(|(_, anim)| {
                (
                    sim.interner.resolve(anim.type_id()).to_string(),
                    [
                        anim.world_coord().x,
                        anim.world_coord().y,
                        anim.world_coord().z,
                    ],
                    anim.draw_flags(),
                    anim.z_adjust(),
                )
            })
            .collect();
        Self {
            sounds,
            lighting,
            flashes,
            anims,
        }
    }

    fn expected(row: &Value) -> Self {
        let mut calls = Self::default();
        for event in row["events"].as_array().unwrap() {
            match event[0].as_str().unwrap() {
                "radar_event" => calls
                    .sounds
                    .push(Sound::Radar(int(&event[1]), cell_of(&event[2]))),
                "text" if event[1] == "TXT_LIGHTNING_STORM" => calls.sounds.push(Sound::Began),
                "eva" => calls.sounds.push(Sound::Approaching),
                "play_at" => calls
                    .sounds
                    .push(Sound::At(sound_name(&event[1]), triple(&event[2]))),
                "update_lighting" => calls.lighting += 1,
                "flash" => calls.flashes.push((int(&event[1]), triple(&event[3]))),
                "anim" => {
                    let row = &event[4];
                    assert_eq!((int(&row[0]), int(&row[1]), int(&row[4])), (0, 1, 0));
                    calls.anims.push((
                        event[2].as_str().unwrap_or_default().to_string(),
                        triple(&event[3]),
                        int(&row[2]) as u32,
                        int(&row[3]),
                    ));
                }
                _ => {}
            }
        }
        calls
    }
}

fn assert_rng(sim: &Simulation, row: &Value) {
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_after"].as_str().unwrap(),
        "{row}"
    );
}

fn strike_cells(spec: &Value) -> (StrikeCell, StrikeCell) {
    let object = |kind: &Value, slot: u64| -> (Option<u64>, bool) {
        match kind {
            Value::Null => (None, false),
            Value::String(kind) => (Some(slot * 10), kind == "infantry"),
            Value::Array(pair) => (
                Some(slot * 10 + pair[1].as_u64().unwrap()),
                pair[0] == "infantry",
            ),
            other => panic!("{other}"),
        }
    };
    let read = |spec: &Value, base: &Value| {
        let field = |key: &str| {
            spec.get(key)
                .or_else(|| base.get(key))
                .unwrap_or(&Value::Null)
        };
        let (building, _) = object(field("building"), 1);
        let (nearest, nearest_is_infantry) = object(field("nearest"), 2);
        StrikeCell {
            building,
            nearest,
            nearest_is_infantry,
            level: field("level").as_i64().unwrap_or(0) as i32,
            land: field("land").as_i64().unwrap_or(0) as i32,
        }
    };
    let before = read(spec, spec);
    let after = read(spec.get("after").unwrap_or(&Value::Null), spec);
    (before, after)
}

fn lighting_timing_rules(deferment: i32, duration: i32, rate: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n\
         LightningDeferment={deferment}\n\
         LightningStormDuration={duration}\n\
         LightningHitDelay=1000\n\
         LightningScatterDelay=1000\n\
         [AudioVisual]\n\
         AmbientChangeRate={rate}\n\
         AmbientChangeStep=.2\n"
    )))
    .expect("lighting timing rules should parse")
}

fn began(event: &SimSoundEvent) -> bool {
    matches!(event, SimSoundEvent::LightningStormBegan)
}

fn launched(event: &SimSoundEvent) -> bool {
    matches!(event, SimSoundEvent::SuperWeaponLaunched { .. })
}

fn launch(sim: &mut Simulation, rules: &RuleSet) -> InternedId {
    let owner = sim.interner.intern("Americans");
    let sw_type = charge_super(sim, owner, STORM);
    assert!(lightning_storm::launch(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.interner,
        &mut sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.power_states,
        &sim.super_weapons,
        &mut sim.lightning_storm,
        &sim.psychic_dominator,
        rules,
        owner,
        sw_type,
        (8, 9)
    ));
    owner
}

#[test]
fn a_storm_starts_and_ends_after_the_frames_ambient_rung() {
    let rules = lighting_timing_rules(1, 2, ".0012");
    assert_eq!(rules.general.ambient_change_interval_frames, 1);
    let mut sim = Simulation::with_seed(0x420);
    let rng_before = sim.scenario_rng.state();
    launch(&mut sim, &rules);
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal,
        "a deferred launch selects nothing"
    );
    let globals = |sim: &Simulation| {
        let (active, time_to_end, ..) = sim.lightning_storm.globals_for_test();
        (active, time_to_end)
    };

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, false));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Ion
    );
    assert_eq!(sim.session.lighting().target_ambient(), 87);
    assert_eq!(
        sim.session.lighting().current_ambient(),
        100,
        "the frame's ambient rung ran before the start"
    );

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, false));
    assert_eq!(sim.session.lighting().current_ambient(), 87);
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, false), "start + duration still rages");
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, true));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Ion
    );

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (false, false));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal
    );
    assert_eq!(sim.session.lighting().target_ambient(), 100);
    assert_eq!(
        sim.session.lighting().current_ambient(),
        87,
        "the end selects Normal after this frame's ambient rung"
    );

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(sim.session.lighting().current_ambient(), 100);
    assert_eq!(sim.scenario_rng.state(), rng_before);
}

#[test]
fn a_zero_deferment_storm_starts_on_the_launch_frame() {
    let rules = lighting_timing_rules(0, 2, ".2");
    let mut sim = Simulation::with_seed(0x423);
    launch(&mut sim, &rules);
    let position = |wanted: fn(&SimSoundEvent) -> bool| sim.sound_events.iter().position(&wanted);
    assert!(position(began).unwrap() < position(launched).unwrap());
}

fn registry_only_warhead_rules() -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=DUMMY\n\n\
         [VehicleTypes]\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=GAPOWR\n\n\
         [Animations]\n0=WCLBOLT1\n1=WCLBOLT2\n2=WCLBOLT3\n\n\
         [Warheads]\n0=LWH\n\n\
         [DUMMY]\nStrength=100\nArmor=none\nSpeed=4\n\n\
         [GAPOWR]\nStrength=200\nArmor=wood\n\n\
         [General]\nLightningDamage=100\nLightningWarhead=LWH\n\
         WeatherConBoltExplosion=EXPLOSION\nWeatherConBolts=WCLBOLT1,WCLBOLT2,WCLBOLT3\n\n\
         [LWH]\nCellSpread=1\nPercentAtMax=1\nAnimList=EXPLOSION\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("lightning test rules should parse");
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[EXPLOSION]\nRate=900\n[WCLBOLT1]\nLayer=ground\n[WCLBOLT2]\nLayer=ground\n\
         [WCLBOLT3]\nLayer=ground\n",
    ));
    for name in ["EXPLOSION", "WCLBOLT1", "WCLBOLT2", "WCLBOLT3"] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.replace_art_registry_for_test(art);
    rules
}

fn strike(
    sim: &mut Simulation,
    rules: &RuleSet,
    (x, y): (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
) {
    let owner = sim.interner.intern("Americans");
    *sim.lightning_storm = LightningStorm::raging_for_test(owner, (x as i16, y as i16));
    let _ = lightning_storm::ground_strike(
        sim,
        rules,
        registry,
        [i32::from(x) * 256 + 128, i32::from(y) * 256 + 128, 0],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

#[test]
fn renamed_general_weather_bolt_reaches_ground_strike() {
    let ini = IniFile::from_str(
        "[Animations]\n0=CUSTOMBOLT\n\
         [General]\nWeatherConBolts=CUSTOMBOLT\nLightningWarhead=LWH\n\
         [Warheads]\n0=LWH\n[LWH]\nCellSpread=0\n",
    );
    let mut rules = RuleSet::from_ini(&ini).expect("renamed bolt rules");
    let mut art = ArtRegistry::from_ini(&IniFile::from_str("[CUSTOMBOLT]\nLayer=ground\n"));
    art.bind_anim_frame_count_for_test("CUSTOMBOLT", 10);
    rules.replace_art_registry_for_test(art);
    assert_eq!(rules.general.weather_con_bolts, ["CUSTOMBOLT"]);

    let mut sim = Simulation::with_seed(1);
    strike(&mut sim, &rules, (5, 5), None);
    let custom = sim.interner.intern("CUSTOMBOLT");
    assert!(
        sim.anims().any(|(_, anim)| anim.type_id() == custom),
        "the production strike must construct the renamed bolt"
    );
}

#[test]
fn a_strikes_explosion_precedes_its_area_damage_on_ore() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=LWH\n\
         [Animations]\n0=WCLBOLT1\n1=WCLBOLT2\n2=WCLBOLT3\n\
         [OverlayTypes]\n0=ORE\n\
         [SmudgeTypes]\n0=CR1\n\
         [Tiberiums]\n0=Riparius\n\
         [General]\nLightningDamage=100\nLightningWarhead=LWH\n\
         WeatherConBoltExplosion=EXPLOSION\nWeatherConBolts=WCLBOLT1,WCLBOLT2,WCLBOLT3\n\
         [LWH]\nCellSpread=0\nAnimList=EXPLOSION\nTiberium=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ORE]\nTiberium=yes\nChainReaction=yes\n\
         [Riparius]\nImage=1\nValue=25\n\
         [CR1]\nCrater=yes\nWidth=1\nHeight=1\n",
    );
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
    let mut rules = RuleSet::from_ini(&ini).expect("ore-order lightning rules");
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[EXPLOSION]\nCrater=yes\nScorch=no\nFrameWidth=100\nFrameHeight=100\n",
    )));
    let overlay_registry = OverlayTypeRegistry::from_ini(&ini, None);
    let ore_id = overlay_registry.id_for_name("ORE").expect("ORE overlay id");

    let mut sim = Simulation::with_seed(1);
    *sim.resolved_terrain = Some(test_grid(10, 10, |rx, ry| ResolvedTerrainCell {
        filled_clear: true,
        accepts_smudge: true,
        allows_tiberium: true,
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }));
    *sim.smudge_grid = Some(crate::sim::smudge_grid::SmudgeGrid::new(10, 10));
    *sim.ore_growth_state = crate::sim::ore_growth::OreGrowthState::new(10, 10);
    let mut overlay = OverlayGrid::new(10, 10);

    overlay.place_overlay(5, 5, ore_id, 9);
    *sim.overlay_grid = Some(overlay);

    strike(&mut sim, &rules, (5, 5), Some(&overlay_registry));

    assert_eq!(
        sim.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_id,
        None,
        "the area damage clears the reduced ore"
    );
    assert!(
        sim.smudge_grid
            .as_ref()
            .unwrap()
            .cell(5, 5)
            .type_id
            .is_none(),
        "the explosion's crater met dense ore"
    );

    let mut expected = SimRng::new(1);
    let _ = expected.next_u32();

    if rules.ares() {
        let _ = expected.next_range_i32_inclusive(0, 99);
    }
    assert_eq!(sim.scenario_rng.state(), expected.state());
}

#[test]
fn a_strike_destroying_a_wall_publishes_navigation_and_radar_inline() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=IonWH\n\
         [OverlayTypes]\n0=TESTWALL\n\
         [General]\nLightningDamage=100\nLightningWarhead=IonWH\n\
         [IonWH]\nCellSpread=0\nWall=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [TESTWALL]\nWall=yes\nArmor=concrete\nStrength=1\n",
    );
    let art = IniFile::from_str("[TESTWALL]\nDamageLevels=2\n");
    let rules = RuleSet::from_ini(&ini).expect("lightning wall rules");
    let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let wall_id = registry.id_for_name("TESTWALL").expect("test wall id");

    let mut terrain = test_grid(12, 12, crate::map::resolved_terrain::test_flat_cell);
    let mut overlays = OverlayGrid::new(12, 12);
    overlays.place_overlay(5, 5, wall_id, 0);
    assert!(crate::sim::overlay_grid::recalc_overlay_passability(
        &mut overlays,
        &mut terrain,
        &registry,
        5,
        5,
    ));
    let _ = overlays.take_dirty_cells();

    let mut sim = Simulation::with_seed(1);
    *sim.overlay_grid = Some(overlays);
    *sim.resolved_terrain = Some(terrain);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert!(!sim.path_grid().unwrap().is_walkable(5, 5));
    let ground_zone = |sim: &Simulation| {
        sim.zone_grid
            .as_ref()
            .and_then(|zones| zones.map_for(crate::rules::locomotor_type::MovementZone::Normal))
            .expect("normal zone map")
            .zone_at(5, 5, MovementLayer::Ground)
    };
    assert_eq!(
        ground_zone(&sim),
        crate::sim::pathfinding::zone_map::ZONE_INVALID
    );

    strike(&mut sim, &rules, (5, 5), Some(&registry));

    assert_eq!(
        sim.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_id,
        None
    );
    assert!(sim.path_grid().unwrap().is_walkable(5, 5));
    assert_ne!(
        ground_zone(&sim),
        crate::sim::pathfinding::zone_map::ZONE_INVALID
    );
    assert_eq!(
        sim.dirty_cells.radar(),
        vec![
            (5, 5),
            (5, 3),
            (6, 4),
            (4, 4),
            (5, 4),
            (4, 6),
            (3, 5),
            (4, 5),
            (6, 6),
            (5, 7),
            (5, 6),
            (7, 5),
            (6, 5),
        ]
    );
    assert_eq!(sim.dirty_cells.radar_generation(), 13);
    assert_eq!(
        sim.dirty_cells.tactical_for_test(),
        vec![
            (5, 5),
            (5, 3),
            (6, 4),
            (5, 5),
            (4, 4),
            (5, 4),
            (4, 4),
            (5, 5),
            (4, 6),
            (3, 5),
            (4, 5),
            (5, 5),
            (6, 6),
            (5, 7),
            (4, 6),
            (5, 6),
            (6, 4),
            (7, 5),
            (6, 6),
            (5, 5),
            (6, 5),
        ]
    );
}

#[test]
fn a_bridge_strike_hits_the_deck_only() {
    let rules = registry_only_warhead_rules();
    let mut sim = Simulation::with_seed(1);
    let owner = sim.interner.intern("Soviet");
    let type_ref = sim.interner.intern("DUMMY");
    for (id, on_bridge, layer) in [
        (1, false, MovementLayer::Ground),
        (2, true, MovementLayer::Bridge),
    ] {

        let mut entity = GameEntity::test_default(id, "DUMMY", "Soviet", 5, 5);
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(type_ref);
        entity.health = Health::new(100);
        entity.set_on_bridge(on_bridge);
        if on_bridge {
            entity.position.set_z_for_test(4);
        }
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.lifecycle.set_cell_marked_for_test(true);
        sim.substrate.entities.insert(entity);
        sim.substrate
            .occupancy
            .add(5, 5, id, layer, None, CellListInsertion::PrependNonBuilding);
    }
    *sim.resolved_terrain = Some(test_grid(10, 10, |rx, ry| {
        let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
        if (rx, ry) == (5, 5) {
            cell.bridge_facts = BridgeCellFacts {
                raw_flags: BRIDGE_FLAG_STRUCTURAL,
                ..BridgeCellFacts::default()
            };
            cell.has_bridge_deck = true;
            cell.bridge_walkable = true;
            cell.bridge_deck_level = 4;
        }
        cell
    }));

    strike(&mut sim, &rules, (5, 5), None);

    assert_eq!(sim.substrate.entities.get(1).unwrap().health.current(), 100);
    assert_eq!(sim.substrate.entities.get(2).unwrap().health.current(), 0);
}

#[test]
fn a_strike_damages_a_building() {
    let rules = registry_only_warhead_rules();
    let mut sim = Simulation::with_seed(1);
    let mut building = GameEntity::test_default_of_category(
        10,
        "GAPOWR",
        "Soviet",
        5,
        5,
        EntityCategory::Structure,
    );
    building.lifecycle.set_in_limbo_for_test(false);
    building.lifecycle.set_cell_marked_for_test(true);
    building.set_owner_for_test(sim.interner.intern("Soviet"));
    building.set_type_ref_for_test(sim.interner.intern("GAPOWR"));
    building.health = Health::new(150);
    sim.substrate.entities.insert(building);

    strike(&mut sim, &rules, (5, 5), None);

    let building = sim.substrate.entities.get(10).expect("building remains");
    assert_eq!(building.health.current(), 50);
    assert!(matches!(
        building.health.compare_ratio(
            sim.interner
                .object_type(building.type_ref(), &rules)
                .unwrap()
                .strength,
            rules.general.condition_yellow,
        ),
        crate::util::native_x87::MaskedX87Ordering::Less
            | crate::util::native_x87::MaskedX87Ordering::Equal
    ));
}

#[test]
fn a_fatal_strike_runs_the_death_transaction_inline() {
    fn run(carrier_hp: i32) -> (Simulation, u64) {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=BOOMER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Warheads]\n0=LightningWH\n1=WallWH\n\
             [Animations]\n0=WCLBOLT1\n1=WCLBOLT2\n2=WCLBOLT3\n\
             [OverlayTypes]\n0=TESTWALL\n\
             [BOOMER]\nStrength=101\nArmor=heavy\nExplodes=yes\nDeathWeapon=DeathBoom\n\
             [DeathBoom]\nDamage=214\nWarhead=WallWH\n\
             [General]\nLightningDamage=100\nLightningWarhead=LightningWH\n\
             WeatherConBolts=WCLBOLT1,WCLBOLT2,WCLBOLT3\nMetallicDebris=DBRIS1SM\n\
             [LightningWH]\nCellSpread=1\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [WallWH]\nCellSpread=0\nWall=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [TESTWALL]\nWall=yes\nArmor=concrete\nStrength=400\n",
        );
        let art = IniFile::from_str("[TESTWALL]\nDamageLevels=2\n");
        let rules = RuleSet::from_ini(&ini).expect("lightning death transaction rules");
        let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art));
        let mut sim = Simulation::with_seed(1);
        sim.resolve_rule_animation_lists(&rules);
        let mut carrier = GameEntity::test_default(10, "BOOMER", "Soviet", 5, 5);
        carrier.set_owner_for_test(sim.interner.intern("Soviet"));
        carrier.set_type_ref_for_test(sim.interner.intern("BOOMER"));
        carrier.health = Health::new(carrier_hp);
        sim.substrate.entities.insert(carrier);
        let _ = sim.reveal(10);
        let mut overlays = OverlayGrid::new(12, 12);
        overlays.place_overlay(5, 5, 0, 0);
        *sim.overlay_grid = Some(overlays);
        *sim.resolved_terrain = Some(crate::sim::tiberium::test_support::flat_terrain(12, 12));
        strike(&mut sim, &rules, (5, 5), Some(&registry));
        let rng = sim.scenario_rng.state();
        (sim, rng)
    }

    let (fatal, fatal_rng) = run(100);
    assert!(fatal.substrate.entities.get(10).is_some_and(|entity| {
        entity.health.current() == 0
            && entity.death.is_dying()
            && !entity.seldom.in_logic_vector.is_member()
    }));
    assert_eq!(
        fatal.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_id,
        None
    );
    assert!(fatal.substrate.pending_delete.contains_object(&10));
    assert!(!fatal.live_object_order_snapshot().contains(&10));

    let mut expected = SimRng::new(1);
    let _ = expected.next_u32();
    let _ = expected.next_range_u32_inclusive(0, 400);
    let _ = expected.next_range_i32_inclusive(2, 4);
    assert_eq!(fatal_rng, expected.state());

    let (boundary, boundary_rng) = run(101);
    assert_eq!(
        boundary
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(5, 5)
            .overlay_id,
        Some(0)
    );
    assert!(boundary.substrate.pending_delete.is_empty());
    assert!(boundary.live_object_order_snapshot().contains(&10));
    assert_eq!(
        boundary
            .substrate
            .entities
            .get(10)
            .unwrap()
            .health
            .current(),
        1
    );
    let mut expected = SimRng::new(1);
    let _ = expected.next_u32();
    assert_eq!(boundary_rng, expected.state());
}

pub(crate) fn retail_rules() -> Option<RuleSet> {
    let mut rules = retail_rules_binding(&[
        ("WCCLOUD1", 59),
        ("WCCLOUD2", 60),
        ("WCCLOUD3", 60),
        ("WCLBOLT1", 3),
        ("WCLBOLT2", 3),
        ("WCLBOLT3", 3),
        ("EXPLOLB", 31),
    ])?;
    rules.bind_anim_shp_height_for_test("WCLBOLT1", 370);
    Some(rules)
}

#[test]
fn retail_storm_rules() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let general = &rules.general;
    assert_eq!(
        (
            general.lightning_deferment,
            general.lightning_damage,
            general.lightning_storm_duration,
            general.lightning_hit_delay,
            general.lightning_scatter_delay,
            general.lightning_cell_spread,
            general.lightning_separation,
        ),
        (250, 250, 180, 10, 5, 10, 3)
    );
    assert_eq!(general.lightning_warhead, "IonWH");
    assert_eq!(general.weather_con_bolt_explosion, "EXPLOLB");
    assert_eq!(
        general.weather_con_clouds,
        ["WCCLOUD1", "WCCLOUD2", "WCCLOUD3"]
    );

    let bolts: &[&str] = if rules.ares() {
        &["WCLBOLT1", "WCLBOLT3"]
    } else {
        &["WCLBOLT1", "WCLBOLT2", "WCLBOLT3"]
    };
    assert_eq!(general.weather_con_bolts, bolts);

    assert_eq!(general.metallic_debris.len(), 15);
    assert_eq!(
        general.metallic_debris.last().map(String::as_str),
        Some("D")
    );
    assert_eq!(general.lightning_sounds, ["WeatherStrike"]);
    assert_eq!(general.storm_sound.as_deref(), Some("WeatherIntro"));
    assert!(general.lightning_print_text);
    let sw = rules.super_weapon(STORM).unwrap();
    assert_eq!(sw.kind, SuperWeaponKind::LightningStorm);
}

#[test]
fn retail_storm_strikes_through_production_frames() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let russians = sim.interner.intern("Russians");
    let target = (30, 30);
    let tank = sim
        .spawn_object_at_height("HTNK", "Russians", target.0, target.1, 0, 0, &rules)
        .expect("HTNK stands at the target");
    let strength = sim.substrate.entities.get(tank).unwrap().health.current();
    let sw_type = charge_super(&mut sim, americans, STORM);

    let (warned, began): (fn(&SimSoundEvent) -> bool, fn(&SimSoundEvent) -> bool) = if rules.ares()
    {
        (
            |event| matches!(event, SimSoundEvent::AresLightningStormApproaching { .. }),
            |event| matches!(event, SimSoundEvent::AresSuperWeaponActivated { .. }),
        )
    } else {
        (
            |event| matches!(event, SimSoundEvent::LightningStormApproaching),
            began,
        )
    };
    click(&mut sim, &rules, americans, STORM, target);
    assert!(!sim.super_weapons[&americans][&sw_type].is_ready);
    assert!(sim.sound_events.iter().any(launched));
    assert!(
        lightning_storm::has_deferment(&sim.lightning_storm)
            && !lightning_storm::raging(&sim.lightning_storm)
    );

    let mut warnings = Vec::new();
    let mut frames = 0;
    while !lightning_storm::raging(&sim.lightning_storm) {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        frames += 1;
        if sim.sound_events.iter().any(warned) {
            warnings.push(frames);
        }
        assert!(frames <= 250, "the countdown ends");
    }
    assert_eq!((frames, warnings), (250, vec![25]));
    assert!(sim.sound_events.iter().any(began));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Ion
    );
    let (_, _, _, duration, start, ..) = sim.lightning_storm.globals_for_test();
    let outage = |house| {
        sim.power_states
            .get(&house)
            .map(|state| state.radar_outage_for_test())
            .map(|timer| (timer.start_frame(), timer.duration()))
    };
    assert_eq!(duration, 180);
    assert_eq!(outage(russians), Some((start, duration)));
    assert!(outage(americans).is_none_or(|(_, duration)| duration == 0));

    let mut strikes = 0;
    while lightning_storm::raging(&sim.lightning_storm) {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        frames += 1;
        strikes += sim
            .sound_events
            .iter()
            .filter(|event| {
                matches!(event, SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(&rules) == "WeatherStrike")
            })
            .count();
        assert!(frames < 2000, "the storm ends");
    }
    assert!(strikes > 0);
    assert!(
        sim.substrate
            .entities
            .get(tank)
            .is_none_or(|entity| entity.health.current() < strength),
        "the strikes reached the tank"
    );
    let (active, time_to_end, _, _, _, cell, owner) = sim.lightning_storm.globals_for_test();
    assert_eq!(
        (active, time_to_end, cell, owner),
        (false, false, (0, 0), None)
    );
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal
    );
}

fn ares_storm_rules(keys: &str) -> RuleSet {
    let anims: String = FIXTURE_ANIMS
        .iter()
        .enumerate()
        .map(|(index, (name, ..))| format!("{index}={name}\n"))
        .collect();
    fixture_rules_with(&format!(
        "[Animations]\n{anims}[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=ROD\n\
         [ROD]\nStrength=400\nArmor=none\nLightningRod=yes\nLightningRod.Modifier=0.5\n\
         [SuperWeaponTypes]\n0=Storm\n\
         [Storm]\nType=LightningStorm\nSW.Deferment=0\nLightning.PrintText=yes\n{keys}"
    ))
}

fn ares_storm_world(rules: &RuleSet) -> (Simulation, Vec<InternedId>) {
    let houses = [serde_json::json!([0, false]), serde_json::json!([0, false])];
    fixture_world(rules, 7, 1000, (60, 60), &[], &houses, Some(0))
}

fn ares_fire_storm(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cell: (u16, u16),
) -> bool {
    let sw_type = charge_super(sim, owner, "Storm");
    sim.fire_super_weapon(
        rules,
        owner,
        sw_type,
        cell,
        None,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    )
}

#[test]
fn ares_storm_reads_its_handler_keys_over_layers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::superweapon_targeting::HouseMask;
    use crate::rules::superweapon_type::AresSuperWeaponMessage as M;
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=CLOUD\n1=BOLT\n2=BANG\n[CLOUD]\nRate=1\n[BOLT]\nRate=1\n[BANG]\nRate=1\n\
         [BuildingTypes]\n0=ROD\n[ROD]\nLightningRod=yes\nLightningRod.Modifier=0.5\n\
         [SuperWeaponTypes]\n0=Storm\n1=Plain\n\
         [Storm]\nType=LightningStorm\nAction=Nuke\nLightning.Duration=90\n\
         Lightning.HitDelay=4\nLightning.ScatterCount=3\nLightning.CloudHeight=600\n\
         Lightning.DebrisMax=6\nLightning.PrintText=no\nLightning.IgnoreLightningRod=yes\n\
         Lightning.BoltExplosion=BANG\nLightning.RadarOutageAffects=all\n\
         Lightning.Clouds=CLOUD,NOSUCH\nLightning.Bolts=BOLT\n\
         [Plain]\nType=LightningStorm\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[Storm]\nLightning.Bolts=<default>\nLightning.BoltExplosion=none\n\
             Lightning.Separation=0\n",
        ),
    );
    let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(rules.object("NOSUCH").is_none(), "Find never allocates");
    let storm = rules.super_weapon("Storm").unwrap();
    assert_eq!(
        (
            storm.action.as_deref(),
            storm.pre_click,
            storm.post_click,
            storm.pre_dependent
        ),
        (Some("LightningStorm"), false, false, -1)
    );
    let messages = storm.ares_messages();
    assert_eq!(
        [M::Launch, M::Activate, M::Abort].map(|message| messages.label(message)),
        [
            "TXT_LIGHTNING_STORM_APPROACHING",
            "TXT_LIGHTNING_STORM",
            "Msg:LightningStormActive"
        ]
    );
    let read = rules
        .super_weapon_metadata("Storm")
        .unwrap()
        .launch()
        .lightning()
        .clone();
    assert_eq!(
        (
            read.duration,
            read.hit_delay,
            read.scatter_count,
            read.cloud_height,
            read.separation,
            read.print_text,
            read.ignore_lightning_rod,
        ),
        (Some(90), Some(4), 3, 600, Some(0), Some(false), true)
    );
    assert_eq!(
        (read.debris_min, read.debris_max, read.radar_outage_affects),
        (2, 6, HouseMask::ALL)
    );
    assert_eq!(read.bolt_explosion, Some(None), "an explicit none");
    assert_eq!(read.clouds, Some(vec!["CLOUD".to_owned()]));
    assert_eq!(read.bolts, None, "<default> unsets the list");
    let plain = rules
        .super_weapon_metadata("Plain")
        .unwrap()
        .launch()
        .lightning()
        .clone();
    assert_eq!(
        (
            plain.scatter_count,
            plain.cloud_height,
            plain.debris_min,
            plain.debris_max,
            plain.radar_outage_affects,
            plain.clouds,
        ),
        (1, -1, 2, 4, HouseMask::ENEMIES, None),
        "Initialize's values"
    );
    let rod = rules.object("ROD").unwrap().building_type_ext();
    assert_eq!(
        (rod.lightning_rod, rod.lightning_rod_modifier.bits()),
        (true, 0.5_f64.to_bits())
    );
}

#[test]
fn ares_storm_starts_with_its_type_keys() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ares_storm_rules(
        "Lightning.Duration=30\nLightning.RadarOutage=7\nLightning.RadarOutageAffects=all\n\
         Lightning.HitDelay=4\nLightning.ScatterDelay=0\nLight.Ambient=12\nLight.Red=7\n",
    );
    let (mut sim, houses) = ares_storm_world(&rules);
    let storm_type = sim.interner.intern("Storm");
    sim.take_sound_events_for_test();
    assert!(ares_fire_storm(&mut sim, &rules, houses[0], (40, 40)));
    let (active, _, _, duration, start, cell, owner) = sim.lightning_storm.globals_for_test();
    assert_eq!(
        (active, duration, start, cell, owner),
        (true, 30, 1000, (40, 40), Some(houses[0]))
    );
    for house in &houses {
        let timer = sim.power_states[house].radar_outage_for_test();
        assert_eq!((timer.start_frame(), timer.duration()), (1000, 7));
    }
    let lighting = sim.session.lighting();
    assert_eq!(lighting.selected_profile(), ScenarioLightingProfile::Ion);
    assert_eq!(lighting.target_ambient(), 12);
    assert_eq!(lighting.alternate_rgb().unwrap()[0], 70);
    let events = sim.take_sound_events_for_test();
    assert!(events.iter().any(|event| matches!(
        event,
        SimSoundEvent::AresSuperWeaponActivated { owner, sw_type }
            if *owner == houses[0] && *sw_type == storm_type
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        SimSoundEvent::VocCentered { sound_id } if sound_id.name_in(&rules) == "WeatherIntro"
    )));
    assert!(!events.iter().any(began), "no stock line");

    let process = |sim: &mut Simulation, frame: u32| {
        sim.session.set_binary_frame_for_test(frame);
        let _ = lightning_storm::process(
            sim,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    };
    process(&mut sim, 1002);
    assert!(sim.lightning_storm.clouds_for_test().0.is_empty());
    process(&mut sim, 1004);
    assert_eq!(
        sim.lightning_storm.clouds_for_test().0.len(),
        1,
        "Lightning.HitDelay=4, not LightningHitDelay=10"
    );

    assert!(!ares_fire_storm(&mut sim, &rules, houses[0], (40, 40)));
    assert!(
        sim.take_sound_events_for_test()
            .iter()
            .any(|event| matches!(
                event,
                SimSoundEvent::AresSuperWeaponAborted { owner, .. } if *owner == houses[0]
            ))
    );

    process(&mut sim, 1031);
    assert_eq!(
        sim.lightning_storm.globals_for_test().1,
        true,
        "time to end"
    );
    sim.lightning_storm
        .set_clouds_for_test(Vec::new(), Vec::new());
    process(&mut sim, 1032);
    assert!(!lightning_storm::raging(&sim.lightning_storm));
    assert_eq!(sim.lightning_storm.ares_light(), None);
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal
    );
}

#[test]
fn ares_storm_strike_scales_a_lightning_rods_damage() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ares_storm_rules("SW.Damage=200\nLightning.BoltExplosion=WCCLOUD2\n");
    let (mut sim, houses) = ares_storm_world(&rules);
    let at = (30, 30);
    let rod = 10;
    let mut building = GameEntity::test_default_of_category(
        rod,
        "ROD",
        "H1",
        at.0,
        at.1,
        EntityCategory::Structure,
    );
    building.lifecycle.set_in_limbo_for_test(false);
    building.lifecycle.set_cell_marked_for_test(true);
    building.set_owner_for_test(houses[1]);
    building.set_type_ref_for_test(sim.interner.intern("ROD"));
    building.health = Health::new(400);
    sim.substrate.entities.insert(building);
    sim.substrate.occupancy.add(
        at.0,
        at.1,
        rod,
        MovementLayer::Ground,
        None,
        CellListInsertion::AppendBuilding,
    );
    assert!(ares_fire_storm(&mut sim, &rules, houses[0], (40, 40)));
    let anims_before = sim.anims().count();
    let _ = lightning_storm::ground_strike(
        &mut sim,
        &rules,
        None,
        [i32::from(at.0) * 256 + 128, i32::from(at.1) * 256 + 128, 0],
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.get(rod).unwrap().health.current(),
        300
    );
    let made: Vec<String> = sim
        .anims()
        .skip(anims_before)
        .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_string())
        .collect();
    assert!(made.iter().any(|name| name == "WCCLOUD2"), "{made:?}");
    assert!(!made.iter().any(|name| name == "WCBOLTX"), "{made:?}");
}

#[test]
fn ares_storm_lists_strike_from_half_front_to_back() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = fixture_rules();
    let houses = [serde_json::json!([0, false])];
    let (mut sim, ids) = fixture_world(&rules, 7, 1003, (60, 60), &[], &houses, Some(0));
    *sim.lightning_storm =
        LightningStorm::for_test(true, false, 0, 180, 900, (40, 40), Some(ids[0]));
    let clouds: Vec<AnimId> = [(40, 40), (44, 40)]
        .into_iter()
        .map(|(x, y)| {
            let id = super::spawn_super_anim(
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
                "WCCLOUD1",
                [x * 256 + 128, y * 256 + 128, 1320],
            )
            .unwrap();
            sim.substrate
                .anims
                .get_mut(id)
                .unwrap()
                .runtime_mut_for_test()
                .current_frame = 10;
            id
        })
        .collect();
    sim.lightning_storm
        .set_clouds_for_test(clouds.clone(), clouds.clone());
    let _ = lightning_storm::process(
        &mut sim,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.lightning_storm.clouds_for_test().1.is_empty());
    let bolts: Vec<i32> = sim
        .anims()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()).starts_with("WCLBOLT"))
        .map(|(_, anim)| anim.world_coord().x / 256)
        .collect();
    assert_eq!(bolts, [40, 44]);
}
