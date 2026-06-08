use super::*;
use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;

const TICK: u64 = 100;

fn dolphin_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nCloakingStages=9\n\
         [AudioVisual]\nCloakSound=NavalUnitEmerge\n\
         [Warheads]\n0=SonicWH\n1=AllyBlindWH\n2=NoDecloakWH\n\
         [VehicleTypes]\n0=DLPH\n1=DEST\n\
         [DLPH]\nStrength=600\nArmor=none\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\n\
         TypeImmune=yes\nPrimary=SonicZap\n\
         [DEST]\nStrength=600\nArmor=none\nSpeed=6\nPrimary=SonicZap\n\
         Secondary=AllyBlindZap\n\
         [SonicZap]\nDamage=40\nROF=20\nRange=8\nWarhead=SonicWH\n\
         [AllyBlindZap]\nDamage=40\nROF=20\nRange=8\nWarhead=AllyBlindWH\n\
         [SonicWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NoDecloakWH]\nDecloakDamagedTargets=no\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [AllyBlindWH]\nAffectsAllies=no\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("dolphin damage fixture")
}

fn live(mut entity: GameEntity) -> GameEntity {
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.set_in_playfield(true);
    entity
}

fn store(attacker_type: &str, attacker_owner: &str) -> EntityStore {
    let mut store = EntityStore::new();
    store.insert(live(GameEntity::test_default(
        1,
        attacker_type,
        attacker_owner,
        10,
        10,
    )));
    let mut victim = live(GameEntity::test_default(2, "DLPH", "Soviet", 11, 10));
    let mut cloak = CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    victim.install_cloak(Some(Box::new(cloak)));
    store.insert(victim);
    store
}

struct Landed {
    cloak_state: i32,
    sounds: Vec<SimSoundEvent>,
    victim_hp: i32,
}

fn hit(
    entities: &mut EntityStore,
    rules: &RuleSet,
    warhead: &str,
    alliances: &HouseAllianceMap,
) -> Landed {
    hit_records(entities, rules, warhead, alliances, &[40])
}

fn hit_records(
    entities: &mut EntityStore,
    rules: &RuleSet,
    warhead: &str,
    alliances: &HouseAllianceMap,
    damages: &[i32],
) -> Landed {
    let mut interner = test_interner();
    let soviet = interner.intern("Soviet");
    let allies = interner.intern("Americans");
    let warhead_ref = interner.intern(warhead);
    let attacker_owner = entities.get(1).map(|attacker| attacker.owner());

    let mut houses = [
        HouseState::new(soviet, 0, None, false, 0, 10),
        HouseState::new(allies, 1, None, false, 0, 10),
    ]
    .into_iter()
    .collect::<crate::sim::houses::Houses>();
    let mut occupancy = OccupancyGrid::new();
    let mut main_rng = SimRng::new(11);
    let mut scenario_rng = SimRng::new(13);
    let mut handled_deaths = Vec::new();
    let mut hooks = None;
    let mut collected: Vec<SimSoundEvent> = Vec::new();
    let mut sound_sink: Option<&mut Vec<SimSoundEvent>> = Some(&mut collected);

    let records: Vec<EntityDamageEvent> = damages
        .iter()
        .map(|damage| EntityDamageEvent::area(2, *damage, 0, 1, attacker_owner, warhead_ref))
        .collect();

    let _ = commit_damage_events(
        &records,
        entities,
        &mut occupancy,
        rules,
        &mut interner,
        &mut houses,
        alliances,
        &mut main_rng,
        &mut scenario_rng,
        &mut handled_deaths,
        None,
        None,
        None,
        TICK,
        &mut hooks,
        &mut sound_sink,
    );

    let victim = entities.get(2).expect("victim survives the fixture");
    Landed {
        cloak_state: victim.cloak().map_or(-1, |cloak| cloak.state()),
        sounds: collected,
        victim_hp: victim.health.current(),
    }
}

fn cloak_sounds(sounds: &[SimSoundEvent]) -> Vec<&SimSoundEvent> {
    sounds
        .iter()
        .filter(|sound| matches!(sound, SimSoundEvent::CloakSound { .. }))
        .collect()
}

#[test]
fn a_hit_on_an_already_dead_cloaked_dolphin_never_reaches_the_uncloak() {
    let rules = dolphin_rules();
    let mut entities = store("DEST", "Americans");
    entities
        .get_mut(2)
        .expect("victim present")
        .health
        .set_for_test(0);
    let landed = hit(&mut entities, &rules, "SonicWH", &HouseAllianceMap::new());

    assert_eq!(landed.victim_hp, 0, "the kernel is skipped for a corpse");
    assert_eq!(
        landed.cloak_state, 2,
        "native takes the death branch, not the surviving tail"
    );
    assert!(
        cloak_sounds(&landed.sounds).is_empty(),
        "no CloakSound: {:?}",
        landed.sounds
    );
}

#[cfg(feature = "phobos")]
#[test]
fn phobos_decloak_damaged_targets_no_keeps_a_surviving_cloaked_victim_hidden() {
    let rules = dolphin_rules();
    let mut entities = store("DEST", "Americans");
    entities
        .get_mut(2)
        .expect("victim present")
        .health
        .set_for_test(600);

    let hidden = hit(
        &mut entities,
        &rules,
        "NoDecloakWH",
        &HouseAllianceMap::new(),
    );
    assert_eq!(hidden.victim_hp, 560);
    assert_eq!(hidden.cloak_state, 2, "the key suppresses StartUncloaking");
    assert!(
        cloak_sounds(&hidden.sounds).is_empty(),
        "no CloakSound: {:?}",
        hidden.sounds
    );

    let surfaced = hit(&mut entities, &rules, "SonicWH", &HouseAllianceMap::new());
    assert_eq!(
        surfaced.cloak_state, 3,
        "the default warhead still starts uncloaking"
    );
    assert_eq!(cloak_sounds(&surfaced.sounds).len(), 1);
}
