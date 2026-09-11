use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
#[cfg(all(test, tests_sim_h_o))]
use crate::sim::entity_store::EntityStore;
use crate::sim::game_options::GameOptions;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
#[cfg(all(test, tests_sim_h_o))]
use crate::sim::world::FrameChannel;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

pub const EVA_INSUFFICIENT_FUNDS: &str = "EVA_InsufficientFunds";

pub const EVA_LOW_POWER: &str = "EVA_LowPower";

pub const EVA_SILOS_NEEDED: &str = "EVA_SilosNeeded";

const FUNDS_NAG_CREDITS: i32 = 100;

const FRAMES_PER_MINUTE: f64 = 900.0;

pub fn speak_delay_frames(rules: &RuleSet, options: &GameOptions) -> i32 {
    let frames = (rules.general.speak_delay_minutes * FRAMES_PER_MINUTE) as i32;
    options.speed_normalize(frames)
}

fn owns_construction_yard(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let entries = if rules.ares_form() {
        rules.build_const_types().len()
    } else {
        3
    };
    rules.build_const_types().iter().take(entries).any(|name| {
        interner.get(name).is_some_and(|type_id| {
            house
                .tracking()
                .active_count(EntityCategory::Structure, type_id)
                > 0
        })
    })
}

pub(crate) fn update_house_eva(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    let ares = rules.ares_form();
    let now = sim.session.binary_frame() as i32;
    let delay = speak_delay_frames(rules, sim.session.game_options());
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    if !house.is_controlled_by_human(sim.session.rule_policy()) {
        return;
    }
    let available = house.economy().available_money();
    let factories = house.tracking().funds_nag_factories();

    let capacity = house.tracking().storage_capacity();
    let free = house.available_storage();
    let mut timer = *house.eva_funds_timer();
    let mut guard = house.eva_low_power_guard();

    if timer.expired(now) && available < FUNDS_NAG_CREDITS && factories > 0 {
        sim.sound_events.emit(SimSoundEvent::HouseEva {
            owner,
            event: EVA_INSUFFICIENT_FUNDS,
        });
        timer.start(now, delay);
    }

    if timer.expired(now) && free < 30 && capacity > 50 {
        if ares {
            sim.sound_events.emit(SimSoundEvent::HouseEva {
                owner,
                event: EVA_SILOS_NEEDED,
            });
        }
        timer.start(now, delay);
    }

    let short = sim
        .power_states
        .get(&owner)
        .is_some_and(|power| power.low_power());

    if ares && short {
        sim.ares_set_firestorm_state(
            owner,
            false,
            rules,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default(),
        );
    }
    if !short {
        guard = false;
    } else if owns_construction_yard(&sim.interner, &sim.houses, rules, owner) && !guard {
        sim.sound_events.emit(SimSoundEvent::HouseEva {
            owner,
            event: EVA_LOW_POWER,
        });
        guard = true;
    }

    if let Some(house) = sim.houses.get_mut(&owner) {
        house.retain_eva_nag_state(timer, guard);
    }
}

