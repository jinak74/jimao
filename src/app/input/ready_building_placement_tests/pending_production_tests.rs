use super::*;
use crate::ui::sidebar::cameo_order::CameoRequestState;

fn infantry_fixture() -> Option<Fixture> {
    let mut fixture = stock_base_fixture(
        "Russians",
        &[
            ("NACNST", 4),
            ("NAPOWR", 11),
            ("NAHAND", 18),
            ("NARADR", 25),
        ],
        false,
    )?;
    let owner = fixture.owner;
    for _ in 0..8 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    Some(fixture)
}

fn next_command(fixture: &Fixture, command: Command) -> CommandEnvelope {
    CommandEnvelope::new(fixture.owner, fixture.sim.session().tick() + 1, command)
}

#[test]
fn held_e2_resume_suppresses_a_vehicle_pending_request_before_dispatch() {
    let Some(mut fixture) = stock_base_fixture(
        "Russians",
        &[
            ("NACNST", 4),
            ("NAPOWR", 11),
            ("NAHAND", 18),
            ("NAWEAP", 25),
        ],
        false,
    ) else {
        return;
    };
    let owner = fixture.owner;
    let e2 = fixture.sim.interner().get("E2").unwrap();
    let htnk = fixture.sim.interner().get("HTNK").unwrap();
    for _ in 0..8 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    let commands = [
        next_command(&fixture, Command::QueueProduction { type_id: e2 }),
        next_command(
            &fixture,
            Command::SuspendProduction {
                category: ProductionCategory::Infantry,
            },
        ),
    ];
    let frame = advance_commands(&mut fixture, &commands);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    assert!(
        fixture
            .projection
            .model.saved_order()
            .unwrap()
            .prediction_categories()
            .is_empty()
    );
    let resumed = press_cameo(&mut fixture, "E2", SidebarTab::Infantry, CameoPress::Left);
    assert_eq!(resumed.order, Some(CameoOrder::Produce));
    let vehicle = press_cameo(&mut fixture, "HTNK", SidebarTab::Vehicle, CameoPress::Left);
    assert_eq!(vehicle.order, Some(CameoOrder::Produce));
    assert_eq!(fixture.projection.model.cameo_request(htnk), None);
    let right = press_cameo(
        &mut fixture,
        "HTNK",
        SidebarTab::Vehicle,
        CameoPress::Right { shift: false },
    );
    assert_eq!(right.order, None);
    assert!(!right.sound);
    assert_eq!(right.eva, None);
}

#[test]
fn busy_infantry_left_and_queued_right_do_not_hold_the_current_head() {
    let Some(mut fixture) = infantry_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let e2 = fixture.sim.interner().get("E2").unwrap();
    let flakt = fixture.sim.interner().get("FLAKT").unwrap();
    let command = next_command(&fixture, Command::QueueProduction { type_id: e2 });
    let frame = advance_commands(&mut fixture, &[command]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    let held = fixture
        .sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id;
    let queued_left = press_cameo(
        &mut fixture,
        "FLAKT",
        SidebarTab::Infantry,
        CameoPress::Left,
    );
    assert_eq!(queued_left.order, Some(CameoOrder::Produce));
    assert_eq!(
        fixture.projection.model.cameo_request(flakt),
        None,
        "a busy-category request has no pending-first flag"
    );
    let command = next_command(&fixture, Command::QueueProduction { type_id: flakt });
    let frame = advance_commands(&mut fixture, &[command]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    let right = press_cameo(
        &mut fixture,
        "FLAKT",
        SidebarTab::Infantry,
        CameoPress::Right { shift: false },
    );
    assert_eq!(right.order, Some(CameoOrder::Abandon { all: false }));
    assert_eq!(right.eva, None);
    let factory = fixture
        .sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    assert_eq!(factory.object.unwrap().entity_id, held);
    assert!(factory.is_running());
    assert_eq!(factory.queue.len(), 1);
}
