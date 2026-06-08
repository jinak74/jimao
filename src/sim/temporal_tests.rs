use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::run_walk_boundary;
use crate::sim::radar_jammer::update_ares_radar_jammer;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::building_operational_state;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::retain_process_state_for_load;

fn erase_awards(rules: &RuleSet) -> usize {
    if rules.ares_form() { 1 } else { 2 }
}

const RULES: &str = "\
[General]
WarpAway=WARPAWAY
ChronoSparkle1=CHRONOSK
[CombatDamage]
OpenToppedWarpDistance=7
C4Warhead=Super
[InfantryTypes]
0=CLEG
1=CLEGU
2=CLEG1
3=E1
[VehicleTypes]
0=HTNK
1=BFRT
2=FV
[AircraftTypes]
[BuildingTypes]
0=GAPOWR
1=GACNST
2=YAPOWR
3=GAWEAP
4=NATBNK
[Warheads]
0=ChronoBeam
1=Super
2=AP
[CLEG]
Strength=125
Cost=1500
Speed=4
Sight=6
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=NeutronRifle
ElitePrimary=NeutronRifleE
IFVMode=10
[CLEGU]
Strength=125
Cost=1500
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=CRNeutronRifle
Trainable=no
[CLEG1]
Strength=125
Cost=1500
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=Beam1
[E1]
Strength=125
Cost=200
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=M60
[HTNK]
Strength=400
Cost=900
Speed=4
ROT=5
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Gun
[BFRT]
Strength=300
Speed=4
Passengers=5
SizeLimit=2
OpenTopped=yes
[FV]
Strength=200
Speed=4
Passengers=1
SizeLimit=1
Gunner=yes
[GAPOWR]
Strength=750
Cost=900
Power=100
[GACNST]
Strength=1000
Power=-50
[GAWEAP]
Strength=1000
WeaponsFactory=yes
Factory=UnitType
[NATBNK]
Strength=1000
Bunker=yes
[YAPOWR]
Strength=1000
Power=150
InfantryAbsorb=yes
Passengers=5
SizeLimit=15
[NeutronRifle]
Damage=8
ROF=120
Range=5
Projectile=InvisibleMedium
Warhead=ChronoBeam
[NeutronRifleE]
Damage=16
ROF=120
Range=5
Projectile=InvisibleMedium
Warhead=ChronoBeam
[CRNeutronRifle]
Damage=5
ROF=120
Range=6
Projectile=InvisibleLow
Warhead=ChronoBeam
[Beam1]
Damage=1
ROF=120
Range=5
Projectile=InvisibleMedium
Warhead=ChronoBeam
[M60]
Damage=15
ROF=20
Range=4
Projectile=InvisibleLow
Warhead=AP
[Gun]
Damage=90
ROF=65
Range=5.75
Projectile=InvisibleLow
Warhead=AP
[InvisibleMedium]
Inviso=yes
[InvisibleLow]
Inviso=yes
[ChronoBeam]
Temporal=yes
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

const ART: &str = "\
[GAPOWR]
Foundation=2x2
[GACNST]
Foundation=4x4
[GAWEAP]
Foundation=3x3
[YAPOWR]
Foundation=3x3
[WARPAWAY]
Rate=300
[CHRONOSK]
Rate=150
LoopStart=0
LoopEnd=2
LoopCount=1
";

fn rules() -> RuleSet {
    rules_from(RULES, ART)
}

fn rules_from(text: &str, art_text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(text),
        &IniFile::from_str(art_text),
    )
    .expect("temporal rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(art_text));
    art.bind_anim_frame_count_for_test("WARPAWAY", 20);
    art.bind_anim_frame_count_for_test("CHRONOSK", 3);
    rules.replace_art_registry_for_test(art);
    rules
}

fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    for (name, side, human) in [
        ("Americans", 0, true),
        ("Russians", 1, false),
        ("Allies2", 0, false),
    ] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.substrate.entities.get(id).expect("entity")
}

fn link(sim: &Simulation, id: u64) -> TemporalLink {
    entity(sim, id)
        .temporal
        .link
        .as_deref()
        .cloned()
        .expect("a Temporal firer")
}

fn head_of(sim: &Simulation, id: u64) -> Option<u64> {
    entity(sim, id).temporal.head
}

fn erased(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .is_none_or(|entity| !entity.lifecycle.object_alive())
}

fn chain(
    sim: &mut Simulation,
    rules: &RuleSet,
    target: u64,
    attackers: &[u64],
    warp_remaining: i32,
) {
    for (n, &attacker) in attackers.iter().enumerate() {
        let link = TemporalLink {
            target: Some(target),
            prev: n.checked_sub(1).map(|prev| attackers[prev]),
            next: attackers.get(n + 1).copied(),
            warp_remaining: if n == 0 { warp_remaining } else { 0 },
        };
        sim.substrate
            .entities
            .get_mut(attacker)
            .unwrap()
            .temporal
            .link = Some(Box::new(link));
    }
    let victim = sim.substrate.entities.get_mut(target).unwrap();
    victim.temporal.head = attackers.first().copied();
    victim.set_warped_out(!attackers.is_empty());
    sim.substrate
        .set_building_online_for_temporal(target, attackers.is_empty(), rules.ares_form());
}

const PLACE_ORIGIN: i32 = 16 * 256;

fn place(sim: &mut Simulation, id: u64, coord: [i32; 3]) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    let (x, y) = (coord[0] + PLACE_ORIGIN, coord[1] + PLACE_ORIGIN);
    entity.position.set_rx_for_test((x / 256) as u16);
    entity.position.set_ry_for_test((y / 256) as u16);
    entity
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(x % 256));
    entity
        .position
        .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(y % 256));
    entity.position.set_exact_z_leptons_for_test(Some(coord[2]));
}

fn set_elite(sim: &mut Simulation, id: u64) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity
        .veterancy
        .set_raw_for_test(crate::util::native_x87::NativeF32Bits::from_bits(
            2.0f32.to_bits(),
        ));
}

fn veterancy(sim: &Simulation, id: u64) -> f32 {
    f32::from_bits(entity(sim, id).veterancy.raw().bits())
}

fn put_on_attack(sim: &mut Simulation, id: u64) {
    let now = sim.session.binary_frame();
    let _ = sim
        .substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Attack), now);
}

fn warp_away_anims(sim: &Simulation) -> Vec<AnimWorldCoord> {
    sim.substrate
        .anims
        .iter()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "WARPAWAY")
        .map(|(&id, anim)| {
            assert_eq!(anim.draw_flags(), TEMPORAL_ANIM_DRAW_FLAGS);
            anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.resolved_terrain.as_ref(),
                id,
            )
            .unwrap()
        })
        .collect()
}

fn unit_lost_events(sim: &Simulation) -> usize {
    sim.sound_events
        .iter()
        .filter(|event| matches!(event, SimSoundEvent::UnitLost { .. }))
        .count()
}

fn house_stats(sim: &Simulation, house: &str) -> crate::sim::house_state::MatchStatistics {
    let id = sim.interner.get(house).unwrap();
    *sim.houses.get(&id).unwrap().stats()
}

#[test]
fn init_links_only_temporal_firers() {
    let rules = rules();
    let has_link = |kind: &str| init_temporal(rules.object(kind).unwrap(), &rules).has_link();
    assert!(has_link("CLEG"));
    assert!(has_link("CLEGU"));
    assert!(!has_link("E1"));
    assert!(!has_link("HTNK"));
    assert!(!has_link("FV"), "the IFV borrows its gunner's link");
    let mut sim = sim(1);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Americans", 10, 10);
    assert!(
        entity(&sim, cleg).temporal.has_link(),
        "construction installs it"
    );
    assert!(!entity(&sim, cleg).temporal.is_warping_someone());
}

#[derive(serde::Deserialize)]
struct NativeCase {
    input: NativeInput,
    attackers: Vec<NativeNode>,
    events: Vec<serde_json::Value>,
    target_head: String,
    target_warped: u8,
}

