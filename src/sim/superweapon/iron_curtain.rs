#[cfg(all(test, tests_sim_superweapon))]
#[path = "iron_curtain_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::combat::EntityDamageEvent;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::superweapon::cell_grid::{live_successor, native_cells_3x3, selected_cell_list};
use crate::sim::superweapon::invulnerability::{InvulnKind, techno_iron_curtain};
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::{SimSoundEvent, Simulation};

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Observed {

    Curtain((i16, i16), u64),

    ReceiveDamage(EntityDamageEvent),

    ExitUnit(u64),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static OBSERVED: std::cell::RefCell<Option<Vec<Observed>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn observe(call: Observed) {
    OBSERVED.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(call);
        }
    });
}

pub(crate) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if !super::is_charged(&sim.super_weapons, owner, sw_type) {
        return false;
    }
    super::spawn_cell_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        &rules.general.iron_curtain_invoke_anim,
        target_rx,
        target_ry,
    );

    let world = crate::sim::components::DriveCoord::cell(target_rx, target_ry, 0).into();
    sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
    sim.sound_events.emit(SimSoundEvent::RadarEvent {
        radar: RadarEventRequest::new(RadarEventType::ImpactSilent, target_rx, target_ry),
    });

    let mut curtained = 0;
    for (x, y) in native_cells_3x3(target_rx, target_ry) {
        let Some(((rx, ry), layer)) =
            selected_cell_list(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy, x, y)
        else {
            continue;
        };
        let mut next = sim
            .substrate
            .occupancy
            .get(rx, ry)
            .and_then(|cell| cell.first_on_layer(layer));
        while let Some(id) = next {
            if let Some(category) = sim
                .substrate
                .entities
                .get(id)
                .filter(|entity| !entity.chrono_warp_latch())
                .map(|entity| entity.category())
            {
                #[cfg(any(test, feature = "test-support"))]
                observe(Observed::Curtain((x, y), id));
                curtain_object(
                    &mut sim.substrate,
                    &mut sim.interner,
                    sim.session.binary_frame(),
                    rules,
                    id,
                    category,
                    Some(owner),
                    rules.general.iron_curtain_duration,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
                curtained += 1;
            }
            next = live_successor(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                id,
                (rx, ry),
                layer,
            );
        }
    }

    log::info!(
        "IronCurtain launched at ({}, {}) by '{}', {} objects called",
        target_rx,
        target_ry,
        sim.interner.resolve(owner),
        curtained
    );
    true
}

pub(crate) fn at_waypoint(
    sim: &mut Simulation,
    rules: &RuleSet,
    waypoint: i32,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(cell) = sim.session.waypoint_cell(waypoint) else {
        return false;
    };
    if sim.resolved_terrain.is_none() {
        return false;
    }
    let coord = crate::sim::cell_rect::get_cellclass_fallback(
        sim.resolved_terrain.as_ref(),
        i32::from(cell.0),
        i32::from(cell.1),
    )

    .get_coords();
    super::spawn_super_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        &rules.general.iron_curtain_invoke_anim,
        [coord.x, coord.y, coord.z.wrapping_add(5)],
    );
    for &(dx, dy) in crate::sim::combat::cell_spread::sweep(1) {
        let (x, y) = (cell.0.wrapping_add(dx), cell.1.wrapping_add(dy));
        let crate::sim::cell_rect::CellRef::Real(real) =
            crate::sim::cell_rect::get_cellclass_fallback(
                sim.resolved_terrain.as_ref(),
                i32::from(x),
                i32::from(y),
            )
        else {
            continue;
        };
        let cell = (real.rx, real.ry);
        let layer = MovementLayer::Ground;
        let mut next = sim
            .substrate
            .occupancy
            .get(cell.0, cell.1)
            .and_then(|cell| cell.first_on_layer(layer));
        while let Some(id) = next {
            if let Some(category) = sim
                .substrate
                .entities
                .get(id)
                .map(|entity| entity.category())
            {
                #[cfg(any(test, feature = "test-support"))]
                observe(Observed::Curtain((x, y), id));
                curtain_object(
                    &mut sim.substrate,
                    &mut sim.interner,
                    sim.session.binary_frame(),
                    rules,
                    id,
                    category,
                    None,
                    rules.general.iron_curtain_duration,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
            }
            next = live_successor(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                id,
                cell,
                layer,
            );
        }
    }
    true
}

