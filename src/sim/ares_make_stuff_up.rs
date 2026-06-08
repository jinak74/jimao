use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresMadeUpRules {

    veteran_ratio: i32,

    build_speed: i32,

    buildup_time: i32,

    refund_percent: i32,

    growth_rate_divisor: i32,

    stray_cells: i32,

    flight_level: i32,

    fall_rates_flipped: bool,

    crews: [Option<String>; 3],

    hover_height: i32,

    wind_direction: i32,

    maximum_queued_objects: i32,

    max_waypoint_path_length: i32,

    cruise_height: i32,

    colors: [i32; 4],

    pose_dir: i32,

    deploy_dir: i32,

    gravity: i32,

    ivan_timed_delay: i32,

    player_flags: [bool; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
pub(crate) enum MadeUpCrew {
    Allied,
    Soviet,
    Third,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
pub(crate) enum MadeUpPlayerFlag {
    AutoCrush,
    ReturnFire,
    Scatter,
}

const CREW_IDS: [&str; 3] = ["JOSH", "CAML", "COW"];

#[cfg(test)]
fn hundredths(draw: i32) -> f64 {
    f64::from(draw) / 100.0
}

#[cfg(test)]
impl AresMadeUpRules {
    pub(crate) fn veteran_ratio(&self) -> f64 {
        hundredths(self.veteran_ratio)
    }
    pub(crate) fn stray(&self) -> i32 {
        self.stray_cells << 8
    }
    pub(crate) fn flight_level(&self) -> i32 {
        self.flight_level
    }

    pub(crate) fn crew<'a>(
        &'a self,
        crew: MadeUpCrew,
        authored: Option<&'a str>,
    ) -> Option<&'a str> {
        self.crews[crew as usize].as_deref().or(authored)
    }
    pub(crate) fn deploy_dir(&self) -> i32 {
        self.deploy_dir
    }
    pub(crate) fn gravity(&self, authored: i32) -> i32 {
        authored.wrapping_add(self.gravity)
    }
    pub(crate) fn player_flag(&self, flag: MadeUpPlayerFlag) -> bool {
        self.player_flags[flag as usize]
    }
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn ares_made_up_rules(&self) -> Option<&AresMadeUpRules> {
        self.ares_made_up_rules.as_ref()
    }
}

pub(crate) fn ares_make_stuff_up_rules(
    ares_made_up_rules_slot: &mut Option<crate::sim::ares_make_stuff_up::AresMadeUpRules>,
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
) {
    if !rules.ares_general().can_make_stuff_up() {
        return;
    }
    let rng = &mut *scenario_rng;
    let mut draw = |low: i32, high: i32| rng.next_range_i32_inclusive(low, high);
    let veteran_ratio = draw(1, 500);
    let build_speed = draw(1, 350);
    let buildup_time = draw(1, 50);
    let refund_percent = draw(1, 900);
    let growth_rate_divisor = draw(1, 5);
    let stray_cells = draw(1, 5);
    let flight_level = draw(900, 2500);
    let fall_rates_flipped = draw(1, 10) == 3;

    let found = CREW_IDS.map(|id| {
        rules
            .infantry_ids
            .iter()
            .find(|name| name.eq_ignore_ascii_case(id))
            .cloned()
    });
    let crews = found.map(|id| id.filter(|_| draw(0, 4) == 0));
    let hover_height = draw(-30, 30);
    let wind_direction = draw(0, 7);
    let maximum_queued_objects = draw(-5, 5);
    let max_waypoint_path_length = draw(-5, 5);
    let cruise_height = draw(-200, 200);
    let colors = [(); 4].map(|()| draw(-1, 1));
    let pose_dir = draw(0, 255);
    let deploy_dir = draw(0, 255);
    let gravity = draw(-2, 2);
    let ivan_timed_delay = draw(-150, 150);
    let player_flags = [(); 3].map(|()| draw(0, 2) == 0);

    for high in (43..=52).rev() {
        draw(0, high);
    }
    *ares_made_up_rules_slot = Some(AresMadeUpRules {
        veteran_ratio,
        build_speed,
        buildup_time,
        refund_percent,
        growth_rate_divisor,
        stray_cells,
        flight_level,
        fall_rates_flipped,
        crews,
        hover_height,
        wind_direction,
        maximum_queued_objects,
        max_waypoint_path_length,
        cruise_height,
        colors,
        pose_dir,
        deploy_dir,
        gravity,
        ivan_timed_delay,
        player_flags,
    });
}

pub(crate) fn ares_make_stuff_up_logic(
    entities: &mut EntityStore,
    anims: &mut AnimStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
) {
    if !rules.ares_general().can_make_stuff_up() || binary_frame % 90 != 0 {
        return;
    }
    for index in 0..entities.infantry_registry_len() {
        let Some(id) = entities.infantry_registry_at(index) else {
            continue;
        };
        let Some(entity) = entities.get(id) else {
            continue;
        };
        if entity.category() != EntityCategory::Infantry {
            continue;
        }
        if !entity.is_falling_down() {
            let roll = rng.next_range_i32_inclusive(0, 99);
            let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                continue;
            };
            let entity = entities.get_mut(id).expect("same infantry row");
            if roll < 8 {
                crate::sim::infantry::apply_panic_force(object, entity);
            } else if roll < 12 {
                crate::sim::infantry::apply_unpanic_force(object, entity);
            }
        } else if let Some(canopy) = entity.parachute_animation() {
            if crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 415 {
                if let Some(anim) = anims.get_mut(canopy) {
                    anim.end_loops();
                }
                if let Some(entity) = entities.get_mut(id) {
                    entity.drop_parachute_as_bomb();
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn rules(general: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\n{general}\n[InfantryTypes]\n0=E1\n1=JOSH\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\n\
             Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Infantry\n\
             [JOSH]\nStrength=50\nArmor=none\nSpeed=4\n"
        ));
        let layers = crate::rules::native_processing::RulesLayerStack::new(ini);
        let processed = layers
            .process_with_fixed_art(&IniFile::from_str(""))
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    }

    #[test]
    fn ares_make_stuff_up_draws_in_dll_order_and_saves_the_values() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules("CanMakeStuffUp=yes");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let mut replay = sim.scenario_rng.clone();
        ares_make_stuff_up_rules(&mut sim.ares_made_up_rules, &mut sim.scenario_rng, &rules);
        let mut ranges = vec![
            (1, 500),
            (1, 350),
            (1, 50),
            (1, 900),
            (1, 5),
            (1, 5),
            (900, 2500),
            (1, 10),
            (0, 4),
            (-30, 30),
            (0, 7),
            (-5, 5),
            (-5, 5),
            (-200, 200),
            (-1, 1),
            (-1, 1),
            (-1, 1),
            (-1, 1),
            (0, 255),
            (0, 255),
            (-2, 2),
            (-150, 150),
            (0, 2),
            (0, 2),
            (0, 2),
        ];
        ranges.extend((43..=52).rev().map(|high| (0, high)));
        let draws: Vec<i32> = ranges
            .iter()
            .map(|&(low, high)| replay.next_range_i32_inclusive(low, high))
            .collect();
        assert_eq!(sim.scenario_rng.logical_state(), replay.logical_state());
        let made_up = sim.ares_made_up_rules().unwrap().clone();
        assert_eq!(made_up.veteran_ratio(), f64::from(draws[0]) / 100.0);
        assert_eq!(made_up.stray(), draws[5] << 8);
        assert_eq!(made_up.flight_level(), draws[6]);
        assert_eq!(
            made_up.crew(MadeUpCrew::Allied, None),
            (draws[8] == 0).then_some("JOSH")
        );
        assert_eq!(made_up.crew(MadeUpCrew::Soviet, Some("E1")), Some("E1"));
        assert_eq!(made_up.deploy_dir(), draws[19]);
        assert_eq!(made_up.gravity(6), 6 + draws[20]);
        assert_eq!(
            made_up.player_flag(MadeUpPlayerFlag::Scatter),
            draws[24] == 0
        );
        let hashed = sim.state_hash();
        let saved = sim.ares_made_up_rules.take();
        assert_ne!(sim.state_hash(), hashed, "the written values are hashed");
        *sim.ares_made_up_rules = saved;
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "STUFF", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        assert_eq!(restored.ares_made_up_rules(), Some(&made_up));

        let mut off = Simulation::new();
        let before = off.scenario_rng.logical_state();
        ares_make_stuff_up_rules(
            &mut off.ares_made_up_rules,
            &mut off.scenario_rng,
            &self::rules(""),
        );
        assert_eq!(off.scenario_rng.logical_state(), before);
        assert!(off.ares_made_up_rules().is_none());
    }

    #[test]
    fn ares_make_stuff_up_rolls_each_infantryman_every_ninety_frames() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules("CanMakeStuffUp=yes");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let soldiers: Vec<u64> = (0..3)
            .map(|i| {
                sim.spawn_object("E1", "Americans", 10 + i, 10, 0, &rules)
                    .unwrap()
            })
            .collect();
        sim.session.set_binary_frame_for_test(91);
        let before = sim.scenario_rng.logical_state();
        ares_make_stuff_up_logic(
            &mut sim.substrate.entities,
            &mut sim.substrate.anims,
            &sim.interner,
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
        );
        assert_eq!(sim.scenario_rng.logical_state(), before);

        sim.session.set_binary_frame_for_test(180);
        let mut replay = sim.scenario_rng.clone();

        let rolls: Vec<(u64, i32)> = (0..sim.substrate.entities.infantry_registry_len())
            .filter_map(|index| sim.substrate.entities.infantry_registry_at(index))
            .map(|id| (id, replay.next_range_i32_inclusive(0, 99)))
            .collect();
        ares_make_stuff_up_logic(
            &mut sim.substrate.entities,
            &mut sim.substrate.anims,
            &sim.interner,
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
        );
        for (id, roll) in rolls {
            if !soldiers.contains(&id) {
                continue;
            }
            let fear = sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .infantry
                .as_ref()
                .unwrap()
                .fear_level();
            assert_eq!(fear == 300, roll < 8, "roll {roll}");
        }
        assert_eq!(sim.scenario_rng.logical_state(), replay.logical_state());
    }
}
