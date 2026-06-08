use crate::map::houses::{HouseAllianceMap, is_allied_with};
use crate::rules::object_type::ObjectType;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::spy_infiltration::InfiltrationEffect;

#[derive(Clone, Copy)]
pub(crate) enum SuperWeaponEvaStage {
    Ready,
    Activated,
    Detected,
}

pub(crate) fn resolved_superweapon_eva<'a>(
    sw: &'a crate::rules::superweapon_type::SuperWeaponType,
    stage: SuperWeaponEvaStage,
    stock: Option<&'static str>,
    ares: bool,
) -> Option<&'a str> {
    if ares && let Some(eva) = sw.ares_eva() {
        return match stage {
            SuperWeaponEvaStage::Ready => eva.ready(),
            SuperWeaponEvaStage::Activated => eva.activated(),
            SuperWeaponEvaStage::Detected => eva.detected(),
        };
    }
    stock
}

pub(crate) const EVA_NEW_RALLY_POINT_ESTABLISHED: &str = "EVA_NewRallyPointEstablished";

pub(crate) const EVA_STRUCTURE_SOLD: &str = "EVA_StructureSold";

pub(crate) const EVA_REPAIRING: &str = "EVA_Repairing";

pub(crate) const EVA_BUILDING_CAPTURED: &str = "EVA_BuildingCaptured";

pub(crate) const EVA_TECH_BUILDING_LOST: &str = "EVA_TechBuildingLost";

pub(crate) const EVA_PLAYER_DEFEATED: &str = "EVA_PlayerDefeated";

const EVA_RADAR_SABOTAGED: &str = "EVA_RadarSabotaged";

const EVA_BUILDING_INF_RADAR_SABOTAGED: &str = "EVA_BuildingInfRadarSabotaged";

const EVA_POWER_SABOTAGED: &str = "EVA_PowerSabotaged";

const EVA_BUILDING_INFILTRATED: &str = "EVA_BuildingInfiltrated";

const EVA_ENEMY_BASE_POWERED_DOWN: &str = "EVA_EnemyBasePoweredDown";

const EVA_CASH_STOLEN: &str = "EVA_CashStolen";

const EVA_BUILDING_INF_CASH_STOLEN: &str = "EVA_BuildingInfCashStolen";

const EVA_TECHNOLOGY_STOLEN: &str = "EVA_TechnologyStolen";

const EVA_NEW_TECHNOLOGY_ACQUIRED: &str = "EVA_NewTechnologyAcquired";

pub(crate) fn super_weapon_ready_event(kind: SuperWeaponKind) -> Option<&'static str> {
    Some(match kind {
        SuperWeaponKind::MultiMissile => "EVA_NuclearMissileReady",
        SuperWeaponKind::IronCurtain => "EVA_IronCurtainReady",
        SuperWeaponKind::LightningStorm => "EVA_LightningStormReady",
        SuperWeaponKind::ChronoSphere => "EVA_ChronosphereReady",
        SuperWeaponKind::ChronoWarp
        | SuperWeaponKind::NoEffect
        | SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::UnitDelivery
        | SuperWeaponKind::HunterSeeker
        | SuperWeaponKind::Protect
        | SuperWeaponKind::Battery
        | SuperWeaponKind::SonarPulse
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::Firestorm
        | SuperWeaponKind::DropPod

        | SuperWeaponKind::IonCannon => return None,
        SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop => "EVA_ReinforcementsReady",
        SuperWeaponKind::PsychicDominator => "EVA_PsychicDominatorReady",
        SuperWeaponKind::SpyPlane => "EVA_SpyPlaneReady",
        SuperWeaponKind::GeneticConverter => "EVA_GeneticMutatorReady",
        SuperWeaponKind::ForceShield => "EVA_ForceShieldReady",
        SuperWeaponKind::PsychicReveal => "EVA_PsychicRevealReady",
    })
}

pub(crate) fn super_weapon_detected_event(
    kind: SuperWeaponKind,
    list_index: usize,
) -> Option<&'static str> {

    if kind.is_extension() {
        return None;
    }
    match list_index {
        0 => Some("EVA_NuclearSiloDetected"),
        1 => Some("EVA_IronCurtainDetected"),
        2 => Some("EVA_WeatherDeviceReady"),
        3 => Some("EVA_ChronosphereDetected"),
        7 => Some("EVA_PsychicDominatorDetected"),
        9 => Some("EVA_GeneticMutatorDetected"),
        _ => None,
    }
}

