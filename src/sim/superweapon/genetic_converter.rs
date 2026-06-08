#[cfg(all(test, tests_sim_superweapon))]
#[path = "genetic_converter_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::combat::world_receiver::apply_area_damage;
use crate::sim::intern::InternedId;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::superweapon::cell_grid::{live_successor, native_cells_3x3, selected_cell_list};
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::world::FrameEffects;
use crate::sim::world::{SimSoundEvent, Simulation};

const MUTATE_EXPLOSION_DAMAGE: i32 = 10_000;

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Observed {

    AreaDamage([i32; 3], i32, (u64, Option<InternedId>, InternedId)),

    ReceiveDamage((i16, i16), crate::sim::combat::EntityDamageEvent),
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
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if !super::is_charged(&sim.super_weapons, owner, sw_type) {
        return false;
    }
    let general = &rules.general;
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
        &general.ion_blast_anim,
        target_rx,
        target_ry,
    );

    let deck = super::deck_coords(sim.resolved_terrain.as_ref(), (target_rx, target_ry));
    let [x, y, z] = deck;
    sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world: crate::sim::anim_class::AnimWorldCoord { x, y, z },
    });
    sim.sound_events.emit(SimSoundEvent::RadarEvent {
        radar: RadarEventRequest::new(RadarEventType::ImpactSilent, target_rx, target_ry),
    });

    if general.mutate_explosion {
        let Some(warhead) = rules.warhead(&general.mutate_explosion_warhead) else {
            return true;
        };
        let [x, y, z] = deck;
        let origin = (
            RAD_NO_ATTACKER,
            Some(owner),
            sim.interner.intern(&general.mutate_explosion_warhead),
        );
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::AreaDamage(
            [x, y, z],
            MUTATE_EXPLOSION_DAMAGE,
            origin,
        ));

        apply_area_damage(
            sim,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
            MUTATE_EXPLOSION_DAMAGE,
            warhead,
            false,
            origin,
            frame_effects,
        );
        return true;
    }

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
            next = live_successor(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                id,
                (rx, ry),
                layer,
            );
            let infantry = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
            if !infantry {
                continue;
            }
            if let Some(event) = super::strength_receiver_event(
                &mut sim.interner,
                &sim.substrate,
                rules,
                id,
                &general.mutate_warhead,
                Some(owner),
                true,
            ) {
                #[cfg(any(test, feature = "test-support"))]
                observe(Observed::ReceiveDamage((x, y), event));
                sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
            }
        }
    }
    true
}

fn ares_warhead<'r>(rules: &'r RuleSet, sw: &SuperWeaponType) -> Option<&'r str> {
    let launch = rules.super_weapon_metadata(&sw.id)?.launch();
    if let Some(warhead) = launch.warhead().flatten() {
        return Some(warhead);
    }
    let general = &rules.general;
    Some(
        if launch
            .mutate()
            .explosion
            .unwrap_or(general.mutate_explosion)
        {
            &general.mutate_explosion_warhead
        } else {
            &general.mutate_warhead
        },
    )
}

pub(super) fn ares_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !super::is_charged(&sim.super_weapons, owner, sw_type) {
        return;
    }
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return;
    };
    let launch = metadata.launch();
    let mutate = launch.mutate();
    let explosion = mutate.explosion.unwrap_or(rules.general.mutate_explosion);
    let warhead_name = ares_warhead(rules, sw).unwrap_or_default().to_owned();
    if explosion {
        let Some(warhead) = rules.warhead(&warhead_name) else {
            return;
        };
        let [x, y, z] = super::deck_coords(sim.resolved_terrain.as_ref(), cell);
        let origin = (
            RAD_NO_ATTACKER,
            Some(owner),
            sim.interner.intern(&warhead_name),
        );
        apply_area_damage(
            sim,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
            launch.damage().unwrap_or(10000),
            warhead,
            false,
            origin,
            frame_effects,
        );
        return;
    }
    let range = match launch.range() {
        (width, height) if width < 0.0 && height < 0 => (3.0, 3),
        range => range,
    };
    let targeting = metadata.targeting();
    for id in super::protect::area_technos(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        range,
        cell,
    ) {
        let Some(entity) = sim.substrate.entities.get(id) else {
            continue;
        };
        if entity.category() != EntityCategory::Infantry
            || !targeting.affects_house().intersects(ares_house_relation(
                &sim.interner,
                &sim.house_alliances,
                owner,
                entity.owner(),
            ))
            || !super::protect::techno_affected(
                sim.resolved_terrain.as_ref(),
                entity,
                targeting.affects_target(),
            )
        {
            continue;
        }
        let Some(object) = sim.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if object.cyborg && mutate.ignore_cyborg || object.not_human && mutate.ignore_not_human {
            continue;
        }
        let warhead = if object.natural && mutate.kill_natural {
            rules.bridge_warheads.c4_name.clone()
        } else {
            warhead_name.clone()
        };
        if let Some(event) = super::strength_receiver_event(
            &mut sim.interner,
            &sim.substrate,
            rules,
            id,
            &warhead,
            Some(owner),
            true,
        ) {
            sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
        }
    }
}
