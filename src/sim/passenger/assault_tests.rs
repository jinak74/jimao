use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

pub(crate) struct AssaultScene {
    pub(crate) rules: RuleSet,
    pub(crate) sim: Simulation,
    pub(crate) grid: PathGrid,
    pub(crate) boris: u64,
    pub(crate) bunker: u64,
    pub(crate) occupants: Vec<u64>,
}

pub(crate) fn ordered_assault(extra: &str) -> Option<AssaultScene> {
    let patch = IniFile::from_str(&format!("[BORIS]\nAssaulter=yes\n{extra}"));
    let mut rules = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)?
        .rules
        .with_fresh_serial();
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    let object = rules.object("BORIS").unwrap();
    assert!(object.assaulter && !object.occupier);
    assert_eq!(
        rules.weapon("AKM").unwrap().assault_anim.as_deref(),
        Some("UCBLOOD")
    );

    let mut sim = Simulation::with_seed(41);
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    for (name, human) in [("Americans", true), ("Russians", false)] {
        let id = sim.interner.intern(name);
        let side = rules.country_side_index_raw(name).unwrap();
        sim.houses
            .register(HouseState::new(id, side, Some(id), human, 10_000, 10));
    }
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.resolve_rule_animation_lists(&rules);
    let spawn = |sim: &mut Simulation, kind: &str, owner: &str, rx: u16, ry: u16| {
        sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, &rules)
            .unwrap_or_else(|| panic!("retail {kind} spawns"))
    };
    let bunker = spawn(&mut sim, "NABNKR", "Russians", 14, 10);
    let occupants: Vec<u64> = (0..2)
        .map(|i| spawn(&mut sim, "E2", "Russians", 12, 13 + i))
        .collect();
    for &occupant in &occupants {
        assert!(
            crate::sim::passenger::add_garrison_occupant(
                &mut sim,
                &rules,
                occupant,
                bunker,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap()
        );
    }
    let boris = spawn(&mut sim, "BORIS", "Americans", 11, 10);
    let americans = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::CaptureBuilding {
            engineer_id: boris,
            target_building_id: bunker,
        },
    ));
    Some(AssaultScene {
        rules,
        sim,
        grid,
        boris,
        bunker,
        occupants,
    })
}

impl AssaultScene {

    pub(crate) fn run_until_cleared(&mut self, frames: usize) -> bool {
        for _ in 0..frames {
            let commands = self.sim.take_due_commands();
            self.sim
                .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
            if self.occupant_count() == 0 {
                return true;
            }
        }
        false
    }

    pub(crate) fn occupant_count(&self) -> u32 {
        self.sim
            .substrate
            .entities
            .get(self.bunker)
            .map_or(0, |bunker| {
                bunker.passenger_role().occupants().count() as u32
            })
    }

    pub(crate) fn stats(&self, house: &str) -> (u32, u32) {
        let id = self.sim.interner.get(house).unwrap();
        let stats = self.sim.houses.get(&id).unwrap().stats();
        (stats.kills(), stats.losses())
    }
}

#[test]
fn an_assaulter_kills_the_occupants_of_an_enemy_building() {
    let Some(mut scene) = ordered_assault("") else {
        return;
    };
    assert!(scene.run_until_cleared(300), "Boris clears the bunker");
    let sim = &scene.sim;
    for &occupant in &scene.occupants {
        assert!(
            sim.substrate
                .entities
                .get(occupant)
                .is_none_or(|entity| !entity.lifecycle.object_alive()),
            "occupant {occupant} killed"
        );
    }
    let bunker = sim.substrate.entities.get(scene.bunker).unwrap();
    assert_eq!(sim.interner.resolve(bunker.owner()), "Russians");
    let boris = sim.substrate.entities.get(scene.boris).unwrap();
    assert!(boris.lifecycle.object_alive() && !boris.passenger_role().is_inside_transport());
    assert_eq!(boris.category(), EntityCategory::Infantry);
    let splashes = sim
        .substrate
        .anims
        .iter()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "UCBLOOD")
        .count();
    assert_eq!(splashes, 2);
    let (russians, americans) = if scene.rules.ares_form() {
        ((0, 2), (2, 0))
    } else {
        ((2, 0), (0, 2))
    };
    assert_eq!(scene.stats("Russians"), russians);
    assert_eq!(scene.stats("Americans"), americans);
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_higher_assaulter_level_keeps_the_assaulter_out() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(mut scene) = ordered_assault("[NABNKR]\nAssaulter.Level=1\n") else {
        return;
    };
    assert!(!scene.run_until_cleared(150));
    assert_eq!(scene.occupant_count(), 2);
    let sim = &scene.sim;
    assert!(
        !sim.substrate
            .anims
            .iter()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "UCBLOOD")
    );
}
