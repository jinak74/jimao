use super::chronosphere_tests::{charge_super, click, retail_rules_binding, step, world_with};
use super::lightning_storm::LightningStorm;
use super::psychic_dominator::{PsychicDominatorState, fires_for_test};
use crate::map::lighting::{ParsedLightingProfiles, parse_lighting_profiles};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::LightingEvent;
use crate::sim::light_sources::update_lighting;
use crate::sim::mission::MissionType;
use crate::sim::scenario_session::{
    ScenarioLightProfileUnits, ScenarioLightingProfile, ScenarioLightingState,
};
use crate::sim::timer::CdTimer;
use crate::sim::world::tick_scenario_lighting_transition;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const DOMINATOR: &str = "PsychicDominatorSpecial";
const TARGET: (u16, u16) = (40, 40);

const ORACLE_CELL: (i16, i16) = (33, 44);

const FIRST_ANIM_FRAMES: i32 = 60;
const SECOND_ANIM_FRAMES: i32 = 21;

fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[
        ("PDFXCLD", FIRST_ANIM_FRAMES),
        ("PDFXLOC", SECOND_ANIM_FRAMES),
        ("MINDANIM", 8),
        ("MINDANIMR", 8),
    ])
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn pair(value: &Value) -> (i32, i32) {
    (int(&value[0]), int(&value[1]))
}

fn global_lighting_events(sim: &Simulation) -> usize {
    sim.lighting_sources
        .pending()
        .iter()
        .filter(|event| matches!(event, LightingEvent::Global { .. }))
        .count()
}

fn relight_profiles(sim: &Simulation) -> Vec<ScenarioLightingProfile> {
    sim.lighting_sources
        .pending()
        .iter()
        .filter_map(|event| match event {
            LightingEvent::RelightProfile { cell_profile, .. } => Some(*cell_profile),
            _ => None,
        })
        .collect()
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, at: (u16, u16)) -> u64 {
    sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} stands at {at:?}"))
}

fn owner_name(sim: &Simulation, id: u64) -> &str {
    let owner = sim.substrate.entities.get(id).expect("alive").owner();
    sim.interner.resolve(owner)
}

fn attached_anim(sim: &Simulation, id: u64, kind: &str) -> bool {
    sim.anims().any(|(_, anim)| {
        anim.owner_entity() == Some(id) && sim.interner.resolve(anim.type_id()) == kind
    })
}

fn anim_kind(sim: &Simulation) -> Option<&str> {
    let anim = sim.anim(sim.psychic_dominator.anim()?)?;
    Some(sim.interner.resolve(anim.type_id()))
}

#[test]
fn retail_dominator_rules() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let general = &rules.general;
    assert_eq!(
        (
            general.dominator_warhead.as_str(),
            general.dominator_first_anim.as_str(),
            general.dominator_second_anim.as_str(),
        ),
        ("DominatorWH", "PDFXCLD", "PDFXLOC")
    );
    assert_eq!(
        (
            general.dominator_fire_at_percentage,
            general.dominator_capture_range,
            general.dominator_damage,
        ),
        (20, 1, 1000)
    );
    assert_eq!(
        rules.mind_control.perma_controlled_anim.as_deref(),
        Some("MINDANIMR")
    );
    assert_eq!(
        general.psychic_dominator_activate_sound.as_deref(),
        Some("PsychicDominatorActivate")
    );
    let sw = rules.super_weapon(DOMINATOR).unwrap();
    assert_eq!(sw.kind, SuperWeaponKind::PsychicDominator);
    assert!(!sw.pre_click && !sw.post_click);
}

