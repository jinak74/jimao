use super::eva_producers;
use crate::audio::events::{GameSoundEvent, SoundEventQueue, SoundSource};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::{ClientWorld, SimSoundEvent, Simulation};

#[cfg(all(test, tests_app_match))]
#[path = "bridge_child_sound_tests.rs"]
mod bridge_child_sound_tests;

#[cfg(all(test, tests_app_match))]
#[path = "selection_voice_tests.rs"]
mod selection_voice_tests;

#[cfg(all(test, tests_app_match))]
#[path = "sound_boundary_tests.rs"]
mod sound_boundary_tests;

#[cfg(all(test, tests_app_match))]
#[path = "building_death_sound_tests.rs"]
mod building_death_sound_tests;

pub(crate) fn selection_voice_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<GameSoundEvent> {
    let sound_id = sim.selection_voice_request(rules, entity_id, voices_enabled)?;
    Some(GameSoundEvent::UnitSelected {
        speaker_id: entity_id,
        sound_id: rules.sound_name(sound_id),
    })
}

pub(crate) fn default_order_voice_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<GameSoundEvent> {
    let sound_id =
        sim.order_voice_request(rules, entity_id, "VoiceSpecialAttack", None, voices_enabled)?;
    Some(GameSoundEvent::UnitMoveOrder {
        speaker_id: entity_id,
        sound_id: rules.sound_name(sound_id),
    })
}

pub(crate) fn deploy_order_voice_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<GameSoundEvent> {

    if !voices_enabled {
        return None;
    }
    let sound_id = sim.deploy_voice_request(rules, entity_id, true)?;
    Some(GameSoundEvent::UnitVoiceRequested {
        speaker_id: entity_id,
        sound_id: rules.sound_name(sound_id),
    })
}

fn collect_eva_object(
    hud_text: &mut Option<&mut Vec<crate::app::input::messages::HudMessage>>,
    label: &'static str,
    type_id: crate::sim::intern::InternedId,
) {
    if let Some(messages) = hud_text.as_deref_mut() {
        messages.push(crate::app::input::messages::HudMessage::EvaObjectLine { label, type_id });
    }
}

fn collect_eva_text(
    hud_text: &mut Option<&mut Vec<crate::app::input::messages::HudMessage>>,
    label: &'static str,
) {
    if let Some(messages) = hud_text.as_deref_mut() {
        messages.push(crate::app::input::messages::HudMessage::EvaTextLine { label });
    }
}