#[derive(serde::Deserialize)]
struct NativeInput {
    name: String,
    attackers: Vec<NativeAttacker>,
    warp_remaining: i32,
    target: NativeTarget,
    #[serde(default)]
    corrupt_head: bool,
    #[serde(default)]
    detached: bool,
}

#[derive(serde::Deserialize)]
struct NativeAttacker {
    damage: i32,
    #[serde(default = "trainable_default")]
    trainable: u8,
    #[serde(default)]
    open_topped: u8,
    coords: Option<[i32; 3]>,
}

fn trainable_default() -> u8 {
    1
}

#[derive(serde::Deserialize)]
struct NativeTarget {
    coords: [i32; 3],
    rtti: u8,
}

#[derive(serde::Deserialize)]
struct NativeNode {
    target: String,
    prev: String,
    next: String,
    warp_remaining: i32,
}

fn native_name(value: Option<u64>, target: u64, attackers: &[u64]) -> String {
    match value {
        None => "0x0".to_string(),
        Some(id) if id == target => "target".to_string(),
        Some(id) => {
            let n = attackers
                .iter()
                .position(|&a| a == id)
                .expect("an attacker");
            format!("temporal{n}")
        }
    }
}

#[test]
fn erase_awards_price_each_cost_by_its_house() {
    let rules = rules_from(
        &format!(
            "{RULES}[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nCostUnitsMult=.5\n[Russians]\nCostInfantryMult=.5\n"
        ),
        ART,
    );
    let mut sim = sim(9);
    for house in sim.houses.values_mut() {
        house.project_country_mults(&rules, &sim.interner);
    }
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    chain(&mut sim, &rules, tank, &[cleg], 1);
    let mut expected = entity(&sim, cleg).clone();

    let awards = if rules.ares_form() {
        &[(750, 450)][..]
    } else {
        &[(750, 450), (1500, 450)][..]
    };
    assert_eq!(awards.len(), erase_awards(&rules));
    for &(owner_cost, target_cost) in awards {
        expected.veterancy.award_kill(
            owner_cost,
            target_cost,
            true,
            rules.general.veteran_ratio,
            rules.general.veteran_cap,
        );
    }
    sim.temporal_update_head(
        cleg,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(erased(&sim, tank));
    assert_eq!(
        veterancy(&sim, cleg),
        f32::from_bits(expected.veterancy.raw().bits())
    );
    let russians = sim.interner.get("Russians").unwrap();
    assert_eq!(sim.houses[&russians].economy().score(), 450);
}

#[test]
fn npatch_erasing_an_allied_tank_pays_no_experience() {
    let mut rules = rules();
    rules.set_npatch_for_test(true);
    let mut sim = sim(9);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let before = veterancy(&sim, cleg);
    chain(&mut sim, &rules, tank, &[cleg], 1);
    sim.temporal_update_head(
        cleg,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(erased(&sim, tank));
    assert_eq!(
        veterancy(&sim, cleg),
        before,
        "an allied victim pays nothing"
    );
}

#[test]
fn an_erased_player_building_is_remembered_for_spacebar() {
    let rules = rules();
    let mut sim = sim(9);
    let own = spawn(&mut sim, &rules, "GAPOWR", "Americans", 12, 10);
    let rival = spawn(&mut sim, &rules, "GAPOWR", "Allies2", 20, 10);
    let red = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let blue = spawn(&mut sim, &rules, "CLEG", "Russians", 18, 10);
    chain(&mut sim, &rules, own, &[red], 1);
    chain(&mut sim, &rules, rival, &[blue], 1);
    let _ = sim.drain_trigger_effects();
    for head in [red, blue] {
        sim.temporal_update_head(
            head,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    assert!(erased(&sim, own) && erased(&sim, rival));
    assert_eq!(
        sim.drain_trigger_effects(),
        [crate::sim::trigger_runtime::TriggerEffect::RecentEventCell { cell: (13, 11) }]
    );
}

#[test]
fn retarget_and_counter_warp_release() {
    let rules = rules();
    let mut sim = sim(4);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let other_tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 14);
    let red = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let blue = spawn(&mut sim, &rules, "CLEG", "Americans", 8, 10);

    sim.temporal_initiate_warp(
        red,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_update_head(
        red,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(link(&sim, red).warp_remaining, 3992);
    sim.temporal_initiate_warp(
        red,
        Some(other_tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(head_of(&sim, tank), None, "released");
    assert_eq!(head_of(&sim, other_tank), Some(red));
    assert_eq!(link(&sim, red).warp_remaining, 4000, "a fresh start");
    assert_eq!(
        entity(&sim, tank).health.current(),
        400,
        "nothing was lost or healed"
    );

    sim.temporal_initiate_warp(
        blue,
        Some(red),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(head_of(&sim, red), Some(blue));
    assert_eq!(head_of(&sim, other_tank), None);
    assert!(!entity(&sim, red).temporal.is_warping_someone());
}

#[test]
fn let_go_hands_over_progress_or_frees_the_target() {
    let rules = rules();
    let mut sim = sim(5);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let a = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let b = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 11);
    let c = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    chain(&mut sim, &rules, tank, &[a, b, c], 1234);

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        b,
        rules.ares_form(),
    );
    assert_eq!((link(&sim, a).next, link(&sim, c).prev), (Some(c), Some(a)));
    assert_eq!(link(&sim, b), TemporalLink::default().with_remaining(0));

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        a,
        rules.ares_form(),
    );
    assert_eq!(head_of(&sim, tank), Some(c));
    assert_eq!(link(&sim, c).warp_remaining, 1234, "progress inherited");
    assert_eq!(link(&sim, c).prev, None);

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        c,
        rules.ares_form(),
    );
    assert_eq!(head_of(&sim, tank), None);
    assert!(!entity(&sim, tank).is_warped_out());
}

impl TemporalLink {
    fn with_remaining(mut self, warp_remaining: i32) -> Self {
        self.warp_remaining = warp_remaining;
        self
    }
}

#[test]
fn pointer_expiry_passes_the_chain_on() {
    let rules = rules();
    let mut sim = sim(6);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let a = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let b = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 11);
    chain(&mut sim, &rules, tank, &[a, b], 777);

    sim.uninit_with_rules(a, &rules);
    assert_eq!(head_of(&sim, tank), Some(b));
    assert_eq!(link(&sim, b).warp_remaining, 777);

    put_on_attack(&mut sim, b);
    sim.uninit_with_rules(tank, &rules);
    assert_eq!(link(&sim, b).target, None);
    assert_eq!(
        entity(&sim, b).mission.queued().known(),
        Some(MissionType::Guard),
        "the target arm idles its attacker"
    );
}

#[test]
fn the_ifv_borrows_its_gunners_beam() {
    let rules = rules();
    let mut sim = sim(8);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let partner = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    let ifv = spawn(&mut sim, &rules, "FV", "Russians", 9, 10);

    sim.substrate.temporal_receive_gunner(ifv, cleg);
    assert!(!entity(&sim, cleg).temporal.has_link());
    assert!(entity(&sim, ifv).temporal.has_link());

    sim.temporal_initiate_warp(
        ifv,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_initiate_warp(
        partner,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(head_of(&sim, tank), Some(ifv));
    assert_eq!(link(&sim, partner).prev, Some(ifv));

    crate::sim::world::Simulation::temporal_remove_gunner(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        ifv,
        cleg,
        rules.ares_form(),
    );
    assert!(!entity(&sim, ifv).temporal.has_link());
    assert!(entity(&sim, cleg).temporal.has_link());
    assert!(
        !entity(&sim, cleg).temporal.is_warping_someone(),
        "RemoveGunner lets go"
    );
    assert_eq!(head_of(&sim, tank), Some(partner), "the chain continues");
}

#[test]
fn a_warped_building_goes_offline() {
    let rules = rules();
    let mut sim = sim(9);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let now = sim.session.binary_frame();
    let _ =
        sim.substrate
            .mission_assign_exact(plant, MissionId::from_known(MissionType::Guard), now);
    let americans = sim.interner.get("Americans").unwrap();
    let output = |sim: &mut Simulation| {
        crate::sim::power_system::tick_power_states(
            &mut sim.power_states,
            &mut sim.substrate.entities,
            &rules,
            &sim.interner,
            sim.session.binary_frame(),
        );
        sim.power_states
            .get(&americans)
            .map_or(0, |state| state.total_output())
    };
    assert_eq!(output(&mut sim), 100);
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            plant,
            &rules
        ),
        Some(true)
    );

    sim.temporal_initiate_warp(
        cleg,
        Some(plant),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(!entity(&sim, plant).building_online());
    assert_eq!(output(&mut sim), 0, "GetPowerOutput 0x0044E7C7");
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            plant,
            &rules
        ),
        Some(false)
    );

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    assert!(entity(&sim, plant).building_online());
    assert_eq!(output(&mut sim), 100);
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            plant,
            &rules
        ),
        Some(true)
    );
}