pub(crate) fn super_weapon_detected_allowed(
    alliances: &HouseAllianceMap,
    owner_name: &str,
    local_name: &str,
    local_defeated: bool,
    game_mode_nonzero: bool,
    aux_building_satisfied: bool,
) -> bool {
    !owner_name.eq_ignore_ascii_case(local_name)
        && !is_allied_with(alliances, owner_name, local_name)
        && !local_defeated
        && game_mode_nonzero
        && aux_building_satisfied
}

pub(crate) fn capture_eva_events(
    tech_building: bool,
    radar_accepted: bool,
    capture_eva_event: Option<&str>,
    tech_lost_event: Option<&str>,
    local_is_old_owner: bool,
    local_is_new_owner: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    if !(local_is_old_owner || local_is_new_owner) {
        return lines;
    }
    if tech_building {
        if local_is_old_owner && let Some(event) = tech_lost_event {
            lines.push(event.to_string());
        }
        if local_is_new_owner && let Some(event) = capture_eva_event {
            lines.push(event.to_string());
        }
    } else if radar_accepted {
        lines.push(EVA_BUILDING_CAPTURED.to_string());
    }
    lines
}

pub(crate) fn infiltration_eva_events(
    effect: InfiltrationEffect,
    radar_accepted: bool,
    local_is_owner: bool,
    local_is_infiltrator: bool,
) -> Vec<String> {
    let owner = local_is_owner && radar_accepted;
    let infiltrator = local_is_infiltrator && radar_accepted;
    let mut lines: Vec<&str> = Vec::new();
    match effect {
        InfiltrationEffect::Radar { owner_spy_sat } => {
            if owner && !owner_spy_sat {
                lines.push(EVA_RADAR_SABOTAGED);
            }
            if infiltrator && !owner_spy_sat {
                lines.push(EVA_BUILDING_INF_RADAR_SABOTAGED);
            }
        }

        InfiltrationEffect::Power => {
            if owner {
                lines.push(EVA_POWER_SABOTAGED);
            } else if infiltrator {
                lines.extend([EVA_BUILDING_INFILTRATED, EVA_ENEMY_BASE_POWERED_DOWN]);
            }
        }
        InfiltrationEffect::Tech | InfiltrationEffect::Factory => {
            if owner {
                lines.push(EVA_TECHNOLOGY_STOLEN);
            }
            if infiltrator {
                lines.extend([EVA_BUILDING_INFILTRATED, EVA_NEW_TECHNOLOGY_ACQUIRED]);
            }
        }
        InfiltrationEffect::SuperWeapon => {
            if local_is_owner || infiltrator {
                lines.push(EVA_BUILDING_INFILTRATED);
            }
        }
        InfiltrationEffect::Cash => {
            if owner {
                lines.push(EVA_CASH_STOLEN);
            }
            if infiltrator {
                lines.push(EVA_BUILDING_INF_CASH_STOLEN);
            }
        }
        InfiltrationEffect::None => {}

        InfiltrationEffect::Ares(arms) => {
            let either = owner || infiltrator;
            if let Some(owner_spy_sat) = arms.radar_reset
                && !owner_spy_sat
            {
                if owner {
                    lines.push(EVA_RADAR_SABOTAGED);
                }
                if infiltrator {
                    lines.push(EVA_BUILDING_INF_RADAR_SABOTAGED);
                }
            }
            if arms.power_outage {
                if owner {
                    lines.push(EVA_POWER_SABOTAGED);
                }
                if infiltrator {
                    lines.extend([EVA_BUILDING_INFILTRATED, EVA_ENEMY_BASE_POWERED_DOWN]);
                }
            }
            if arms.tech_stolen {
                if owner {
                    lines.push(EVA_TECHNOLOGY_STOLEN);
                }
                if infiltrator {
                    lines.extend([EVA_BUILDING_INFILTRATED, EVA_NEW_TECHNOLOGY_ACQUIRED]);
                }
            }
            if arms.undo_reverse_engineer {
                if owner {
                    lines.push(EVA_BUILDING_INFILTRATED);
                }
                if infiltrator {
                    lines.push(EVA_BUILDING_INFILTRATED);
                }
            }
            for applied in [arms.supers_reset, arms.super_granted] {
                if applied && either {
                    lines.push(EVA_BUILDING_INFILTRATED);
                }
            }
            if arms.cash_stolen {
                if owner {
                    lines.push(EVA_CASH_STOLEN);
                }
                if infiltrator {
                    lines.push(EVA_BUILDING_INF_CASH_STOLEN);
                }
            }
            if arms.veterancy_stolen {
                if owner {
                    lines.push(EVA_TECHNOLOGY_STOLEN);
                }
                if infiltrator {
                    lines.extend([EVA_BUILDING_INFILTRATED, EVA_NEW_TECHNOLOGY_ACQUIRED]);
                }
            }
            for revealed in [arms.production_revealed, arms.radar_revealed] {
                if revealed && either {
                    lines.push(EVA_BUILDING_INFILTRATED);
                }
            }
        }
    }
    lines.into_iter().map(str::to_string).collect()
}