#[test]
fn retail_dominator_strike_captures_the_block() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", TARGET);
    let conscript = spawn(&mut sim, &rules, "E2", "Russians", (41, 40));
    let far = spawn(&mut sim, &rules, "HTNK", "Russians", (43, 40));
    let curtained = spawn(&mut sim, &rules, "HTNK", "Russians", (40, 41));
    let frame = sim.session.binary_frame();
    crate::sim::superweapon::invulnerability::apply_invulnerability(
        sim.substrate.entities.get_mut(curtained).unwrap(),
        frame,
        10_000,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
    );
    let own = spawn(&mut sim, &rules, "MTNK", "Americans", (39, 40));
    let robot = spawn(&mut sim, &rules, "ROBO", "Russians", (41, 41));
    let squad = [
        spawn(&mut sim, &rules, "E2", "Russians", (40, 39)),
        spawn(&mut sim, &rules, "E2", "Russians", (40, 39)),
    ];

    let dumpster = spawn(&mut sim, &rules, "CAMISC03", "Russians", (39, 39));
    let dumpster_strength = sim
        .substrate
        .entities
        .get(dumpster)
        .unwrap()
        .health
        .current();
    let normal_ambient = sim.session.lighting().normal().ambient_percent;
    let dominator_ambient = sim.session.lighting().dominator().ambient_percent;
    let sw_type = charge_super(&mut sim, americans, DOMINATOR);

    click(&mut sim, &rules, americans, DOMINATOR, TARGET);
    assert_eq!(sim.psychic_dominator.status_number(), 1);
    assert!(!sim.super_weapons[&americans][&sw_type].is_ready);
    let first = sim.psychic_dominator.anim().expect("PDFXCLD");
    let anim = sim.anim(first).unwrap();
    assert_eq!(sim.interner.resolve(anim.type_id()), "PDFXCLD");
    let ground = crate::sim::projectile::cell_ground_coord(
        sim.resolved_terrain.as_ref(),
        TARGET.0,
        TARGET.1,
    );
    let ground = [ground.x, ground.y, ground.z];
    assert_eq!(
        [
            anim.world_coord().x,
            anim.world_coord().y,
            anim.world_coord().z
        ],
        [ground[0], ground[1], ground[2] + 750]
    );
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Dominator
    );
    assert_eq!(sim.session.lighting().target_ambient(), dominator_ambient);
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::RadarEvent { radar } if (radar.rx, radar.ry) == TARGET
    )));

    let mut frames = 0;
    loop {
        let stage = sim.anim(first).map(|anim| anim.runtime().current_frame);
        step(&mut sim, &rules);
        frames += 1;
        if sim.psychic_dominator.status_number() == 3 {
            assert!(stage.is_some_and(|stage| stage >= 12), "{stage:?}");
            break;
        }
        assert!(stage.is_some_and(|stage| stage < 12), "{stage:?}");
        assert!(frames < 200, "no strike");
    }
    assert_eq!(anim_kind(&sim), Some("PDFXLOC"));

    assert_eq!(sim.ion_blasts().collect::<Vec<_>>(), [(ground, 1)]);
    let struck_at = frames;
    for id in [tank, conscript, squad[0], squad[1], own] {
        assert_eq!(owner_name(&sim, id), "Americans");
        let link = &sim.substrate.entities.get(id).unwrap().seldom.mind_control;
        assert!(link.is_mind_controlled() && link.controller().is_none());
        assert!(attached_anim(&sim, id, "MINDANIMR"), "{id} ringed");
    }
    for id in [far, curtained, robot] {
        assert_eq!(owner_name(&sim, id), "Russians");
        assert!(
            !sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .mind_control
                .is_mind_controlled()
        );
    }
    let dumpster_health = sim
        .substrate
        .entities
        .get(dumpster)
        .unwrap()
        .health
        .current();
    assert!(dumpster_health < dumpster_strength);
    assert_eq!(owner_name(&sim, dumpster), "Russians");
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        400
    );

    let mission = sim.substrate.entities.get(tank).unwrap().mission.clone();
    assert_ne!(mission.queued().known(), Some(MissionType::Hunt));

    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "test_map", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("load")
        .sim;
    loaded
        .restore_after_snapshot_load()
        .expect("mind-control links resolve");
    assert_eq!(*loaded.psychic_dominator, *sim.psychic_dominator);

    assert_eq!(loaded.ion_blasts().count(), 0);
    for id in [tank, conscript] {
        let entity = loaded.substrate.entities.get(id).unwrap();
        assert_eq!(
            entity.seldom.mind_control,
            sim.substrate.entities.get(id).unwrap().seldom.mind_control
        );
        assert!(
            entity.seldom.mind_control.is_mind_controlled()
                && entity.seldom.mind_control.controller().is_none()
        );
    }

    charge_super(&mut sim, americans, DOMINATOR);
    click(&mut sim, &rules, americans, DOMINATOR, (20, 20));
    frames += 1;
    assert!(sim.super_weapons[&americans][&sw_type].is_ready);
    assert_eq!(
        sim.psychic_dominator.cell(),
        (TARGET.0 as i16, TARGET.1 as i16)
    );

    let ripple = |sim: &Simulation, frames: i32| {
        let age = frames - struck_at;
        let expected = if age < 79 {
            vec![(ground, age + 1)]
        } else {
            vec![]
        };
        assert_eq!(
            sim.ion_blasts().collect::<Vec<_>>(),
            expected,
            "frame {frames}"
        );
    };
    let mut faded = false;
    while sim.psychic_dominator.status_number() != 0 {
        step(&mut sim, &rules);
        frames += 1;
        ripple(&sim, frames);
        assert!(frames < 400, "the Dominator never ends");
        if sim.psychic_dominator.status_number() == 5 && !faded {
            faded = true;
            assert_eq!(sim.psychic_dominator.cell(), (0, 0));
            assert_eq!(sim.psychic_dominator.anim(), None);
            assert_eq!(
                sim.session.lighting().selected_profile(),
                ScenarioLightingProfile::Normal
            );
            assert_eq!(sim.session.lighting().target_ambient(), normal_ambient);
        }
    }
    assert!(faded);
    while frames - struck_at < 80 {
        step(&mut sim, &rules);
        frames += 1;
        ripple(&sim, frames);
    }
    assert_eq!(sim.session.lighting().current_ambient(), normal_ambient);
    assert_eq!(relight_profiles(&sim), [ScenarioLightingProfile::Normal]);

    assert_eq!(owner_name(&sim, tank), "Americans");
    assert!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .seldom
            .mind_control
            .is_mind_controlled()
    );
}

