use super::*;
use crate::app::presentation::frame::PresentationFrame;
use crate::render::surface_line::{SurfaceDraw, SurfaceLineViewport};
use crate::sim::command::Command;

fn view() -> SurfaceLineViewport {
    SurfaceLineViewport {
        camera: [-1000, 0],
        clip: [0, 0, 2000, 2000],
        z_origin_y: 0,
        zoom: 1.,
    }
}

fn palette() -> crate::assets::pal_file::Palette {
    let mut bytes = vec![0u8; 768];
    bytes[24..27].copy_from_slice(&[63, 8, 8]);
    crate::assets::pal_file::Palette::from_bytes(&bytes).unwrap()
}

fn duel(rules: &RuleSet, kind: &str, shooter: &str) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x23);
    let player = sim.interner().get("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(player);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    sim.spawn_object("GAPOWR", "Americans", 3, 24, 0, rules)
        .expect("american power plant");
    let victim = if shooter == "Americans" {
        "Russians"
    } else {
        "Americans"
    };
    let firer = sim
        .spawn_object(kind, shooter, 12, 16, 64, rules)
        .expect("firer");
    let target = sim
        .spawn_object("HTNK", victim, 16, 16, 192, rules)
        .expect("target");
    (sim, firer, target)
}

fn first_shot(
    sim: &mut Simulation,
    rules: &RuleSet,
    shooter: &str,
    firer: u64,
    target: u64,
) -> u32 {
    assert!(sim.apply_command(
        shooter,
        &Command::Attack {
            attacker_id: firer,
            target_id: target,
        },
        Some(rules),
    ));
    let palette = palette();
    for _ in 0..300 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        let entity = sim.entities().get(firer).unwrap();
        if entity.last_fire_frame.frame() >= 0 {
            return entity.last_fire_frame.frame() as u32;
        }
        let frame = PresentationFrame::of_test(sim, rules);
        let record = frame.object(firer).unwrap();
        assert!(target_laser_draws(None, record, sim, rules, || Some(&palette), view()).is_empty());
    }
    panic!("{shooter}'s {firer} never fired");
}

#[test]
fn the_players_apocalypse_marks_its_target_for_fourteen_frames() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    assert!(rules.object("APOC").unwrap().target_laser);
    assert!(!rules.object("HTNK").unwrap().target_laser);
    let (mut sim, apoc, rhino) = duel(rules, "APOC", "Americans");
    let shot = first_shot(&mut sim, rules, "Americans", apoc, rhino);
    let palette = palette();
    let entity = sim.entities().get(apoc).unwrap();
    let presentation = PresentationFrame::of_test(&sim, rules);
    let record = presentation.object(apoc).unwrap();

    assert_eq!(sim.session().binary_frame(), shot + 1);
    let at =
        |frame| target_laser_draws_at(None, record, &sim, rules, || Some(&palette), view(), frame);
    assert_eq!(
        target_laser_draws(None, record, &sim, rules, || Some(&palette), view()),
        at(shot + 1)
    );

    let word = action_line_word(&palette, 8);
    let [start, end] = attack_line_points(entity, &sim, rules)
        .unwrap()
        .map(|p| [p.x as i32 + 1000, p.y as i32]);
    let lit = |frame| {
        let draws = at(frame);
        assert_eq!(
            draws[..2],
            [start, end].map(|[x, y]| SurfaceDraw::OpaqueRect {
                rect: [x - 2, y - 2, 3, 3],
                word,
            })
        );
        draws[2..]
            .iter()
            .map(|draw| match *draw {
                SurfaceDraw::OpaqueRect {
                    rect: [x, y, 1, 1],
                    word: stored,
                } if stored == word => [x, y],
                other => panic!("{other:?}"),
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    let mut walk = std::collections::BTreeSet::new();
    crate::render::surface_line::patterned_line(start, end, &[1; 16], 0, |point| {
        walk.insert(point);
    });
    assert!(walk.len() > 20, "the laser spans the four cells");
    let (first, second) = (lit(shot + 1), lit(shot + 2));
    assert!(first.is_disjoint(&second));
    assert_eq!(&first | &second, walk);
    assert_eq!(lit(shot + 14), second, "the 14th render");
    assert!(at(shot + 15).is_empty(), "the timer ran out");

    sim.entity_mut_for_test(apoc)
        .unwrap()
        .attack_target
        .set_for_test(None);
    let presentation = PresentationFrame::of_test(&sim, rules);
    let record = presentation.object(apoc).unwrap();
    assert!(
        target_laser_draws_at(
            None,
            record,
            &sim,
            rules,
            || Some(&palette),
            view(),
            shot + 1
        )
        .is_empty(),
        "6FF960 needs a Target"
    );
}

#[test]
fn neither_a_computer_apocalypse_nor_the_players_rhino_draws_a_laser() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let palette = palette();
    for (kind, shooter) in [("APOC", "Russians"), ("HTNK", "Americans")] {
        let (mut sim, firer, target) = duel(rules, kind, shooter);
        first_shot(&mut sim, rules, shooter, firer, target);
        let entity = sim.entities().get(firer).unwrap();
        assert!(entity.attack_target.target().is_some());
        let presentation = PresentationFrame::of_test(&sim, rules);
        let record = presentation.object(firer).unwrap();
        assert!(
            target_laser_draws(None, record, &sim, rules, || Some(&palette), view()).is_empty(),
            "{shooter}'s {kind}"
        );
    }
}

#[test]
fn an_infantry_attack_line_starts_where_its_shot_leaves() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, gi, rhino) = duel(rules, "E1", "Americans");
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: gi,
            target_id: rhino,
        },
        Some(rules),
    ));
    let mut muzzle = None;
    for _ in 0..300 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        if let Some(shot) = sim.fire_events().iter().find(|shot| shot.attacker_id == gi) {
            muzzle = Some(shot.fire_coord);
            break;
        }
    }
    let muzzle = muzzle.expect("the GI fires at the Rhino");
    let entity = sim.entities().get(gi).unwrap();
    let [start, _] = attack_line_points(entity, &sim, rules).unwrap();
    let at = |x, y, z| -> ScreenPoint {
        crate::util::lepton::absolute_leptons_to_screen(x, y, z).into()
    };
    assert_eq!(start, at(muzzle.x, muzzle.y, muzzle.z));
    let feet = crate::sim::movement::ground_pose::object_location(entity, sim.resolved_terrain());
    assert_ne!(start, at(feet.x, feet.y, feet.z));
}