#[test]
fn a_warped_buildings_slot_anims_freeze() {
    let art_text = ART.replace(
        "[GAPOWR]\nFoundation=2x2\n",
        "[GAPOWR]\nFoundation=2x2\nActiveAnim=PWRA\n[PWRA]\nLoopCount=-1\nRate=900\n",
    );
    let mut rules = rules_from(&format!("{RULES}[Animations]\n0=PWRA\n"), &art_text);
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(&art_text));
    for (name, frames) in [("WARPAWAY", 20), ("CHRONOSK", 3), ("PWRA", 40)] {
        art.bind_anim_frame_count_for_test(name, frames);
    }
    rules.replace_art_registry_for_test(art);
    let mut sim = sim(9);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let anim = set_building_anim_slot(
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
        plant,
        3,
        false,
        false,
        0,
        &rules,
    )
    .expect("ActiveAnim");
    let mut now = sim.session.binary_frame();
    let mut play = |sim: &mut Simulation, anim: u64| {
        for _ in 0..30 {
            now += 1;
            sim.session.set_binary_frame_for_test(now);
            sim.visit_anim(
                anim,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        }
        sim.anim(anim).unwrap().runtime().current_frame
    };
    let start = sim.anim(anim).unwrap().runtime().current_frame;
    let playing = play(&mut sim, anim);
    assert_ne!(playing, start, "a live slot anim plays");

    sim.temporal_initiate_warp(
        cleg,
        Some(plant),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.anim(anim).unwrap().draw_runtime().forced_translucent);
    assert_eq!(play(&mut sim, anim), playing, "AI stops at 0x004244A9");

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
        plant,
        3,
    );
    let created = set_building_anim_slot(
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
        plant,
        3,
        false,
        false,
        0,
        &rules,
    )
    .expect("ActiveAnim");
    assert!(!sim.anim(created).unwrap().draw_runtime().forced_translucent);
    let start = sim.anim(created).unwrap().runtime().current_frame;
    assert_eq!(play(&mut sim, created), start, "created frozen");

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    assert!(!sim.anim(created).unwrap().draw_runtime().forced_translucent);
    assert_ne!(play(&mut sim, created), start, "the release frees it");
}

#[test]
fn trigger_online_is_independent_of_temporal_and_corrupt_chain_clear_does_not_restore_it() {
    let rules = rules();
    let mut sim = sim(0x6162);
    let building = spawn(&mut sim, &rules, "GACNST", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let other = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    let mut effects = FrameEffects::default();
    assert!(sim.go_building_offline(building, &rules, &mut effects));
    assert!(!entity(&sim, building).is_warped_out());
    sim.temporal_initiate_warp(cleg, Some(building), &rules, None, &mut effects);
    assert!(!entity(&sim, building).building_online());
    assert!(sim.go_building_online(building, &rules, &mut effects));
    assert!(entity(&sim, building).building_online());
    assert!(
        entity(&sim, building).is_warped_out(),
        "452260 has no Temporal gate"
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Independent online", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    loaded.resolve_type_handles(&rules);
    assert!(entity(&loaded, building).building_online());
    assert!(entity(&loaded, building).is_warped_out());
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    assert!(
        entity(&sim, building).building_online(),
        "71AC3D forces on without normal callbacks"
    );
    sim.temporal_initiate_warp(cleg, Some(building), &rules, None, &mut effects);

    sim.substrate.temporal_link_mut(other).unwrap().target = Some(building);
    sim.substrate.temporal_link_mut(cleg).unwrap().prev = Some(other);
    sim.temporal_update_head(cleg, &rules, None, &mut effects);
    assert!(!entity(&sim, building).is_warped_out());
    assert!(!entity(&sim, building).building_online());
}

#[test]
fn house_cleanup_leaves_a_warped_bridge_hut_offline_when_it_survives_c4() {
    use crate::sim::command::Command;
    use crate::sim::world::HouseBlowupSubset;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let hut_type = rules.object("CABHUT").unwrap();
    assert!(hut_type.bridge_repair_hut && hut_type.immune && hut_type.warpable);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x71ad40);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let hut = spawn(&mut sim, &rules, "CABHUT", "Russians", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Americans", 10, 10);

    spawn(&mut sim, &rules, "GACNST", "Americans", 24, 16);
    spawn(&mut sim, &rules, "NACNST", "Russians", 24, 24);
    let owner = entity(&sim, hut).owner();
    let health = entity(&sim, hut).health.current();
    let attacker = entity(&sim, cleg).owner();
    sim.session.set_current_house_for_test(Some(attacker));
    sim.fog.mark_visible_for_owner(attacker, 13, 10);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: cleg,
            target_id: hut,
        },
        Some(&rules),
    ));
    let grid = path_grid_snapshot(&sim.path_grid).unwrap();
    for _ in 0..120 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        if entity(&sim, hut).is_warped_out() {
            break;
        }
    }
    assert_eq!(
        head_of(&sim, hut),
        Some(cleg),
        "the ordinary shot starts the warp: fire={:?}, mission={:?}, target={:?}",
        crate::sim::combat::fire_error_world::FireSubject {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            voxel_anims: &sim.substrate.voxel_anims,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            alliances: &sim.house_alliances,
            active_wave_links: &sim.active_wave_links,
            houses: &sim.houses,
            terrain: sim.resolved_terrain.as_ref(),
            overlays: sim.overlay_grid.as_ref(),
            power_states: &sim.power_states,
            rules: &rules,
            fog: None,
            firer: entity(&sim, cleg),
            obj: rules.object("CLEG").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(hut)),
            weapon_index: 0,
        }
        .fire_error(true),
        entity(&sim, cleg).mission.current().known(),
        entity(&sim, cleg).attack_target.target()
    );
    assert!(!entity(&sim, hut).building_online());
    sim.house_blowup(
        owner,
        HouseBlowupSubset::All,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(
        entity(&sim, hut).health.current(),
        health,
        "the immune hut survives"
    );
    assert!(!entity(&sim, hut).is_warped_out());
    assert_eq!(link(&sim, cleg).target, None);
    assert!(
        !entity(&sim, hut).building_online(),
        "71AD40 does not restore a surviving building's online latch"
    );
    assert!(sim.go_building_online(hut, &rules, &mut FrameEffects::default()));
}

fn silo_rules() -> RuleSet {
    rules_from(
        &format!(
            "{}[SuperWeaponTypes]\n0=NukeSpecial\n\
             [NukeSpecial]\nType=MultiMissile\nRechargeTime=1\n\
             [SILO]\nStrength=40\nSuperWeapon=NukeSpecial\n",
            RULES.replace("3=GAWEAP\n", "3=GAWEAP\n4=SILO\n")
        ),
        ART,
    )
}

