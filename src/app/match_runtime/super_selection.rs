use std::collections::BTreeSet;

use crate::app::types::TargetingMode;
use crate::audio::events::{GameSoundEvent, SoundEventQueue};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::anim_class::AnimId;
use crate::sim::world::{SimSoundEvent, Simulation};

fn chrono_warp_selection(rules: &RuleSet) -> Option<&str> {
    rules
        .super_weapon_order
        .get(crate::sim::superweapon::CHRONO_WARP_SELECTION_INDEX)
        .map(String::as_str)
}

pub(crate) fn chrono_warp_selected(targeting: Option<&TargetingMode>, rules: &RuleSet) -> bool {
    let selected = targeting.and_then(TargetingMode::as_super_weapon);
    if rules.ares_form() {
        selected.is_some_and(|name| {
            rules
                .super_weapon(name)
                .is_some_and(|sw| sw.kind == SuperWeaponKind::ChronoWarp)
        })
    } else {
        selected.is_some_and(|name| {
            chrono_warp_selection(rules).is_some_and(|warp| warp.eq_ignore_ascii_case(name))
                || rules.super_weapon(name).is_some_and(|warp| {
                    warp.kind == SuperWeaponKind::ChronoWarp
                        && crate::sim::superweapon::paid_pair_source(rules, warp).is_some()
                })
        })
    }
}

pub(super) fn follow_selection_writes(
    targeting: &mut Option<TargetingMode>,
    events: &[SimSoundEvent],
    sim: &Simulation,
    rules: &RuleSet,
    local_owner_name: Option<&str>,
) {
    let ares = rules.ares_form();
    for event in events {
        let (SimSoundEvent::SuperWeaponLaunched { owner, sw_type, .. }
        | SimSoundEvent::NuclearLaunchFinished { owner, sw_type }
        | SimSoundEvent::SuperWeaponStatusChanged { owner, sw_type }) = event
        else {
            continue;
        };
        if !local_owner_name
            .is_some_and(|local| local.eq_ignore_ascii_case(sim.interner().resolve(*owner)))
        {
            continue;
        }
        let selected = targeting.as_ref().and_then(TargetingMode::as_super_weapon);

        if matches!(event, SimSoundEvent::NuclearLaunchFinished { .. }) {
            if selected.is_some() {
                *targeting = None;
            }
            continue;
        }
        if let SimSoundEvent::SuperWeaponStatusChanged { .. } = event {

            if sim
                .paid_super_weapon_selection(*owner)
                .is_some_and(|selection| selection.destination == *sw_type)
            {
                continue;
            }
            if selected
                .is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(*sw_type)))
            {
                *targeting = None;
            }
            continue;
        }
        if sim
            .next_paid_super_weapon_selection(rules, *owner, *sw_type)
            .is_some()
        {

            if let Some(selection) = sim
                .paid_super_weapon_selection(*owner)
                .filter(|selection| selection.source == *sw_type)
                && selected
                    .is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(*sw_type)))
            {
                *targeting = Some(TargetingMode::SuperWeapon(
                    sim.interner().resolve(selection.destination).to_owned(),
                ));
            }
            continue;
        }

        if ares
            && rules
                .super_weapon(sim.interner().resolve(*sw_type))
                .is_some_and(|sw| {
                    matches!(
                        sw.kind,
                        SuperWeaponKind::MultiMissile
                            | SuperWeaponKind::PsychicDominator
                            | SuperWeaponKind::GeneticConverter
                    )
                })
        {
            if selected
                .is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(*sw_type)))
            {
                *targeting = None;
            }
            continue;
        }
        match rules
            .super_weapon(sim.interner().resolve(*sw_type))
            .map(|sw| {
                if ares {
                    sw.kind.ares_handler_kind()
                } else {
                    sw.kind
                }
            }) {
            Some(
                SuperWeaponKind::GenericWarhead
                | SuperWeaponKind::UnitDelivery
                | SuperWeaponKind::HunterSeeker
                | SuperWeaponKind::Protect
                | SuperWeaponKind::Battery
                | SuperWeaponKind::SonarPulse
                | SuperWeaponKind::EMPulse
                | SuperWeaponKind::Firestorm
                | SuperWeaponKind::DropPod,
            ) if ares => {

                if selected
                    .is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(*sw_type)))
                {
                    *targeting = None;
                }
            }
            Some(SuperWeaponKind::ChronoSphere) => {

                let warp = if ares {
                    rules
                        .super_weapon(sim.interner().resolve(*sw_type))
                        .and_then(|sphere| {
                            crate::sim::superweapon::ares_chrono_warp_for(rules, sphere)
                        })
                } else {
                    chrono_warp_selection(rules)
                };
                *targeting = warp.map(|name| TargetingMode::SuperWeapon(name.to_string()));
            }
            Some(
                SuperWeaponKind::IronCurtain
                | SuperWeaponKind::LightningStorm
                | SuperWeaponKind::ChronoWarp
                | SuperWeaponKind::ParaDrop
                | SuperWeaponKind::AmerParaDrop
                | SuperWeaponKind::PsychicDominator
                | SuperWeaponKind::SpyPlane
                | SuperWeaponKind::GeneticConverter
                | SuperWeaponKind::ForceShield
                | SuperWeaponKind::PsychicReveal

                | SuperWeaponKind::IonCannon,
            ) if selected.is_some() => {
                *targeting = None;
            }
            _ => {}
        }
    }
}