#[cfg(any(test, feature = "test-support"))]
fn tick_house_eva(sim: &mut Simulation, rules: &RuleSet) {
    for owner in sim.houses.order().to_vec() {
        update_house_eva(sim, rules, owner);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::house_tracking::FactorySlot;
    use crate::sim::timer::CdTimer;

    fn rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(
            "[General]\nSpeakDelayIsInAudioVisual=yes\n\n\
             [AudioVisual]\nSpeakDelay=2\n\n\
             [AI]\nBuildConst=GACNST,NACNST\nBuildPower=GAPOWR\n\n\
             [BuildingTypes]\n0=GAPOWR\n1=GAPILE\n2=GAREFN\n3=GASILO\n4=GACNST\n5=NACNST\n\
             6=GAYARD\n7=GAAIRC\n\n\
             [GAPOWR]\nStrength=750\nPower=200\n\n\
             [GAPILE]\nStrength=500\nPower=-10\nFactory=InfantryType\n\n\
             [GAREFN]\nStrength=900\nPower=-50\nStorage=2000\n\n\
             [GASILO]\nStrength=300\nStorage=2000\n\n\
             [GACNST]\nStrength=1000\nFactory=BuildingType\n\n\
             [NACNST]\nStrength=1000\nFactory=BuildingType\n\n\
             [GAYARD]\nStrength=1000\nFactory=UnitType\nNaval=yes\n\n\
             [GAAIRC]\nStrength=1000\nFactory=AircraftType\n",
        ))
        .expect("rules parse")
    }

    fn structure(sim: &mut Simulation, rules: &RuleSet, type_id: &str, cx: u16) -> u64 {
        sim.spawn_object(type_id, "Americans", cx, 5, 0, rules)
            .expect("building placed")
    }

    fn set_health(entities: &mut EntityStore, id: u64, health: i32) {
        entities.get_mut(id).unwrap().health.set_for_test(health);
    }

    fn sim_with_house(credits: i32, human: bool) -> (Simulation, InternedId) {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), human, credits, 10));
        (sim, owner)
    }

    fn house_lines(sounds: &mut FrameChannel<SimSoundEvent>) -> Vec<&'static str> {
        sounds
            .take_for_test()
            .into_iter()
            .filter_map(|event| match event {
                SimSoundEvent::HouseEva { event, .. } => Some(event),
                _ => None,
            })
            .collect()
    }

    fn run_frames(sim: &mut Simulation, rules: &RuleSet, frames: u32) -> Vec<(u32, &'static str)> {
        let mut lines = Vec::with_capacity(frames as usize);
        for _ in 0..frames {
            crate::sim::power_system::tick_power_states(
                &mut sim.power_states,
                &mut sim.substrate.entities,
                rules,
                &sim.interner,
                sim.session.binary_frame(),
            );
            tick_house_eva(sim, rules);
            let frame = sim.session.binary_frame();
            for line in house_lines(&mut sim.sound_events) {
                lines.push((frame, line));
            }
            let session = &mut *sim.session;
            session.set_binary_frame_for_test(session.binary_frame() + 1);
        }
        lines
    }

    #[test]
    fn speak_delay_frames_follows_the_native_speed_normaliser() {
        let rules = rules();
        let mut options = GameOptions::default();
        assert_eq!(options.game_speed, 1);
        assert_eq!(speak_delay_frames(&rules, &options), 7200);
        options.game_speed = 4;
        assert_eq!(speak_delay_frames(&rules, &options), 2880);
        options.game_speed = 0;
        assert_eq!(speak_delay_frames(&rules, &options), 14400);
        options.game_speed = 7;
        assert_eq!(speak_delay_frames(&rules, &options), 1800);
    }

    #[test]
    fn funds_nag_repeats_every_speak_delay_while_broke_with_a_factory() {
        let rules = rules();
        let (mut sim, owner) = sim_with_house(50, true);
        sim.session.game_options_mut_for_test().game_speed = 4;
        structure(&mut sim, &rules, "GAPILE", 3);
        let lines = run_frames(&mut sim, &rules, 2880 * 2 + 2);
        let nags: Vec<u32> = lines
            .iter()
            .filter(|(_, line)| *line == EVA_INSUFFICIENT_FUNDS)
            .map(|(frame, _)| *frame)
            .collect();

        assert_eq!(nags, vec![1, 1 + 2880, 1 + 2880 * 2]);
        assert_eq!(
            *sim.houses[&owner].eva_funds_timer(),
            CdTimer::started(1 + 2880 * 2, 2880)
        );
    }

    #[test]
    fn funds_nag_is_silent_at_one_hundred_credits_or_without_a_factory() {
        let rules = rules();

        let (mut sim, _) = sim_with_house(100, true);
        structure(&mut sim, &rules, "GAPILE", 3);
        assert!(run_frames(&mut sim, &rules, 40).is_empty());

        let (mut sim, _) = sim_with_house(0, true);
        structure(&mut sim, &rules, "GAREFN", 3);
        assert!(run_frames(&mut sim, &rules, 40).is_empty());

        let (mut sim, _) = sim_with_house(0, true);
        structure(&mut sim, &rules, "GAAIRC", 3);
        assert!(run_frames(&mut sim, &rules, 40).is_empty());

        let (mut sim, _) = sim_with_house(0, false);
        structure(&mut sim, &rules, "GAPILE", 3);
        assert!(run_frames(&mut sim, &rules, 40).is_empty());
    }

    #[test]
    fn factory_counters_follow_placement_capture_and_death() {
        let rules = rules();
        let (mut sim, owner) = sim_with_house(0, true);
        let soviet = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(soviet, 1, Some(soviet), false, 0, 10));
        let barracks = structure(&mut sim, &rules, "GAPILE", 3);
        structure(&mut sim, &rules, "GAPILE", 4);
        let yard = structure(&mut sim, &rules, "GAYARD", 6);
        structure(&mut sim, &rules, "GAAIRC", 8);
        structure(&mut sim, &rules, "GAREFN", 10);
        let counts = |sim: &Simulation, house| {
            let tracking = sim.houses[&house].tracking();
            [
                FactorySlot::Aircraft,
                FactorySlot::Infantry,
                FactorySlot::Vehicle,
                FactorySlot::Building,
                FactorySlot::Naval,
            ]
            .map(|slot| tracking.factory_count(slot))
        };
        assert_eq!(counts(&sim, owner), [1, 2, 0, 0, 1]);
        assert_eq!(sim.houses[&owner].tracking().funds_nag_factories(), 3);

        sim.change_owner_with_rules(
            barracks,
            soviet,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(counts(&sim, owner), [1, 1, 0, 0, 1]);
        assert_eq!(counts(&sim, soviet), [0, 1, 0, 0, 0]);

        sim.uninit_with_rules(barracks, &rules);
        assert_eq!(counts(&sim, soviet), [0; 5]);
        assert_eq!(counts(&sim, owner), [1, 1, 0, 0, 1]);

        sim.techno_limbo_with_rules(yard, &rules);
        sim.techno_limbo_with_rules(yard, &rules);
        assert_eq!(counts(&sim, owner), [1, 1, 0, 0, 0]);
        sim.change_owner_with_rules(
            yard,
            soviet,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(counts(&sim, owner), [1, 1, 0, 0, -1]);
        assert_eq!(counts(&sim, soviet), [0, 0, 0, 0, 1]);
    }

    #[test]
    fn low_power_is_silent_without_a_construction_yard() {
        let rules = rules();
        let (mut sim, owner) = sim_with_house(5_000, true);
        let plant = structure(&mut sim, &rules, "GAPOWR", 3);
        structure(&mut sim, &rules, "GAPILE", 4);
        structure(&mut sim, &rules, "GAREFN", 6);
        set_health(&mut sim.substrate.entities, plant, 1);
        let lines = run_frames(&mut sim, &rules, 10);
        assert!(lines.is_empty(), "{lines:?}");
        assert!(sim.power_states[&owner].is_low_power());
        assert!(!sim.houses[&owner].eva_low_power_guard());
    }

    #[test]
    fn low_power_announces_once_per_shortfall_with_a_construction_yard() {
        let rules = rules();
        let (mut sim, owner) = sim_with_house(5_000, true);
        structure(&mut sim, &rules, "NACNST", 3);
        let plant = structure(&mut sim, &rules, "GAPOWR", 6);
        structure(&mut sim, &rules, "GAPILE", 7);

        assert!(run_frames(&mut sim, &rules, 3).is_empty());

        set_health(&mut sim.substrate.entities, plant, 1);
        let lines = run_frames(&mut sim, &rules, 5);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].1, EVA_LOW_POWER);
        assert!(sim.houses[&owner].eva_low_power_guard());

        set_health(&mut sim.substrate.entities, plant, 750);
        assert!(run_frames(&mut sim, &rules, 2).is_empty());
        assert!(!sim.houses[&owner].eva_low_power_guard());

        set_health(&mut sim.substrate.entities, plant, 1);
        let lines = run_frames(&mut sim, &rules, 5);
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn low_power_guard_survives_the_no_yard_exit() {
        let rules = rules();
        let (mut sim, owner) = sim_with_house(5_000, true);
        let yard = structure(&mut sim, &rules, "GACNST", 3);
        let plant = structure(&mut sim, &rules, "GAPOWR", 6);
        structure(&mut sim, &rules, "GAPILE", 7);
        set_health(&mut sim.substrate.entities, plant, 1);
        assert_eq!(run_frames(&mut sim, &rules, 2).len(), 1);
        sim.uninit_with_rules(yard, &rules);
        assert!(run_frames(&mut sim, &rules, 2).is_empty());
        assert!(sim.houses[&owner].eva_low_power_guard());
        structure(&mut sim, &rules, "GACNST", 9);
        assert!(run_frames(&mut sim, &rules, 2).is_empty());
    }

    #[test]
    fn ares_silo_nag_speaks_when_storage_is_nearly_full() {
        use crate::util::native_x87::NativeF32Bits;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules();
        let (mut sim, owner) = sim_with_house(5_000, true);
        structure(&mut sim, &rules, "GASILO", 3);
        let give = |sim: &mut Simulation, units: f32| {
            crate::sim::ares_tiberium_storage::give_tiberium(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &mut sim.houses,
                owner,
                NativeF32Bits::from_bits(units.to_bits()),
                0,
                &rules,
            );
        };
        give(&mut sim, 1960.0);
        assert!(run_frames(&mut sim, &rules, 3).is_empty());
        give(&mut sim, 20.0);
        assert_eq!(run_frames(&mut sim, &rules, 2), vec![(3, EVA_SILOS_NEEDED)]);
        assert_eq!(
            *sim.houses[&owner].eva_funds_timer(),
            CdTimer::started(3, speak_delay_frames(&rules, sim.session.game_options()))
        );
    }
}