#[test]
fn a_warped_superweapon_building_holds_its_super() {
    let rules = silo_rules();
    let (mut sim, grid) = arena(9, &rules);
    let silo = spawn(&mut sim, &rules, "SILO", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let americans = sim.interner.get("Americans").unwrap();
    let nuke = sim.interner.get("NukeSpecial").unwrap();
    let step = |sim: &mut Simulation| sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    let state = |sim: &Simulation| {
        let inst = &sim.super_weapons[&americans][&nuke];
        (
            inst.is_active(),
            inst.is_suspended(),
            inst.charge_start_tick(),
            inst.charge_duration(),
        )
    };
    step(&mut sim);
    let (active, held, start, _) = state(&sim);
    assert!(active && !held && start != -1, "granted and charging");

    sim.temporal_initiate_warp(
        cleg,
        Some(silo),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    step(&mut sim);
    let warped = state(&sim);
    assert_eq!((warped.0, warped.1, warped.2), (true, true, -1), "held");
    for _ in 0..5 {
        step(&mut sim);
    }
    assert_eq!(state(&sim), warped, "the time left stays");

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    step(&mut sim);
    let (active, held, start, duration) = state(&sim);
    assert!(active && !held && start != -1, "released");
    assert_eq!(duration, warped.3, "it runs on from the time left");
}

#[test]
fn a_super_holds_only_while_no_provider_is_online() {
    let rules = rules_from(
        &format!(
            "{}[SuperWeaponTypes]\n0=NukeSpecial\n1=SpyPlaneSpecial\n\
             [NukeSpecial]\nType=MultiMissile\nRechargeTime=1\n\
             [SpyPlaneSpecial]\nType=SpyPlane\nRechargeTime=1\nIsPowered=no\n\
             [SILO]\nStrength=40\nSuperWeapon=NukeSpecial\n\
             [RADAR]\nStrength=40\nSuperWeapon=SpyPlaneSpecial\n",
            RULES.replace("3=GAWEAP\n", "3=GAWEAP\n4=SILO\n5=RADAR\n")
        ),
        ART,
    );
    let (mut sim, grid) = arena(12, &rules);
    let silos = [12, 14].map(|rx| spawn(&mut sim, &rules, "SILO", "Americans", rx, 10));
    let radar = spawn(&mut sim, &rules, "RADAR", "Americans", 16, 10);
    let clegs = [12, 14, 16].map(|rx| spawn(&mut sim, &rules, "CLEG", "Russians", rx, 12));
    let americans = sim.interner.get("Americans").unwrap();
    let [nuke, spy_plane] =
        ["NukeSpecial", "SpyPlaneSpecial"].map(|sw| sim.interner.get(sw).unwrap());
    let step = |sim: &mut Simulation| sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    let held = |sim: &Simulation, sw| sim.super_weapons[&americans][&sw].is_suspended();
    step(&mut sim);
    assert!(!held(&sim, nuke) && !held(&sim, spy_plane), "both charging");

    sim.temporal_initiate_warp(
        clegs[0],
        Some(silos[0]),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_initiate_warp(
        clegs[2],
        Some(radar),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    step(&mut sim);
    assert!(!held(&sim, nuke), "the other silo is online");
    assert_eq!(held(&sim, spy_plane), rules.ares_form(), "not IsPowered=");

    sim.temporal_initiate_warp(
        clegs[1],
        Some(silos[1]),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    step(&mut sim);
    assert!(held(&sim, nuke), "no silo is online");
    assert_eq!(held(&sim, spy_plane), rules.ares_form(), "still charging");
}

#[test]
fn a_stock_read_game_with_an_ares_key_keeps_stock_superweapons() {
    let rules = rules_from(
        &format!(
            "{}[SuperWeaponTypes]\n0=SpyPlaneSpecial\n\
             [SpyPlaneSpecial]\nType=SpyPlane\nRechargeTime=1\nIsPowered=no\n\
             [RADAR]\nStrength=40\nSuperWeapon=SpyPlaneSpecial\n",
            RULES
                .replace("3=GAWEAP\n", "3=GAWEAP\n4=RADAR\n")
                .replace("[CLEG]\n", "[CLEG]\nImmuneToAbduction=yes\n")
        ),
        ART,
    );
    assert!(rules.ares(), "the key turns Ares on");
    assert!(!rules.reads_ares_way(), "read the stock way");
    let (mut sim, grid) = arena(12, &rules);
    spawn(&mut sim, &rules, "RADAR", "Americans", 16, 10);
    let americans = sim.interner.get("Americans").unwrap();
    let spy_plane = sim.interner.get("SpyPlaneSpecial").unwrap();
    for _ in 0..3 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    }
    let instance = &sim.super_weapons[&americans][&spy_plane];
    assert!(instance.is_active(), "granted by its provider");
    assert!(!instance.is_suspended(), "charging");
}

#[test]
fn erasing_a_superweapon_building_revokes_its_super() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = silo_rules();
    let (mut sim, grid) = arena(11, &rules);
    let silo = spawn(&mut sim, &rules, "SILO", "Americans", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let americans = sim.interner.get("Americans").unwrap();
    let nuke = sim.interner.get("NukeSpecial").unwrap();

    let owner = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: cleg,
            target_id: silo,
        },
    ));
    let mut held = false;
    let mut erased_at = None;
    for frame in 0..200 {
        sim.sound_events.clear_for_test();
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if erased(&sim, silo) {
            erased_at = Some(frame);
            break;
        }
        held |= head_of(&sim, silo) == Some(cleg)
            && sim.super_weapons[&americans][&nuke].is_suspended();
    }
    assert!(held, "held while warped");
    assert!(erased_at.is_some(), "the silo is erased");
    assert!(!sim.super_weapons[&americans][&nuke].is_active(), "revoked");
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::SuperWeaponStatusChanged { owner, sw_type }
            if *owner == americans && *sw_type == nuke
    )));
}

#[test]
fn a_warped_object_is_frozen_and_immune() {
    let rules = rules();
    let (mut sim, _grid) = arena(10, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Russians", 12, 12);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(gi)));
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    sim.session.set_binary_frame_for_test(48);
    assert!(
        sim.temporal_ai_prologue(
            tank,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
            &mut false,
        ),
        "frozen"
    );
    assert_eq!(link(&sim, cleg).warp_remaining, 3992, "one step");
    assert!(
        entity(&sim, tank).attack_target.target().is_none(),
        "TarCom dropped"
    );
    let sparkles: Vec<AnimWorldCoord> = sim
        .substrate
        .anims
        .iter()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "CHRONOSK")
        .map(|(&id, _)| {
            anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.resolved_terrain.as_ref(),
                id,
            )
            .unwrap()
        })
        .collect();
    let location = location_coord(entity(&sim, tank));
    assert_eq!(sparkles.len(), 1, "frame 48 sparkles");
    assert_eq!(
        (sparkles[0].x, sparkles[0].y, sparkles[0].z),
        (location.x + 0x78, location.y + 0x78, location.z)
    );
    sim.session.set_binary_frame_for_test(49);
    assert!(sim.temporal_ai_prologue(
        tank,
        &rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
        &mut false,
    ));
    assert_eq!(
        sim.substrate
            .anims
            .iter()
            .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "CHRONOSK")
            .count(),
        1,
        "frame 49 does not"
    );

    let warhead = sim.interner.intern("AP");
    let hit = |ignore_defenses| {
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            tank,
            100,
            0,
            gi,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses,
                arg6: false,
            },
        )
    };
    sim.commit_noncombat_aoe_hits(
        &rules,
        None,
        &[hit(false)],
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(entity(&sim, tank).health.current(), 400, "immune");
    sim.commit_noncombat_aoe_hits(
        &rules,
        None,
        &[hit(true)],
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(entity(&sim, tank).health.current(), 300, "ignoreDefenses");
}

#[test]
fn a_chrono_legionnaire_erases_a_tank() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(11, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let mut experienced = entity(&sim, cleg).clone();

    for _ in 0..erase_awards(&rules) {
        experienced.veterancy.award_kill(
            1500,
            900,
            true,
            rules.general.veteran_ratio,
            rules.general.veteran_cap,
        );
    }

    let owner = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: cleg,
            target_id: tank,
        },
    ));
    let mut started = None;
    let mut erased_after = None;
    for frame in 0..700 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if started.is_none() && head_of(&sim, tank) == Some(cleg) {
            started = Some(frame);
            assert_eq!(entity(&sim, tank).health.current(), 400, "no damage");
        }
        if erased(&sim, tank) {
            erased_after = Some(frame);
            break;
        }
    }
    let started = started.expect("the warp starts");
    let erased_after = erased_after.expect("the tank is erased");
    assert_eq!(
        erased_after - started,
        500,
        "one step per tank AI turn, the first on the turn after the shot"
    );
    assert_eq!(warp_away_anims(&sim).len(), 1);
    let stats = house_stats(&sim, "Russians");
    assert_eq!(stats.units_killed(), 1);
    assert_eq!(house_stats(&sim, "Americans").units_lost(), 1);
    assert_eq!(
        veterancy(&sim, cleg),
        f32::from_bits(experienced.veterancy.raw().bits()),
        "experience twice"
    );
    assert!(!entity(&sim, cleg).temporal.is_warping_someone());
    assert!(
        !sim.substrate
            .entities
            .values()
            .any(
                |entity| entity.category() == crate::map::entities::EntityCategory::Infantry
                    && entity.owner() == sim.interner.get("Americans").unwrap()
            ),
        "no survivors"
    );
}