pub(super) fn dispatch_sim_sound_events(
    events: impl IntoIterator<Item = SimSoundEvent>,
    sim: ClientWorld<'_>,
    rules: &RuleSet,
    local_owner_name: Option<&str>,
    admit_radar: &mut dyn FnMut(crate::sim::radar::RadarEventRequest) -> bool,
    output: &mut SoundEventQueue,
    mut hud_text: Option<&mut Vec<crate::app::input::messages::HudMessage>>,
) {

    let ares = rules.ares_form();

    for sim_event in events {
        let app_event: GameSoundEvent = match sim_event {
            SimSoundEvent::PlanningNodeAdded { owner } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let Some(sound_id) = rules.general.add_planning_mode_command_sound.as_deref()
                else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::TriggerAudio { reference, target } => {
                GameSoundEvent::TriggerAudio { reference, target }
            }
            SimSoundEvent::TriggerEva { index } => GameSoundEvent::TriggerEva { index },
            SimSoundEvent::VocCenteredIndex { index } => GameSoundEvent::VocIndex { index },
            SimSoundEvent::UnitVoiceVisit { owner } => GameSoundEvent::UnitVoiceVisit { owner },
            SimSoundEvent::UnitVoiceRequested { owner, sound_id } => {
                GameSoundEvent::UnitVoiceRequested {
                    speaker_id: owner,
                    sound_id,
                }
            }
            SimSoundEvent::UnitVoiceDestroyed { owner } => {
                GameSoundEvent::UnitVoiceDestroyed { owner }
            }
            SimSoundEvent::UnitVoiceMoved { from, to } => {
                GameSoundEvent::UnitVoiceMoved { from, to }
            }
            SimSoundEvent::ObjectSoundStarted {
                owner,
                sound_id,
                world,
            } => GameSoundEvent::AnimationStarted {
                anim_id: owner,
                sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::AnimationStarted {
                anim_id,
                sound_id,
                world,
            } => GameSoundEvent::AnimationStarted {
                anim_id,
                sound_id,
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::AnimationStopped {
                anim_id,
                stop_sound_id,
                world,
            } => GameSoundEvent::AnimationStopped {
                anim_id,
                stop_sound_id: stop_sound_id.map(|id| rules.sound_name(sim.interner().resolve(id))),
                source: Some(anim_world_sound_source(world)),
            },

            SimSoundEvent::GattlingLoop {
                owner,
                sound_id,
                world,
            } => GameSoundEvent::AnimationStarted {
                anim_id: owner,
                sound_id,
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::GattlingLoopStop { owner } => GameSoundEvent::AnimationStopped {
                anim_id: owner,
                stop_sound_id: None,
                source: None,
            },
            SimSoundEvent::GattlingLoopRelease { owner }
            | SimSoundEvent::ObjectSoundReleased { owner } => {
                GameSoundEvent::AnimationReleased { anim_id: owner }
            }
            SimSoundEvent::ObjectSoundDetached { owner } => {
                GameSoundEvent::AnimationDetached { anim_id: owner }
            }
            SimSoundEvent::AircraftPhase { sound_id, world } => GameSoundEvent::AircraftPhase {
                sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityDied {
                die_sound_id,
                world,
            } => GameSoundEvent::EntityDestroyed {
                sound_id: die_sound_id,
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityCrushed {
                crush_sound_id,
                world,
            } => GameSoundEvent::EntityCrushed {
                sound_id: rules.sound_name(sim.interner().resolve(crush_sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityDeployed {
                deploy_sound_id,
                world,
            } => GameSoundEvent::EntityDeployed {
                sound_id: rules.sound_name(sim.interner().resolve(deploy_sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityUndeployed {
                undeploy_sound_id,
                world,
            } => GameSoundEvent::EntityUndeployed {
                sound_id: rules.sound_name(sim.interner().resolve(undeploy_sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::ChronoTeleport { sound_id, world } => GameSoundEvent::ChronoTeleport {
                sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::UnitPromoted {
                owner,
                sound_id,
                type_id,
                world,
                eva,
            } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }

                if let Some(sound_id) = sound_id {
                    output.push(GameSoundEvent::UnitPromoted {
                        sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                        source: Some(anim_world_sound_source(world)),
                    });
                }
                if rules.ares() {

                    if let Some(eva) = eva {
                        output.push(GameSoundEvent::Eva {
                            event: sim.interner().resolve(eva).to_string(),
                            type_override: None,
                        });
                        collect_eva_object(&mut hud_text, "JIM:EvaUnitPromoted", type_id);
                    }
                } else {

                    output.push(GameSoundEvent::Eva {
                        event: "EVA_UnitPromoted".to_string(),
                        type_override: None,
                    });
                    collect_eva_object(&mut hud_text, "JIM:EvaUnitPromoted", type_id);
                }
                continue;
            }
            SimSoundEvent::CloakSound {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => cloak_sound_for_app(sound_id, rx, ry, sub_x, sub_y, world_z_leptons),
            SimSoundEvent::WallCrushed {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z(
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                );
                GameSoundEvent::WallCrushed {
                    sound_id,
                    source: Some(SoundSource::new((sx, sy), (rx, ry))),
                }
            }
            SimSoundEvent::VocCentered { sound_id } => GameSoundEvent::VocAt {
                sound_id,

                source: None,
            },
            SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {

                if let Some(houses) = audible_to
                    && !houses.iter().any(|&house| sim.house_is_human_player(house))
                {
                    continue;
                }
                let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z(
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                );
                GameSoundEvent::VocAt {
                    sound_id,
                    source: Some(SoundSource::new((sx, sy), (rx, ry))),
                }
            }
            SimSoundEvent::VocAtCoord {
                sound_id,
                coordinate,
                flags,
            } => {
                let coordinate = [coordinate.x, coordinate.y, coordinate.z];
                GameSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags,
                    source: SoundSource::from_coordinate(coordinate),
                }
            }
            SimSoundEvent::VocStopAtCoord { coordinate, flags } => GameSoundEvent::VocStopAtCoord {
                coordinate: [coordinate.x, coordinate.y, coordinate.z],
                flags,
            },
            SimSoundEvent::BuildingComplete { owner, type_id } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "JIM:EvaConstructionComplete", type_id);

                GameSoundEvent::Eva {
                    event: "EVA_ConstructionComplete".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::SuperWeaponActivation { sw_type, world } => {
                let Some(sw) = rules.super_weapon(sim.interner().resolve(sw_type)) else {
                    continue;
                };

                if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::MultiMissile {
                    let cue =
                        superweapon_launch_cue(sw.kind, &rules.general, sw.start_sound.as_deref());
                    if let Some(event) =
                        superweapon_activation_eva(cue.eva_event, sim, local_owner_name)
                    {
                        output.push(event);
                    }
                    continue;
                }

                if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
                    let cue =
                        superweapon_launch_cue(sw.kind, &rules.general, sw.start_sound.as_deref());
                    if let Some(sound_id) = cue.sound_id {
                        output.push(GameSoundEvent::VocAt {
                            sound_id: rules.sound_name(sound_id),
                            source: Some(anim_world_sound_source(world)),
                        });
                    }
                }

                if ares
                    && sw.kind.ares_handler_kind()
                        == crate::rules::superweapon_type::SuperWeaponKind::Protect
                    && let Some(sound_id) = sw.start_sound.as_deref()
                {
                    output.push(GameSoundEvent::VocAt {
                        sound_id: rules.sound_name(sound_id),
                        source: Some(anim_world_sound_source(world)),
                    });
                }
                continue;
            }
            SimSoundEvent::SuperWeaponLaunched { owner, sw_type, .. }
            | SimSoundEvent::NuclearLaunchFinished { owner, sw_type } => {
                use crate::rules::superweapon_type::SuperWeaponKind;
                let Some(sw) = rules.super_weapon(sim.interner().resolve(sw_type)) else {
                    continue;
                };
                if let SimSoundEvent::SuperWeaponLaunched { world, .. } = sim_event {

                    if sw.kind == SuperWeaponKind::MultiMissile || (ares && sw.ares_eva().is_some())
                    {
                        continue;
                    }

                    let cue = if sw.kind == SuperWeaponKind::ForceShield {
                        SuperWeaponLaunchCue::default()
                    } else {
                        superweapon_launch_cue(sw.kind, &rules.general, sw.start_sound.as_deref())
                    };
                    let line = eva_producers::resolved_superweapon_eva(
                        sw,
                        eva_producers::SuperWeaponEvaStage::Activated,
                        cue.eva_event,
                        ares,
                    );
                    if let Some(event) = superweapon_activation_eva(line, sim, local_owner_name) {
                        output.push(event);
                    }

                    if let Some(sound_id) = cue.sound_id.filter(|_| cue.positional) {
                        let coordinate = [world.x, world.y, world.z];
                        output.push(GameSoundEvent::VocAtCoord {
                            sound_id: rules.sound_name(sound_id),
                            coordinate,
                            flags: 0,
                            source: SoundSource::from_coordinate(coordinate),
                        });
                    }
                }
                let Some(ready) = launch_drops_ready_line(sw.kind)
                    .filter(|_| owner_is_local(sim.interner(), owner, local_owner_name))
                else {
                    continue;
                };
                GameSoundEvent::EvaRemove {
                    event: ready.to_owned(),
                }
            }
            SimSoundEvent::RadarEvent { radar } => {

                let _ = admit_radar(radar);
                continue;
            }
            SimSoundEvent::LightningStormBegan => {

                let Some(sound_id) = rules.general.storm_sound.as_deref() else {
                    continue;
                };
                GameSoundEvent::SuperWeaponActivated {
                    sound_id: rules.sound_name(sound_id),
                    source: None,
                    eva_event: None,
                }
            }
            SimSoundEvent::LightningStormApproaching => {

                if local_owner_name.is_none() {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_LightningStormCreated".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::UnitComplete {
                owner,
                radar,
                type_id,
            } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }

                if !admit_radar(radar) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "JIM:EvaUnitReady", type_id);
                GameSoundEvent::Eva {
                    event: "EVA_UnitReady".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::MatchOutcome { owner, kind } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: outcome_eva_event(kind, sim.session().uses_campaign_world()).to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::WallSold { receiver } => {
                let receiver_name = sim.interner().resolve(receiver);
                let Some(event) =
                    wall_sell_sound_for_local(receiver_name, local_owner_name, Some(rules))
                else {
                    continue;
                };
                event
            }
            SimSoundEvent::CannotDeployHere { owner } => {
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }

                GameSoundEvent::Eva {
                    event: "EVA_CannotDeployHere".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::ProductionRefused { owner } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }
                let Some(sound_id) = rules.general.scold_sound.as_deref() else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::BuildingPlaced {
                owner,
                building_type,
            } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let sound_id = rules.general.building_slam.as_deref();

                let sound_id = if ares {
                    sim.interner()
                        .object_type_in_category(
                            building_type,
                            crate::rules::object_type::ObjectCategory::Building,
                            rules,
                        )
                        .and_then(|object| object.slam_sound())
                        .unwrap_or(sound_id)
                } else {
                    sound_id
                };
                let Some(sound_id) = sound_id else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::StructureGarrisoned { owner, type_id } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "JIM:EvaStructureGarrisoned", type_id);

                GameSoundEvent::Eva {
                    event: "EVA_StructureGarrisoned".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::StructureAbandoned { radar, type_id, .. } => {

                if !admit_radar(radar) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "JIM:EvaStructureAbandoned", type_id);
                GameSoundEvent::Eva {
                    event: "EVA_StructureAbandoned".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::BuildingGarrisonedSfx { owner, world } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }
                let sound_id = match Some(rules)
                    .and_then(|r| r.general.building_garrisoned_sound.as_deref())
                {
                    Some(s) if !s.is_empty() => rules.sound_name(s),
                    _ => continue,
                };
                GameSoundEvent::BuildingGarrisonedSfx {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::ChuteSound { world } => {
                let sound_id = match Some(rules).and_then(|r| r.general.chute_sound.as_deref()) {
                    Some(s) if !s.is_empty() => rules.sound_name(s),
                    _ => continue,
                };
                GameSoundEvent::ChuteSound {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::BunkerWallsUp { world } => {

                let sound_id =
                    match Some(rules).and_then(|r| r.general.bunker_walls_up_sound.as_deref()) {
                        Some(s) if !s.is_empty() => rules.sound_name(s),
                        _ => continue,
                    };
                GameSoundEvent::BunkerWalls {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::BunkerWallsDown { world } => {

                let sound_id =
                    match Some(rules).and_then(|r| r.general.bunker_walls_down_sound.as_deref()) {
                        Some(s) if !s.is_empty() => rules.sound_name(s),
                        _ => continue,
                    };
                GameSoundEvent::BunkerWalls {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::BridgeRepaired { world, radar } => {

                let sound_id = rules
                    .bridge_rules
                    .repair_sound
                    .as_deref()
                    .unwrap_or_default();
                let source = if sound_id.is_empty() {
                    None
                } else {
                    Some(anim_world_sound_source(world))
                };

                let eva_event = radar
                    .is_some_and(&mut *admit_radar)
                    .then(|| "EVA_BridgeRepaired".to_string());
                if sound_id.is_empty() && eva_event.is_none() {
                    continue;
                }
                GameSoundEvent::BridgeRepaired {
                    sound_id: rules.sound_name(sound_id),
                    source,
                    eva_event,
                }
            }
            SimSoundEvent::UnderAttack {
                owner,
                miner,
                radar,
                ..
            } => {

                let is_local = owner_is_local(sim.interner(), owner, local_owner_name);
                if !is_local || !admit_radar(radar) {
                    continue;
                }

                let cue = if miner {
                    "EVA_OreMinerUnderAttack"
                } else {
                    "EVA_OurBaseIsUnderAttack"
                };
                output.push(GameSoundEvent::Eva {
                    event: cue.to_string(),
                    type_override: None,
                });
                collect_eva_text(
                    &mut hud_text,
                    if miner {
                        "JIM:EvaHarvesterUnderAttack"
                    } else {
                        "JIM:EvaBaseUnderAttack"
                    },
                );
                if let Some(siren) = base_under_attack_siren(miner, rules) {
                    output.push(siren);
                }
                continue;
            }
            SimSoundEvent::AllyUnderAttack { owner, radar } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) || !admit_radar(radar) {
                    continue;
                }
                output.push(GameSoundEvent::Eva {
                    event: "EVA_OurAllyIsUnderAttack".to_string(),
                    type_override: None,
                });
                collect_eva_text(&mut hud_text, "JIM:EvaAllyUnderAttack");
                if let Some(siren) = base_under_attack_siren(false, rules) {
                    output.push(siren);
                }
                continue;
            }
            SimSoundEvent::UnitLost {
                owner,
                radar,
                type_id,
                ares,
            } => {
                let event = match ares {

                    None => {
                        if !sim.house_is_human_player(owner) || !admit_radar(radar) {
                            continue;
                        }
                        "EVA_UnitLost".to_string()
                    }

                    Some(ares) => {
                        if !sim.house_is_human_player(owner) {
                            continue;
                        }
                        if ares.radar_event {
                            let _ = admit_radar(radar);
                        }
                        sim.interner().resolve(ares.eva).to_string()
                    }
                };
                collect_eva_object(&mut hud_text, "JIM:EvaUnitLost", type_id);
                GameSoundEvent::Eva {
                    event,
                    type_override: None,
                }
            }
            SimSoundEvent::SuperWeaponInsufficientFunds { .. } if !ares => continue,
            SimSoundEvent::AresSuperWeaponRefused { .. } => continue,
            SimSoundEvent::AresSuperWeaponActivated { .. }
            | SimSoundEvent::AresLightningStormApproaching { .. }
            | SimSoundEvent::AresSuperWeaponAborted { .. } => continue,

            SimSoundEvent::AresAlliedRadarEvent { owner, radar } => {
                let local = local_owner_name.and_then(|name| {
                    sim.houses()
                        .order()
                        .iter()
                        .copied()
                        .find(|&house| sim.interner().resolve(house).eq_ignore_ascii_case(name))
                });
                if local.is_some_and(|local| {
                    sim.house_alliances()
                        .is_allied(sim.interner(), owner, local)
                }) {
                    let _ = admit_radar(radar);
                }
                continue;
            }

            SimSoundEvent::AresSuperWeaponActivatedEva { sw_type } => {
                let Some(event) = rules
                    .super_weapon(sim.interner().resolve(sw_type))
                    .and_then(|sw| sw.ares_eva())
                    .and_then(|eva| eva.activated())
                    .filter(|_| local_owner_name.is_some() && !sim.local_player_defeated())
                else {
                    continue;
                };
                GameSoundEvent::SuperWeaponActivated {
                    sound_id: crate::rules::ruleset::SoundName::Static(""),
                    source: None,
                    eva_event: Some(event.to_string()),
                }
            }

            SimSoundEvent::AresSuperWeaponDrainRefused { sw_type, .. } => {
                let Some(event) = sim
                    .interner()
                    .try_resolve(sw_type)
                    .and_then(|name| rules.super_weapon(name))
                    .and_then(|sw| sw.insufficient_funds_eva.as_deref())
                else {
                    continue;
                };
                GameSoundEvent::Eva {
                    event: event.to_owned(),
                    type_override: None,
                }
            }

            SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type } => {
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let Some(event) = sim
                    .interner()
                    .try_resolve(sw_type)
                    .and_then(|name| rules.super_weapon(name))
                    .and_then(|sw| sw.insufficient_funds_eva.as_deref())
                else {
                    continue;
                };
                GameSoundEvent::Eva {
                    event: event.to_owned(),
                    type_override: None,
                }
            }
            SimSoundEvent::HouseEva { owner, event } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::StructureSold { owner, type_id } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "JIM:EvaStructureSold", type_id);
                GameSoundEvent::Eva {
                    event: eva_producers::EVA_STRUCTURE_SOLD.to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::SellClick { owner } => {

                if !sim.house_is_human_player(owner) {
                    continue;
                }
                let Some(sound_id) = rules.general.generic_click_sound.as_deref() else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::Repairing { owner, type_id } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "JIM:EvaRepairing", type_id);
                GameSoundEvent::Eva {
                    event: eva_producers::EVA_REPAIRING.to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::UnitRepaired {
                owner,
                owner_admitted,
                radar,
            } => {

                if (!owner_admitted && !owner_is_local(sim.interner(), owner, local_owner_name))
                    || !admit_radar(radar)
                {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_UnitRepaired".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::BuildingCaptured {
                old_owner,
                new_owner,
                tech_building,
                radar,
                capture_eva_event,
                ares_tech,
            } => {

                let local_is_old = sim.house_is_human_player(old_owner);
                let local_is_new = sim.house_is_human_player(new_owner);

                let radar_accepted =
                    (local_is_old || local_is_new) && radar.is_some_and(&mut *admit_radar);
                let capture_event = capture_eva_event.map(|id| sim.interner().resolve(id));

                let tech_lost = if rules.ares() {
                    ares_tech
                        .lost_eva_event
                        .map(|id| sim.interner().resolve(id))
                } else {
                    Some(eva_producers::EVA_TECH_BUILDING_LOST)
                };
                for event in eva_producers::capture_eva_events(
                    tech_building,
                    radar_accepted,
                    capture_event,
                    tech_lost,
                    local_is_old,
                    local_is_new,
                ) {
                    output.push(GameSoundEvent::Eva {
                        event,
                        type_override: None,
                    });
                }
                continue;
            }
            SimSoundEvent::BuildingInfiltrated {
                owner,
                infiltrator,
                effect,
                radar,
            } => {

                let local_is_owner = sim.house_is_human_player(owner);
                let local_is_infiltrator = sim.house_is_human_player(infiltrator);
                let radar_accepted = (local_is_owner || local_is_infiltrator) && admit_radar(radar);
                for event in eva_producers::infiltration_eva_events(
                    effect,
                    radar_accepted,
                    local_is_owner,
                    local_is_infiltrator,
                ) {
                    output.push(GameSoundEvent::Eva {
                        event,
                        type_override: None,
                    });
                }

                if radar_accepted
                    && local_is_infiltrator
                    && matches!(
                        effect,
                        crate::sim::spy_infiltration::InfiltrationEffect::Cash
                    )
                {
                    collect_eva_text(&mut hud_text, "JIM:EvaCashStolen");
                }
                continue;
            }
            SimSoundEvent::SuperWeaponReady { owner, sw_type } => {

                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let type_name = sim.interner().resolve(sw_type);
                let Some(event) = rules.super_weapon(type_name).and_then(|sw| {
                    eva_producers::resolved_superweapon_eva(
                        sw,
                        eva_producers::SuperWeaponEvaStage::Ready,
                        eva_producers::super_weapon_ready_event(sw.kind),
                        ares,
                    )
                }) else {
                    continue;
                };
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }

            SimSoundEvent::SuperWeaponStatusChanged { .. } => continue,

            SimSoundEvent::LightningStormRefused { .. }
            | SimSoundEvent::PsychicDominatorRefused { .. } => continue,
            SimSoundEvent::AresSuperWeaponFinished { owner, sw_type, .. } => {
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let Some(event) = rules
                    .super_weapon(sim.interner().resolve(sw_type))
                    .and_then(|sw| sw.ares_eva())
                    .and_then(|eva| eva.ready())
                else {
                    continue;
                };
                GameSoundEvent::EvaRemove {
                    event: event.to_string(),
                }
            }
            SimSoundEvent::SuperWeaponDetected { owner, sw_type } => {

                if !super_weapon_detection_admitted(sim, rules, owner, sw_type, local_owner_name) {
                    continue;
                }
                let type_name = sim.interner().resolve(sw_type).to_string();
                let Some(event) = rules
                    .super_weapon_order
                    .iter()
                    .position(|section| section.eq_ignore_ascii_case(&type_name))
                    .and_then(|index| {
                        let sw = rules.super_weapon(&type_name)?;
                        eva_producers::resolved_superweapon_eva(
                            sw,
                            eva_producers::SuperWeaponEvaStage::Detected,
                            eva_producers::super_weapon_detected_event(sw.kind, index),
                            ares,
                        )
                    })
                else {
                    continue;
                };
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }

            SimSoundEvent::AllianceChanged { eva: Some(eva), .. } => GameSoundEvent::Eva {
                event: eva.event().to_string(),
                type_override: None,
            },
            SimSoundEvent::AllianceChanged { eva: None, .. } => continue,
            SimSoundEvent::PlayerDefeated { house } => {

                let event = if owner_is_local(sim.interner(), house, local_owner_name) {
                    "EVA_YouHaveLost"
                } else {
                    eva_producers::EVA_PLAYER_DEFEATED
                };
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }

            SimSoundEvent::GameSpeedChanged { .. } => continue,
        };
        output.push(app_event);
    }
}

fn super_weapon_detection_admitted(
    sim: ClientWorld<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    owner: crate::sim::intern::InternedId,
    sw_type: crate::sim::intern::InternedId,
    local_owner_name: Option<&str>,
) -> bool {
    let Some(local_name) = local_owner_name else {
        return false;
    };
    let owner_name = sim.interner().resolve(owner).to_string();
    let type_name = sim.interner().resolve(sw_type).to_string();

    let aux_satisfied = if rules.ares_form() {
        sim.super_weapon_available(rules, owner, &type_name)
    } else {
        rules
            .super_weapon(&type_name)
            .is_none_or(|sw| sim.super_weapon_available(rules, owner, &sw.id))
    };
    eva_producers::super_weapon_detected_allowed(
        sim.house_alliances().as_map(),
        &owner_name,
        local_name,
        sim.local_player_defeated(),
        sim.session().game_mode_nonzero(),
        aux_satisfied,
    )
}

pub(super) fn ares_tech_capture_messages(
    events: &[SimSoundEvent],
    sim: &crate::sim::world::Simulation,
    local_owner_name: Option<&str>,
) -> Vec<crate::app::input::messages::HudMessage> {
    use crate::app::input::messages::HudMessage;
    let local = local_owner_name.and_then(|name| sim.interner().get(name));
    let mut lines = Vec::with_capacity(events.len());
    for event in events {
        if let SimSoundEvent::BuildingCaptured {
            old_owner,
            new_owner,
            tech_building: true,
            ares_tech,
            ..
        } = *event
        {
            for (owner, label) in [
                (old_owner, ares_tech.message_lost),
                (new_owner, ares_tech.message_capture),
            ] {
                if let Some(label) = label
                    && Some(owner) == local
                {
                    lines.push(HudMessage::AresTechCaptureLabel(label));
                }
            }
        }
    }
    lines
}

pub(super) fn ares_superweapon_messages(
    events: &[SimSoundEvent],
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    local_owner_name: Option<&str>,
) -> Vec<crate::app::input::messages::HudMessage> {
    use crate::app::input::messages::HudMessage;
    use crate::rules::superweapon_type::AresSuperWeaponMessage as M;
    let interner = sim.interner();
    let local = local_owner_name.and_then(|name| interner.get(name));
    let line = |sw_type, message, firer| {
        Some(HudMessage::AresSuperWeaponMessage {
            sw_type,
            message,
            firer,
        })
    };
    events
        .iter()
        .filter_map(|event| match *event {
            SimSoundEvent::SuperWeaponDetected { owner, sw_type } => {
                super_weapon_detection_admitted(
                    sim.client_world(),
                    rules,
                    owner,
                    sw_type,
                    local_owner_name,
                )
                .then(|| line(sw_type, M::Detected, Some(owner)))
                .flatten()
            }
            SimSoundEvent::SuperWeaponReady { owner, .. }
            | SimSoundEvent::SuperWeaponInsufficientFunds { owner, .. }
                if Some(owner) != local =>
            {
                None
            }
            SimSoundEvent::SuperWeaponReady { owner, sw_type } => {
                line(sw_type, M::Ready, Some(owner))
            }
            SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type } => {
                line(sw_type, M::InsufficientFunds, Some(owner))
            }
            SimSoundEvent::AresSuperWeaponDrainRefused { sw_type, .. } => {
                line(sw_type, M::InsufficientFunds, local)
            }
            SimSoundEvent::AresSuperWeaponFinished {
                owner,
                sw_type,
                message: true,
            }
            | SimSoundEvent::AresLightningStormApproaching { owner, sw_type } => {
                line(sw_type, M::Launch, Some(owner))
            }
            SimSoundEvent::AresSuperWeaponActivated { owner, sw_type } => {
                line(sw_type, M::Activate, Some(owner))
            }

            SimSoundEvent::AresSuperWeaponAborted { owner, sw_type } if Some(owner) == local => {
                line(sw_type, M::Abort, Some(owner))
            }
            _ => None,
        })
        .collect()
}

fn wall_sell_sound_for_local(
    receiver_name: &str,
    local_owner: Option<&str>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Option<GameSoundEvent> {
    if !local_owner.is_some_and(|local| local.eq_ignore_ascii_case(receiver_name)) {
        return None;
    }
    let rules = rules?;
    Some(GameSoundEvent::UiSound {
        sound_id: rules.sound_name(rules.general.sell_sound.as_deref()?),
    })
}

fn base_under_attack_siren(
    miner: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<GameSoundEvent> {
    if miner {
        return None;
    }
    let sound_id = rules
        .general
        .base_under_attack_sound
        .as_deref()
        .filter(|id| !id.is_empty())?;
    Some(GameSoundEvent::BaseUnderAttackSfx {
        sound_id: rules.sound_name(sound_id),
    })
}

fn superweapon_activation_eva(
    line: Option<&str>,
    sim: ClientWorld<'_>,
    local_owner_name: Option<&str>,
) -> Option<GameSoundEvent> {
    let line = line.filter(|_| local_owner_name.is_some() && !sim.local_player_defeated())?;
    Some(GameSoundEvent::SuperWeaponActivated {
        sound_id: crate::rules::ruleset::SoundName::Static(""),
        source: None,
        eva_event: Some(line.to_owned()),
    })
}

fn launch_drops_ready_line(
    kind: crate::rules::superweapon_type::SuperWeaponKind,
) -> Option<&'static str> {
    use crate::rules::superweapon_type::SuperWeaponKind as K;
    match kind {
        K::MultiMissile => Some("EVA_NuclearMissileReady"),
        K::IronCurtain => Some("EVA_IronCurtainReady"),
        K::LightningStorm => Some("EVA_LightningStormReady"),
        K::ChronoWarp => Some("EVA_ChronosphereReady"),
        K::PsychicDominator => Some("EVA_PsychicDominatorReady"),
        K::ParaDrop | K::AmerParaDrop => Some("EVA_ReinforcementsReady"),
        K::SpyPlane => Some("EVA_SpyPlaneReady"),
        K::GeneticConverter => Some("EVA_GeneticMutatorReady"),
        K::ForceShield => Some("EVA_ForceShieldReady"),
        K::PsychicReveal => Some("EVA_PsychicRevealReady"),
        _ => None,
    }
}

fn owner_is_local(
    interner: &crate::sim::intern::StringInterner,
    owner: crate::sim::intern::InternedId,
    local_owner_name: Option<&str>,
) -> bool {
    let owner_str = interner.resolve(owner);
    local_owner_name.is_some_and(|local| local.eq_ignore_ascii_case(owner_str))
}

pub(crate) fn outcome_eva_event(
    kind: crate::sim::house_state::HouseOutcomeKind,
    campaign: bool,
) -> &'static str {

    match (kind, campaign) {
        (crate::sim::house_state::HouseOutcomeKind::Victory, true) => "EVA_MissionAccomplished",
        (crate::sim::house_state::HouseOutcomeKind::Defeat, true) => "EVA_MissionFailed",
        (crate::sim::house_state::HouseOutcomeKind::Victory, false) => "EVA_YouAreVictorious",
        (crate::sim::house_state::HouseOutcomeKind::Defeat, false) => "EVA_YouHaveLost",
    }
}

pub(crate) fn anim_world_sound_source(
    world: crate::sim::anim_class::AnimWorldCoord,
) -> SoundSource {
    let (rx, ry, sub_x, sub_y, _) = world.to_cell_sub_z();
    let screen = crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
    SoundSource::new(screen, (rx, ry))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SuperWeaponLaunchCue<'a> {

    pub sound_id: Option<&'a str>,

    pub positional: bool,

    pub eva_event: Option<&'static str>,
}

pub(crate) fn superweapon_launch_cue<'a>(
    kind: crate::rules::superweapon_type::SuperWeaponKind,
    general: &'a crate::rules::ruleset::GeneralRules,
    start_sound: Option<&'a str>,
) -> SuperWeaponLaunchCue<'a> {
    use crate::rules::superweapon_type::SuperWeaponKind as K;
    let positional = SuperWeaponLaunchCue {
        positional: true,
        ..Default::default()
    };
    match kind {
        K::MultiMissile => SuperWeaponLaunchCue {

            eva_event: Some("EVA_NuclearMissileLaunched"),
            ..Default::default()
        },
        K::IronCurtain => SuperWeaponLaunchCue {
            eva_event: Some("EVA_IronCurtainActivated"),
            ..Default::default()
        },

        K::LightningStorm => SuperWeaponLaunchCue {
            eva_event: Some("EVA_LightningStormCreated"),
            ..Default::default()
        },
        K::ChronoWarp => SuperWeaponLaunchCue {
            eva_event: Some("EVA_ChronosphereActivated"),
            ..Default::default()
        },
        K::PsychicDominator => SuperWeaponLaunchCue {
            sound_id: general.psychic_dominator_activate_sound.as_deref(),

            eva_event: Some("EVA_PsychicDominatorActivated"),
            ..positional
        },
        K::GeneticConverter => SuperWeaponLaunchCue {
            sound_id: general.genetic_mutator_activate_sound.as_deref(),

            eva_event: Some("EVA_GeneticMutatorActivated"),
            ..positional
        },
        K::ForceShield => SuperWeaponLaunchCue {
            sound_id: start_sound.map(str::trim).filter(|s| !s.is_empty()),
            ..positional
        },
        K::PsychicReveal => SuperWeaponLaunchCue {
            sound_id: general.psychic_reveal_activate_sound.as_deref(),
            ..positional
        },

        K::ChronoSphere
        | K::ParaDrop
        | K::AmerParaDrop
        | K::SpyPlane
        | K::NoEffect
        | K::GenericWarhead
        | K::UnitDelivery
        | K::HunterSeeker
        | K::Protect
        | K::Battery
        | K::SonarPulse
        | K::EMPulse
        | K::Firestorm
        | K::DropPod

        | K::IonCannon => SuperWeaponLaunchCue::default(),
    }
}

pub(super) fn hud_messages(
    events: &[SimSoundEvent],
    interner: &crate::sim::intern::StringInterner,
    local_owner_name: Option<&str>,
) -> Vec<crate::app::input::messages::HudMessage> {
    use crate::app::input::messages::HudMessage;
    events
        .iter()
        .filter_map(|event| match *event {
            SimSoundEvent::LightningStormBegan => {
                Some(HudMessage::SuperWeapon("TXT_LIGHTNING_STORM"))
            }
            SimSoundEvent::LightningStormApproaching => {
                Some(HudMessage::SuperWeapon("TXT_LIGHTNING_STORM_APPROACHING"))
            }
            SimSoundEvent::LightningStormRefused { owner } => {
                owner_is_local(interner, owner, local_owner_name)
                    .then_some(HudMessage::SuperWeapon("Msg:LightningStormActive"))
            }
            SimSoundEvent::PsychicDominatorRefused { owner } => {
                owner_is_local(interner, owner, local_owner_name)
                    .then_some(HudMessage::SuperWeapon("Msg:DominatorActive"))
            }
            SimSoundEvent::AresSuperWeaponRefused { owner, sw_type } => {

                owner_is_local(interner, owner, local_owner_name)
                    .then_some(HudMessage::AresSuperWeaponRefused(sw_type))
            }

            SimSoundEvent::HouseEva {
                owner,
                event: crate::sim::house_eva::EVA_LOW_POWER,
            } => owner_is_local(interner, owner, local_owner_name).then_some(HudMessage::LowPower),

            SimSoundEvent::PlayerDefeated { house } => Some(HudMessage::PlayerDefeated(house)),

            SimSoundEvent::GameSpeedChanged { house } => {
                (!owner_is_local(interner, house, local_owner_name))
                    .then_some(HudMessage::PlayerChangedSpeed(house))
            }

            SimSoundEvent::AllianceChanged {
                owner,
                other,
                formed,
                line: true,
                ..
            } => Some(HudMessage::Alliance {
                owner,
                other,
                formed,
            }),
            _ => None,
        })
        .collect()
}

fn cloak_sound_for_app(
    sound_id: crate::rules::ruleset::SoundName,
    rx: u16,
    ry: u16,
    sub_x: crate::util::fixed_math::SimFixed,
    sub_y: crate::util::fixed_math::SimFixed,
    world_z_leptons: i32,
) -> GameSoundEvent {
    let (sx, sy) =
        crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world_z_leptons);
    GameSoundEvent::CloakSound {
        sound_id,
        source: Some(SoundSource::new((sx, sy), (rx, ry))),
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::app::input::messages::HudMessage;
    use crate::util::fixed_math::SimFixed;

    fn dispatch_rules() -> RuleSet {
        RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nFixtureOnly=1\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [E1]\nVoiceFeedback=Feedback\n\
             [AudioVisual]\nBaseUnderAttackSound=Siren\n",
        ))
        .unwrap()
    }

    fn ares_foot_lost_line(
        rules: &RuleSet,
        sim: &mut Simulation,
    ) -> Option<crate::sim::world::AresUnitLostLine> {
        rules
            .ares_form()
            .then(|| crate::sim::world::AresUnitLostLine {
                eva: sim.intern("EVA_UnitLost"),
                radar_event: true,
            })
    }

    #[test]
    fn hunter_seeker_eva_runs_after_payload_and_cleans_ready_after_sound() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ini_parser::IniFile;
        use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
        use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
        use crate::sim::command::Command;
        use crate::sim::superweapon::SuperWeaponInstance;
        use std::sync::Arc;
        let root = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=HUNTER\n\
             [HUNTER]\nStrength=1\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [BuildingTypes]\n0=LAUNCHER\n\
             [LAUNCHER]\nStrength=500\n[SuperWeaponTypes]\n0=Seek\n[Seek]\n\
             Type=HunterSeeker\nIsPowered=no\nHunterSeeker.Type=HUNTER\n\
             HunterSeeker.Buildings=LAUNCHER\nSW.Sound=Launch\n",
        );
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            root, None, IniFile::from_str("[LAUNCHER]\nFoundation=1x1\n"),
            Arc::new(SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=Launch\n"))),
            Arc::new(EvaRegistry::from_ini(&IniFile::from_str(
                "[DialogList]\n0=EVA_HunterSeekerReady\n1=EVA_HunterSeekerDetected\n2=EVA_HunterSeekerLaunched\n",
            ))),
        ).unwrap();
        let (rules, ..) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let local = sim.intern("Americans");
        let enemy = sim.intern("Russians");
        let typ = sim.intern("Seek");
        let hear = |events: Vec<SimSoundEvent>, sim: &Simulation| {
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                events,
                sim.client_world(),
                &rules,
                Some("Americans"),
                &mut |_| true,
                &mut output,
                None,
            );
            output.drain()
        };
        let heard = hear(
            vec![
                SimSoundEvent::SuperWeaponReady {
                    owner: local,
                    sw_type: typ,
                },
                SimSoundEvent::SuperWeaponReady {
                    owner: enemy,
                    sw_type: typ,
                },
                SimSoundEvent::SuperWeaponDetected {
                    owner: local,
                    sw_type: typ,
                },
                SimSoundEvent::SuperWeaponDetected {
                    owner: enemy,
                    sw_type: typ,
                },
            ],
            &sim,
        );
        let names: Vec<_> = heard
            .iter()
            .filter_map(|event| match event {
                GameSoundEvent::Eva { event, .. } => Some(event.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["EVA_HunterSeekerReady", "EVA_HunterSeekerDetected"]);
        sim.spawn_object_at_height("LAUNCHER", "Americans", 10, 10, 0, 0, &rules)
            .unwrap();
        let mut sw = SuperWeaponInstance::new(typ, local, 0);
        sw.set_is_active_for_test(true);
        sw.set_is_ready_for_test(true);
        sim.super_weapons_mut_for_test()
            .entry(local)
            .or_default()
            .insert(typ, sw);
        sim.take_sound_events_for_test();
        assert!(sim.apply_command(
            "Americans",
            &Command::LaunchSuperWeapon {
                sw_type_id: typ,
                target_rx: 0,
                target_ry: 0,
            },
            Some(&rules)
        ));
        let heard = hear(sim.take_sound_events_for_test(), &sim);
        let order: Vec<_> = heard
            .iter()
            .filter_map(|event| match event {
                GameSoundEvent::SuperWeaponActivated {
                    eva_event: Some(event),
                    ..
                } => Some(event.as_str()),
                GameSoundEvent::VocAtCoord { sound_id, .. } => Some(sound_id.name_in(&rules)),
                GameSoundEvent::EvaRemove { event } => Some(event.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            order,
            [
                "EVA_HunterSeekerLaunched",
                "Launch",
                "EVA_HunterSeekerReady"
            ]
        );
        let heard = hear(
            vec![SimSoundEvent::AresSuperWeaponFinished {
                owner: enemy,
                sw_type: typ,
                message: true,
            }],
            &sim,
        );
        assert!(
            heard.is_empty(),
            "remote launches must not erase the listener's Ready queue"
        );
    }

    #[test]
    fn superweapon_money_refusal_eva_is_owner_local_configurable_and_silenceable() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for (setting, expected) in [
            ("", Some("EVA_InsufficientFunds")),
            ("EVA.InsufficientFunds=CustomFunds\n", Some("CustomFunds")),
            ("EVA.InsufficientFunds=none\n", None),
        ] {
            let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
                "[SuperWeaponTypes]\n0=Paid\n[Paid]\nType=PsychicReveal\nMoney.Amount=-500\n{setting}"
            ));
            let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
                .process_with_fixed_art(&crate::rules::ini_parser::IniFile::empty())
                .unwrap();
            let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
            let eva = crate::rules::sound_ini::EvaRegistry::from_ini(
                &crate::rules::ini_parser::IniFile::from_str(
                    "[DialogList]\n0=EVA_InsufficientFunds\n1=CustomFunds\n",
                ),
            );
            rules.bind_type_eva_references(processed.ini(), &eva);
            let mut sim = Simulation::new();
            let local = sim.intern("Americans");
            let other = sim.intern("Russians");
            let sw_type = sim.intern("Paid");
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [local, other]
                    .map(|owner| SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type }),
                sim.client_world(),
                &rules,
                Some("Americans"),
                &mut |_| panic!("money refusal must not create a radar event"),
                &mut output,
                None,
            );
            let events = output.drain();
            let cues: Vec<_> = events
                .iter()
                .map(|event| match event {
                    GameSoundEvent::Eva {
                        event,
                        type_override,
                    } => {
                        assert!(type_override.is_none());
                        event.as_str()
                    }
                    other => panic!("unexpected event {other:?}"),
                })
                .collect();
            assert_eq!(cues, expected.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_self_click_deploy_speaks_voice_deploy() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6FFD3A);
        let miner = sim
            .spawn_object("SMIN", "Americans", 10, 10, 0, &rules)
            .expect("SMIN spawns");
        assert!(matches!(
            deploy_order_voice_event(&mut sim, &rules, miner, true),
            Some(GameSoundEvent::UnitVoiceRequested { speaker_id, ref sound_id })
                if speaker_id == miner && sound_id.name_in(&rules) == "SlaveMinerDeployVoice"
        ));
        assert!(deploy_order_voice_event(&mut sim, &rules, miner, false).is_none());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn building_slam_plays_only_for_the_local_owner() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "Hills.mmx",
            &crate::rules::ini_parser::IniFile::from_str("[AudioVisual]\nBuildingSlam=Unknown\n"),
        ) else {
            return;
        };
        let rules = retail.rules;
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let building_type = sim.intern("GAPOWR");
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                SimSoundEvent::BuildingPlaced {
                    owner: remote,
                    building_type,
                },
                SimSoundEvent::BuildingPlaced {
                    owner: local,
                    building_type,
                },
            ],
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |_| true,
            &mut output,
            None,
        );
        let emitted = output.drain();
        assert_eq!(emitted.len(), 1);
        assert!(matches!(
            &emitted[0],
            GameSoundEvent::UiSound { sound_id } if sound_id.name_in(&rules) == "PlaceBuilding"
        ));
    }

    #[test]
    fn ares_slam_sound_replaces_the_building_slam() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ini_parser::IniFile;
        let ini = IniFile::from_str(
            "[BuildingTypes]\n0=LOUD\n1=QUIET\n[LOUD]\nSlamSound=Slam\n[QUIET]\nSlamSound=none\n",
        );
        let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
        let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=Slam\n",
        ));
        rules.bind_type_sound_references(&ini, &sounds);
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let [loud, quiet] = ["LOUD", "QUIET"].map(|name| sim.intern(name));
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [loud, quiet].map(|building_type| SimSoundEvent::BuildingPlaced {
                owner: local,
                building_type,
            }),
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |_| true,
            &mut output,
            None,
        );
        let emitted = output.drain();
        assert_eq!(emitted.len(), 1);
        assert!(matches!(
            &emitted[0],
            GameSoundEvent::UiSound { sound_id } if sound_id.name_in(&rules) == "Slam"
        ));
    }

    #[test]
    fn planning_add_sound_uses_retail_rule_and_local_admitted_event() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let mut rules = retail.rules;
        let expected = rules
            .general
            .add_planning_mode_command_sound
            .clone()
            .expect("retail planning add sound");
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let events = [
            SimSoundEvent::PlanningNodeAdded { owner: remote },
            SimSoundEvent::PlanningNodeAdded { owner: local },
        ];
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            events.clone(),
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |_| panic!("planning add is not a radar event"),
            &mut output,
            None,
        );
        assert!(matches!(output.drain().as_slice(),
            [GameSoundEvent::UiSound { sound_id }] if sound_id.name_in(&rules) == expected));
        dispatch_sim_sound_events(
            events.clone(),
            sim.client_world(),
            &rules,
            None,
            &mut |_| panic!("planning add is not a radar event"),
            &mut output,
            None,
        );
        assert!(output.drain().is_empty());
        rules.general.add_planning_mode_command_sound = None;
        dispatch_sim_sound_events(
            events,
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut |_| panic!("planning add is not a radar event"),
            &mut output,
            None,
        );
        assert!(output.drain().is_empty());
    }

    #[test]
    fn dispatcher_preserves_batch_and_multi_cue_order_and_listener_gates() {
        let rules = dispatch_rules();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");

        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        let sound = sim.intern("Promotion");
        let promoted_type = sim.intern("E1");
        let eva = sim.intern("EVA_UnitPromoted");
        let promotion = |owner| SimSoundEvent::UnitPromoted {
            owner,
            sound_id: Some(sound),
            type_id: promoted_type,

            world: crate::sim::anim_class::AnimWorldCoord {
                x: 5 * 256 + 128,
                y: 7 * 256 + 128,
                z: 0,
            },
            eva: Some(eva),
        };
        use crate::sim::radar::{RadarEventRequest, RadarEventType};

        let attack = |owner, miner, radar_accepts: bool| {
            let rx = if radar_accepts { 5 } else { 99 };
            let event_type = if miner {
                RadarEventType::HarvesterUnderAttack
            } else {
                RadarEventType::BaseUnderAttack
            };
            SimSoundEvent::UnderAttack {
                owner,
                miner,
                radar: RadarEventRequest::new(event_type, rx, 7),
                rx,
                ry: 7,
            }
        };
        let lost_line = ares_foot_lost_line(&rules, &mut sim);
        let unit_lost = |owner, rx| SimSoundEvent::UnitLost {
            owner,
            radar: RadarEventRequest::new(RadarEventType::UnitLost, rx, 7),
            type_id: promoted_type,
            ares: lost_line,
        };
        let mut admitted = Vec::new();
        let mut admit_radar = |request: RadarEventRequest| {
            admitted.push((request.event_type, request.rx));
            request.rx != 99
        };
        let mut output = SoundEventQueue::new();
        output.push(GameSoundEvent::UiSound {
            sound_id: crate::rules::ruleset::SoundName::Unlisted("Earlier".into()),
        });
        dispatch_sim_sound_events(
            [
                promotion(remote),
                promotion(local),
                attack(local, false, true),
                attack(remote, false, true),
                attack(local, false, false),
                attack(local, true, true),
                unit_lost(remote, 5),
                unit_lost(local, 99),
                unit_lost(local, 5),
            ],
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut admit_radar,
            &mut output,
            None,
        );
        assert_eq!(
            admitted,
            [
                (RadarEventType::BaseUnderAttack, 5),
                (RadarEventType::BaseUnderAttack, 99),
                (RadarEventType::HarvesterUnderAttack, 5),
                (RadarEventType::UnitLost, 99),
                (RadarEventType::UnitLost, 5),
            ],
            "only the local player's events reach its radar array, once each, in producer order"
        );
        let events = output.drain();
        let mut expected = vec![
            "Earlier",
            "Promotion",
            "EVA_UnitPromoted",
            "EVA_OurBaseIsUnderAttack",
            "Siren",
            "EVA_OreMinerUnderAttack",
            "EVA_UnitLost",
        ];

        if rules.ares_form() {
            expected.push("EVA_UnitLost");
        }
        assert_eq!(
            events
                .iter()
                .map(|event| event.sound_id(Some(rules.sound_names())))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(events[1].source().unwrap().cell(), (5, 7));
        assert!(matches!(
            events[4],
            GameSoundEvent::BaseUnderAttackSfx { .. }
        ));
    }

    #[test]
    fn depot_and_hospital_eva_use_their_native_listener_and_radar_admission() {
        use crate::sim::house_state::HouseState;
        use crate::sim::radar::{RadarEventRequest, RadarEventType};
        let rules = dispatch_rules();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let controlled = sim.intern("Alliance");
        let mut house = HouseState::new(controlled, 0, None, false, 0, 10);
        house.set_player_control_for_test(true);
        sim.houses_mut_for_test().register(house);
        assert!(sim.house_is_human_player(controlled));
        let repaired = |owner, rx, owner_admitted| SimSoundEvent::UnitRepaired {
            owner,
            owner_admitted,
            radar: RadarEventRequest::new(RadarEventType::UnitRepaired, rx, 7),
        };
        let repair_type = sim.intern("GAPOWR");
        let mut admitted = Vec::new();
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                repaired(remote, 5, false),
                repaired(controlled, 6, false),
                repaired(controlled, 8, true),
                SimSoundEvent::Repairing {
                    owner: local,
                    type_id: repair_type,
                },
                SimSoundEvent::HouseEva {
                    owner: local,
                    event: "EVA_InsufficientFunds",
                },
                repaired(local, 99, false),
                repaired(local, 5, false),
            ],
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |request| {
                admitted.push((request.event_type, request.rx));
                request.rx != 99
            },
            &mut output,
            None,
        );
        assert_eq!(
            admitted,
            [
                (RadarEventType::UnitRepaired, 8),
                (RadarEventType::UnitRepaired, 99),
                (RadarEventType::UnitRepaired, 5)
            ]
        );
        assert_eq!(
            output
                .drain()
                .iter()
                .map(|event| event.sound_id(Some(rules.sound_names())))
                .collect::<Vec<_>>(),
            [
                "EVA_UnitRepaired",
                "EVA_Repairing",
                "EVA_InsufficientFunds",
                "EVA_UnitRepaired"
            ],
        );
    }

    #[test]
    fn a_campaign_player_control_house_announces_its_lost_unit() {
        use crate::sim::house_state::HouseState;
        use crate::sim::radar::{RadarEventRequest, RadarEventType};
        let rules = dispatch_rules();
        let mut sim = Simulation::new();
        let player = sim.intern("Americans");
        let ally = sim.intern("Alliance");
        let lost_type = sim.intern("E1");
        sim.houses_mut_for_test()
            .register(HouseState::new(player, 0, None, true, 0, 10));
        let mut house = HouseState::new(ally, 0, None, false, 0, 10);
        house.set_player_control_for_test(true);
        sim.houses_mut_for_test().register(house);
        let radar = RadarEventRequest::new(RadarEventType::UnitLost, 20, 30);
        let lost_line = ares_foot_lost_line(&rules, &mut sim);
        let lost = |sim: &Simulation| {
            let mut asked = 0;
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [SimSoundEvent::UnitLost {
                    owner: ally,
                    radar,
                    type_id: lost_type,
                    ares: lost_line,
                }],
                sim.client_world(),
                &rules,
                Some("Americans"),
                &mut |_| {
                    asked += 1;
                    true
                },
                &mut output,
                None,
            );
            let spoken: Vec<String> = output
                .drain()
                .iter()
                .map(|event| event.sound_id(Some(rules.sound_names())).to_string())
                .collect();
            (asked, spoken)
        };
        assert_eq!(lost(&sim), (1, vec!["EVA_UnitLost".to_string()]));

        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        assert_eq!(lost(&sim), (0, Vec::new()));
    }


    #[test]
    fn dispatcher_preserves_resolved_feedback_before_the_building_cue() {
        let rules = dispatch_rules();
        let sim = Simulation::new();
        let before = sim.rng_state();
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                SimSoundEvent::VocAt {
                    sound_id: crate::rules::ruleset::SoundName::Unlisted("Feedback".into()),
                    audible_to: None,
                    rx: 3,
                    ry: 4,
                    sub_x: SimFixed::from_num(61),
                    sub_y: SimFixed::from_num(174),
                    world_z_leptons: 104,
                },
                SimSoundEvent::VocAtCoord {
                    sound_id: crate::rules::ruleset::SoundName::Unlisted("Damaged".into()),
                    coordinate: crate::sim::components::DriveCoord {
                        x: 3 * 256 + 61,
                        y: 4 * 256 + 174,
                        z: 104,
                    },
                    flags: 0,
                },
            ],
            sim.client_world(),
            &rules,
            Some("DifferentListener"),
            &mut |_| panic!("these cues have no radar gate"),
            &mut output,
            None,
        );
        let events = output.drain();
        assert_eq!(
            events
                .iter()
                .map(|event| event.sound_id(Some(rules.sound_names())))
                .collect::<Vec<_>>(),
            ["Feedback", "Damaged"]
        );
        let source = events[0].source().unwrap();
        assert!(matches!(&events[1], GameSoundEvent::VocAtCoord { .. }));
        assert_eq!(events[1].source(), Some(source));
        assert_eq!(source.cell(), (3, 4));
        assert_eq!(
            source.screen_pos(),
            crate::util::lepton::lepton_to_screen_exact_z(
                3,
                4,
                SimFixed::from_num(61),
                SimFixed::from_num(174),
                104,
            )
        );
        assert_eq!(
            sim.rng_state(),
            before,
            "the app only forwards resolved requests"
        );
    }

    #[test]
    fn launch_drops_the_ready_line_for_its_player_only() {
        launch_drops_the_ready_line(
            "ChronoWarpSpecial",
            "EVA_ChronosphereActivated",
            "EVA_ChronosphereReady",
        );
        launch_drops_the_ready_line(
            "PsychicDominatorSpecial",
            "EVA_PsychicDominatorActivated",
            "EVA_PsychicDominatorReady",
        );
    }

    #[test]
    fn ares_launch_eva_follows_the_data_type_and_skips_the_stock_tail() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ini_parser::IniFile;
        use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
        use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
        use std::sync::Arc;
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str(
                "[SuperWeaponTypes]\n0=Sphere\n1=Warp\n\
                 [Sphere]\nType=ChronoSphere\n[Warp]\nType=ChronoWarp\n",
            ),
            None,
            IniFile::empty(),
            Arc::new(SoundRegistry::from_ini(&IniFile::empty())),
            Arc::new(EvaRegistry::from_ini(&IniFile::from_str(
                "[DialogList]\n0=EVA_ChronosphereReady\n1=EVA_ChronosphereActivated\n",
            ))),
        )
        .unwrap();
        let (rules, ..) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let (sphere, warp) = (sim.intern("Sphere"), sim.intern("Warp"));
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                SimSoundEvent::SuperWeaponLaunched {
                    owner: local,
                    sw_type: warp,
                    world: crate::sim::components::DriveCoord::cell(40, 40, 0).into(),
                },
                SimSoundEvent::AresSuperWeaponActivatedEva { sw_type: sphere },
                SimSoundEvent::AresSuperWeaponFinished {
                    owner: remote,
                    sw_type: sphere,
                    message: true,
                },
                SimSoundEvent::AresSuperWeaponFinished {
                    owner: local,
                    sw_type: sphere,
                    message: true,
                },
            ],
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |_| true,
            &mut output,
            None,
        );
        let emitted = output.drain();
        assert!(
            matches!(
                emitted.as_slice(),
                [
                    GameSoundEvent::SuperWeaponActivated { eva_event: Some(line), .. },
                    GameSoundEvent::EvaRemove { event },
                ] if line == "EVA_ChronosphereActivated" && event == "EVA_ChronosphereReady"
            ),
            "{emitted:?}"
        );
    }

    fn launch_drops_the_ready_line(name: &str, activated: &str, ready: &str) {
        use crate::sim::radar::{RadarEventRequest, RadarEventType};

        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nFixtureOnly=1\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
                 [BuildingTypes]\n[SuperWeaponTypes]\n0=ChronoWarpSpecial\n\
                 1=PsychicDominatorSpecial\n[ChronoWarpSpecial]\nType=ChronoWarp\n\
                 [PsychicDominatorSpecial]\nType=PsychicDominator\n",
            ))
            .unwrap();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let sw_type = sim.intern(name);
        let launched = |owner| SimSoundEvent::SuperWeaponLaunched {
            owner,
            sw_type,
            world: crate::sim::components::DriveCoord::cell(40, 40, 0).into(),
        };
        let radar = |rx, ry| SimSoundEvent::RadarEvent {
            radar: RadarEventRequest::new(RadarEventType::ImpactSilent, rx, ry),
        };
        let mut admitted = Vec::new();
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                radar(21, 21),
                radar(40, 40),
                launched(remote),
                launched(local),
            ],
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |request| {
                admitted.push((request.rx, request.ry));
                true
            },
            &mut output,
            None,
        );
        assert_eq!(admitted, [(21, 21), (40, 40)]);
        let emitted = output.drain();
        assert!(
            matches!(
                emitted.as_slice(),
                [
                    GameSoundEvent::SuperWeaponActivated { eva_event: Some(remote_line), .. },
                    GameSoundEvent::SuperWeaponActivated { eva_event: Some(local_line), .. },
                    GameSoundEvent::EvaRemove { event },
                ] if remote_line == activated
                    && local_line == activated
                    && event == ready
            ),
            "{emitted:?}"
        );
    }

    #[derive(Clone, Copy)]
    enum NuclearOrder {
        Silo,
        OneTime,
        MissingSilo,
    }

    #[test]
    fn silent_launches_drop_their_ready_line_for_their_player_only() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            silent_launches_drop_their_ready_line(ares_way);
        }
    }

    fn silent_launches_drop_their_ready_line(ares_way: bool) {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nFixtureOnly=1\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
                 [BuildingTypes]\n[SuperWeaponTypes]\n0=ParaDropSpecial\n\
                 1=AmericanParaDropSpecial\n2=SpyPlaneSpecial\n[ParaDropSpecial]\n\
                 Type=ParaDrop\n[AmericanParaDropSpecial]\nType=AmerParaDrop\n\
                 [SpyPlaneSpecial]\nType=SpyPlane\n",
            ))
            .unwrap();
        let ares = rules.ares_form();
        assert_eq!(ares, ares_way);
        for (name, ready) in [
            ("ParaDropSpecial", "EVA_ReinforcementsReady"),
            ("AmericanParaDropSpecial", "EVA_ReinforcementsReady"),
            ("SpyPlaneSpecial", "EVA_SpyPlaneReady"),
        ] {
            let mut sim = Simulation::new();
            let local = sim.intern("Local");
            let remote = sim.intern("Remote");
            let sw_type = sim.intern(name);
            let launched = |owner| SimSoundEvent::SuperWeaponLaunched {
                owner,
                sw_type,
                world: crate::sim::components::DriveCoord::cell(40, 40, 0).into(),
            };
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [launched(remote), launched(local)],
                sim.client_world(),
                &rules,
                Some("LOCAL"),
                &mut |_| true,
                &mut output,
                None,
            );
            let emitted = output.drain();
            if ares {
                assert!(emitted.is_empty(), "{name}: {emitted:?}");
                continue;
            }
            assert!(
                matches!(
                    emitted.as_slice(),
                    [GameSoundEvent::EvaRemove { event }] if event == ready
                ),
                "{name}: {emitted:?}"
            );
        }
    }

    #[test]
    fn gsi_04_07_wall_sell_sound_is_global_only_for_local_receiver() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nFixtureOnly=1\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
                 [AudioVisual]\nSellSound=SellBuilding\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        let receiver = sim.intern("Receiver");
        let receiver_name = sim.interner().resolve(receiver);

        assert!(matches!(
            wall_sell_sound_for_local(receiver_name, Some("receiver"), Some(&rules)),
            Some(crate::audio::events::GameSoundEvent::UiSound { sound_id })
                if sound_id.name_in(&rules) == "SellBuilding"
        ));
        assert!(
            wall_sell_sound_for_local(receiver_name, Some("WallOwner"), Some(&rules)).is_none()
        );
        assert!(wall_sell_sound_for_local(receiver_name, None, Some(&rules)).is_none());

        let no_sound =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
            ))
            .unwrap();
        assert!(
            wall_sell_sound_for_local(receiver_name, Some("Receiver"), Some(&no_sound)).is_none()
        );
    }

    #[test]
    fn every_superweapon_case_plays_the_cue_its_native_arm_plays() {
        use crate::rules::superweapon_type::SuperWeaponKind as K;
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let g = retail.rules.general;
        let cue = |kind, start: Option<&'static str>| superweapon_launch_cue(kind, &g, start);
        let generic = cue(K::GenericWarhead, None);
        assert_eq!(generic.sound_id, None);
        assert_eq!(generic.eva_event, None);

        let nuke = cue(K::MultiMissile, None);
        assert_eq!(nuke.sound_id, None);
        assert_eq!(nuke.eva_event, Some("EVA_NuclearMissileLaunched"));

        let ic = cue(K::IronCurtain, None);
        assert_eq!(ic.sound_id, None);
        assert_eq!(ic.eva_event, Some("EVA_IronCurtainActivated"));

        let storm = cue(K::LightningStorm, None);
        assert_eq!(
            storm.sound_id, None,
            "case 2 reaches no VocClass call of its own"
        );
        assert_eq!(storm.eva_event, Some("EVA_LightningStormCreated"));

        assert_eq!(
            cue(K::ChronoWarp, None).eva_event,
            Some("EVA_ChronosphereActivated")
        );
        assert_eq!(cue(K::ChronoSphere, None), SuperWeaponLaunchCue::default());

        for kind in [K::ParaDrop, K::AmerParaDrop, K::SpyPlane] {
            assert_eq!(
                cue(kind, None),
                SuperWeaponLaunchCue::default(),
                "{kind:?} plays nothing in gamemd"
            );
        }

        let dominator = cue(K::PsychicDominator, None);
        assert_eq!(
            dominator.sound_id.as_deref(),
            Some("PsychicDominatorActivate")
        );
        assert!(dominator.positional);
        assert_eq!(dominator.eva_event, Some("EVA_PsychicDominatorActivated"));
        let mutator = cue(K::GeneticConverter, None);
        assert_eq!(mutator.sound_id.as_deref(), Some("GeneticMutatorActivate"));
        assert!(mutator.positional);
        assert_eq!(mutator.eva_event, Some("EVA_GeneticMutatorActivated"));

        let reveal = cue(K::PsychicReveal, None);
        assert_eq!(reveal.sound_id.as_deref(), Some("PsychicRevealActivate"));
        assert_eq!(reveal.eva_event, None);
    }

    #[test]
    fn force_shield_takes_its_cue_from_the_launched_type_not_from_audiovisual() {

        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::sound_ini::SoundRegistry;
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[SuperWeaponTypes]\n0=Shield\n[Shield]\nType=ForceShield\n\
             StartSound=forceshieldstarting\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Shield]\nStartSound=MissingStart\n"),
        );
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let sounds =
            SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=ForceShieldStarting\n"));
        rules.bind_type_sound_references(processed.ini(), &sounds);
        assert_eq!(
            rules.super_weapon("Shield").unwrap().start_sound.as_deref(),
            Some("ForceShieldStarting")
        );
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let sw_type = sim.intern("Shield");
        let world = crate::sim::anim_class::AnimWorldCoord {
            x: -257,
            y: 1537,
            z: 104,
        };
        let dispatch = |rules: &RuleSet, event| {
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [event],
                sim.client_world(),
                rules,
                Some("LOCAL"),
                &mut |_| panic!("ForceShield sound has no radar admission"),
                &mut output,
                None,
            );
            output.drain()
        };

        for cue in [Some("ForceShieldStarting"), None, Some("  ")] {
            rules.super_weapons.values_mut().next().unwrap().start_sound = cue.map(str::to_owned);
            let early = dispatch(
                &rules,
                SimSoundEvent::SuperWeaponActivation { sw_type, world },
            );
            if cue == Some("ForceShieldStarting") {
                assert!(matches!(early.as_slice(), [GameSoundEvent::VocAt {
                    sound_id, source: Some(_),
                }] if sound_id.name_in(&rules) == "ForceShieldStarting"));
            } else {
                assert!(early.is_empty());
            }
            for owner in [local, remote] {
                let tail = dispatch(
                    &rules,
                    SimSoundEvent::SuperWeaponLaunched {
                        owner,
                        sw_type,
                        world,
                    },
                );
                if owner == local {
                    assert!(
                        matches!(tail.as_slice(), [GameSoundEvent::EvaRemove { event }]
                        if event == "EVA_ForceShieldReady")
                    );
                } else {
                    assert!(tail.is_empty());
                }
            }
        }
    }

    #[test]
    fn ares_superweapon_message_lines_follow_their_printing_hooks() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::app::input::messages::HudMessage;
        use crate::rules::superweapon_type::AresSuperWeaponMessage as M;
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[SuperWeaponTypes]\n0=Cell\n[Cell]\nType=Battery\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let sw_type = sim.intern("Cell");
        let events = [
            SimSoundEvent::SuperWeaponReady {
                owner: local,
                sw_type,
            },
            SimSoundEvent::SuperWeaponReady {
                owner: remote,
                sw_type,
            },
            SimSoundEvent::SuperWeaponInsufficientFunds {
                owner: remote,
                sw_type,
            },
            SimSoundEvent::AresSuperWeaponFinished {
                owner: remote,
                sw_type,
                message: true,
            },
            SimSoundEvent::AresSuperWeaponDrainRefused {
                owner: remote,
                sw_type,
            },
        ];
        let line = |message, firer| HudMessage::AresSuperWeaponMessage {
            sw_type,
            message,
            firer,
        };
        assert_eq!(
            ares_superweapon_messages(&events, &sim, &rules, Some("Local")),
            [
                line(M::Ready, Some(local)),
                line(M::Launch, Some(remote)),
                line(M::InsufficientFunds, Some(local)),
            ]
        );
    }

    #[test]
    fn ares_tech_capture_labels_print_for_the_local_sides() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::app::input::messages::HudMessage;
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let lost = sim.intern("MSG:OilLost");
        let captured = sim.intern("MSG:OilCaptured");
        let capture = |old_owner, new_owner, tech_building| SimSoundEvent::BuildingCaptured {
            old_owner,
            new_owner,
            tech_building,
            radar: None,
            capture_eva_event: None,
            ares_tech: crate::sim::world::AresTechCaptureLines {
                lost_eva_event: None,
                message_lost: Some(lost),
                message_capture: Some(captured),
            },
        };
        let events = [
            capture(local, remote, true),
            capture(remote, local, true),
            capture(remote, remote, true),
            capture(local, remote, false),
        ];
        assert_eq!(
            ares_tech_capture_messages(&events, &sim, Some("Local")),
            [
                HudMessage::AresTechCaptureLabel(lost),
                HudMessage::AresTechCaptureLabel(captured),
            ]
        );
    }

    #[test]
    fn a_refused_super_tells_only_its_own_player() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let sw_type = sim.intern("Strike");
        let events = [
            SimSoundEvent::LightningStormRefused { owner: local },
            SimSoundEvent::PsychicDominatorRefused { owner: other },
            SimSoundEvent::PsychicDominatorRefused { owner: local },
            SimSoundEvent::LightningStormRefused { owner: other },
            SimSoundEvent::AresSuperWeaponRefused {
                owner: local,
                sw_type,
            },
            SimSoundEvent::AresSuperWeaponRefused {
                owner: other,
                sw_type,
            },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("Local")),
            [
                HudMessage::SuperWeapon("Msg:LightningStormActive"),
                HudMessage::SuperWeapon("Msg:DominatorActive"),
                HudMessage::AresSuperWeaponRefused(sw_type),
            ]
        );
        assert!(hud_messages(&events, sim.interner(), None).is_empty());
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            events.clone(),
            sim.client_world(),
            &dispatch_rules(),
            Some("Local"),
            &mut |_| panic!("a refusal is not a radar event"),
            &mut output,
            None,
        );
        assert!(output.drain().is_empty());
    }

    #[test]
    fn a_game_speed_names_its_house_unless_it_is_this_players() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let events = [
            SimSoundEvent::GameSpeedChanged { house: other },
            SimSoundEvent::GameSpeedChanged { house: local },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("Local")),
            [HudMessage::PlayerChangedSpeed(other)]
        );
    }

    #[test]
    fn a_defeat_names_the_house_and_tells_the_local_player_they_lost() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let events = [
            SimSoundEvent::PlayerDefeated { house: other },
            SimSoundEvent::PlayerDefeated { house: local },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("Local")),
            [
                HudMessage::PlayerDefeated(other),
                HudMessage::PlayerDefeated(local)
            ]
        );
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            events,
            sim.client_world(),
            &dispatch_rules(),
            Some("Local"),
            &mut |_| panic!("a defeat is not a radar event"),
            &mut output,
            None,
        );
        let evas: Vec<String> = output
            .drain()
            .into_iter()
            .filter_map(|event| match event {
                GameSoundEvent::Eva { event, .. } => Some(event),
                _ => None,
            })
            .collect();
        assert_eq!(evas, ["EVA_PlayerDefeated", "EVA_YouHaveLost"]);
    }

    #[test]
    fn initial_unknown_super_uses_ordinal_detection_and_keeps_selection_after_click() {
        use crate::app::input::state::MatchInputState;
        use crate::app::input::superweapon_cameo::{self, SuperWeaponClick};
        use crate::app::types::TargetingMode;
        use crate::rules::ini_parser::IniFile;
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::superweapon::{SuperWeaponInstance, superweapon_views_for_owner};
        use crate::sim::world::{FrameEffects, TickLane};
        use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

        fn frame(sim: &mut Simulation, rules: &RuleSet) -> Vec<SimSoundEvent> {
            let commands = sim.take_due_commands();
            sim.advance_app_frame(
                &commands,
                rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap()
            .sound_events
        }
        fn hear(
            events: Vec<SimSoundEvent>,
            sim: &Simulation,
            rules: &RuleSet,
        ) -> Vec<GameSoundEvent> {
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                events,
                sim.client_world(),
                rules,
                Some("Americans"),
                &mut |_| false,
                &mut output,
                None,
            );
            output.drain()
        }

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [BuildingTypes]\n0=PROVIDER\n\
             [PROVIDER]\nStrength=1000\nTurret=no\nSight=0\nSuperWeapon=Blank\n\
             [SuperWeaponTypes]\n0=Blank\n\
             [Blank]\nType=NoSuchKind\nRechargeTime=1\nIsPowered=no\nShowTimer=yes\nAction=IronCurtain\nSidebarImage=EMPTYICO\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[PROVIDER]\nFoundation=1x1\n"),
        )
        .unwrap();
        assert_eq!(rules.super_weapon("Blank").unwrap().kind.native_index(), -1);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .super_weapons = true;
        let local = sim.interner().get("Americans").unwrap();
        let enemy = sim.interner().get("Russians").unwrap();
        let id = sim.interner().get("Blank").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&local)
            .unwrap()
            .set_player_control_for_test(true);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));

        for owner in [local, enemy] {
            sim.super_weapons_mut_for_test()
                .entry(owner)
                .or_default()
                .insert(id, SuperWeaponInstance::new(id, owner, 0));
        }
        sim.spawn_object("PROVIDER", "Americans", 8, 8, 0, &rules)
            .unwrap();
        sim.take_sound_events_for_test();

        sim.spawn_object("PROVIDER", "Russians", 24, 24, 0, &rules)
            .unwrap();
        let events = sim.take_sound_events_for_test();
        assert!(events.iter().any(|event| matches!(event,
            SimSoundEvent::SuperWeaponDetected { owner, sw_type } if *owner == enemy && *sw_type == id)));
        let heard = hear(events, &sim, &rules);
        let lines: Vec<_> = heard
            .iter()
            .filter_map(|event| match event {
                GameSoundEvent::Eva { event, .. } => Some(event.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            ["EVA_NuclearSiloDetected"],
            "ordinal0 detection is independent of Type=-1"
        );

        for _ in 0..8 {
            frame(&mut sim, &rules);
        }
        let instance = &sim.super_weapons()[&local][&id];
        assert!(instance.is_active() && !instance.is_ready());
        let deadline = instance
            .charge_start_tick()
            .wrapping_add(instance.charge_duration())
            .wrapping_add(1);
        sim.session_mut_for_test()
            .set_binary_frame_for_test(deadline as u32);
        let events = frame(&mut sim, &rules);
        assert!(events.iter().any(|event| matches!(event,
            SimSoundEvent::SuperWeaponReady { owner, sw_type } if *owner == local && *sw_type == id)));
        assert!(
            hear(events, &sim, &rules).is_empty(),
            "Type=-1 has no ready line"
        );

        let view = superweapon_views_for_owner(&sim, &rules, &local)
            .pop()
            .unwrap();
        assert!(view.can_fire);
        let mut input = MatchInputState::new(Default::default());
        let mut gadgets = SidebarGadgetState::default();
        assert_eq!(
            superweapon_cameo::press(
                &mut input,
                &mut gadgets,
                Some(&view),
                rules.super_weapon("Blank").unwrap().action.as_deref(),
                false
            ),
            SuperWeaponClick::Target
        );
        let selection = input.targeting_mode.clone();
        assert_eq!(selection, Some(TargetingMode::SuperWeapon("Blank".into())));
        sim.queue_command(CommandEnvelope::new(
            local,
            sim.session().tick() + 1,
            Command::LaunchSuperWeapon {
                sw_type_id: id,
                target_rx: 20,
                target_ry: 20,
            },
        ));
        let events = frame(&mut sim, &rules);
        let instance = &sim.super_weapons()[&local][&id];
        assert!(
            instance.is_active() && !instance.is_ready(),
            "the ordinary queued click was consumed"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, SimSoundEvent::SuperWeaponLaunched { .. }))
        );
        crate::app::match_runtime::super_selection::follow_selection_writes(
            &mut input.targeting_mode,
            &events,
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(
            input.targeting_mode, selection,
            "default Launch has no selection-clear tail"
        );
        assert!(
            hear(events, &sim, &rules).is_empty(),
            "no launch cue or queued-Ready removal"
        );
    }

    #[test]
    fn construction_detection_uses_the_shared_extension_building_gate() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ini_parser::IniFile;
        use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
        use crate::rules::sound_ini::EvaRegistry;
        use std::sync::Arc;
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=AUX\n1=VETO\n[AUX]\nStrength=100\n[VETO]\nStrength=100\n[SuperWeaponTypes]\n0=Gate\n[Gate]\nType=IronCurtain\nSW.AuxBuildings=AUX\nSW.NegBuildings=VETO\n",
        );

        let mut rules_owner = NativeRulesProcessOwner::from_cold_start_sources(
            ini,
            None,
            IniFile::from_str("[AUX]\nFoundation=1x1\n[VETO]\nFoundation=1x1\n"),
            Arc::default(),
            Arc::new(EvaRegistry::from_ini(&IniFile::from_str(
                "[DialogList]\n0=EVA_IronCurtainDetected\n",
            ))),
        )
        .unwrap();
        let (rules, ..) = rules_owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let owner = sim.interner().get("Russians").unwrap();
        let sw_type = sim.interner().get("Gate").unwrap();
        let hear = |sim: &Simulation| {
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [SimSoundEvent::SuperWeaponDetected { owner, sw_type }],
                sim.client_world(),
                &rules,
                Some("Americans"),
                &mut |_| false,
                &mut output,
                None,
            );
            output.drain()
        };
        assert!(hear(&sim).is_empty());
        sim.spawn_object_at_height("AUX", "Russians", 6, 6, 0, 0, &rules)
            .unwrap();
        assert!(
            matches!(hear(&sim).as_slice(), [GameSoundEvent::Eva { event, .. }] if event == "EVA_IronCurtainDetected")
        );
        sim.spawn_object_at_height("VETO", "Russians", 8, 8, 0, 0, &rules)
            .unwrap();
        assert!(hear(&sim).is_empty());
    }

    #[test]
    fn low_power_advice_posts_its_local_message_in_event_order() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let events = [
            SimSoundEvent::LightningStormBegan,
            SimSoundEvent::HouseEva {
                owner: other,
                event: crate::sim::house_eva::EVA_LOW_POWER,
            },
            SimSoundEvent::HouseEva {
                owner: local,
                event: crate::sim::house_eva::EVA_LOW_POWER,
            },
            SimSoundEvent::HouseEva {
                owner: local,
                event: crate::sim::house_eva::EVA_INSUFFICIENT_FUNDS,
            },
            SimSoundEvent::PsychicDominatorRefused { owner: local },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("local")),
            [
                HudMessage::SuperWeapon("TXT_LIGHTNING_STORM"),
                HudMessage::LowPower,
                HudMessage::SuperWeapon("Msg:DominatorActive")
            ],
            "House4F8D14's admitted EVA also posts4F8D5C's localized row"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn house_low_power_warning_rearms_after_power_restoration_and_sale() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::{FrameEffects, TickLane};

        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE")
            .expect("physical buildup assets for the ordinary sale");
        let mut rules = retail.rules;
        rules.bind_building_buildup_assets(&assets, "TEMPERATE");
        assert!(
            rules.has_buildup("GAPOWR"),
            "Sell_Back requires bound buildup art"
        );
        let mut sim = Simulation::with_seed(0x4F8D_005C);

        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let mut house = HouseState::new(owner, 0, Some(owner), true, 50_000, 10);
        house.project_country_mults(&rules, sim.interner());
        sim.houses_mut_for_test().register(house);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        for (name, x) in [("GACNST", 4), ("GAPILE", 11)] {
            sim.spawn_object(name, "Americans", x, 4, 0, &rules)
                .expect("supplied live stock base");
        }
        let mut runtime = SimRuntime {
            simulation: sim,
            resources: SimResources::new(rules).into(),
        };
        let frame = |runtime: &mut SimRuntime, commands: &[CommandEnvelope]| {
            let output = runtime
                .advance_frame(
                    commands,
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .unwrap();
            let sim = &runtime.simulation;
            let hash = sim.state_hash();
            let messages = hud_messages(&output.sound_events, sim.interner(), Some("Americans"));
            assert!(hud_messages(&output.sound_events, sim.interner(), Some("Other")).is_empty());
            let mut sounds = SoundEventQueue::new();
            dispatch_sim_sound_events(
                output.sound_events,
                sim.client_world(),
                &runtime.resources.rules,
                Some("Americans"),
                &mut |_| false,
                &mut sounds,
                None,
            );
            let voice_count = sounds
                .drain()
                .iter()
                .filter(|event| {
                    matches!(event, GameSoundEvent::Eva { event, .. }
                    if event == crate::sim::house_eva::EVA_LOW_POWER)
                })
                .count();
            assert_eq!(
                messages.len(),
                voice_count,
                "voice and text share admission"
            );
            assert!(
                messages
                    .iter()
                    .all(|message| *message == HudMessage::LowPower)
            );
            assert_eq!(
                sim.state_hash(),
                hash,
                "presentation cannot change simulation"
            );
            messages.len()
        };
        let first: usize = (0..4).map(|_| frame(&mut runtime, &[])).sum();
        assert_eq!(first, 1, "one warning for the initial shortage");
        let plant = runtime
            .simulation
            .spawn_object("GAPOWR", "Americans", 18, 4, 0, &runtime.resources.rules)
            .expect("live stock plant restores power");
        assert_eq!((0..4).map(|_| frame(&mut runtime, &[])).sum::<usize>(), 0);
        let sell = CommandEnvelope::new(
            owner,
            runtime.simulation.session().tick(),
            Command::SellBuilding { entity_id: plant },
        );
        let mut second = frame(&mut runtime, &[sell]);
        for _ in 0..180 {
            second += frame(&mut runtime, &[]);
        }
        assert_eq!(
            second, 1,
            "Selling the restored plant admits one new warning"
        );
        assert!(
            runtime.simulation.entities().get(plant).is_none(),
            "sale completed"
        );
    }

    #[test]
    fn the_storm_plays_its_cue_and_lines_where_the_sim_reports_them() {
        use crate::rules::superweapon_type::SuperWeaponKind as K;
        let mut rules = dispatch_rules();
        rules.general.storm_sound = Some("WeatherIntro".to_string());
        rules.general.lightning_print_text = false;
        assert_eq!(
            superweapon_launch_cue(K::LightningStorm, &rules.general, None),
            SuperWeaponLaunchCue {
                eva_event: Some("EVA_LightningStormCreated"),
                ..Default::default()
            },
            "the launch speaks with or without LightningPrintText"
        );

        let sim = Simulation::new();
        let events = [
            SimSoundEvent::LightningStormBegan,
            SimSoundEvent::LightningStormApproaching,
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), None),
            [
                HudMessage::SuperWeapon("TXT_LIGHTNING_STORM"),
                HudMessage::SuperWeapon("TXT_LIGHTNING_STORM_APPROACHING")
            ]
        );
        let mut output = SoundEventQueue::new();
        for local in [Some("Local"), None] {
            dispatch_sim_sound_events(
                events.clone(),
                sim.client_world(),
                &rules,
                local,
                &mut |_| panic!("the storm's lines are not radar events"),
                &mut output,
                None,
            );
        }
        let played = output.drain();
        assert!(
            matches!(
                &played[..],
                [
                    GameSoundEvent::SuperWeaponActivated {
                        sound_id,
                        source: None,
                        eva_event: None,
                    },
                    GameSoundEvent::Eva {
                        event,
                        type_override: None,
                    },
                    GameSoundEvent::SuperWeaponActivated { .. },
                ] if sound_id.name_in(&rules) == "WeatherIntro" && event == "EVA_LightningStormCreated"
            ),
            "the cue plays centred on every client, the EVA line with a local \
             player: {played:?}"
        );
    }

    #[test]
    fn eva_text_facts_follow_the_voice_gates() {
        use crate::sim::radar::{RadarEventRequest, RadarEventType};

        let rules = dispatch_rules();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let building = sim.intern("GAPOWR");
        let unit = sim.intern("HTNK");
        let promoted_eva = sim.intern("EVA_UnitPromoted");
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        let radar = RadarEventRequest::new(RadarEventType::UnitReady, 15, 15);
        let admitted_events = [
            SimSoundEvent::BuildingComplete {
                owner: remote,
                type_id: building,
            },
            SimSoundEvent::BuildingComplete {
                owner: local,
                type_id: building,
            },
            SimSoundEvent::UnitComplete {
                owner: local,
                radar,
                type_id: unit,
            },

            SimSoundEvent::UnitPromoted {
                owner: remote,
                sound_id: None,
                type_id: unit,
                world: crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 },
                eva: Some(promoted_eva),
            },
            SimSoundEvent::UnitPromoted {
                owner: local,
                sound_id: None,
                type_id: unit,
                world: crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 },
                eva: Some(promoted_eva),
            },
        ];
        let mut facts = Vec::new();
        let mut output = SoundEventQueue::new();
        let mut admit = |_| true;
        dispatch_sim_sound_events(
            admitted_events,
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut admit,
            &mut output,
            Some(&mut facts),
        );
        assert_eq!(
            facts,
            vec![
                HudMessage::EvaObjectLine {
                    label: "JIM:EvaConstructionComplete",
                    type_id: building
                },
                HudMessage::EvaObjectLine {
                    label: "JIM:EvaUnitReady",
                    type_id: unit
                },
                HudMessage::EvaObjectLine {
                    label: "JIM:EvaUnitPromoted",
                    type_id: unit
                },
            ]
        );

        let mut refused_facts = Vec::new();
        let mut refused_output = SoundEventQueue::new();
        let mut refuse = |_| false;
        dispatch_sim_sound_events(
            [SimSoundEvent::UnitComplete {
                owner: local,
                radar,
                type_id: unit,
            }],
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut refuse,
            &mut refused_output,
            Some(&mut refused_facts),
        );
        assert!(refused_facts.is_empty());
        assert!(refused_output.drain().is_empty());
    }

    #[test]
    fn eva_object_rows_follow_each_voice_gate() {
        use crate::sim::radar::{RadarEventRequest, RadarEventType};

        let rules = dispatch_rules();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let building = sim.intern("GAPOWR");
        let unit = sim.intern("E1");
        let lost_line = ares_foot_lost_line(&rules, &mut sim);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        let radar = RadarEventRequest::new(RadarEventType::UnitLost, 15, 15);
        let events = [
            SimSoundEvent::UnitLost {
                owner: local,
                radar,
                type_id: unit,
                ares: lost_line,
            },
            SimSoundEvent::Repairing {
                owner: local,
                type_id: building,
            },
            SimSoundEvent::StructureSold {
                owner: local,
                type_id: building,
            },
            SimSoundEvent::StructureGarrisoned {
                owner: local,
                type_id: building,
            },
            SimSoundEvent::StructureAbandoned {
                owner: local,
                radar,
                type_id: building,
            },
        ];
        let row = |label, type_id| HudMessage::EvaObjectLine { label, type_id };
        let mut facts = Vec::new();
        let mut output = SoundEventQueue::new();
        let mut admit = |_| true;
        dispatch_sim_sound_events(
            events,
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut admit,
            &mut output,
            Some(&mut facts),
        );
        assert_eq!(
            facts,
            vec![
                row("JIM:EvaUnitLost", unit),
                row("JIM:EvaRepairing", building),
                row("JIM:EvaStructureSold", building),
                row("JIM:EvaStructureGarrisoned", building),
                row("JIM:EvaStructureAbandoned", building),
            ]
        );
        assert_eq!(
            output.drain().len(),
            5,
            "each admitted row still plays its native voice"
        );

        let mut refused = Vec::new();
        let mut refused_output = SoundEventQueue::new();
        let mut refuse = |_| false;
        dispatch_sim_sound_events(
            [
                SimSoundEvent::UnitLost {
                    owner: remote,
                    radar,
                    type_id: unit,
                    ares: lost_line,
                },
                SimSoundEvent::UnitLost {
                    owner: local,
                    radar,
                    type_id: unit,
                    ares: lost_line,
                },
                SimSoundEvent::StructureAbandoned {
                    owner: local,
                    radar,
                    type_id: building,
                },
            ],
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut refuse,
            &mut refused_output,
            Some(&mut refused),
        );

        let expected_refused = if rules.ares_form() {
            vec![row("JIM:EvaUnitLost", unit)]
        } else {
            Vec::new()
        };
        assert_eq!(refused, expected_refused);
        assert_eq!(
            refused_output.drain().len(),
            expected_refused.len(),
            "a refused owner or radar request keeps neither voice nor row"
        );

        let mut plain = Vec::new();
        let mut plain_output = SoundEventQueue::new();
        let mut allow = |_| true;
        dispatch_sim_sound_events(
            [SimSoundEvent::UnitRepaired {
                owner: local,
                owner_admitted: false,
                radar,
            }],
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut allow,
            &mut plain_output,
            Some(&mut plain),
        );
        assert!(plain.is_empty());
        assert_eq!(
            plain_output.drain().len(),
            1,
            "an out-of-scope EVA keeps its voice"
        );
    }
}
