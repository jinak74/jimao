use super::*;
use crate::rules::retail_ini_fixture::retail_battle_rules_for_map;
use crate::sim::combat::TargetKind;
use crate::sim::combat::world_fire::FireVisit;
use crate::sim::house_state::HouseState;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::{MainRng, SimRng};
use crate::sim::world::Simulation;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}
fn point<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|i| int(&value[i]))
}
fn coord(value: &Value) -> ProjectileCoord {
    let [x, y, z] = point(value);
    ProjectileCoord::new(x, y, z)
}

#[test]
fn a_unit_owns_one_bolt_whose_source_follows_it() {
    use crate::sim::combat::electric_bolt::ElectricBoltOwner;
    let owner = ElectricBoltOwner {
        unit: 7,
        weapon_index: 0,
    };
    let birth = |x| ElectricBoltBirth {
        frame: 0,
        from: ProjectileCoord::new(x, 0, 0),
        to: ProjectileCoord::new(0, 0, 0),
        z_adjust: 0,
        phase: 0,
        alternate_color: false,
        colors: [None; 3],
        owner: Some(owner),
    };
    let mut bolts = ElectricBolts::default();
    bolts.create(birth(10));
    bolts.create(birth(20));
    let owners: Vec<_> = bolts.live.iter().map(|bolt| bolt.birth.owner).collect();
    assert_eq!(owners, [Some(owner), None]);

    let host = SimHost::default();
    bolts.live[0].owner_source = Some(ProjectileCoord::new(99, 1, 2));
    bolts.follow_owners(&host);
    let sources: Vec<_> = bolts.live.iter().map(|bolt| bolt.birth.from.x).collect();
    assert_eq!(sources, [99, 20], "only the owned bolt follows");
    bolts.live[0].owner_source = Some(ProjectileCoord::new(0, 0, 0));
    bolts.follow_owners(&host);
    assert_eq!(bolts.live[0].birth.from, ProjectileCoord::new(99, 1, 2));
    bolts.live[0].owner_source = None;
    bolts.follow_owners(&host);
    assert_eq!(bolts.live[0].birth.owner, None, "the gone Unit detaches");
    assert_eq!(bolts.live[0].birth.from, ProjectileCoord::new(99, 1, 2));

    let mut bolts = ElectricBolts::default();
    bolts.create(birth(10));
    bolts.live[0].decay = 0;
    bolts.live.retain(|bolt| bolt.decay != 0);
    bolts.create(birth(30));
    assert_eq!(
        bolts.live[0].birth.owner,
        Some(owner),
        "the slot is free again"
    );
}