#[test]
fn a_warped_war_factory_holds_its_queue_until_released() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::production::ProductionCategory;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, grid) = arena(0x4521C8, &rules);
    let americans = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(10_000);
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 22, 16);
    let factory = spawn(&mut sim, &rules, "GAWEAP", "Americans", 14, 8);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let order = |sim: &mut Simulation, command: Command| {
        let at = sim.session.tick() + 1;
        sim.queue_command(CommandEnvelope::new(americans, at, command));
    };
    let step = |sim: &mut Simulation, frames: usize| {
        for _ in 0..frames {
            let commands = sim.take_due_commands();
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        }
    };
    let queue = |sim: &Simulation| {
        let view = sim
            .production
            .factories()
            .view(americans, ProductionCategory::Vehicle)
            .expect("the Grizzly's factory");
        (view.suspended, view.progress)
    };
    let tank = sim.interner.intern("MTNK");
    order(&mut sim, Command::QueueProduction { type_id: tank });
    step(&mut sim, 30);
    let (held, before) = queue(&sim);
    assert!(!held && before > 0, "the Grizzly builds");

    order(
        &mut sim,
        Command::Attack {
            attacker_id: cleg,
            target_id: factory,
        },
    );
    for _ in 0..300 {
        if head_of(&sim, factory) == Some(cleg) {
            break;
        }
        step(&mut sim, 1);
    }
    assert_eq!(head_of(&sim, factory), Some(cleg), "the warp starts");
    step(&mut sim, 2);
    let (held, warped) = queue(&sim);
    step(&mut sim, 60);
    let (_, later) = queue(&sim);
    assert_eq!(held, rules.ares_form(), "suspended while warped");
    assert_eq!(later > warped, !rules.ares_form(), "builds while warped");

    order(
        &mut sim,
        Command::Move {
            entity_id: cleg,
            target_rx: 4,
            target_ry: 4,
        },
    );
    for _ in 0..300 {
        if head_of(&sim, factory).is_none() {
            break;
        }
        step(&mut sim, 1);
    }
    assert_eq!(head_of(&sim, factory), None, "the walk lets it go");
    step(&mut sim, 2);
    let (held, released) = queue(&sim);
    step(&mut sim, 60);
    assert!(!held, "resumed on release");
    assert!(queue(&sim).1 > released, "builds again");
}

#[test]
fn retail_cleg_attack_constructs_sparkles_and_warp_away_from_loaded_assets() {
    use crate::rules::effect_asset_catalog::tolerant_anim_class_roots;
    use crate::sim::command::Command;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    let mut rules = retail.rules;
    let roots = tolerant_anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    for name in [
        &rules.general.chrono_sparkle1.name,
        &rules.general.warp_away.name,
    ] {
        assert!(
            rules.art().anim_runtime_config(name).is_some_and(|config| {
                config.raw_shp_frame_count.is_some_and(|frames| frames > 0)
            }),
            "production animation roots must bind [{name}]'s retail SHP"
        );
    }

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let tank = sim
        .spawn_object("MTNK", "Russians", 13, 10, 0, &rules)
        .unwrap();
    let cleg = sim
        .spawn_object("CLEG", "Americans", 10, 10, 64, &rules)
        .unwrap();
    let owner = entity(&sim, cleg).owner();
    sim.session.set_current_house_for_test(Some(owner));
    sim.fog.mark_visible_for_owner(owner, 13, 10);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: cleg,
            target_id: tank,
        },
        Some(&rules)
    ));
    let grid = path_grid_snapshot(&sim.path_grid).unwrap();
    let target_location = location_coord(entity(&sim, tank));
    let mut saw_sparkle = false;
    for _ in 0..1000 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        for (&id, anim) in sim.substrate.anims.iter() {
            let name = sim.interner.resolve(anim.type_id());
            if name == rules.general.chrono_sparkle1.name {
                let coord = anim_absolute_coord(
                    &sim.substrate.entities,
                    &sim.substrate.anims,
                    sim.resolved_terrain.as_ref(),
                    id,
                )
                .unwrap();
                assert_eq!(
                    coord,
                    AnimWorldCoord {
                        x: target_location.x + 0x78,
                        y: target_location.y + 0x78,
                        z: target_location.z,
                    }
                );
                saw_sparkle = true;
            }
            if name == rules.general.warp_away.name {
                assert!(saw_sparkle, "the held target sparkles before its erase");
                assert_eq!(
                    anim_absolute_coord(
                        &sim.substrate.entities,
                        &sim.substrate.anims,
                        sim.resolved_terrain.as_ref(),
                        id
                    ),
                    Some(target_location)
                );
                assert!(erased(&sim, tank));
                return;
            }
        }
    }
    panic!("ordinary retail CLEG attack never produced its erase animation");
}

#[test]
fn erasing_a_bunkered_tank_clears_its_bunker() {
    use crate::sim::docking::bunker_install::{BunkerRuntime, BunkerState};

    let rules = rules();
    let (mut sim, _grid) = arena(11, &rules);
    let bunker = spawn(&mut sim, &rules, "NATBNK", "Americans", 10, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 12, 10);
    if let Some(building) = sim.substrate.entities.get_mut(bunker) {
        building.building.bunker_runtime = Some(BunkerRuntime::idle());
    }

    crate::sim::docking::bunker_link::install_bunker_link(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.lifecycle_outputs,
        &mut sim.sound_events,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        bunker,
        tank,
        &rules,
    );
    crate::sim::docking::bunker_link::emit_bunker_wall_anim(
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
        &mut sim.bunker_wall_events,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        bunker,
        true,
        &rules,
    );
    assert_eq!(entity(&sim, bunker).bunker.occupant(), Some(tank));
    assert_eq!(
        entity(&sim, tank).bunker.link(),
        crate::sim::docking::bunker_link::BunkerLink::Installed(bunker)
    );
    sim.sound_events.clear_for_test();

    chain(&mut sim, &rules, tank, &[cleg], 8);
    sim.temporal_update_head(cleg, &rules, None, &mut FrameEffects::default());

    assert!(erased(&sim, tank), "the bunkered tank is erased");
    let building = entity(&sim, bunker);
    assert_eq!(building.bunker.occupant(), None);
    assert_eq!(
        building
            .building
            .bunker_runtime
            .map(|runtime| runtime.state()),
        Some(BunkerState::Idle)
    );
    assert_eq!(
        sim.bunker_wall_events
            .iter()
            .filter(|event| !event.up && event.building_id == bunker)
            .count(),
        1,
        "one walls-down anim on the erase"
    );
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::BunkerWallsDown { .. }))
            .count(),
        1,
        "ClearBunker plays the walls-down sound once"
    );
}

#[test]
fn a_legionnaires_inviso_bullet_warps_after_existing_object_turns() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    for target_first in [false, true] {
        let (mut sim, grid) = arena(11, &rules);
        let (cleg, tank) = if target_first {
            let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);
            (spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10), tank)
        } else {
            let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
            (cleg, spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10))
        };

        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::Attack {
                attacker_id: cleg,
                target_id: tank,
            },
        ));
        let mut started = false;
        for _ in 0..60 {
            let before = entity(&sim, tank).mission.ai_counter();
            let commands = sim.take_due_commands();
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
            if head_of(&sim, tank) == Some(cleg) {
                assert_eq!(
                    entity(&sim, tank).mission.ai_counter(),
                    before.wrapping_add(1),
                    "target_first={target_first}: Bullet AI follows the existing target's turn"
                );
                sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
                assert_eq!(
                    entity(&sim, tank).mission.ai_counter(),
                    before.wrapping_add(1),
                    "target_first={target_first}: the next Temporal prologue freezes the mission"
                );
                started = true;
                break;
            }
        }
        assert!(started, "the production fire path must start the warp");
    }
}

