use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{
    EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TerrainDamageEvent,
};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::cell_content::cell_objects;

fn members<'w>(
    occupancy: &'w OccupancyGrid,
    terrain_objects: &'w TerrainObjectStore,
    rx: u16,
    ry: u16,
) -> impl Iterator<Item = CellObjectMember> + 'w {
    cell_objects(occupancy, terrain_objects, (rx, ry), MovementLayer::Ground)
}

pub(super) fn apply(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    rx: u16,
    ry: u16,
    frame_effects: &mut FrameEffects<'_>,
) {
    let warhead_ref = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let mut current = members(&sim.substrate.occupancy, &sim.terrain_objects, rx, ry).next();
    while let Some(member) = current {

        let next = {
            let mut current_list = members(&sim.substrate.occupancy, &sim.terrain_objects, rx, ry);
            current_list.find(|candidate| *candidate == member);
            current_list.next()
        };
        match member {
            CellObjectMember::Entity(stable_id) => {
                if let Some(entity) = sim.substrate.entities.get(stable_id) {

                    let event = EntityDamageEvent::direct_receiver(
                        stable_id,
                        entity.health.current(),
                        0,
                        RAD_NO_ATTACKER,
                        None,
                        warhead_ref,
                        ReceiverCallFlags {
                            ignore_defenses: true,
                            arg6: true,
                        },
                    );
                    sim.commit_direct_damage_receiver(rules, registry, event, frame_effects);
                }
            }
            CellObjectMember::Terrain(stable_id) => {
                if let Some(terrain) = sim.terrain_objects.objects().get(&stable_id) {
                    let event = TerrainDamageEvent {
                        damage_writeback: None,
                        stable_id,
                        rx,
                        ry,
                        damage: terrain.health(),
                        distance_leptons: 0,
                        warhead_ref,
                        near_center_ic_isolation_eligible: false,
                    };
                    sim.commit_direct_terrain_damage_receiver(
                        rules,
                        registry,
                        event,
                        true,
                        frame_effects,
                    );
                }
            }
        }
        current = next;
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::LifecycleTestEvent;

    fn world(rules: &RuleSet) -> Simulation {
        let mut sim = Simulation::with_seed(31);
        crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, rules);
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            rules,
        );
        let cells = (0..8)
            .flat_map(|y| {
                (0..8).map(move |x| {
                    crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                })
            })
            .collect();
        *sim.resolved_terrain =
            Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(8, 8, cells));
        sim
    }

    fn place(sim: &mut Simulation, rules: &RuleSet, name: &str, x: u16) -> u64 {
        let id = sim
            .construct_object_limbo_at_height(
                name,
                "Americans",
                x,
                4,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();

        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_location(crate::sim::components::DriveCoord {
                x: i32::from(x) * 256 + 128,
                y: 4 * 256 + 128,
                z: 0,
            });
        sim.reveal(id);
        id
    }

    fn stock_cascade_rules() -> RuleSet {

        let art = IniFile::from_str(&format!(
            "{}\n{}",
            crate::rules::retail_ini_fixture::GI_ART_EXCERPT,
            crate::rules::retail_ini_fixture::TRST_ART_EXCERPT
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n1=TERROR\n[VehicleTypes]\n0=MTNK\n\
             [AircraftTypes]\n[BuildingTypes]\n0=BUNK\n[CombatDamage]\nC4Warhead=Super\n\
             [E1]\nImage=GI\nStrength=125\nArmor=none\nSpeed=4\nDieSound=GIDie\n\
             [TERROR]\nImage=TRST\nStrength=75\nArmor=flak\nSpeed=6\nExplodes=yes\nDeathWeapon=TerrorBomb\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
             [BUNK]\nStrength=1000\nDieSound=BuildingDie\n\
             [TerrorBomb]\nDamage=225\nWarhead=TerrorBombWH\nSuicide=yes\n\
             [Warheads]\n0=Super\n1=TerrorBombWH\n\
             [Super]\nInfDeath=2\nPenetratesBunker=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [TerrorBombWH]\nInfDeath=4\nCellSpread=2\nPercentAtMax=.5\n\
             Verses=150%,100%,100%,90%,50%,50%,100%,150%,30%,100%,100%\n",
        ), &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    #[test]
    fn bridge_ground_zero_health_building_skips_the_techno_death_tail() {
        use crate::sim::world::SimSoundEvent;
        let rules = stock_cascade_rules();
        let mut sim = world(&rules);
        let building = place(&mut sim, &rules, "BUNK", 4);
        sim.substrate
            .entities
            .get_mut(building)
            .unwrap()
            .health
            .set_for_test(0);
        apply(
            &mut sim,
            &rules,
            None,
            4,
            4,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(!sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::VocAt { .. }
                | SimSoundEvent::VocAtCoord { .. }
                | SimSoundEvent::EntityDied { .. }
        )));
        assert!(
            sim.substrate
                .entities
                .get(building)
                .unwrap()
                .lifecycle
                .object_alive()
        );
        assert!(sim.substrate.pending_delete.is_empty());
    }

    #[test]
    fn bridge_ground_forced_c4_leaves_a_retail_bridge_repair_hut_untouched() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let hut_type = rules.object("CABHUT").expect("retail CABHUT");
        assert!(hut_type.bridge_repair_hut && hut_type.immune);
        let mut sim = world(&rules);
        let hut = place(&mut sim, &rules, "CABHUT", 4);
        assert_eq!(
            members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4).collect::<Vec<_>>(),
            vec![CellObjectMember::Entity(hut)]
        );
        apply(
            &mut sim,
            &rules,
            None,
            4,
            4,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let hut = sim.substrate.entities.get(hut).unwrap();
        assert_eq!(hut.health.current(), hut_type.strength);
        assert!(hut.lifecycle.object_alive());
        assert!(sim.substrate.pending_delete.is_empty());
    }

    #[test]
    fn bridge_ground_forced_super_damages_an_occupied_tank_bunker() {

        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n[VehicleTypes]\n0=TANK\n[AircraftTypes]\n\
             [BuildingTypes]\n0=NATBNK\n[TANK]\nStrength=100\nSpeed=4\n\
             [NATBNK]\nStrength=1000\nTankBunker=yes\n\
             [CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
             [Super]\nInfDeath=2\nPenetratesBunker=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            ),
            &IniFile::from_str("[NATBNK]\nFoundation=2x2\n"),
        )
        .unwrap();
        let mut sim = world(&rules);
        let bunker = place(&mut sim, &rules, "NATBNK", 3);
        let occupant = place(&mut sim, &rules, "TANK", 6);
        crate::sim::docking::bunker_link::install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            bunker,
            occupant,
            &rules,
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(bunker)
                .unwrap()
                .bunker
                .occupant(),
            Some(occupant)
        );
        assert_eq!(
            members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4).collect::<Vec<_>>(),
            vec![CellObjectMember::Entity(bunker)]
        );
        apply(
            &mut sim,
            &rules,
            None,
            4,
            4,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.entities.get(bunker).unwrap().health.current(),
            0
        );
    }

    #[test]
    fn bridge_ground_dispatches_terrain_and_keeps_stock_wood_gate() {
        use crate::map::overlay::TerrainObject;
        use crate::sim::terrain_object::TerrainObjectLifecycle;
        for wood in [false, true] {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
                 [TerrainTypes]\n0=TREE\n[TREE]\nStrength=100\nTemperateOccupationBits=7\n\
                 [CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n\
                 [C4]\nWood={}\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
                if wood { "yes" } else { "no" },
            )))
            .unwrap();
            let mut sim = world(&rules);
            crate::sim::terrain_spawn::seed_terrain_animations(
                &mut sim,
                &[TerrainObject {
                    rx: 4,
                    ry: 4,
                    name: "TREE".into(),
                }],
                &rules,
                false,
            );
            let id = sim.terrain_objects.cell_index()[&(4, 4)];
            assert_eq!(
                members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4).collect::<Vec<_>>(),
                vec![CellObjectMember::Terrain(id)]
            );
            apply(
                &mut sim,
                &rules,
                None,
                4,
                4,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let tree = &sim.terrain_objects.objects()[&id];
            if wood {
                assert_eq!(tree.health(), 0);
                assert_eq!(tree.lifecycle(), TerrainObjectLifecycle::Destroyed);
                assert!(!tree.in_logic_vector());
                assert!(
                    members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4)
                        .next()
                        .is_none()
                );
                assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0);
            } else {
                assert_eq!(tree.health(), 100);
                assert!(tree.is_live());
                assert_eq!(sim.terrain_objects.cell_index()[&(4, 4)], id);
            }
        }
    }

    #[test]
    fn bridge_ground_stops_after_nested_death_removes_captured_successor() {

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=NEXT\n1=TAIL\n[VehicleTypes]\n0=HEAD\n\
             [AircraftTypes]\n[BuildingTypes]\n[CombatDamage]\nC4Warhead=Super\n\
             [HEAD]\nStrength=100\nArmor=light\nSpeed=4\nExplodes=yes\nDeathWeapon=Boom\n\
             [NEXT]\nStrength=1\nArmor=none\nSpeed=4\n\
             [TAIL]\nStrength=100\nArmor=heavy\nSpeed=4\n\
             [Boom]\nDamage=100\nWarhead=EXP\n[Warheads]\n0=Super\n1=EXP\n\
             [Super]\nInfDeath=2\nPenetratesBunker=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [EXP]\nCellSpread=0.5\nPercentAtMax=1\nInfDeath=3\n\
             Verses=100%,100%,100%,100%,100%,0%,100%,100%,100%,100%,100%\n",
        ))
        .unwrap();
        let mut sim = world(&rules);
        let tail = place(&mut sim, &rules, "TAIL", 4);
        let next = place(&mut sim, &rules, "NEXT", 4);
        let head = place(&mut sim, &rules, "HEAD", 4);
        assert_eq!(
            members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4).collect::<Vec<_>>(),
            vec![
                CellObjectMember::Entity(head),
                CellObjectMember::Entity(next),
                CellObjectMember::Entity(tail),
            ]
        );
        apply(
            &mut sim,
            &rules,
            None,
            4,
            4,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.entities.get(head).unwrap().health.current(),
            0
        );
        assert_eq!(
            sim.substrate.entities.get(next).unwrap().health.current(),
            0
        );
        assert_eq!(
            sim.substrate.entities.get(tail).unwrap().health.current(),
            100
        );
        assert_eq!(
            members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4).collect::<Vec<_>>(),
            vec![CellObjectMember::Entity(tail)]
        );
    }

    #[test]
    fn bridge_ground_uses_membership_order_and_nonanchor_building_foundation() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=BIG\n[E1]\nStrength=100\nSpeed=4\n\
             [BIG]\nStrength=1000\n\
             [CombatDamage]\nC4Warhead=KILL\n[Warheads]\n0=KILL\n\
             [KILL]\nInfDeath=3\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n",
            ),
            &IniFile::from_str("[BIG]\nFoundation=2x1\n"),
        )
        .unwrap();
        let mut sim = Simulation::with_seed(31);
        crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, &rules);
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            &rules,
        );
        let cells = (0..8)
            .flat_map(|y| {
                (0..8).map(move |x| {
                    crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                })
            })
            .collect();
        *sim.resolved_terrain =
            Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(8, 8, cells));
        let mut create = |name, x, marked| {
            let id = sim
                .construct_object_limbo_at_height(
                    name,
                    "Americans",
                    x,
                    4,
                    0,
                    0,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();

            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .position
                .put_location(crate::sim::components::DriveCoord {
                    x: i32::from(x) * 256 + 128,
                    y: 4 * 256 + 128,
                    z: 0,
                });
            if marked {
                sim.reveal(id);
            }
            id
        };
        let older = create("E1", 4, true);
        let newer = create("E1", 4, true);
        let building = create("BIG", 3, true);
        let unmarked = create("E1", 4, false);
        assert_eq!(
            members(&sim.substrate.occupancy, &sim.terrain_objects, 4, 4).collect::<Vec<_>>(),
            vec![
                CellObjectMember::Entity(newer),
                CellObjectMember::Entity(older),
                CellObjectMember::Entity(building),
            ]
        );
        apply(
            &mut sim,
            &rules,
            None,
            4,
            4,
            &mut crate::sim::world::FrameEffects::default(),
        );
        for id in [older, newer, building] {
            assert_eq!(
                sim.substrate.entities.get(id).unwrap().health.current(),
                0,
                "receiver {id}"
            );
        }
        assert!(
            sim.substrate
                .entities
                .get(unmarked)
                .unwrap()
                .health
                .current()
                > 0
        );
        let order: Vec<_> = sim
            .lifecycle_test_events_for_test()
            .iter()
            .filter_map(|event| {
                if let LifecycleTestEvent::UninitClassPre { stable_id } = event {
                    [older, newer].contains(stable_id).then_some(*stable_id)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            order,
            vec![newer, older],
            "native cell-list order, not ascending stable IDs"
        );
    }
}