pub(crate) fn rally_point_announces(obj: &ObjectType) -> bool {
    !obj.construction_yard && !obj.resource_destination
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn ready_table_follows_the_type_index_jump_table() {
        use SuperWeaponKind as K;
        assert_eq!(super_weapon_ready_event(K::GenericWarhead), None);
        assert_eq!(
            super_weapon_ready_event(K::MultiMissile),
            Some("EVA_NuclearMissileReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::IronCurtain),
            Some("EVA_IronCurtainReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::LightningStorm),
            Some("EVA_LightningStormReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::ChronoSphere),
            Some("EVA_ChronosphereReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::ChronoWarp),
            None,
            "case 4 jumps past PlayEVA"
        );
        assert_eq!(
            super_weapon_ready_event(K::ParaDrop),
            Some("EVA_ReinforcementsReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::AmerParaDrop),
            Some("EVA_ReinforcementsReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::PsychicDominator),
            Some("EVA_PsychicDominatorReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::SpyPlane),
            Some("EVA_SpyPlaneReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::GeneticConverter),
            Some("EVA_GeneticMutatorReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::ForceShield),
            Some("EVA_ForceShieldReady")
        );
        assert_eq!(
            super_weapon_ready_event(K::PsychicReveal),
            Some("EVA_PsychicRevealReady")
        );
    }

    #[test]
    fn detected_table_follows_the_list_index_jump_table() {
        assert_eq!(
            super_weapon_detected_event(SuperWeaponKind::MultiMissile, 0),
            Some("EVA_NuclearSiloDetected")
        );
        assert_eq!(
            super_weapon_detected_event(SuperWeaponKind::MultiMissile, 1),
            Some("EVA_IronCurtainDetected")
        );
        assert_eq!(
            super_weapon_detected_event(SuperWeaponKind::MultiMissile, 2),
            Some("EVA_WeatherDeviceReady")
        );
        assert_eq!(
            super_weapon_detected_event(SuperWeaponKind::MultiMissile, 3),
            Some("EVA_ChronosphereDetected")
        );
        for silent in [4, 5, 6, 8, 10, 11, 12] {
            assert_eq!(
                super_weapon_detected_event(SuperWeaponKind::MultiMissile, silent),
                None,
                "index {silent}"
            );
        }
        assert_eq!(
            super_weapon_detected_event(SuperWeaponKind::MultiMissile, 7),
            Some("EVA_PsychicDominatorDetected")
        );
        assert_eq!(
            super_weapon_detected_event(SuperWeaponKind::MultiMissile, 9),
            Some("EVA_GeneticMutatorDetected")
        );
    }

    #[test]
    fn detected_listener_gates_match_native_order() {
        let mut alliances = HouseAllianceMap::new();
        assert!(super_weapon_detected_allowed(
            &alliances,
            "Russians",
            "Americans",
            false,
            true,
            true
        ));
        assert!(!super_weapon_detected_allowed(
            &alliances,
            "Americans",
            "Americans",
            false,
            true,
            true
        ));
        assert!(!super_weapon_detected_allowed(
            &alliances,
            "Russians",
            "Americans",
            true,
            true,
            true
        ));
        assert!(!super_weapon_detected_allowed(
            &alliances,
            "Russians",
            "Americans",
            false,
            false,
            true
        ));
        assert!(!super_weapon_detected_allowed(
            &alliances,
            "Russians",
            "Americans",
            false,
            true,
            false
        ));

        alliances
            .entry("RUSSIANS".to_string())
            .or_default()
            .insert("AMERICANS".to_string());
        assert!(!super_weapon_detected_allowed(
            &alliances,
            "Russians",
            "Americans",
            false,
            true,
            true
        ));
        assert!(super_weapon_detected_allowed(
            &alliances,
            "Americans",
            "Russians",
            false,
            true,
            true
        ));
    }

    #[test]
    fn unit_delivery_superweapon_has_no_native_eva_even_in_a_stock_list_slot() {
        for index in 0..12 {
            assert_eq!(
                super_weapon_detected_event(SuperWeaponKind::UnitDelivery, index),
                None
            );
        }
        assert_eq!(
            super_weapon_ready_event(SuperWeaponKind::UnitDelivery),
            None
        );
    }

    #[test]
    fn capture_lines_follow_the_change_owner_block() {

        assert_eq!(
            capture_eva_events(false, true, None, Some(EVA_TECH_BUILDING_LOST), false, true),
            vec![EVA_BUILDING_CAPTURED.to_string()]
        );
        assert_eq!(
            capture_eva_events(false, true, None, Some(EVA_TECH_BUILDING_LOST), true, false),
            vec![EVA_BUILDING_CAPTURED.to_string()]
        );
        assert!(
            capture_eva_events(
                false,
                false,
                None,
                Some(EVA_TECH_BUILDING_LOST),
                true,
                false
            )
            .is_empty()
        );
        assert!(
            capture_eva_events(
                false,
                true,
                None,
                Some(EVA_TECH_BUILDING_LOST),
                false,
                false
            )
            .is_empty()
        );

        assert_eq!(
            capture_eva_events(
                true,
                false,
                Some("EVA_OilRefineryCaptured"),
                Some(EVA_TECH_BUILDING_LOST),
                false,
                true
            ),
            vec!["EVA_OilRefineryCaptured".to_string()]
        );
        assert_eq!(
            capture_eva_events(
                true,
                false,
                Some("EVA_OilRefineryCaptured"),
                Some(EVA_TECH_BUILDING_LOST),
                true,
                false
            ),
            vec![EVA_TECH_BUILDING_LOST.to_string()]
        );
        assert!(
            capture_eva_events(true, false, None, Some(EVA_TECH_BUILDING_LOST), false, true)
                .is_empty()
        );
        assert!(
            capture_eva_events(true, true, None, Some(EVA_TECH_BUILDING_LOST), false, false)
                .is_empty()
        );

        assert_eq!(
            capture_eva_events(true, false, None, Some("EVA_OurOilLost"), true, false),
            vec!["EVA_OurOilLost".to_string()]
        );
        assert!(capture_eva_events(true, false, None, None, true, false).is_empty());
    }

    #[test]
    fn rally_line_skips_construction_yards_and_resource_destinations() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=GAWEAP\n\
             [GACNST]\nStrength=1000\nArmor=wood\nConstructionYard=yes\n\
             [GAREFN]\nStrength=1000\nArmor=wood\nRefinery=yes\nDockUnload=yes\nResourceDestination=yes\n\
             [GAWEAP]\nStrength=1000\nArmor=wood\nFactory=UnitType\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rally test rules should parse");
        assert!(rally_point_announces(
            rules.object("GAWEAP").expect("GAWEAP")
        ));
        assert!(!rally_point_announces(
            rules.object("GACNST").expect("GACNST")
        ));
        assert!(!rally_point_announces(
            rules.object("GAREFN").expect("GAREFN")
        ));
    }

    fn retail_temporal_warning_runtime(
        target_type: &str,
    ) -> Option<(
        crate::sim::runtime::SimRuntime,
        crate::sim::intern::InternedId,
        crate::sim::intern::InternedId,
        u64,
        u64,
    )> {
        use crate::sim::house_state::HouseState;
        use crate::sim::overlay_grid::OverlayGrid;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::Simulation;

        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
        let rules = retail.rules;
        let mut sim = Simulation::with_seed(0x4F93_E000);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let local = sim.intern("YuriCountry");
        let enemy = sim.intern("Americans");
        for owner in [local, enemy] {
            let side = rules
                .country_side_index(sim.interner().resolve(owner))
                .expect("the stock country has a Side")
                .0;
            let mut house = HouseState::new(owner, side, Some(owner), true, 50_000, 10);
            house.project_country_mults(&rules, sim.interner());
            sim.houses_mut_for_test().register(house);
        }
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);

        let ore_id = rules
            .overlay_registry()
            .id_for_name("TIB01")
            .expect("stock ore overlay");
        let mut ore = OverlayGrid::new(32, 32);
        for ry in 19..=21 {
            for rx in 23..=25 {
                ore.place_overlay(rx, ry, ore_id, 11);
                ore.recalculate_runtime_cell(
                    sim.resolved_terrain_mut_for_test()
                        .as_mut()
                        .expect("arena terrain"),
                    rules.overlay_registry(),
                    (rx, ry),
                );
            }
        }
        *sim.overlay_grid_mut_for_test() = Some(ore);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        sim.fog_mut_for_test().reveal_all_for_owner(local);
        for (kind, rx) in [("YACNST", 4), ("YAPOWR", 12)] {
            sim.spawn_object_at_height(kind, "YuriCountry", rx, 4, 0, 0, &rules)
                .unwrap_or_else(|| panic!("healthy stock base prerequisite {kind}"));
        }
        let target = sim
            .spawn_object_at_height(target_type, "YuriCountry", 20, 20, 0, 0, &rules)
            .unwrap_or_else(|| panic!("healthy stock target {target_type}"));

        let attacker = sim
            .spawn_object_at_height("CLEG", "Americans", 6, 20, 0, 0, &rules)
            .expect("stock hostile Chrono Legionnaire");
        let resources = SimResources::new(rules);
        Some((
            SimRuntime {
                simulation: sim,
                resources: resources.into(),
            },
            local,
            enemy,
            target,
            attacker,
        ))
    }

    #[test]
    fn retail_temporal_deployed_miner_warning_and_release_use_the_miner_cue() {
        use crate::app::match_runtime::sound_dispatch::dispatch_sim_sound_events;
        use crate::audio::events::{GameSoundEvent, SoundEventQueue};
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::radar::{RadarEventRequest, RadarEventType};
        use crate::sim::world::{FrameEffects, SimSoundEvent, TickLane};

        for (target_type, expected_miner, expected_radar, expected_eva, expected_siren) in [
            (
                "YAREFN",
                true,
                RadarEventType::HarvesterUnderAttack,
                "EVA_OreMinerUnderAttack",
                false,
            ),
            (
                "YAPOWR",
                false,
                RadarEventType::BaseUnderAttack,
                "EVA_OurBaseIsUnderAttack",
                true,
            ),
        ] {
            let Some((mut runtime, local, enemy, target, attacker)) =
                retail_temporal_warning_runtime(target_type)
            else {
                return;
            };
            let health = runtime
                .simulation
                .entities()
                .get(target)
                .unwrap()
                .health
                .current();
            for _ in 0..8 {
                let due = runtime.simulation.take_due_commands();
                let frame = runtime
                    .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
                    .expect("settled retail base frame");
                assert!(
                    frame
                        .sound_events
                        .iter()
                        .all(|event| { !matches!(event, SimSoundEvent::UnderAttack { .. }) })
                );
            }
            assert!(
                !runtime
                    .simulation
                    .entities()
                    .get(target)
                    .unwrap()
                    .is_warped_out()
            );
            let attack = CommandEnvelope::new(
                enemy,
                runtime.simulation.session().tick() + 1,
                Command::Attack {
                    attacker_id: attacker,
                    target_id: target,
                },
            );
            runtime.simulation.queue_command(attack.clone());
            let mut attack_dispatched = false;
            let mut notice_seen = false;
            for _ in 0..1024 {
                let due = runtime.simulation.take_due_commands();
                let mut frame = runtime
                    .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
                    .expect("ordinary retail Temporal attack frame");
                attack_dispatched |= frame
                    .take_admitted_commands()
                    .iter()
                    .any(|command| command.payload == attack.payload);
                let Some((miner, radar)) = frame.sound_events.iter().find_map(|event| {
                    if let SimSoundEvent::UnderAttack {
                        owner,
                        miner,
                        radar,
                        ..
                    } = event
                        && *owner == local
                    {
                        Some((*miner, *radar))
                    } else {
                        None
                    }
                }) else {
                    continue;
                };
                assert!(
                    attack_dispatched,
                    "the real Attack event must reach its receiver"
                );
                let victim = runtime.simulation.entities().get(target).unwrap();
                assert_eq!(victim.temporal.chain_head(), Some(attacker));
                assert_eq!(victim.health.current(), health);
                assert_eq!(victim.owner(), local);
                assert_eq!(
                    (miner, radar.event_type),
                    (expected_miner, expected_radar),
                    "{target_type}: the actual first-head notice must use HouseNotify's stock subtype"
                );

                let radar_accepted = true;
                let mut admitted = Vec::<RadarEventRequest>::new();
                let mut output = SoundEventQueue::new();
                dispatch_sim_sound_events(
                    frame.sound_events.iter().cloned(),
                    runtime.simulation.client_world(),
                    &runtime.resources.rules,
                    Some("YuriCountry"),
                    &mut |request| {
                        admitted.push(request);
                        radar_accepted
                    },
                    &mut output,
                    None,
                );
                assert_eq!(admitted, [radar], "one real local radar admission request");
                let sounds = output.drain();
                assert!(sounds.iter().any(|event| {
                    matches!(event, GameSoundEvent::Eva { event, .. } if event == expected_eva)
                }));
                let wrong_eva = if expected_miner {
                    "EVA_OurBaseIsUnderAttack"
                } else {
                    "EVA_OreMinerUnderAttack"
                };
                assert!(!sounds.iter().any(|event| {
                    matches!(event, GameSoundEvent::Eva { event, .. } if event == wrong_eva)
                }));
                assert_eq!(
                    sounds.iter().any(|event| {
                        matches!(event, GameSoundEvent::BaseUnderAttackSfx { .. })
                    }),
                    expected_siren,
                    "{target_type}: the ore-miner jump must skip the shared base siren"
                );
                notice_seen = true;
                break;
            }
            assert!(
                notice_seen,
                "the stock {target_type} must receive the real beam"
            );

            for _ in 0..4 {
                let due = runtime.simulation.take_due_commands();
                let frame = runtime
                    .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
                    .expect("held first-head frame");
                assert!(
                    frame
                        .sound_events
                        .iter()
                        .all(|event| { !matches!(event, SimSoundEvent::UnderAttack { .. }) })
                );
                assert!(
                    runtime
                        .simulation
                        .entities()
                        .get(target)
                        .unwrap()
                        .is_warped_out()
                );
            }
            runtime.simulation.queue_command(CommandEnvelope::new(
                enemy,
                runtime.simulation.session().tick() + 1,
                Command::Stop {
                    entity_id: attacker,
                },
            ));
            let mut released = false;
            for _ in 0..128 {
                let due = runtime.simulation.take_due_commands();
                let frame = runtime
                    .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
                    .expect("ordinary Stop/release frame");
                assert!(
                    frame
                        .sound_events
                        .iter()
                        .all(|event| { !matches!(event, SimSoundEvent::UnderAttack { .. }) })
                );
                let victim = runtime
                    .simulation
                    .entities()
                    .get(target)
                    .expect("not erased");
                assert_eq!(victim.owner(), local);
                assert_eq!(victim.health.current(), health);
                if !victim.is_warped_out() {
                    assert!(victim.building_online());
                    released = true;
                    break;
                }
            }
            assert!(
                released,
                "Stop must release and preserve the stock {target_type}"
            );
        }
    }

    #[test]
    fn ares_infiltration_lines_follow_each_applied_arm() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::spy_infiltration::{AresInfiltrationArms, InfiltrationEffect};
        let effect = InfiltrationEffect::Ares(AresInfiltrationArms {
            radar_reset: Some(false),
            super_granted: true,
            cash_stolen: true,
            ..Default::default()
        });
        assert_eq!(
            infiltration_eva_events(effect, true, false, true),
            [
                "EVA_BuildingInfRadarSabotaged",
                "EVA_BuildingInfiltrated",
                "EVA_BuildingInfCashStolen"
            ]
        );
        assert_eq!(
            infiltration_eva_events(effect, true, true, false),
            [
                "EVA_RadarSabotaged",
                "EVA_BuildingInfiltrated",
                "EVA_CashStolen"
            ]
        );
        assert!(infiltration_eva_events(effect, false, true, false).is_empty());
    }

    #[test]
    fn ares_stolen_tech_lines_follow_the_power_outage() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::spy_infiltration::{AresInfiltrationArms, InfiltrationEffect};
        let effect = InfiltrationEffect::Ares(AresInfiltrationArms {
            power_outage: true,
            tech_stolen: true,
            ..Default::default()
        });
        assert_eq!(
            infiltration_eva_events(effect, true, true, false),
            ["EVA_PowerSabotaged", "EVA_TechnologyStolen"]
        );
        assert_eq!(
            infiltration_eva_events(effect, true, false, true),
            [
                "EVA_BuildingInfiltrated",
                "EVA_EnemyBasePoweredDown",
                "EVA_BuildingInfiltrated",
                "EVA_NewTechnologyAcquired"
            ]
        );
    }
}
