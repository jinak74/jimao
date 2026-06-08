use super::{FrameEffects, Simulation, TickLane};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::WeaponSlot;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::util::save_codec;

const CENTERS: [(u16, u16); 3] = [(17, 24), (31, 24), (24, 17)];
const DOG_CELL: (u16, u16) = (24, 24);

fn advance(sim: &mut Simulation, rules: &RuleSet) -> super::SimFrameOutput {
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    let output = sim
        .advance_app_frame(
            &commands,
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("ordinary DESO overlap frame");
    assert!(output.tick.frame_committed);
    output
}

fn create_overlap(rules: &RuleSet, count: usize, dog_cell: (u16, u16)) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 31, 64);
    let mut desos = Vec::new();
    for (index, &(rx, ry)) in CENTERS[..count].iter().enumerate() {
        let id = sim
            .spawn_object("DESO", "Americans", rx, ry, 0, rules)
            .unwrap();
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        actor.mission_leaf.set_infantry_doing_verified(27).unwrap();
        let frame = 13 + index as u32;
        actor.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Guard),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: frame,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(frame),
        });
        desos.push(id);
    }
    sim.session.set_binary_frame_for_test(13);
    assert!(sim.radiation.is_empty());

    for frame in 13..=15 {
        assert_eq!(sim.session.binary_frame(), frame);
        let output = advance(&mut sim, rules);
        let index = (frame - 13) as usize;
        let shots: Vec<_> = output
            .fire_events
            .iter()
            .filter(|shot| {
                desos.contains(&shot.attacker_id)
                    && sim.interner.resolve(shot.weapon_id) == "RadEruptionWeapon"
            })
            .collect();
        if index < count {
            assert_eq!(shots.len(), 1, "one first Guard shot on frame{frame}");
            assert_eq!(shots[0].attacker_id, desos[index]);
            assert_eq!(shots[0].weapon_slot, WeaponSlot::Secondary);
            assert_eq!(
                shots[0].target,
                TargetKind::Cell(CENTERS[index].0, CENTERS[index].1)
            );
            assert!(
                sim.radiation.site_at(CENTERS[index]).is_some(),
                "the real Bullet must create its site before frame16"
            );
        } else {
            assert!(shots.is_empty());
        }
    }
    assert_eq!(sim.session.binary_frame(), 16);
    assert_eq!(sim.radiation.sites().count(), count);
    for center in &CENTERS[..count] {
        let site = sim.radiation.site_at(*center).unwrap();
        assert_eq!(site.level(), 500);
        assert_eq!(site.radius_leptons(), 2688);
    }

    let dog = sim
        .spawn_object("DOG", "Americans", dog_cell.0, dog_cell.1, 0, rules)
        .unwrap();
    assert_eq!(
        sim.substrate.entities.get(dog).unwrap().health.current(),
        100
    );
    (sim, dog)
}

#[test]
fn overlapping_stock_fields_preserve_serialized_bits_hash_and_decay() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let (scene, _) = create_overlap(&rules, 3, DOG_CELL);
    let bytes = save_codec::serialize(&scene.radiation).unwrap();
    let mut reference = Simulation::with_seed(0);
    *reference.radiation = (*scene.radiation).clone();
    let mut restored = Simulation::with_seed(0);
    *restored.radiation = save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.state_hash(), reference.state_hash());
    let before_decay = reference.radiation.cell_level(DOG_CELL).to_bits();
    let initial_hash = reference.state_hash();

    for frame in 16..110 {
        for world in [&mut reference, &mut restored] {
            world.radiation.tick_decay(
                frame,
                &rules,
                scene.resolved_terrain.as_ref(),
                &mut crate::sim::light_sources::LightingSources::default(),
            );
        }
        assert_eq!(
            save_codec::serialize(&restored.radiation).unwrap(),
            save_codec::serialize(&reference.radiation).unwrap(),
            "retained cell bits/site timers after frame{frame}"
        );
        assert_eq!(
            restored.state_hash(),
            reference.state_hash(),
            "numeric-state hash continuation frame{frame}"
        );
    }
    assert_ne!(
        reference.radiation.cell_level(DOG_CELL).to_bits(),
        before_decay,
        "the comparison must execute real field decay"
    );
    assert_ne!(
        reference.state_hash(),
        initial_hash,
        "the existing world hash must observe changed radiation state"
    );
}