#[test]
fn only_temporal_fire_reaches_a_warped_target() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(14, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Russians", 13, 13);
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let owner = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: gi,
            target_id: tank,
        },
    ));
    for _ in 0..40 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    }
    assert_eq!(head_of(&sim, tank), Some(cleg), "still warped");
    assert_eq!(entity(&sim, tank).health.current(), 400);
    assert!(
        entity(&sim, gi)
            .attack_target
            .target()
            .is_none_or(|attack| attack != crate::sim::combat::TargetKind::Entity(tank)),
        "the illegal target is dropped"
    );
}

#[test]
fn moving_releases_the_target() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(12, &rules);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);

    let owner = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: cleg,
            target_id: tank,
        },
    ));
    let step = |sim: &mut Simulation, commands: &[CommandEnvelope]| {
        sim.advance_tick(commands, Some(&rules), Some(&grid), None, 33);
    };
    for _ in 0..200 {
        let commands = sim.take_due_commands();
        step(&mut sim, &commands);
        if head_of(&sim, tank).is_some() {
            break;
        }
    }
    assert_eq!(head_of(&sim, tank), Some(cleg));
    for _ in 0..30 {
        let commands = sim.take_due_commands();
        step(&mut sim, &commands);
    }
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: cleg,
            target_rx: 4,
            target_ry: 10,
        },
    ));
    for _ in 0..120 {
        let commands = sim.take_due_commands();
        step(&mut sim, &commands);
        if head_of(&sim, tank).is_none() {
            break;
        }
    }
    assert_eq!(head_of(&sim, tank), None, "released on the move");
    assert!(!erased(&sim, tank));
    assert_eq!(entity(&sim, tank).health.current(), 400);
}

fn chronosphere_under_beam() -> (RuleSet, Simulation, u64, u64) {
    let rules = rules();
    let mut sim = sim(95);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let legionnaire = spawn(&mut sim, &rules, "CLEG", "Russians", 11, 13);
    let mut ctx = crate::sim::world::ObjectAiCtx::default();
    let destination = crate::sim::components::DriveCoord::cell(14, 10, 0);
    assert!(
        sim.foot_chrono_warp_to(tank, destination, &rules, None, &mut ctx.effects)
            .unwrap()
    );
    sim.process_chrono_warp(tank, &rules, &mut ctx).unwrap();
    assert!(entity(&sim, tank).is_warped_out());
    sim.temporal_detonation(
        legionnaire,
        TemporalShotTarget::Object(tank),
        &rules,
        None,
        &mut ctx.effects,
    );
    assert_eq!(head_of(&sim, tank), Some(legionnaire));
    (rules, sim, tank, legionnaire)
}

#[test]
fn chronosphere_state_two_clears_warp_out_under_a_living_erase_head() {
    let (rules, mut sim, tank, legionnaire) = chronosphere_under_beam();
    let mut ctx = crate::sim::world::ObjectAiCtx::default();
    let end = sim.session.binary_frame() + 60;
    sim.session.set_binary_frame_for_test(end);
    sim.process_chrono_warp(tank, &rules, &mut ctx).unwrap();
    sim.process_chrono_warp(tank, &rules, &mut ctx).unwrap();
    let landed = entity(&sim, tank);
    assert!(landed.is_warping_in() && landed.ai_frozen());
    assert!(!landed.is_warped_out());
    assert_eq!(landed.temporal.chain_head(), Some(legionnaire));

    let cleared = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .set_warped_out(true);
    assert_ne!(sim.state_hash(), cleared);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .set_warped_out(false);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "overlapping warp", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .restore_references_for_test()
        .unwrap();
    assert!(!entity(&restored, tank).is_warped_out());
    assert_eq!(head_of(&restored, tank), Some(legionnaire));

    for _ in 0..4 {
        sim.process_chrono_warp(tank, &rules, &mut ctx).unwrap();
    }
    assert!(!entity(&sim, tank).ai_frozen());
    assert_eq!(head_of(&sim, tank), Some(legionnaire));
    let second = spawn(&mut sim, &rules, "CLEG", "Russians", 13, 13);
    sim.temporal_initiate_warp(second, Some(tank), &rules, None, &mut ctx.effects);
    assert!(entity(&sim, tank).is_warped_out());
    assert_eq!(head_of(&sim, tank), Some(legionnaire));
}

#[test]
fn releasing_the_only_erase_beam_thaws_a_departing_chronosphere_tank() {
    let (rules, mut sim, tank, legionnaire) = chronosphere_under_beam();
    Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        legionnaire,
        rules.ares_form(),
    );
    assert_eq!(head_of(&sim, tank), None);
    assert!(entity(&sim, tank).chrono_warp_latch());
    assert!(!entity(&sim, tank).is_warped_out());
    assert!(!entity(&sim, tank).ai_frozen());
}

