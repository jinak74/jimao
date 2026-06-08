use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::world::FrameEffects;
use crate::sim::world::house_added_to_game;
use crate::sim::world::install_session_admission;

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n\
         [BuildingTypes]\n0=REFN\n1=SILO\n2=CASHREFN\n\
         [REFN]\nStrength=900\nRefinery=yes\nStorage=10\nRefinery.UseStorage=yes\n\
         [SILO]\nStrength=300\nStorage=20\n\
         [CASHREFN]\nStrength=900\nRefinery=yes\nStorage=10\n",
    ))
    .unwrap()
}

fn scene(rules: &RuleSet, credits: i32) -> (Simulation, InternedId, u64, u64) {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, credits, 10));
    let refinery = sim
        .spawn_object("REFN", "Americans", 4, 4, 0, rules)
        .unwrap();
    let silo = sim
        .spawn_object("SILO", "Americans", 10, 10, 0, rules)
        .unwrap();
    (sim, owner, refinery, silo)
}

fn deposit(sim: &mut Simulation, rules: &RuleSet, refinery: u64, bales: i32) {
    crate::sim::miner::pay_refinery_owner(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &mut sim.houses,
        rules,
        refinery,
        TiberiumTypeId(0),
        bales,
    );
}

fn stored(sim: &Simulation, id: u64) -> i32 {
    ares_ledger_store(&sim.substrate.entities, &sim.houses, id)
        .map_or(0, |store| store.total_amount())
}

fn house_stored(sim: &Simulation, owner: InternedId) -> i32 {
    sim.houses[&owner]
        .economy()
        .ares_storage()
        .house_store()
        .total_amount()
}

#[test]
fn use_storage_refinery_fills_its_house_storage_in_order() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, owner, refinery, silo) = scene(&rules, 0);
    deposit(&mut sim, &rules, refinery, 15);
    assert_eq!((stored(&sim, refinery), stored(&sim, silo)), (10, 5));
    assert_eq!(house_stored(&sim, owner), 15);
    let economy = sim.houses[&owner].economy();
    assert_eq!((economy.credits(), economy.score()), (0, 75));
    assert_eq!(economy.available_money(), 15 * 25);

    deposit(&mut sim, &rules, refinery, 20);
    assert_eq!((stored(&sim, refinery), stored(&sim, silo)), (10, 20));
    assert_eq!(house_stored(&sim, owner), 30);
    assert_eq!(sim.houses[&owner].economy().credits(), 0);

    let cash = sim
        .spawn_object("CASHREFN", "Americans", 14, 4, 0, &rules)
        .unwrap();
    let score = sim.houses[&owner].economy().score();
    deposit(&mut sim, &rules, cash, 4);
    let economy = sim.houses[&owner].economy();
    assert_eq!((economy.credits(), economy.score()), (100, score));
    assert_eq!(stored(&sim, cash), 0);
}

#[test]
fn ai_refinery_payment_uses_the_admitted_economy_policy() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let skirmish = ScenarioGameMode::from_game_mode(5);
    let campaign = ScenarioGameMode::from_game_mode(0);
    let skirmish_policy = skirmish.stock_rule_policy(None);
    for (mode, policy, expected) in [
        (campaign, campaign.stock_rule_policy(None), (4, false)),
        (skirmish, skirmish_policy, (0, true)),

        (
            skirmish,
            skirmish_policy.with_uses_ai_economy(false),
            (4, false),
        ),
    ] {
        let (mut sim, owner, refinery, _) = scene(&rules, 0);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(false);
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);

        deposit(&mut sim, &rules, refinery, 4);
        assert_eq!(
            (
                stored(&sim, refinery),
                sim.houses[&owner].economy().credits() > 0,
            ),
            expected
        );
    }
}

#[test]
fn spending_past_the_balance_drains_storage_and_returns_change() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, owner, refinery, silo) = scene(&rules, 10);
    deposit(&mut sim, &rules, refinery, 15);
    crate::sim::credit_income::spend_money(&mut sim.houses, owner, 50);
    let economy = sim.houses[&owner].economy();
    assert_eq!((economy.credits(), economy.spent_credits()), (10, 50));
    assert_eq!((stored(&sim, refinery), stored(&sim, silo)), (8, 5));
    assert_eq!(house_stored(&sim, owner), 13);
    assert_eq!(economy.available_money(), 13 * 25 + 10);
}

#[test]
fn selling_destroying_or_capturing_a_storage_building_moves_its_share() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, owner, refinery, silo) = scene(&rules, 0);
    let spare = sim
        .spawn_object("SILO", "Americans", 14, 14, 0, &rules)
        .unwrap();
    deposit(&mut sim, &rules, refinery, 30);
    assert_eq!(
        (
            stored(&sim, refinery),
            stored(&sim, silo),
            stored(&sim, spare)
        ),
        (10, 20, 0)
    );

    sim.house_removed_from_game(silo, &rules, &mut FrameEffects::default());
    assert_eq!(house_stored(&sim, owner), 10);
    ares_sale_storage_payout(
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &mut sim.houses,
        silo,
        &rules,
    );
    assert_eq!(stored(&sim, spare), 20);
    assert_eq!(house_stored(&sim, owner), 30);

    sim.ares_destroy_refinery_storage(refinery, &rules);
    assert_eq!(stored(&sim, refinery), 0);
    assert_eq!(house_stored(&sim, owner), 20);

    let rival = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(rival, 1, Some(rival), false, 0, 10));
    sim.house_removed_from_game(spare, &rules, &mut FrameEffects::default());
    sim.substrate
        .entities
        .get_mut(spare)
        .unwrap()
        .set_owner_for_test(rival);
    house_added_to_game(
        &mut sim.substrate.entities,
        &sim.interner,
        &mut sim.houses,
        &mut sim.power_states,
        spare,
        &rules,
    );
    assert_eq!(house_stored(&sim, owner), 0);
    assert_eq!(house_stored(&sim, rival), 20);
    assert_eq!(stored(&sim, spare), 20);
}
