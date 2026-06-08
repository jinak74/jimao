use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::intern_rule_type_ids;

fn fixture(
    factory_fields: &str,
    target_fields: &str,
    tech_level: i32,
) -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=SOURCE\n1=BUYER\n[BuildingTypes]\n0=YARD\n1=OTHER\n2=TARGET\n\
         [YARD]\nStrength=100\nFactory=BuildingType\nOwner=SOURCE,BUYER\n{factory_fields}\n\
         [OTHER]\nStrength=100\nFactory=BuildingType\nOwner=SOURCE,BUYER\n\
         [TARGET]\nStrength=100\nTechLevel={tech_level}\nOwner=SOURCE,BUYER\n{target_fields}\n"
    )))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("HUMAN");
    let country = sim.interner.intern("BUYER");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
    (sim, rules, owner)
}

fn factory(sim: &mut Simulation, rules: &RuleSet, id: u64, ty: &str) {
    crate::sim::production::tests::spawn_structure(sim, rules, id, "HUMAN", ty, id as u16 * 4, 8);

    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .initialize_factory_country(rules.country_index("SOURCE"));
}

#[test]
fn campaign_does_not_apply_the_ares_skirmish_superweapon_shell_gate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner) = fixture(
        "",
        "SuperWeapon=SW0\n[SuperWeaponTypes]\n0=SW0\n[SW0]\nType=MultiMissile\nDisableableFromShell=yes",
        1,
    );
    let target = rules.object("TARGET").unwrap();
    assert!(rules.super_weapon("SW0").unwrap().disableable_from_shell);
    assert!(!rules.is_build_tech("TARGET"));
    factory(&mut sim, &rules, 1, "YARD");
    sim.session.game_options_mut_for_test().super_weapons = false;
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let campaign = Campaign.stock_rule_policy(None);
    for (mode, policy, expected) in [
        (Campaign, campaign, CanBuild::Yes),
        (Skirmish, Skirmish.stock_rule_policy(None), CanBuild::No),
        (
            Campaign,
            campaign.with_uses_room_options(true),
            CanBuild::No,
        ),
    ] {
        sim.session.install_admission(mode, None, policy);

        assert_eq!(
            can_build(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                &rules,
                owner,
                target,
                false,
                true
            ),
            expected
        );
    }
}

#[test]
fn passing_factory_country_is_not_final_permission_without_an_available_factory() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner) = fixture("", "FactoryOwners=SOURCE", 1);
    let target = rules.object("TARGET").unwrap();
    let source = rules.country_index("SOURCE").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .acquire_factory_plan(source);
    assert_eq!(
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            false,
            true
        ),
        CanBuild::No
    );
    factory(&mut sim, &rules, 1, "YARD");
    assert_eq!(
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            false,
            true
        ),
        CanBuild::Yes
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_building_online_for_test(false);
    assert_eq!(
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            false,
            true
        ),
        CanBuild::AtLimit
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_building_online_for_test(true);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .deactivated
        .set_for_test(true);
    assert_eq!(
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            false,
            true
        ),
        CanBuild::AtLimit
    );

    assert_eq!(
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            true,
            true
        ),
        CanBuild::Yes
    );
}

#[test]
fn built_at_overrides_explicit_only_and_an_offline_tail_does_not_hide_an_online_factory() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner) = fixture("Factory.ExplicitOnly=yes", "BuiltAt=YARD", 1);
    let target = rules.object("TARGET").unwrap();
    factory(&mut sim, &rules, 1, "YARD");
    assert_eq!(
        find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            true,
            true,
            false
        ),
        Some(1)
    );
    let (_, implicit, _) = fixture("Factory.ExplicitOnly=yes", "", 1);
    assert_eq!(
        find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &implicit,
            owner,
            implicit.object("TARGET").unwrap(),
            true,
            true,
            false
        ),
        None
    );
    let (_, other_only, _) = fixture("Factory.ExplicitOnly=yes", "BuiltAt=OTHER", 1);
    assert_eq!(
        find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &other_only,
            owner,
            other_only.object("TARGET").unwrap(),
            true,
            true,
            false
        ),
        None
    );
    factory(&mut sim, &rules, 2, "YARD");
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_building_online_for_test(false);
    assert_eq!(
        query_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            true,
            true,
            false,
            false
        ),
        FactorySearch::Online(1)
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_building_online_for_test(true);
    assert_eq!(
        find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            true,
            true,
            false
        ),
        Some(2)
    );
    assert_eq!(
        query_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            target,
            true,
            true,
            false,
            true
        ),
        FactorySearch::Online(1)
    );
}
