use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::movement::SpeedRules;
use crate::sim::movement::motion_query::is_moving_now;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::util::fixed_math::{SIM_ONE, SimFixed};
use crate::util::native_x87::NativeF64Bits;

fn entity_with(kind: LocomotorKind) -> GameEntity {
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 5, 5);
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    entity
}

fn mtnk_rules() -> RuleSet {
    RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=6\n",
    ))
    .expect("minimal MTNK rules")
}

fn order_route() -> crate::sim::components::FootPathQueue {
    crate::sim::movement::fixture_path_replay(&[(5, 5), (6, 5)])
}

fn driving_mtnk() -> GameEntity {
    let mut entity = entity_with(LocomotorKind::Drive);
    let head = DriveCoord {
        x: 6 * 256 + 128,
        y: 5 * 256 + 128,
        z: 0,
    };
    entity.foot_speed.set_speed_fraction(SIM_ONE);
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_destination_for_test(Some(head))
                    .with_head_to_for_test(Some(head))
            ))
    );
    entity
}

#[test]
fn speed_crate_reaches_the_next_moving_query() {
    let mut entity = driving_mtnk();
    let rules = mtnk_rules();
    let interner = crate::sim::intern::test_interner();
    let houses = crate::sim::houses::Houses::default();
    let speed = SpeedRules::new(&rules, &interner, &houses);

    let full = speed.owner_current_speed(&entity);
    assert!(full > 1, "MTNK covers several leptons per frame");
    entity
        .foot_speed
        .set_speed_fraction(SimFixed::lit("0.75") / SimFixed::from_num(full));
    assert!(!is_moving_now(&entity, speed, 100));

    assert!(
        entity
            .foot_speed
            .accept_speed_crate(NativeF64Bits::from_bits(2.0f64.to_bits()))
    );
    assert!(is_moving_now(&entity, speed, 100));
}

#[test]
fn unit_parked_on_its_head_to_reports_not_moving() {
    let mut entity = entity_with(LocomotorKind::Drive);
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default().with_head_to_for_test(Some(DriveCoord {
                    x: 5 * 256 + i32::from(entity.position.sub_x().to_num::<i32>() as i16),
                    y: 5 * 256 + i32::from(entity.position.sub_y().to_num::<i32>() as i16),
                    z: 0,
                }))
            ))
    );

    let state = ready_state_for(
        &entity,
        crate::sim::movement::SpeedRules::new(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &crate::sim::intern::test_interner(),
            &crate::sim::houses::Houses::default(),
        ),
        100,
    )
    .expect("Drive has a producer");
    assert!(!state.is_moving_now());
}