#[test]
fn a_warp_in_progress_survives_a_snapshot() {
    let rules = rules();
    let mut sim = sim(13);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let a = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let b = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 11);
    sim.temporal_initiate_warp(
        a,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_initiate_warp(
        b,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_update_head(
        a,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let terrain = sim.resolved_terrain.as_ref().unwrap().clone();
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(
        terrain.width(),
        terrain.height(),
    ));
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::empty();
    sim.restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .expect("publish fixture map authority");

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let saved_hash = sim.state_hash();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "temporal", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored
        .restore_after_snapshot_load()
        .expect("temporal links resolve");
    restored.rebuild_caches_after_load(
        terrain,
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .expect("restore fixture map authority and navigation");
    let hash = restored.state_hash();
    assert_eq!(
        hash,
        saved_hash,
        "the admitted load restores the hash; saved owners {:?}; restored owners {:?}",
        sim.hash_owner_diagnostics_for_test(),
        restored.hash_owner_diagnostics_for_test(),
    );
    assert_eq!(
        restored.substrate.entities.get(tank).unwrap().temporal,
        entity(&sim, tank).temporal
    );
    assert_eq!(
        restored.substrate.entities.get(a).unwrap().temporal,
        entity(&sim, a).temporal
    );
    assert_ne!(
        {
            let mut other = restored;
            crate::sim::world::Simulation::temporal_let_go(
                &mut other.substrate,
                &mut other.houses,
                &mut other.power_states,
                b,
                rules.ares_form(),
            );
            other.state_hash()
        },
        hash,
        "the chain is hashed"
    );
}

#[test]
fn a_warped_object_runs_none_of_its_ai_phases() {

    let ini =
        crate::sim::arena_fixture::clear_ground_ini(&RULES.replace("[E1]\n", "[E1]\nImage=GI\n"));
    let art = IniFile::from_str(&format!(
        "{ART}\n{}",
        crate::rules::retail_ini_fixture::GI_ART_EXCERPT
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("WARPAWAY", 20);
    registry.bind_anim_frame_count_for_test("CHRONOSK", 3);
    rules.install_art_data(registry);
    let mut sim = sim(21);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 16, 16);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let cleg2 = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    {
        let building = sim.substrate.entities.get_mut(plant).unwrap();
        building.health.set_for_test(300);
        building.building.repairing.set_for_test(true);
    }
    let americans = sim.interner.get("Americans").unwrap();
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(5000);
    let now = sim.session.binary_frame();
    let _ = sim
        .substrate
        .mission_assign_exact(gi, MissionId::from_known(MissionType::Guard), now);
    assert!(
        sim.infantry_do_action(
            gi,
            crate::sim::movement::infantry_action::DO_READY,
            false,
            &rules
        )
        .unwrap()
    );
    let idle_turn = |sim: &mut Simulation, frame: u32| {
        let order = sim.live_object_order_snapshot();
        let before = sim.scenario_rng.logical_state();
        crate::sim::infantry::tick_idle_actions(
            &mut sim.substrate.entities,
            &order,
            &sim.houses,
            &rules,
            &sim.interner,
            &mut sim.scenario_rng,
            frame,
        );
        sim.scenario_rng.logical_state() != before
    };
    assert!(
        idle_turn(&mut sim, now.wrapping_add(10_000)),
        "the control draws"
    );
    sim.temporal_initiate_warp(
        cleg,
        Some(gi),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_initiate_warp(
        cleg2,
        Some(plant),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let credits_before = sim.houses[&sim.interner.get("Americans").unwrap()]
        .economy()
        .credits();
    assert!(
        !idle_turn(&mut sim, now.wrapping_add(200_000)),
        "no idle draw while warped"
    );

    let session = &mut *sim.session;
    session.set_binary_frame_for_test(session.binary_frame().next_multiple_of(14));
    let mut ctx = crate::sim::world::ObjectAiCtx::default();
    sim.object_ai_visit_one(plant, Some(&rules), &mut ctx);
    assert_eq!(entity(&sim, plant).health.current(), 300, "no repair");
    assert_eq!(
        sim.houses[&sim.interner.get("Americans").unwrap()]
            .economy()
            .credits(),
        credits_before,
        "no bill"
    );

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg2,
        rules.ares_form(),
    );
    sim.object_ai_visit_one(plant, Some(&rules), &mut ctx);
    assert!(entity(&sim, plant).health.current() > 300);
}

#[test]
fn only_a_temporal_scanner_acquires_a_warped_enemy() {
    let rules = rules();
    let mut sim = sim(22);

    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);

    crate::sim::arena_fixture::discover(&mut sim, tank);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Americans", 12, 13);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 10, 10);
    let second = spawn(&mut sim, &rules, "CLEG", "Americans", 10, 11);
    let acquire = |sim: &Simulation, scanner: u64| {
        crate::sim::combat::combat_targeting::greatest_threat_for_entity(
            &sim.substrate.entities,
            &sim.substrate.occupancy,
            &rules,
            &sim.interner,
            scanner,
            None,
            None,
            false,
            crate::sim::combat::ScanMission::Guard,
            None,
            crate::sim::combat::line_of_fire::LineOfFireInputs::default(),
            Some(crate::sim::combat::greatest_threat::ScanWorld {
                playfield_bounds: sim.playfield_bounds(),
                playfield_size_height: sim.playfield_size_height(),
                display: &sim.substrate.display,
                occupancy: &sim.substrate.occupancy,
                raw_occupation: &sim.substrate.raw_cell_occupation,
                entities: &sim.substrate.entities,
                voxel_anims: &sim.substrate.voxel_anims,
                interner: &sim.interner,
                type_tech_levels: &sim.type_tech_levels,
                terrain_objects: &sim.terrain_objects,
                session: &sim.session,
                rng: &sim.scenario_rng,
                alliances: &sim.house_alliances,
                active_wave_links: &sim.active_wave_links,
                teams: &sim.team_script_vm,
                houses: &sim.houses,
                zone_grid: sim.zone_grid.as_ref(),
                path_grid: sim.path_grid.as_deref(),
                terrain: sim.resolved_terrain.as_ref(),
                overlays: sim.overlay_grid.as_ref(),
                power_states: &sim.power_states,
            }),
            None,
        )
        .object()
    };
    assert_eq!(acquire(&sim, gi), Some(tank), "the control");
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(acquire(&sim, gi), None, "a GI passes over it");
    assert_eq!(
        acquire(&sim, second),
        Some(tank),
        "a Temporal scanner does not"
    );
}

#[test]
fn stop_retains_the_legionnaires_victim_until_attack_dispatch() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(23, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);

    let owner = sim.interner.intern("Americans");
    let step = |sim: &mut Simulation| {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    };
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: cleg,
            target_id: tank,
        },
    ));
    for _ in 0..200 {
        step(&mut sim);
        if head_of(&sim, tank).is_some() {
            break;
        }
    }
    assert_eq!(head_of(&sim, tank), Some(cleg));
    let dispatch = entity(&sim, cleg).mission.dispatch_timer();
    let pending = dispatch
        .remaining_if_pending(sim.session.binary_frame())
        .expect("the first shot precedes the next Attack dispatch");
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Russians",
            &Command::Stop { entity_id: cleg },
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ))
        .is_ok()
    );
    assert!(entity(&sim, cleg).attack_target.target().is_none());
    assert_eq!(
        entity(&sim, cleg).mission.current().known(),
        Some(MissionType::Attack)
    );
    assert_eq!(entity(&sim, cleg).mission.dispatch_timer(), dispatch);
    assert_eq!(
        head_of(&sim, tank),
        Some(cleg),
        "Event6 does not release the beam"
    );
    for _ in 0..pending {
        assert!(!dispatch.due(sim.session.binary_frame()));
        step(&mut sim);
        assert_eq!(
            head_of(&sim, tank),
            Some(cleg),
            "retained until due dispatch"
        );
    }
    assert!(dispatch.due(sim.session.binary_frame()));
    step(&mut sim);
    assert_eq!(head_of(&sim, tank), None, "released");
    assert!(!entity(&sim, cleg).temporal.is_warping_someone());
}

#[test]
fn a_released_mover_does_not_resume_its_order() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(24, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 4, 16);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 4, 26);
    let owner = sim.interner.intern("Americans");
    let step = |sim: &mut Simulation| {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    };
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: tank,
            target_rx: 28,
            target_ry: 16,
        },
    ));
    for _ in 0..40 {
        step(&mut sim);
    }
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(entity(&sim, tank)),
        Some(true),
        "under way"
    );
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    for _ in 0..10 {
        step(&mut sim);
    }
    assert_eq!(
        entity(&sim, tank).navigation.nav_com(),
        None,
        "the order ends"
    );
    let frozen_at = entity(&sim, tank).position.rx();
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    for _ in 0..150 {
        step(&mut sim);
    }
    let tank_entity = entity(&sim, tank);
    assert!(
        crate::sim::movement::motion_query::is_moving(&tank_entity) != Some(true),
        "no order resumed"
    );
    assert!(
        tank_entity.position.rx() <= frozen_at + 1,
        "it finishes at most its current track: {} from {frozen_at}",
        tank_entity.position.rx()
    );
}