pub(crate) fn curtain_object(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    category: EntityCategory,
    house: Option<InternedId>,
    duration: i32,
) {
    match category {
        EntityCategory::Infantry => {

            #[cfg(feature = "phobos")]
            {
                let Some(object) = substrate
                    .entities
                    .get(id)
                    .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                else {
                    return;
                };
                match organic_curtain_outcome(rules, object, InvulnKind::IronCurtain) {
                    (crate::rules::invulnerability_rules::IronCurtainEffect::Ignore, _) => {}
                    (crate::rules::invulnerability_rules::IronCurtainEffect::Invulnerable, _) => {
                        let frame = binary_frame;
                        if let Some(entity) = substrate.entities.get_mut(id) {
                            let object = interner.object_type(entity.type_ref(), rules);
                            techno_iron_curtain(
                                entity,
                                object,
                                frame,
                                duration,
                                InvulnKind::IronCurtain,
                                rules.ares(),
                            );
                        }
                    }
                    (crate::rules::invulnerability_rules::IronCurtainEffect::Kill, warhead) => {
                        receive_strength_as_c4(
                            &mut *substrate,
                            &mut *interner,
                            rules,
                            id,
                            warhead.as_deref(),
                            house,
                            true,
                        )
                    }
                }
            }
            #[cfg(not(feature = "phobos"))]
            receive_strength_as_c4(
                &mut *substrate,
                &mut *interner,
                rules,
                id,
                None,
                house,
                true,
            )
        }
        EntityCategory::Unit | EntityCategory::Aircraft => {
            foot_iron_curtain(substrate, interner, binary_frame, rules, id, duration)
        }
        _ => {
            let frame = binary_frame;
            if let Some(entity) = substrate.entities.get_mut(id) {
                let object = interner.object_type(entity.type_ref(), rules);
                techno_iron_curtain(
                    entity,
                    object,
                    frame,
                    duration,
                    InvulnKind::IronCurtain,
                    rules.ares(),
                );
            }
        }
    }
}

fn foot_iron_curtain(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    duration: i32,
) {
    let Some(organic) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.organic)
    else {
        return;
    };
    if organic {
        #[cfg(feature = "phobos")]
        {
            let Some(object) = substrate
                .entities
                .get(id)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            else {
                return;
            };
            match organic_curtain_outcome(rules, object, InvulnKind::IronCurtain) {
                (crate::rules::invulnerability_rules::IronCurtainEffect::Ignore, _) => return,
                (crate::rules::invulnerability_rules::IronCurtainEffect::Kill, warhead) => {
                    receive_strength_as_c4(
                        &mut *substrate,
                        &mut *interner,
                        rules,
                        id,
                        warhead.as_deref(),
                        None,
                        false,
                    );
                    return;
                }

                (crate::rules::invulnerability_rules::IronCurtainEffect::Invulnerable, _) => {}
            }
        }
        #[cfg(not(feature = "phobos"))]
        {
            receive_strength_as_c4(
                &mut *substrate,
                &mut *interner,
                rules,
                id,
                None,
                None,
                false,
            );
            return;
        }
    }
    if let Some(eater) = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.parasite.eater())
    {
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::ExitUnit(eater));
        crate::sim::combat::parasite::parasite_force_release(
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            binary_frame,
            eater,
            crate::sim::combat::parasite::FORCED_RELEASE_SUPPRESSION_FRAMES,
        );
    }

    let frame = binary_frame;
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.parasite.end_paralysis(frame);
        let object = interner.object_type(entity.type_ref(), rules);
        techno_iron_curtain(
            entity,
            object,
            frame,
            duration,
            InvulnKind::IronCurtain,
            rules.ares(),
        );
    }
}

#[cfg(feature = "phobos")]
fn organic_curtain_outcome(
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    kind: InvulnKind,
) -> (
    crate::rules::invulnerability_rules::IronCurtainEffect,
    Option<String>,
) {
    let globals = rules.invulnerability_globals();
    let (options, curtain) = match kind {
        InvulnKind::IronCurtain => (
            &object.phobos_invulnerability.iron_curtain,
            &globals.iron_curtain,
        ),
        InvulnKind::ForceShield => (
            &object.phobos_invulnerability.force_shield,
            &globals.force_shield,
        ),
    };
    (
        options
            .effect_on_organics
            .unwrap_or(curtain.effect_on_organics),
        options
            .kill_warhead
            .clone()
            .or_else(|| curtain.kill_organics_warhead.clone()),
    )
}

fn receive_strength_as_c4(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    rules: &RuleSet,
    id: u64,
    warhead: Option<&str>,
    house: Option<InternedId>,
    ignore_defenses: bool,
) {
    let warhead = warhead.unwrap_or(&rules.bridge_warheads.c4_name);
    let Some(event) = super::strength_receiver_event(
        &mut *interner,
        &*substrate,
        rules,
        id,
        warhead,
        house,
        ignore_defenses,
    ) else {
        return;
    };
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::ReceiveDamage(event));
    substrate
        .call_follow_ups
        .damage(crate::sim::world::DamageNote::Object(event));
}
