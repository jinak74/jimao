use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::DebugTools;

fn production<'a>(
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    lab: &GameEntity,
) -> Option<(ObjectCategory, &'a str)> {
    interner
        .object_type(lab.type_ref(), rules)?
        .secret_lab()
        .production_override()
        .or_else(|| {
            lab.secret_lab_fallback()
                .map(|(category, id)| (category, interner.resolve(id)))
        })
}

pub(crate) fn house_grants(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    requested: &ObjectType,
) -> bool {
    house.base_projection().secret_labs().iter().any(|&id| {
        entities
            .get(id)
            .and_then(|lab| production(interner, rules, lab))
            .is_some_and(|(category, name)| {
                category == requested.category && name.eq_ignore_ascii_case(&requested.id)
            })
    })
}

impl Simulation {

    pub(crate) fn assign_secret_lab_production(
        interner: &mut StringInterner,
        scenario_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        rules: &RuleSet,
    ) {
        let labs = substrate.entities.par_select(|_, entity| {
            entity.category() == EntityCategory::Structure
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.secret_lab().enabled())
        });
        let lists = rules.general.secret_lab_choices();
        if labs.is_empty() {
            return;
        }
        let choices: Vec<_> = [
            ObjectCategory::Infantry,
            ObjectCategory::Vehicle,
            ObjectCategory::Building,
        ]
        .into_iter()
        .zip(lists)
        .flat_map(|(category, list)| list.iter().map(move |name| (category, name)))
        .collect();

        if choices.is_empty() {
            return;
        }
        if rules.npatch_fixes() {

            let mut remaining = choices.clone();
            for lab in labs {
                if remaining.is_empty() {
                    remaining = choices.clone();
                }
                let high = (remaining.len() - 1) as u32;
                let drawn = scenario_rng.next_range_u32_inclusive(0, high) as usize;
                let (category, name) = remaining.remove(drawn);
                let id = interner.intern(name);
                substrate
                    .entities
                    .get_mut(lab)
                    .expect("registered lab")
                    .assign_secret_lab_fallback((category, id));
            }
            return;
        }
        let total: usize = choices.len();
        if total < labs.len() {
            return;
        }

        for (index, lab) in labs.into_iter().enumerate() {
            let high =
                u32::try_from(total - index - 1).expect("secret production list fits native count");
            let drawn = scenario_rng.next_range_u32_inclusive(0, high) as usize;
            let (category, name) = choices[drawn];
            let id = interner.intern(name);
            substrate
                .entities
                .get_mut(lab)
                .expect("registered lab")
                .assign_secret_lab_fallback((category, id));
        }
    }
}