#[test]
fn retail_computer_dominator_sends_its_captives_hunting() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let russians: InternedId = sim.interner.intern("Russians");
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", TARGET);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", (39, 40));
    let sw_type = charge_super(&mut sim, russians, DOMINATOR);

    assert!(sim.fire_super_weapon(
        &rules,
        russians,
        sw_type,
        TARGET,
        None,
        &mut crate::sim::world::FrameEffects::default(),
        true,
    ));
    let mut frames = 0;
    while sim.psychic_dominator.status_number() != 3 {
        step(&mut sim, &rules);
        frames += 1;
        assert!(frames < 200, "no strike");
    }
    for id in [tank, gi] {
        assert_eq!(owner_name(&sim, id), "Russians");
        let mission = sim.substrate.entities.get(id).unwrap().mission.clone();
        assert!(
            [mission.current().known(), mission.queued().known()]
                .contains(&Some(MissionType::Hunt)),
            "{id}: {mission:?}"
        );
    }
}

#[test]
fn retail_computer_aims_its_dominator_at_the_group() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    let lone = spawn(&mut sim, &rules, "MTNK", "Americans", (20, 20));
    let group = [
        spawn(&mut sim, &rules, "E1", "Americans", (40, 40)),
        spawn(&mut sim, &rules, "E1", "Americans", (41, 40)),
        spawn(&mut sim, &rules, "MTNK", "Americans", (40, 41)),
    ];
    let sw_type = charge_super(&mut sim, russians, DOMINATOR);

    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(sim.psychic_dominator.status_number(), 1);
    assert_eq!(sim.psychic_dominator.owner(), Some(russians));
    let cell = sim.psychic_dominator.cell();
    assert!(
        [(40, 40), (41, 40), (40, 41)].contains(&cell),
        "aimed at {cell:?}"
    );
    assert!(!sim.super_weapons[&russians][&sw_type].is_ready);
    charge_super(&mut sim, russians, DOMINATOR);
    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.super_weapons[&russians][&sw_type].is_ready);
    assert_eq!(sim.psychic_dominator.cell(), cell);

    let mut frames = 0;
    while sim.psychic_dominator.status_number() != 3 {
        step(&mut sim, &rules);
        frames += 1;
        assert!(frames < 200, "no strike");
    }
    for id in group {
        assert_eq!(owner_name(&sim, id), "Russians");
        let mission = sim.substrate.entities.get(id).unwrap().mission.clone();
        assert!(
            [mission.current().known(), mission.queued().known()]
                .contains(&Some(MissionType::Hunt)),
            "{id}: {mission:?}"
        );
    }
    assert_eq!(owner_name(&sim, lone), "Americans");
}

#[test]
fn retail_dominator_takes_a_captive_from_its_controller() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let yuri_house = sim.interner.intern("YuriCountry");
    sim.houses
        .register(HouseState::new(yuri_house, 2, None, true, 0, 10));
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", (37, 40));
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", TARGET);
    assert!(sim.capture_unit(
        yuri,
        tank,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(owner_name(&sim, tank), "YuriCountry");
    assert!(attached_anim(&sim, tank, "MINDANIM"));
    charge_super(&mut sim, americans, DOMINATOR);
    click(&mut sim, &rules, americans, DOMINATOR, TARGET);
    let mut frames = 0;
    while sim.psychic_dominator.status_number() != 3 {
        step(&mut sim, &rules);
        frames += 1;
        assert!(frames < 200, "no strike");
    }
    assert_eq!(owner_name(&sim, tank), "Americans");
    let link = &sim
        .substrate
        .entities
        .get(tank)
        .unwrap()
        .seldom
        .mind_control;
    assert!(link.is_mind_controlled() && link.controller().is_none());
    let manager = sim
        .substrate
        .entities
        .get(yuri)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert_eq!(manager.victims().count(), 0);
    assert!(!attached_anim(&sim, tank, "MINDANIM"));
    assert!(attached_anim(&sim, tank, "MINDANIMR"));
}

#[test]
fn npatch_dominator_strike_kills_book_to_the_owner() {
    let Some(mut rules) = retail_rules() else {
        return;
    };
    rules.set_npatch_for_test(true);
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    let pillbox = spawn(&mut sim, &rules, "GAPILE", "Americans", TARGET);
    let score_before = sim.houses[&russians].economy().score();
    let killed_before = sim.houses[&russians].stats().buildings_killed();
    *sim.psychic_dominator = PsychicDominatorState::for_test(
        2,
        (TARGET.0 as i16, TARGET.1 as i16),
        Some(russians),
        None,
    );
    let mut frames = 0;
    while sim.psychic_dominator.status_number() != 3 {
        step(&mut sim, &rules);
        frames += 1;
        assert!(frames < 200, "no strike");
    }
    assert!(
        sim.substrate.entities.get(pillbox).is_none(),
        "the pillbox died"
    );
    assert_eq!(
        sim.houses[&russians].stats().buildings_killed(),
        killed_before + 1
    );
    assert!(sim.houses[&russians].economy().score() > score_before);
}
