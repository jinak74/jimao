use super::*;
use crate::sim::house_state::HouseState;
use crate::util::native_x87::NativeF32Bits;

fn country_rules(kind: &str, matched: bool, trainable: bool, naval: bool) -> RuleSet {
    let (registry, key) = match kind {
        "infantry" => ("InfantryTypes", "VeteranInfantry"),
        "unit_ctor" | "unit_init" => ("VehicleTypes", "VeteranUnits"),
        "aircraft_init" => ("AircraftTypes", "VeteranAircraft"),
        _ => panic!("unknown native rank caller {kind}"),
    };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=SYNTHCOUNTRY\n[SYNTHCOUNTRY]\n{key}={}\n\
         [{registry}]\n0=TARGET\n[TARGET]\nStrength=200\nSpeed=4\nTrainable={}\nNaval={}\n",
        if matched { "TARGET" } else { ",,," },
        if trainable { "yes" } else { "no" },
        if naval { "yes" } else { "no" },
    )))
    .unwrap()
}

fn install_country_house(sim: &mut Simulation, infiltrated: bool) -> InternedId {
    let owner = sim.interner.intern("FIELD_HOUSE");
    let country = sim.interner.intern("SYNTHCOUNTRY");
    let mut house = HouseState::new(owner, 0, Some(country), true, 0, 10);
    if infiltrated {
        house.grant_veteran_infantry();
        house.grant_veteran_units();
    }
    sim.houses.register(house);
    owner
}

#[test]
fn country_starting_rank_reaches_held_construction_and_map_percent_overrides() {
    for (kind, category) in [
        ("infantry", EntityCategory::Infantry),
        ("unit_ctor", EntityCategory::Unit),
        ("aircraft_init", EntityCategory::Aircraft),
    ] {

        let rules = country_rules(kind, true, false, false);
        let mut held = Simulation::with_seed(0x51_7CC0);
        install_country_house(&mut held, false);
        let id = held
            .construct_object_limbo_at_height(
                "TARGET",
                "FIELD_HOUSE",
                6,
                5,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert_eq!(
            held.substrate
                .entities
                .get(id)
                .unwrap()
                .veterancy
                .raw()
                .bits(),
            0x3f80_0000,
            "{kind}"
        );
        for (percent, expected) in [(None, 0x3f80_0000), (Some(0), 0), (Some(200), 0x4000_0000)] {
            let mut map = Simulation::with_seed(0x51_7CC0);
            install_country_house(&mut map, false);
            let mut placement = map_entity("TARGET", category, (6, 5));
            placement.owner = "FIELD_HOUSE".into();
            placement.veterancy = percent;
            assert_eq!(
                map.spawn_from_map(&[placement], Some(&rules)),
                1,
                "{kind}/{percent:?}"
            );
            assert_eq!(
                map.substrate
                    .entities
                    .values()
                    .next()
                    .unwrap()
                    .veterancy
                    .raw()
                    .bits(),
                expected,
                "map percent applies after the country constructor: {kind}/{percent:?}"
            );
        }
    }
}