pub(crate) fn ares_update_secret_lab(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) {
    use crate::sim::production::RequirementStatus;
    let Some(lab) = entities.get(id) else {
        return;
    };
    if lab.category() != EntityCategory::Structure {
        return;
    }
    let Some(object) = interner.object_type(lab.type_ref(), rules) else {
        return;
    };
    if !object.secret_lab().enabled() {
        return;
    }
    let owner = lab.owner();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.multiplay_passive() || object.secret_lab().production_override().is_some() {
        return;
    }
    let ext = object.building_type_ext();
    if lab.ares_secret_lab_placed() && !ext.secret_lab_generate_on_capture() {
        return;
    }
    let house_bit =
        crate::sim::ai_buildable::house_country_bit(rules, interner.resolve(house.house_type_id()));
    let candidates: Vec<&ObjectType> = match ext.secret_lab_possible_boons() {
        Some(boons) => boons
            .iter()
            .filter_map(|boon| rules.object_in_category(boon.category, &boon.id))
            .collect(),
        None => [
            ObjectCategory::Infantry,
            ObjectCategory::Vehicle,
            ObjectCategory::Building,
        ]
        .into_iter()
        .zip(rules.general.secret_lab_choices())
        .flat_map(|(category, list)| {
            list.iter()
                .filter_map(move |name| rules.object_in_category(category, name))
        })
        .collect(),
    };
    let options: Vec<&ObjectType> = candidates
        .into_iter()
        .filter(|option| {
            option
                .techno_combat()
                .secret_lab_houses()
                .admit(rules, house_bit)
                && matches!(
                    crate::sim::production::requirements_met(
                        &*entities,
                        &*interner,
                        type_tech_levels,
                        session,
                        debug_tools,
                        houses,
                        rules,
                        owner,
                        house,
                        option
                    ),
                    RequirementStatus::Forbidden | RequirementStatus::Incomplete
                )
        })
        .collect();
    let Some(high) = options.len().checked_sub(1) else {
        return;
    };
    let high = u32::try_from(high).expect("secret lab options fit native count");
    let boon = options[rng.next_range_u32_inclusive(0, high) as usize];
    let boon = (boon.category, interner.intern(&boon.id));
    let lab = entities.get_mut(id).expect("rolled lab");
    lab.assign_secret_lab_fallback(boon);
    lab.mark_ares_secret_lab_placed();
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::rng::{SimRng, trace_draws};
    use serde_json::Value;

    fn world(rules: &RuleSet, earlier_names: &[&str]) -> Simulation {
        let mut sim = Simulation::new();
        for name in earlier_names {
            sim.interner.intern(name);
        }
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner.intern("H");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim
    }

    #[test]
    fn secret_lab_fallback_grants_after_an_earlier_lowercase_map_identity() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nSecretInfantry=Q\n[InfantryTypes]\n0=Q\n[Q]\nTechLevel=-1\n\
             [BuildingTypes]\n0=LAB\n[LAB]\nStrength=100\nSecretLab=yes\n",
        ))
        .unwrap();
        let mut sim = world(&rules, &["q"]);
        sim.spawn_object("LAB", "H", 10, 10, 0, &rules).unwrap();
        Simulation::assign_secret_lab_production(
            &mut sim.interner,
            &mut sim.scenario_rng,
            &mut sim.substrate,
            &rules,
        );
        let owner = sim.interner.get("H").unwrap();
        assert!(house_grants(
            &sim.substrate.entities,
            &sim.interner,
            &rules,
            &sim.houses[&owner],
            rules.object("Q").unwrap()
        ));
    }

    fn country_world(lab: &str, extra: &str) -> (Simulation, RuleSet) {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=C0\n1=C1\n\
             [InfantryTypes]\n0=OK\n1=BUILT\n2=NOTC0\n3=FORB\n4=RH\n\
             [VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=LAB\n\
             [LAB]\nStrength=100\nSecretLab=yes\n{lab}\n\
             [OK]\nTechLevel=-1\n[TANK]\nTechLevel=-1\n[BUILT]\nTechLevel=1\n\
             [NOTC0]\nTechLevel=-1\nSecretLab.RequiredHouses=C1\n\
             [FORB]\nTechLevel=-1\nSecretLab.ForbiddenHouses=C0\n\
             [RH]\nTechLevel=1\nRequiredHouses=C1\n{extra}"
        )))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("H");
        let country = sim.interner.intern("C0");
        sim.houses
            .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
        (sim, rules)
    }

    fn placed_limbo_lab(sim: &mut Simulation, rules: &RuleSet) -> u64 {
        let lab = sim
            .construct_object_limbo_at_height(
                "LAB",
                "H",
                8,
                8,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(lab)
            .unwrap()
            .building_art
            .set_actually_placed_for_test(true);
        lab
    }

    fn open(sim: &mut Simulation, rules: &RuleSet, lab: u64, captured: bool) -> usize {
        trace_draws(|| {
            sim.grand_opening(
                lab,
                captured,
                false,
                rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
        })
        .1
        .len()
    }

    fn boon<'w>(
        entities: &'w EntityStore,
        interner: &'w StringInterner,
        lab: u64,
    ) -> Option<&'w str> {
        entities
            .get(lab)
            .unwrap()
            .secret_lab_fallback()
            .map(|(_, name)| interner.resolve(name))
    }

    #[test]
    fn placement_rolls_only_with_ares_and_the_startup_draw_remains() {
        let (mut sim, rules) =
            country_world("", "[General]\nSecretInfantry=OK\nSecretUnits=TANK\n");
        let lab = placed_limbo_lab(&mut sim, &rules);
        let ares = rules.ares_form();
        assert_eq!(open(&mut sim, &rules, lab, false), usize::from(ares));
        assert_eq!(
            boon(&sim.substrate.entities, &sim.interner, lab).is_some(),
            ares
        );
        let mut expected = sim.scenario_rng.clone();
        let pick = ["OK", "TANK"][expected.next_range_u32_inclusive(0, 1) as usize];
        let ((), draws) = trace_draws(|| {
            Simulation::assign_secret_lab_production(
                &mut sim.interner,
                &mut sim.scenario_rng,
                &mut sim.substrate,
                &rules,
            )
        });
        assert_eq!(draws.len(), 1);
        assert_eq!(
            boon(&sim.substrate.entities, &sim.interner, lab),
            Some(pick)
        );
    }

    #[test]
    fn ares_placement_rolls_among_possible_boons_the_owner_cannot_build() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let (mut sim, rules) = country_world(
            "SecretLab.PossibleBoons=OK,BUILT,NOTC0,Missing,FORB,RH",
            "[General]\nSecretUnits=TANK\n",
        );
        let lab = placed_limbo_lab(&mut sim, &rules);
        let mut expected = sim.scenario_rng.clone();
        let pick = ["OK", "RH"][expected.next_range_u32_inclusive(0, 1) as usize];
        assert_eq!(open(&mut sim, &rules, lab, false), 1);
        assert_eq!(
            boon(&sim.substrate.entities, &sim.interner, lab),
            Some(pick)
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            expected.native_state_hex()
        );
        assert!(
            sim.substrate
                .entities
                .get(lab)
                .unwrap()
                .ares_secret_lab_placed()
        );
    }

    #[test]
    fn ares_capture_rolls_again_only_with_generate_on_capture() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for regenerate in ["no", "yes"] {
            let (mut sim, rules) = country_world(
                &format!(
                    "SecretLab.PossibleBoons=OK,RH,TANK\nSecretLab.GenerateOnCapture={regenerate}"
                ),
                "",
            );
            let lab = sim.spawn_object("LAB", "H", 10, 10, 0, &rules).unwrap();
            open(&mut sim, &rules, lab, false);
            assert!(
                sim.substrate
                    .entities
                    .get(lab)
                    .unwrap()
                    .ares_secret_lab_placed()
            );
            assert_eq!(
                open(&mut sim, &rules, lab, true) > 0,
                regenerate == "yes",
                "GenerateOnCapture={regenerate}"
            );
        }
    }

}