pub(super) fn hide_placement_anims(
    hidden: &mut BTreeSet<AnimId>,
    sim: &Simulation,
    chrono_warp_selected: bool,
    local_owner_name: Option<&str>,
    output: &mut SoundEventQueue,
) {
    hidden.retain(|anim| sim.anim(*anim).is_some());
    for (owner, anim) in sim.super_placement_anims() {
        let local = local_owner_name
            .is_some_and(|local| local.eq_ignore_ascii_case(sim.interner().resolve(owner)));
        if (local && chrono_warp_selected) || !hidden.insert(anim) {
            continue;
        }
        output.push(if local {
            GameSoundEvent::AnimationDetached { anim_id: anim }
        } else {
            GameSoundEvent::AnimationStopped {
                anim_id: anim,
                stop_sound_id: None,
                source: None,
            }
        });
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::sim::superweapon::chronosphere_tests::{
        SOURCE, charge_chronosphere, click, retail_world, step,
    };

    fn warp_selected() -> Option<TargetingMode> {
        Some(TargetingMode::SuperWeapon("ChronoWarpSpecial".to_string()))
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn paid_superweapon_selection_tracks_the_ticket_and_never_revives_cancelled_source() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::command::Command;
        let Some((mut rules, mut sim, owner)) = retail_world() else {
            return;
        };
        let source_type = rules
            .super_weapons
            .values_mut()
            .find(|sw| sw.kind == SuperWeaponKind::ChronoSphere)
            .unwrap();
        source_type.money_amount = 500;
        source_type.is_powered = false;
        sim.spawn_object("GACSPH", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let source = charge_chronosphere(&mut sim, owner);
        let ticket = sim
            .next_paid_super_weapon_selection(&rules, owner, source)
            .unwrap();
        assert!(sim.apply_command(
            "Americans",
            &Command::BeginPaidSuperWeapon {
                selection: ticket,
                target_rx: SOURCE.0,
                target_ry: SOURCE.1,
            },
            Some(&rules),
        ));
        let source_events = sim.sound_events().to_vec();
        let mut targeting = Some(TargetingMode::SuperWeapon("ChronoSphereSpecial".into()));
        follow_selection_writes(
            &mut targeting,
            &source_events,
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, warp_selected());
        sim.take_sound_events_for_test();
        assert!(sim.apply_command(
            "Americans",
            &Command::CancelPaidSuperWeapon { selection: ticket },
            Some(&rules),
        ));
        follow_selection_writes(
            &mut targeting,
            sim.sound_events(),
            &sim,
            &rules,
            Some("Americans"),
        );
        assert!(targeting.is_none());
        follow_selection_writes(
            &mut targeting,
            &source_events,
            &sim,
            &rules,
            Some("Americans"),
        );
        assert!(targeting.is_none());
        assert!(sim.paid_super_weapon_selection(owner).is_none());
        assert_eq!(sim.houses()[&owner].economy().credits(), 0);

        sim.take_sound_events_for_test();
        let first = sim
            .next_paid_super_weapon_selection(&rules, owner, source)
            .unwrap();
        for command in [
            Command::BeginPaidSuperWeapon {
                selection: first,
                target_rx: SOURCE.0,
                target_ry: SOURCE.1,
            },
            Command::CancelPaidSuperWeapon { selection: first },
            Command::BeginPaidSuperWeapon {
                selection: crate::sim::superweapon::PaidSuperWeaponSelection {
                    sequence: first.sequence + 1,
                    ..first
                },
                target_rx: SOURCE.0,
                target_ry: SOURCE.1,
            },
        ] {
            assert!(sim.apply_command("Americans", &command, Some(&rules),));
        }
        targeting = Some(TargetingMode::SuperWeapon("ChronoSphereSpecial".into()));
        follow_selection_writes(
            &mut targeting,
            sim.sound_events(),
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, warp_selected());
    }

    #[test]
    fn extensions_only_clear_the_matching_local_selection() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for kind in ["GenericWarhead", "UnitDelivery"] {
            let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[SuperWeaponTypes]\n0=Strike\n1=Other\n[Strike]\nType={kind}\n[Other]\nType=GenericWarhead\n",
        ))).unwrap();
            let mut sim = Simulation::with_seed(0);
            let local = sim.intern("Local");
            let remote = sim.intern("Remote");
            let sw_type = sim.intern("Strike");
            let launched = |owner| SimSoundEvent::SuperWeaponLaunched {
                owner,
                sw_type,
                world: crate::sim::components::DriveCoord::cell(10, 10, 0).into(),
            };
            let mut selected = Some(TargetingMode::SuperWeapon("Other".to_owned()));
            follow_selection_writes(
                &mut selected,
                &[launched(local)],
                &sim,
                &rules,
                Some("Local"),
            );
            assert_eq!(
                selected,
                Some(TargetingMode::SuperWeapon("Other".to_owned()))
            );
            selected = Some(TargetingMode::SuperWeapon("Strike".to_owned()));
            follow_selection_writes(
                &mut selected,
                &[launched(remote)],
                &sim,
                &rules,
                Some("Local"),
            );
            assert!(selected.is_some());
            follow_selection_writes(
                &mut selected,
                &[launched(local)],
                &sim,
                &rules,
                Some("Local"),
            );
            assert!(selected.is_none());
        }
    }

    #[test]
    fn the_local_chronosphere_launches_move_the_selection() {
        let Some((rules, mut sim, local)) = retail_world() else {
            return;
        };
        let remote = sim.intern("Russians");
        let sphere = sim.intern("ChronoSphereSpecial");
        let warp = sim.intern("ChronoWarpSpecial");
        let launched = |owner, sw_type| SimSoundEvent::SuperWeaponLaunched {
            owner,
            sw_type,
            world: crate::sim::components::DriveCoord::cell(21, 21, 0).into(),
        };
        let mut targeting = None;
        follow_selection_writes(
            &mut targeting,
            &[launched(remote, sphere)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, None);
        follow_selection_writes(
            &mut targeting,
            &[launched(local, sphere)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, warp_selected());
        assert!(chrono_warp_selected(targeting.as_ref(), &rules));
        follow_selection_writes(
            &mut targeting,
            &[launched(remote, warp)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, warp_selected());
        follow_selection_writes(
            &mut targeting,
            &[launched(local, warp)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, None);

        let mut input = crate::app::input::state::MatchInputState::new(Default::default());
        assert!(input.begin_building_placement(
            "GAPOWR",
            7,
            crate::sim::intern::InternedId::from_index(0)
        ));
        let mut placing = input.targeting_mode;
        follow_selection_writes(
            &mut placing,
            &[launched(local, warp)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert!(placing.is_some());
    }

    #[test]
    fn the_local_dominator_launch_clears_the_selection() {
        let Some((rules, mut sim, local)) = retail_world() else {
            return;
        };
        let remote = sim.intern("Russians");
        let dominator = sim.intern("PsychicDominatorSpecial");
        let launched = |owner| SimSoundEvent::SuperWeaponLaunched {
            owner,
            sw_type: dominator,
            world: crate::sim::components::DriveCoord::cell(21, 21, 0).into(),
        };
        let selected = || {
            Some(TargetingMode::SuperWeapon(
                "PsychicDominatorSpecial".to_string(),
            ))
        };
        let mut targeting = selected();
        follow_selection_writes(
            &mut targeting,
            &[launched(remote)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, selected());
        follow_selection_writes(
            &mut targeting,
            &[launched(local)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, None);
    }

    #[test]
    fn the_selected_supers_hold_change_or_loss_drops_the_selection() {
        let Some((rules, mut sim, local)) = retail_world() else {
            return;
        };
        let remote = sim.intern("Russians");
        let sphere = sim.intern("ChronoSphereSpecial");
        let warp = sim.intern("ChronoWarpSpecial");
        let changed = |owner, sw_type| SimSoundEvent::SuperWeaponStatusChanged { owner, sw_type };
        let mut targeting = warp_selected();
        follow_selection_writes(
            &mut targeting,
            &[changed(local, sphere), changed(remote, warp)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, warp_selected());
        follow_selection_writes(
            &mut targeting,
            &[changed(local, warp)],
            &sim,
            &rules,
            Some("Americans"),
        );
        assert_eq!(targeting, None);
    }

    #[test]
    fn placement_anims_hide_off_the_chrono_warp_selection() {
        let Some((rules, mut sim, americans)) = retail_world() else {
            return;
        };
        charge_chronosphere(&mut sim, americans);
        click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
        let anims = sim.super_placement_anims();
        assert_eq!(anims.len(), 1);
        let own = anims[0].1;

        let mut hidden = BTreeSet::new();
        let mut output = SoundEventQueue::new();
        hide_placement_anims(&mut hidden, &sim, true, Some("Americans"), &mut output);
        assert!(hidden.is_empty());
        assert!(output.drain().is_empty());

        hide_placement_anims(&mut hidden, &sim, false, Some("Americans"), &mut output);
        hide_placement_anims(&mut hidden, &sim, false, Some("Americans"), &mut output);
        assert_eq!(hidden, BTreeSet::from([own]));

        let ends = output.drain();
        assert!(
            matches!(
                ends.as_slice(),
                [GameSoundEvent::AnimationDetached { anim_id }] if *anim_id == own
            ),
            "{ends:?}"
        );

        let mut theirs = BTreeSet::new();
        hide_placement_anims(&mut theirs, &sim, true, Some("Russians"), &mut output);
        assert_eq!(theirs, BTreeSet::from([own]));
        let stops = output.drain();
        assert!(
            matches!(
                stops.as_slice(),
                [GameSoundEvent::AnimationStopped { anim_id, .. }] if *anim_id == own
            ),
            "{stops:?}"
        );

        click(&mut sim, &rules, americans, "ChronoWarpSpecial", (40, 40));
        for _ in 0..200 {
            if sim.anim(own).is_none() {
                break;
            }
            step(&mut sim, &rules);
        }
        assert!(sim.anim(own).is_none());
        hide_placement_anims(&mut hidden, &sim, false, Some("Americans"), &mut output);
        assert!(hidden.is_empty());
    }

    #[test]
    fn the_selection_holds_from_the_click_to_the_launch_tail() {
        use crate::sim::command::{Command, CommandEnvelope};
        let Some((rules, mut sim, americans)) = retail_world() else {
            return;
        };
        charge_chronosphere(&mut sim, americans);
        let selected = |name: &str| Some(TargetingMode::SuperWeapon(name.to_string()));

        let click = |sim: &mut Simulation, name: &str, (rx, ry): (u16, u16)| {
            let sw_type_id = sim.intern(name);
            sim.queue_command(CommandEnvelope::new(
                americans,
                sim.session().tick() + 3,
                Command::LaunchSuperWeapon {
                    sw_type_id,
                    target_rx: rx,
                    target_ry: ry,
                },
            ));
        };
        let mut targeting = selected("ChronoSphereSpecial");
        let mut hidden = BTreeSet::new();
        let mut output = SoundEventQueue::new();

        let mut frame = |sim: &mut Simulation, targeting: &mut Option<TargetingMode>| {
            step(sim, &rules);
            let events = sim.take_sound_events_for_test();
            follow_selection_writes(targeting, &events, sim, &rules, Some("Americans"));
            let warp = chrono_warp_selected(targeting.as_ref(), &rules);
            hide_placement_anims(&mut hidden, sim, warp, Some("Americans"), &mut output);
        };

        click(&mut sim, "ChronoSphereSpecial", SOURCE);
        for _ in 0..2 {
            frame(&mut sim, &mut targeting);
            assert_eq!(targeting, selected("ChronoSphereSpecial"));
        }
        frame(&mut sim, &mut targeting);
        assert_eq!(targeting, warp_selected());
        let anims = sim.super_placement_anims();
        assert_eq!(anims.len(), 1);
        let own = anims[0].1;

        click(&mut sim, "ChronoWarpSpecial", (40, 40));
        for _ in 0..2 {
            frame(&mut sim, &mut targeting);
            assert_eq!(targeting, warp_selected());
        }
        frame(&mut sim, &mut targeting);
        assert_eq!(targeting, None);
        assert!(sim.super_placement_anims().is_empty());
        let mut frames = 0;
        while sim.anim(own).is_some() {
            frame(&mut sim, &mut targeting);
            frames += 1;
            assert!(frames < 200, "the anim never plays out");
        }
        assert!(frames > 1, "the anim plays out after the warp");
        assert!(hidden.is_empty());
        assert!(output.drain().is_empty());
    }
}