#[test]
fn a_warped_foot_without_a_navcom_skips_the_null_setter() {
    use crate::sim::components::NavTargetRef;
    let rules = rules();
    let (mut sim, _grid) = arena(10, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    {
        let tank = sim.substrate.entities.get_mut(tank).unwrap();
        assert!(tank.navigation.nav_com().is_none());
        tank.navigation
            .push_nav_queue_for_test(NavTargetRef::cell(9, 16));
        tank.seldom.setter_force_reassign.set_for_test(true);
    }
    assert!(
        sim.temporal_ai_prologue(
            tank,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
            &mut false,
        ),
        "frozen"
    );
    let tank = entity(&sim, tank);
    assert!(
        tank.seldom.setter_force_reassign.is_raised(),
        "no setter call"
    );
    assert_eq!(tank.navigation.nav_queue(), vec![NavTargetRef::cell(9, 16)]);
}

#[test]
fn a_warped_infantryman_without_a_navcom_keeps_his_walk_destination() {
    use crate::sim::components::DriveCoord;
    let rules = rules();
    let (mut sim, _grid) = arena(10, &rules);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    sim.temporal_initiate_warp(
        cleg,
        Some(gi),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let destination = DriveCoord::cell(14, 10, 0);
    {
        let gi = sim.substrate.entities.get_mut(gi).unwrap();
        assert!(gi.navigation.nav_com().is_none());
        gi.locomotor
            .as_mut()
            .unwrap()
            .set_walk_destination(Some(destination));
    }
    assert!(
        sim.temporal_ai_prologue(
            gi,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
            &mut false,
        ),
        "frozen"
    );
    let gi = entity(&sim, gi);
    assert_eq!(
        gi.locomotor.as_ref().unwrap().walk_destination(),
        Some(destination)
    );
}

#[test]
fn a_warped_building_cannot_be_captured() {
    let text = format!(
        "{}\n[ENGINEER]\nEngineer=yes\nStrength=75\nSpeed=4\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n",
        RULES
            .replace("3=E1\n", "3=E1\n4=ENGINEER\n")
            .replace("[GAPOWR]\n", "[GAPOWR]\nCapturable=yes\n")
    );
    let rules = rules_from(&text, ART);
    let (mut sim, _) = arena(25, &rules);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 16, 16);
    let engineer = spawn(&mut sim, &rules, "ENGINEER", "Russians", 15, 16);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    sim.substrate
        .entities
        .get_mut(plant)
        .unwrap()
        .health
        .set_for_test(100);
    let americans = sim.interner.get("Americans").unwrap();
    let russians = sim.interner.get("Russians").unwrap();

    let enter = |sim: &mut Simulation| {
        assert!(sim.apply_command(
            "Russians",
            &crate::sim::command::Command::CaptureBuilding {
                engineer_id: engineer,
                target_building_id: plant,
            },
            Some(&rules),
        ));
        sim.substrate
            .mission_assign_exact(
                engineer,
                MissionId::from_known(MissionType::Capture),
                sim.session.binary_frame(),
            )
            .unwrap();
        assert_eq!(
            entity(sim, engineer).navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::object(plant)),
        );

        assert_eq!(
            crate::rules::infantry_sequence::scatter_allowed_by_doing(
                entity(sim, engineer)
                    .mission_leaf
                    .as_infantry()
                    .unwrap()
                    .doing(),
            ),
            Some(true),
        );
        let head = entity(sim, engineer)
            .locomotor
            .as_ref()
            .unwrap()
            .walk_destination()
            .expect("Capture command installed its native building coordinate");
        run_walk_boundary(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            engineer,
            head,
            &rules,
            None,
        );
        sim.substrate
            .entities
            .get_mut(engineer)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(head));
        assert!(
            !sim.run_completed_walk_step(
                engineer,
                head,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            )
            .expect("ordinary capture arrival must finish")
        );
    };
    sim.temporal_initiate_warp(
        cleg,
        Some(plant),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    enter(&mut sim);
    assert_eq!(entity(&sim, plant).owner(), americans, "turned away");
    assert!(!erased(&sim, engineer), "refusal keeps the Engineer alive");
    assert!(
        matches!(
            entity(&sim, engineer).navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::Cell { .. })
        ),
        "refusal clears the building destination and scatters away"
    );
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    enter(&mut sim);
    assert_eq!(entity(&sim, plant).owner(), russians, "captured once free");
    assert!(
        erased(&sim, engineer),
        "capture consumes the Engineer at entry"
    );
}

#[test]
fn a_warped_transport_admits_no_one() {
    let rules = rules();
    let mut sim = sim(26);
    let fortress = spawn(&mut sim, &rules, "BFRT", "Americans", 12, 12);
    let reactor = spawn(&mut sim, &rules, "YAPOWR", "Americans", 16, 16);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let cleg2 = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    for carrier in [fortress, reactor] {
        let entity = sim.substrate.entities.get_mut(carrier).unwrap();
        if entity.passenger_role().cargo().is_none() {
            entity.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(
                crate::sim::passenger::PassengerCargo::new(5, 0.0),
            ));
        }
    }
    let admits = |sim: &Simulation, carrier: u64| {
        crate::sim::passenger::can_enter_transport(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            &rules,
            gi,
            carrier,
        )
    };
    assert!(admits(&sim, fortress));
    assert!(admits(&sim, reactor));
    sim.temporal_initiate_warp(
        cleg,
        Some(fortress),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_initiate_warp(
        cleg2,
        Some(reactor),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(!admits(&sim, fortress), "a warped Unit transport");
    assert!(!admits(&sim, reactor), "a warped absorber");
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg2,
        rules.ares_form(),
    );
    assert!(admits(&sim, fortress));
    assert!(admits(&sim, reactor));
}

#[derive(serde::Deserialize)]
struct NativeWarpCase {
    input: serde_json::Value,
    attackers: Vec<NativeNode>,
    events: Vec<serde_json::Value>,
    target_head: String,
    target_warped: u8,
    other_head: Option<String>,
    other_warped: Option<u8>,
}

fn arena(seed: u64, rules: &RuleSet) -> (Simulation, crate::sim::pathfinding::PathGrid) {
    let mut sim = sim(seed);

    for owner in sim.houses.order().to_vec() {
        for name in &rules.super_weapon_order {
            let id = sim.interner.intern(name);
            sim.super_weapons
                .map_mut_for_test()
                .entry(owner)
                .or_default()
                .insert(
                    id,
                    crate::sim::superweapon::SuperWeaponInstance::new(
                        id,
                        owner,
                        sim.session.binary_frame() as i32,
                    ),
                );
        }
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

#[test]
fn a_landing_aircraft_is_not_warped() {
    let rules = rules();
    let (mut sim, _) = arena(12, &rules);
    let plane = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    for (height, warped) in [(100, rules.ares()), (0, true)] {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.set_category_for_test(EntityCategory::Aircraft);
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Fly,
            ),
        );
        entity.position.set_exact_z_leptons_for_test(Some(height));
        sim.temporal_detonation(
            cleg,
            TemporalShotTarget::Object(plane),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            head_of(&sim, plane) == Some(cleg),
            warped,
            "height {height}"
        );
    }
}

#[test]
fn ares_health_factor_shortens_a_damaged_targets_warp() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let warp = |extra: &str| {
        let text = RULES.replace("Temporal=yes\n", &format!("Temporal=yes\n{extra}"));
        let rules = rules_from(&text, ART);
        let mut sim = sim(9);
        let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .health
            .set_for_test(100);
        sim.temporal_initiate_warp(
            cleg,
            Some(tank),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        link(&sim, cleg).warp_remaining
    };
    assert_eq!(warp(""), 4000);
    assert_eq!(warp("Temporal.HealthFactor=0.5\n"), 2500);
}

#[test]
fn ares_an_unwarpable_veteran_is_not_warped() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules_from(
        &RULES.replace(
            "[HTNK]\nStrength=400\n",
            "[HTNK]\nStrength=400\nVeteranAbilities=UNWARPABLE\n",
        ),
        ART,
    );
    let mut sim = sim(4);
    let veteran = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let rookie = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 14);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    sim.substrate
        .entities
        .get_mut(veteran)
        .unwrap()
        .veterancy
        .set_raw_for_test(crate::util::native_x87::NativeF32Bits::from_bits(
            1.0f32.to_bits(),
        ));
    for target in [veteran, rookie] {
        sim.temporal_initiate_warp(
            cleg,
            Some(target),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    assert_eq!(head_of(&sim, veteran), None);
    assert_eq!(head_of(&sim, rookie), Some(cleg));
}

#[test]
fn ares_temporal_update_frees_the_targets_radar_jammer() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules_from(
        &RULES.replace("[HTNK]\n", "[HTNK]\nRadarJamRadius=5\n"),
        ART,
    );
    let mut sim = sim(7);
    let target = spawn(&mut sim, &rules, "HTNK", "Russians", 20, 20);
    let attacker = spawn(&mut sim, &rules, "CLEG", "Americans", 22, 20);
    update_ares_radar_jammer(
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        &mut sim.power_states,
        sim.session.binary_frame(),
        target,
        &rules,
    );
    assert!(!entity(&sim, target).seldom.ares.radar_jam.is_default());
    chain(&mut sim, &rules, target, &[attacker], 1_000_000);
    sim.temporal_update_head(
        attacker,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(entity(&sim, target).seldom.ares.radar_jam.is_default());
}

#[test]
fn an_untouched_tank_costs_the_prologue_one_lookup() {
    let rules = rules();
    let mut sim = sim(1);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let before = sim.substrate.entities.lookups().0;
    assert!(!sim.temporal_ai_prologue(
        tank,
        &rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
        &mut false,
    ));
    assert_eq!(sim.substrate.entities.lookups().0 - before, 1);
}
