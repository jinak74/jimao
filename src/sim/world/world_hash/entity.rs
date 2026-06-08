use std::hash::{Hash, Hasher};

use crate::sim::game_entity::GameEntity;
use crate::util::state_hasher::StateHasher;

fn hash_mission_com(
    mission: &crate::sim::mission::MissionCom,
    owed_visits: u32,
    hasher: &mut impl Hasher,
) {
    mission.current().raw().hash(hasher);
    mission.suspended().raw().hash(hasher);
    mission.queued().raw().hash(hasher);
    mission.movement_bypass_latch().hash(hasher);
    mission.handler_state().hash(hasher);
    mission.mission_start_frame().hash(hasher);
    mission.ai_counter().wrapping_add(owed_visits).hash(hasher);
    mission.dispatch_timer().start_frame().hash(hasher);
    mission.dispatch_timer().delay().hash(hasher);
}

fn hash_mission_leaf(leaf: &crate::sim::mission::MissionLeafState, hasher: &mut impl Hasher) {
    if let Some(unit) = leaf.as_unit() {
        0u8.hash(hasher);
        unit.deployed().hash(hasher);
        unit.deploy_begin_active().hash(hasher);
        unit.deploy_reverse_active().hash(hasher);
        unit.tracker_byte_18().hash(hasher);
        unit.tracker_byte_19().hash(hasher);
    } else if let Some(infantry) = leaf.as_infantry() {
        1u8.hash(hasher);
        infantry.firing_sequence_latch().hash(hasher);
        infantry.doing().hash(hasher);
        infantry.pending_deploy().hash(hasher);

        if infantry.water_state() != 2 {
            b"infantry-water-state-6e8".hash(hasher);
            infantry.water_state().hash(hasher);
        }
    } else if let Some(aircraft) = leaf.as_aircraft() {
        2u8.hash(hasher);
        aircraft.action_latch().hash(hasher);
        aircraft.transition_ready_latch().hash(hasher);

        if aircraft.paradrop_passes() != 5 {
            b"aircraft-paradrop-passes-6d3".hash(hasher);
            aircraft.paradrop_passes().hash(hasher);
        }
    } else if let Some(building) = leaf.as_building() {
        3u8.hash(hasher);
        building.ready_latch().hash(hasher);
        b"building-repair-progress-620".hash(hasher);
        building.repair_progress().hash(hasher);

        if building.firing_super_weapon() != -1 {
            b"building-firing-super-weapon-5f8".hash(hasher);
            building.firing_super_weapon().hash(hasher);
        }

        if let Some(cell) = building.own_nuke_target() {
            b"building-own-nuke-target-jim".hash(hasher);
            cell.hash(hasher);
        }
    }

    if leaf.as_infantry().is_none() && leaf.foot_firing_sequence_latch() != 0 {
        b"foot-firing-sequence-v1".hash(hasher);
        leaf.foot_firing_sequence_latch().hash(hasher);
    }
    if leaf.foot_idle_entry_latch() != 0 {
        b"foot-idle-entry-6b3".hash(hasher);
        leaf.foot_idle_entry_latch().hash(hasher);
    }
}

pub(super) fn hash_entity_owed(
    entity: &GameEntity,
    frame: u32,
    owed_visits: u32,
    hasher: &mut StateHasher,
) {
    entity.stable_id().hash(hasher);
    if entity.production_start_price() != 0 {

        b"production-start-price".hash(hasher);
        entity.production_start_price().hash(hasher);
    }
    if entity.is_useless() {

        b"techno-useless-v1".hash(hasher);
    }

    b"techno-ammo-reload-v1".hash(hasher);
    entity.ammo().is_some().hash(hasher);
    if let Some(ammo) = entity.ammo() {
        if entity.category() == crate::map::entities::EntityCategory::Aircraft {
            b"aircraft-ammo-v170".hash(hasher);
            ammo.hash(hasher);
        } else {
            ammo.current().hash(hasher);
        }
    }
    entity.ammo_reload_timer().hash(hasher);

    entity.produce_cash.timer().hash(hasher);

    if entity.seldom.ares.cash_upgrade_timers != <[crate::sim::timer::CdTimer; 3]>::default() {
        b"ares-produce-cash-upgrades-v1".hash(hasher);
        entity.seldom.ares.cash_upgrade_timers.hash(hasher);
    }
    entity.drain.target().hash(hasher);
    entity.drain.draining_me().hash(hasher);

    let parasite = &entity.parasite;
    if let Some(class) = parasite.class() {
        b"parasite-v193".hash(hasher);
        class.hash(hasher);
    }
    if parasite.eater().is_some() || parasite.launch_lock() != 0 {
        b"parasite-victim-v193".hash(hasher);
        parasite.eater().hash(hasher);
        parasite.launch_lock().hash(hasher);
    }
    if parasite.paralysis().duration() != 0 {
        0x6a0_u32.hash(hasher);
        parasite.paralysis().hash(hasher);
    }

    if entity.seldom.mega_mission != Default::default() {
        0x5c4_u32.hash(hasher);
        entity.seldom.mega_mission.hash(hasher);
    }
    if entity.building.has_been_captured.is_set() {

        0x6e3_u32.hash(hasher);
    }
    if entity.building.no_survivor.is_set() {

        0x6e0_u32.hash(hasher);
    }
    if entity.is_nominal_survivor() {

        0x6d9_u32.hash(hasher);
    }
    if let Some(production) = entity.secret_lab_fallback() {
        b"building-secret-production-v382".hash(hasher);
        production.hash(hasher);
    }

    if entity.ares_secret_lab_placed() {
        b"ares-secret-lab-placed-v1".hash(hasher);
    }
    if entity.object_group() != -1 {

        b"techno-object-group-v1".hash(hasher);
        entity.object_group().hash(hasher);
    }
    if entity.unit_follower().is_some() || entity.is_unit_follower() {

        b"unit-follower-v1".hash(hasher);
        entity.unit_follower().hash(hasher);
        entity.is_unit_follower().hash(hasher);
    }
    if entity.techno_ctor_random_word() != 0 {
        b"techno-constructor-v1".hash(hasher);
        entity.techno_ctor_random_word().hash(hasher);

        Option::<u8>::None.hash(hasher);
    }
    if entity.building_upgrades().count() != 0
        || entity
            .building_upgrades()
            .types()
            .iter()
            .any(Option::is_some)
    {
        b"building-installed-upgrades-v458".hash(hasher);
        entity.building_upgrades().hash(hasher);
    }

    b"techno-stage-v264".hash(hasher);
    entity.native_stage().hash(hasher);
    entity.native_crush_immunity().hash(hasher);
    b"building-body-v277".hash(hasher);
    entity.hash_building_body(hasher);
    entity.hash_building_health_sample(hasher);
    if let Some(pending) = entity.pending_entry() {
        b"foot-pending-entry-500".hash(hasher);
        pending.hash(hasher);
    }
    if entity.seldom.building_entry.seeking() {
        b"foot-building-entry-68f-690".hash(hasher);
        entity.seldom.building_entry.hash(hasher);
    }
    let latches = entity.house_tracking_latches();
    #[cfg(feature = "phobos")]
    {
        b"phobos-techno-placement-v1".hash(hasher);
        entity.seldom.phobos_placement.hash(hasher);
        if let Some(shield) = &entity.seldom.shield {
            b"phobos-shield-v1".hash(hasher);
            shield.hash(hasher);
        }
        entity
            .seldom
            .wh_anim_remaining_creation_interval
            .hash_state(hasher);
    }
    if entity.tracking_facts().naval_combatant() {

        b"naval-tracking-eligibility-v1".hash(hasher);
    }
    entity.tracking_facts().hash_retained_inputs(hasher);
    if let Some(multiplier) = entity.seldom.ares.factory_plant_multiplier {
        b"ares-plant-multiplier-v1".hash(hasher);
        multiplier.hash(hasher);
    }
    if latches != Default::default() {
        b"house-tracking-infantry-latches-v1".hash(hasher);
        latches.hash(hasher);
    }
    entity.native_unique_id().hash(hasher);
    if let Some(manager) = entity.slave_manager() {
        b"slave-manager-v209".hash(hasher);
        manager.hash(hasher);
    }
    if entity.seldom.slave.owner().is_some() || !entity.seldom.slave.cargo().is_empty() {
        b"slave-v209".hash(hasher);
        entity.seldom.slave.owner().hash(hasher);
        entity.seldom.slave.cargo().len().hash(hasher);
        for bale in entity.seldom.slave.cargo() {
            bale.tiberium_type.0.hash(hasher);
            (bale.resource_type as u8).hash(hasher);
            bale.value.hash(hasher);
        }
    }
    entity.air_spatial_bucket().hash(hasher);
    entity.air_spatial_enter_order().hash(hasher);

    if entity.air_tracker_cell() != (0, 0) {
        b"foot-air-tracker-cell-v289".hash(hasher);
        entity.air_tracker_cell().hash(hasher);
    }
    if entity.air_slot_cell() != (0, 0) {
        b"foot-air-slot-cell-v289".hash(hasher);
        entity.air_slot_cell().hash(hasher);
    }

    entity.lifecycle.object_alive().hash(hasher);
    entity.lifecycle.in_limbo().hash(hasher);
    entity.lifecycle.cell_marked().hash(hasher);
    entity.death.is_dying().hash(hasher);
    entity
        .seldom
        .removal_facts
        .dirty_rect_eligible()
        .hash(hasher);
    entity.seldom.kill_record.is_recorded().hash(hasher);

    entity.in_playfield().hash(hasher);
    entity.move_sound.is_active().hash(hasher);
    entity.crash.is_crashing().hash(hasher);
    entity.crash.seen().hash(hasher);
    if !entity.sinking.is_default() {
        b"techno-sinking-v1".hash(hasher);
        entity.sinking.hash(hasher);
    }
    entity.is_mission_only().hash(hasher);
    if entity.seldom.on_carryall.get() {
        b"foot-on-carryall-v1".hash(hasher);
    }
    entity.move_sound.countdown().hash(hasher);
    entity.position.rx().hash(hasher);
    entity.position.ry().hash(hasher);
    entity.position.z().hash(hasher);

    if let Some(exact_z_leptons) = entity.position.exact_z_leptons() {
        b"exact-object-z-leptons-v1".hash(hasher);
        exact_z_leptons.hash(hasher);
    }
    entity.position.sub_x().hash(hasher);
    entity.position.sub_y().hash(hasher);

    entity.body_facing.hash(hasher);

    if !entity.barrel_elevation_is_constructed() {
        b"barrel-elevation-v1".hash(hasher);
        entity.barrel_elevation().hash(hasher);
    }
    entity.body_frame_counter.get().hash(hasher);
    if entity.unit_firing_counter.get() != -1 {
        b"unit-firing-counter-v1".hash(hasher);
        entity.unit_firing_counter.hash(hasher);
    }
    if entity.unit_death_counter.running() {
        b"unit-death-counter-v1".hash(hasher);
        entity.unit_death_counter.hash(hasher);
    }
    if !entity.building.tesla_charge.is_default() {
        b"building-tesla-charge-v1".hash(hasher);
        entity.building.tesla_charge.hash(hasher);
    }
    if entity.seldom.tesla_charger.is_active() {
        b"foot-tesla-charger-v1".hash(hasher);
    }

    if entity.building_art.wall_tower_variant() != -1 {
        b"building-wall-tower-variant-v1".hash(hasher);
        entity.building_art.wall_tower_variant().hash(hasher);
    }
    if entity.building_art.damage_state_active() {
        b"building-damage-state-v1".hash(hasher);
    }
    if entity.building_art.actually_placed()
        || entity.building_art.anim_slots().iter().any(Option::is_some)
        || (entity.building_art.anim_effect_replay().iter().any(|v| *v))
    {
        b"building-anim-slots-v1".hash(hasher);
        entity.building_art.actually_placed().hash(hasher);
        entity.building_art.anim_slots().hash(hasher);
        entity.building_art.anim_effect_replay().hash(hasher);
    }
    if *entity.building_art.storage() != Default::default() {
        b"building-storage-v1".hash(hasher);
        entity.building_art.storage().hash(hasher);
    }
    if entity.building.building_last_operational.is_operational() {
        b"building-operational-v1".hash(hasher);
    }
    if !entity.building_art.stuff_enabled() {
        b"building-stuff-disabled-v1".hash(hasher);
    }
    if entity.category() == crate::map::entities::EntityCategory::Structure
        && !entity.building_online()
    {
        b"building-online-latch-off-v1".hash(hasher);
    }
    if entity.building.building_online.ares_toggled_off() {
        b"ares-building-toggled-off-v1".hash(hasher);
    }
    if entity.building_art.free_units_done() {
        b"ares-building-free-units-done-v1".hash(hasher);
    }
    if entity.building.building_has_engineer.is_set() {
        b"building-has-engineer-v1".hash(hasher);
    }

    if entity.category() == crate::map::entities::EntityCategory::Structure
        && entity.building_loss_index() != 0
    {
        b"building-loss-index-v1".hash(hasher);
        entity.building_loss_index().hash(hasher);
    }
    if !entity.unit_delivery_provides_base_space() {
        b"unit-delivery-no-base-v1".hash(hasher);
    }
    if entity.ares_chronoshifting() {
        b"ares-building-chronoshift-v1".hash(hasher);
    }
    if let Some(origin) = entity.ares_super_weapon() {
        b"hunter-seeker-source-v1".hash(hasher);
        origin.hash(hasher);
    }
    if let Some(target) = entity.ares_super_target() {
        b"ares-super-target-v1".hash(hasher);
        target.hash(hasher);
    }
    if let Some(pod) = entity.ares_drop_pod() {
        b"ares-drop-pod-v1".hash(hasher);
        pod.hash(hasher);
    }
    if let Some(alt) = entity.ares_alt_occupation() {
        b"ares-alt-occupation-v1".hash(hasher);
        alt.hash(hasher);
    }

    if entity.building.building_powered_center.is_counted() {
        b"building-powered-center-v1".hash(hasher);
    }
    if entity.deactivated.is_offline() {
        b"techno-deactivated-v1".hash(hasher);
    }
    entity.hash_emp_state(hasher);
    if let Some(source) = entity.seldom.ares.powered_by {
        b"ares-powered-by-v1".hash(hasher);
        source.hash(hasher);
    }
    if !entity.seldom.ares.radar_jam.is_default() {
        b"ares-radar-jam-v1".hash(hasher);
        entity.seldom.ares.radar_jam.hash(hasher);
    }
    if !entity.seldom.ares.sensor_array_counter.is_zero() {
        b"ares-sensor-array-counter-v1".hash(hasher);
        entity.seldom.ares.sensor_array_counter.hash(hasher);
    }
    if !entity.seldom.ares.ares_dock_reload_timers.is_empty() {
        b"ares-dock-reload-timers-v1".hash(hasher);
        entity.seldom.ares.ares_dock_reload_timers.hash(hasher);
    }
    if !entity.seldom.ares.ares_firestorm_wall.is_zero() {
        b"ares-firestorm-wall-frame-v1".hash(hasher);
        entity.seldom.ares.ares_firestorm_wall.hash(hasher);
    }
    if entity.seldom.ares.sonar_timer != crate::sim::timer::CdTimer::default() {
        b"ares-sonar-timer-v1".hash(hasher);
        entity.seldom.ares.sonar_timer.hash(hasher);
    }
    if entity.seldom.ares.ares_disable_weapons != crate::sim::timer::CdTimer::default() {
        b"ares-disable-weapons-timer-v1".hash(hasher);
        entity.seldom.ares.ares_disable_weapons.hash(hasher);
    }
    if entity.seldom.ares.ares_self_heal_combat != crate::sim::timer::CdTimer::default() {
        b"ares-self-heal-combat-timer-v1".hash(hasher);
        entity.seldom.ares.ares_self_heal_combat.hash(hasher);
    }
    entity.hash_attach_effects(hasher);
    #[cfg(feature = "phobos")]
    entity.hash_phobos_attach_effects(hasher);

    if entity.category() != crate::map::entities::EntityCategory::Infantry
        && let Some(animation) = entity.animation.as_ref()
    {
        b"entity-animation-v1".hash(hasher);
        animation.sequence().hash(hasher);
        animation.frame_index().hash(hasher);
        animation.elapsed_frames().hash(hasher);
        animation.finished().hash(hasher);
    }
    entity.owner().hash(hasher);
    if let Some(country) = entity.original_factory_country() {
        b"ares-original-factory-country-v1".hash(hasher);
        country.hash(hasher);
    }
    if entity.ares_wave_weapon_slot() != 0 {
        b"ares-wave-weapon-slot-v1".hash(hasher);
        entity.ares_wave_weapon_slot().hash(hasher);
    }

    if entity.initial_owner() != entity.owner() {
        b"techno-initial-owner-v1".hash(hasher);
        entity.initial_owner().hash(hasher);
    }
    entity.health.current().hash(hasher);
    entity.estimated_health.get().hash(hasher);
    entity.type_ref().hash(hasher);
    (entity.category() as u8).hash(hasher);

    let foundation = entity.seldom.type_facts.foundation();
    match foundation {
        crate::rules::foundation::Foundation::Stock(_) => foundation.name().hash(hasher),
        _ => foundation.hash(hasher),
    }
    entity
        .seldom
        .type_facts
        .building_hidden_occupancy()
        .hash(hasher);
    entity
        .seldom
        .type_facts
        .base_reservation_spacing()
        .hash(hasher);
    if entity.seldom.type_facts.build_const_eligible() {
        b"naval-build-const-entity-v1".hash(hasher);
        entity.seldom.type_facts.build_const_eligible().hash(hasher);
    }
    entity.seldom.type_facts.base_plan_type_index().hash(hasher);
    entity.seldom.type_facts.base_plan_is_defense().hash(hasher);
    entity
        .seldom
        .type_facts
        .base_plan_has_undeploy_target()
        .hash(hasher);

    entity.veterancy.rank().hash(hasher);
    entity.veterancy.raw().bits().hash(hasher);
    entity.veterancy.rank_cache().hash(hasher);

    entity
        .seldom
        .crate_multipliers
        .crate_armor()
        .bits()
        .hash(hasher);
    if entity.armor_multiplier() != entity.seldom.crate_multipliers.crate_armor() {
        b"attached-armor-v1".hash(hasher);
        entity.armor_multiplier().bits().hash(hasher);
    }

    if entity.seldom.crate_multipliers.crate_firepower()
        != crate::util::native_x87::NativeF64Bits::ONE
    {
        b"firepower-mult-v1".hash(hasher);
        entity
            .seldom
            .crate_multipliers
            .crate_firepower()
            .bits()
            .hash(hasher);
    }
    if entity.firepower_multiplier() != entity.seldom.crate_multipliers.crate_firepower() {
        b"attached-firepower-v1".hash(hasher);
        entity.firepower_multiplier().bits().hash(hasher);
    }
    entity.berserk.hash(hasher);
    entity
        .seldom
        .ai_sell_repair
        .was_attacked_by_enemy()
        .hash(hasher);
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        entity.seldom.ai_sell_repair.ai_sellable().hash(hasher);
    }
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        entity.building.repairing.is_on().hash(hasher);
        entity.seldom.ai_sell_repair.ai_repairable().hash(hasher);
    }
    let ai_placement_timer = entity.building.ai_placement_timer.timer();
    if ai_placement_timer != crate::sim::timer::CdTimer::default() {
        b"ai-placement-timer-v1".hash(hasher);
        ai_placement_timer.hash(hasher);
    }
    b"base-defense-response-v1".hash(hasher);
    entity.seldom.base_defense_response.hash(hasher);
    entity.mover_facts.regular_crusher().hash(hasher);
    entity.mover_facts.drive_accelerates().hash(hasher);
    entity.damage_fires.is_active().hash(hasher);
    entity.damage_fires.anim_ids().hash(hasher);
    entity.seldom.sight.range().hash(hasher);
    entity.seldom.sight_refresh_timers.hash(hasher);
    if entity.building.gap_generator != crate::sim::world::GapGeneratorRuntime::default() {
        b"gap-operational-v144".hash(hasher);
        entity.building.gap_generator.hash(hasher);
    }

    {

        let path = entity.navigation.path_runtime();
        path.movement_timer().hash(hasher);
        path.blocked_timer().hash(hasher);
        path.path_blocked().hash(hasher);
        path.retries_left().hash(hasher);
        if path.scold_latch_raw() != 0 {
            0x68a_u32.hash(hasher);
            path.scold_latch_raw().hash(hasher);
        }
    }

    let coefficient = entity.navigation.path_threat_coefficient();
    if coefficient.bits() != 0 {
        0x530_u32.hash(hasher);
        coefficient.hash(hasher);
    }

    if let Some(value) = entity.cached_spatial_threat() {
        b"techno-spatial-threat-v1".hash(hasher);
        value.hash(hasher);
    }
    entity.navigation.neighbor_state().hash(hasher);
    entity.navigation.path_replay().hash(hasher);
    entity.navigation.nav_com_aux().hash(hasher);
    entity.navigation.nav_com().hash(hasher);
    entity.navigation.suspended_nav_com().hash(hasher);
    entity.navigation.nav_queue().hash(hasher);

    if !entity.navigation.nav_list().is_empty() || entity.navigation.nav_list_loops() {
        0x5ac_u32.hash(hasher);
        entity.navigation.nav_list().hash(hasher);
        entity.navigation.nav_list_loops().hash(hasher);
    }
    entity.navigation.pending_destination_setter().hash(hasher);

    entity.foot_speed.native_applied_fraction().hash(hasher);
    if entity.foot_speed.crush_slowdown() {
        0x6b5_u32.hash(hasher);
        true.hash(hasher);
    }
    if entity.flight_attitude != Default::default() {
        0x2e8_u32.hash(hasher);
        entity.flight_attitude.hash(hasher);
    }
    entity.foot_speed.crate_multiplier().hash(hasher);
    entity.foot_occupation_enabled().hash(hasher);
    entity.lift.swap_active().hash(hasher);

    if entity.lift.may_end() {
        0x6ae_u32.hash(hasher);
    }
    if let Some(target) = entity.lift.target() {
        0x2ac_u32.hash(hasher);
        target.hash(hasher);
    }
    if let Some(source) = entity.lift.source() {
        0x2b0_u32.hash(hasher);
        source.hash(hasher);
    }
    if entity.seldom.drop_credit.being_manipulated() {
        0x427_u32.hash(hasher);
    }
    if let Some(firer) = entity.seldom.drop_credit.manipulated_by() {
        0x428_u32.hash(hasher);
        firer.hash(hasher);
    }
    if let Some(house) = entity.seldom.drop_credit.warped_by_house() {
        0x42c_u32.hash(hasher);
        house.hash(hasher);
    }

    if entity.seldom.setter_force_reassign.is_raised() {
        0x1f8_u32.hash(hasher);
    }

    if entity.chrono_warp_delay() != 0 {
        0x284_u32.hash(hasher);
        entity.chrono_warp_delay().hash(hasher);
    }

    if entity.seldom.limpets.is_attached() {
        b"ts-limpets-v1".hash(hasher);
        entity.seldom.limpets.hash(hasher);
    }

    if let Some(ref loco) = entity.locomotor {
        1u8.hash(hasher);
        hash_locomotor(loco, hasher);

    } else {
        0u8.hash(hasher);
    }

    entity.on_bridge().hash(hasher);
    entity
        .seldom
        .runtime_bridge_transition
        .pending_mismatch()
        .hash(hasher);
    entity
        .building
        .building_light
        .spotlight_capable()
        .hash(hasher);
    entity.building.building_light.light().hash(hasher);
    entity.low_bridge_tube_state.hash(hasher);
    entity.stealth_ability.granted().hash(hasher);

    if entity.cloak_attached() {
        b"ares-attached-stealth-v1".hash(hasher);
    }
    if let Some(cloak) = entity.cloak() {
        1u8.hash(hasher);
        cloak.state().hash(hasher);
        cloak.depth().hash(hasher);
        cloak.step_delta().hash(hasher);
        cloak.step_timer().timer().start_frame().hash(hasher);
        cloak.step_timer().speed().hash(hasher);
        cloak.step_timer().timer().duration().hash(hasher);
        cloak.recloak_delay().start_frame().hash(hasher);
        cloak.recloak_delay().duration().hash(hasher);
        cloak.building_stage().hash(hasher);
    } else {
        0u8.hash(hasher);
    }
    if let Some(disguise) = entity.seldom.disguise.as_ref() {
        1u8.hash(hasher);
        disguise.hash_state(hasher);
    } else {
        0u8.hash(hasher);
    }

    if let Some(ref inv) = entity.invulnerability {
        1u8.hash(hasher);
        inv.hash_state(hasher);
    } else {
        0u8.hash(hasher);
    }

    if let Some(target) = entity.attack_target.target() {
        1u8.hash(hasher);

        target.hash(hasher);
    } else {
        0u8.hash(hasher);
    }
    entity.seldom.rearm_timer.start_frame().hash(hasher);
    entity.seldom.rearm_timer.duration().hash(hasher);
    entity.seldom.weapon_burst.hash(hasher);
    entity.building.pending_building_fire.pending().hash(hasher);
    if entity.building.prism_support_count.count() != 0 {
        b"prism-support-count-v1".hash(hasher);
        entity.building.prism_support_count.count().hash(hasher);
    }
    entity.seldom.ares.ares_prism.hash_state(hasher);

    entity.current_weapon_number().hash(hasher);

    entity.seldom.radio_contacts.hash_fold(hasher);

    match entity.seldom.tether.partner() {
        Some(sid) => {
            1u8.hash(hasher);
            sid.hash(hasher);
        }
        None => 0u8.hash(hasher),
    }

    entity.hash_capture_infantry_type(hasher);
    match entity.building.pending_c4_detonation.pending() {
        Some(pending) => {
            true.hash(hasher);
            pending.timer().remaining(frame as i32).hash(hasher);
            pending.source_entity_id().hash(hasher);
        }
        None => false.hash(hasher),
    }
    entity.seldom.ares.display_production_to.hash_state(hasher);
    entity.seldom.idle_wander.hash_state(hasher);
    entity.seldom.ares.ares_raid.hash_state(hasher);
    entity
        .seldom
        .ares
        .ares_initial_payload
        .hash_state(entity.category(), hasher);
    entity.bunker.occupant().hash(hasher);

    entity.bunker.link().hash(hasher);
    entity.building.bunker_runtime.hash(hasher);
    if let Some(gate) = entity.building.building_gate {
        1u8.hash(hasher);
        gate.hash_state(hasher);
    } else {
        0u8.hash(hasher);
    }

    entity.hash_door_state(hasher);

    if entity.seldom.mcv_deploy_pending.is_pending() {
        0x4d435644u32.hash(hasher);
        entity.seldom.mcv_deploy_pending.is_pending().hash(hasher);
    }
    entity.hash_deploy_attachment(hasher);
    entity.hash_behind_anim(hasher);

    if let Some(infantry) = entity.infantry {
        1u8.hash(hasher);

        if infantry.is_psycho() {
            0x36D8_u32.hash(hasher);
        }
        infantry.fear_level().hash(hasher);
        infantry.is_prone().hash(hasher);

        infantry.idle_action_timer().hash(hasher);

        if infantry.cell_entry_blocked() {
            0x36DC_u32.hash(hasher);
        }

        let web_end = entity.web_end();
        if web_end != 0 {
            0x5745_4253_u32.hash(hasher);
            web_end.hash(hasher);
        }
    } else {
        0u8.hash(hasher);
    }

    if let Some(miner) = entity.miner() {
        1u8.hash(hasher);

        (miner.kind() as u8).hash(hasher);
        (miner.cargo().len() as u16).hash(hasher);
        for bale in miner.cargo() {
            bale.tiberium_type.0.hash(hasher);
            (bale.resource_type as u8).hash(hasher);
            bale.value.hash(hasher);
        }
        let retired_dock_fold = false;
        if retired_dock_fold {

            None::<u64>.hash(hasher);
        }

        miner.reserved_refinery().hash(hasher);
        let native_ore_field = true;
        if !native_ore_field {

            None::<(u16, u16)>.hash(hasher);
            crate::sim::mission::MissionTimer::default().hash(hasher);
        }
        if native_ore_field {

            miner.unload_active().hash(hasher);
            miner.harvesting().hash(hasher);
        }
        if retired_dock_fold {

            false.hash(hasher);
            0_isize.hash(hasher);
            None::<crate::sim::movement::FacingClass>.hash(hasher);
        }
    } else {
        0u8.hash(hasher);
    }

    let role = entity.passenger_role();
    match role.cargo() {
        Some(cargo) => {
            1u8.hash(hasher);
            cargo.capacity().hash(hasher);
            (cargo.passengers().len() as u32).hash(hasher);
            for &pid in cargo.passengers() {
                pid.hash(hasher);
            }
            debug_assert_eq!(cargo.passenger_sizes().len(), cargo.passengers().len());
            for &passenger_size in cargo.passenger_sizes() {
                passenger_size.to_bits().hash(hasher);
            }
            cargo.total_size().hash(hasher);

            if let Some(link) = role.carrier_link() {
                3u8.hash(hasher);
                link.transport_id().hash(hasher);
                link.open_topped().hash(hasher);

                if role.transporter() == Some(link.transport_id()) {
                    4u8.hash(hasher);
                }
            }

            if entity.seldom.transport_unload_keep_count.count() != 0 {
                entity
                    .seldom
                    .transport_unload_keep_count
                    .count()
                    .hash(hasher);
            }
        }
        None => {
            if let Some(link) = role.carrier_link() {
                3u8.hash(hasher);
                link.transport_id().hash(hasher);

                if link.open_topped() {
                    1u8.hash(hasher);
                }
                if role.transporter() == Some(link.transport_id()) {
                    4u8.hash(hasher);
                }
            } else {
                0u8.hash(hasher);
            }
        }
    }

    if let Some(transporter) = role.transporter()
        && role.carrier_link().map(|link| link.transport_id()) != Some(transporter)
    {
        5u8.hash(hasher);
        transporter.hash(hasher);
    }

    let occupants = role.occupants();
    if entity.category() == crate::map::entities::EntityCategory::Structure
        && (!occupants.is_empty() || occupants.fire_index() != 0)
    {
        b"building-occupants-694-69c".hash(hasher);
        occupants.count().hash(hasher);
        occupants.ids().hash(hasher);
        occupants.fire_index().hash(hasher);
    }

    entity.seldom.airstrike.hash_state(hasher);
    entity.airstrike_tint.hash_state(hasher);
    if entity.seldom.type_facts.spawned_non_missile_aircraft() {
        b"spawned-non-missile-aircraft".hash(hasher);
    }
    if let Some(manager) = entity.spawn_manager() {
        1u8.hash(hasher);
        manager.hash(hasher);
    }
    if let Some(owner_id) = entity.seldom.spawn_owner_id.owner() {
        2u8.hash(hasher);
        owner_id.hash(hasher);
    }

    if let Some(manager) = entity.capture_manager() {
        3u8.hash(hasher);
        manager.hash(hasher);
    }
    if entity.seldom.mind_control != crate::sim::capture_manager::MindControlLink::default() {

        0x2c0_u32.hash(hasher);
        entity.seldom.mind_control.hash(hasher);
    }

    let previous_warp_out = entity.temporal.chain_head().is_some()
        || entity.ares_chronoshifting()
        || entity.chrono_warp().is_some_and(|warp| warp.is_departing());
    if entity.is_warped_out() != previous_warp_out {
        0x270_u32.hash(hasher);
        entity.is_warped_out().hash(hasher);
    }

    if entity.temporal != crate::sim::temporal::TemporalState::default() {
        0x274_u32.hash(hasher);
        entity.temporal.hash(hasher);
    }

    if let Some(bomb) = entity.bomb() {
        0x38_u32.hash(hasher);
        bomb.hash(hasher);
    }

    if entity.gattling != crate::sim::combat::gattling::GattlingState::default() {
        0x140_u32.hash(hasher);
        entity.gattling.hash(hasher);
    }

    if !entity.turret_rotate_latch.is_armed() {
        b"turret-rotate-latch-v1".hash(hasher);
    }

    0u8.hash(hasher);

    if let Some(barrel) = entity.barrel_facing.as_ref() {
        1u8.hash(hasher);
        barrel.hash(hasher);
    } else {
        0u8.hash(hasher);
    }

    if let Some(ref r) = entity.rocking {
        1u8.hash(hasher);
        r.native_bits().hash(hasher);
    } else {
        0u8.hash(hasher);
    }

    hash_mission_com(&entity.mission, owed_visits, hasher);
    hash_mission_leaf(&entity.mission_leaf, hasher);
    if let Some(post) = entity.seldom.patrol_post.cell() {
        b"foot-patrol-post-v1".hash(hasher);
        post.hash(hasher);
    }
    entity.seldom.removal_facts.occupier().hash(hasher);
    entity.passive_scan.timer().hash(hasher);

    entity.passive_scan.last_scan_frame().hash(hasher);
    entity.passive_scan.acquired().hash(hasher);
    entity.hash_distributed_fire(hasher);

    if entity.foot_retarget_after_stop() {
        0x004D_9920_u32.hash(hasher);
        true.hash(hasher);
    }
    match entity.seldom.suspended_attack_target.target() {
        Some(target) => {
            1u8.hash(hasher);
            target.hash(hasher);
        }
        None => 0u8.hash(hasher),
    }
    if let Some(anim) = entity.parachute_animation() {
        b"parachute-animation-v1".hash(hasher);
        anim.hash(hasher);
    }

    if entity.is_falling_down()
        || entity.fall_rate() != 0
        || entity.is_parachuted()
        || entity.was_dropped_as_bomb()
    {
        1u8.hash(hasher);
        entity.is_falling_down().hash(hasher);
        entity.fall_rate().hash(hasher);
        entity.is_parachuted().hash(hasher);
        entity.was_dropped_as_bomb().hash(hasher);
    } else {
        0u8.hash(hasher);
    }

    entity
        .seldom
        .spark_particle_system
        .system()
        .unwrap_or(0)
        .hash(hasher);

    entity.seldom.damage_smoke_system_id.system().hash(hasher);

    if let Some(system) = entity.seldom.railgun_particle_system.system() {
        system.hash(hasher);
    }

    if let Some(system) = entity.seldom.fire_particle_system.system() {
        (0x304_u16, system).hash(hasher);
    }

    if let Some(system) = entity.building.natural_particle_system.system() {
        (0x30C_u16, system).hash(hasher);
    }
    if let Some(system) = entity.building.destroy_smoke_particle_system.system() {
        (0x320_u16, system).hash(hasher);
    }
}

#[deny(unused_variables)]
fn hash_locomotor(
    loco: &crate::sim::movement::locomotor::LocomotorState,
    hasher: &mut impl Hasher,
) {
    let crate::sim::movement::locomotor::LocomotorHashFields {
        kind,
        powered,
        piggyback,
        runtime_payload,
        layer,
        balloon_hover,
        speed_type,
        movement_zone,
    } = loco.hash_fields();

    (kind as u8).hash(hasher);
    powered.hash(hasher);
    (layer as u8).hash(hasher);
    balloon_hover.hash(hasher);
    speed_type.hash(hasher);
    movement_zone.hash(hasher);
    hash_locomotor_payload(runtime_payload, hasher);
    match piggyback {
        Some(stashed) => {
            1u8.hash(hasher);
            hash_locomotor(stashed, hasher);
        }
        None => 0u8.hash(hasher),
    }
}

fn hash_locomotor_payload(
    payload: &crate::sim::movement::locomotion::piggyback::LocomotorRuntimePayload,
    hasher: &mut impl Hasher,
) {
    use crate::sim::movement::locomotion::piggyback::LocomotorRuntimePayload;
    match payload {
        LocomotorRuntimePayload::Drive(state) => {
            0u8.hash(hasher);
            hash_slope_transition_state(state.slope(), hasher);
            state.retained().hash(hasher);
        }
        LocomotorRuntimePayload::Walk(state) => {
            1u8.hash(hasher);
            state.hash(hasher);
        }
        LocomotorRuntimePayload::Teleport(state) => {
            2u8.hash(hasher);
            state.hash(hasher);
        }
        LocomotorRuntimePayload::Rocket(state) => {
            4u8.hash(hasher);
            state.hash(hasher);
        }
        LocomotorRuntimePayload::Hover(state) => {
            6u8.hash(hasher);
            state.hash(hasher);
        }
        LocomotorRuntimePayload::Ship(state) => {
            8u8.hash(hasher);
            hash_slope_transition_state(state.slope(), hasher);
            state.retained().hash(hasher);
        }
        LocomotorRuntimePayload::Fly(state) => {
            9u8.hash(hasher);
            let (target_height, taking_off, landing) = state.height_hash_fields();
            target_height.hash(hasher);
            taking_off.hash(hasher);
            landing.hash(hasher);
            state.destination().hash(hasher);
            state.cruise_mode().hash(hasher);
            state.moving().hash(hasher);
            state.landing_effect_latched().hash(hasher);
            state.airport_bound().hash(hasher);
            state.fall_counter().hash(hasher);
            state.target_speed().bits().hash(hasher);
            state.current_speed().bits().hash(hasher);

            if let Some(rate) = state.spin() {
                rate.hash(hasher);
            }
        }
        LocomotorRuntimePayload::Jumpjet(state) => {
            10u8.hash(hasher);
            state.hash(hasher);
        }
        LocomotorRuntimePayload::Tunnel(state) => {
            11u8.hash(hasher);
            state.hash(hasher);
        }
    }
}

fn hash_slope_transition_state(
    state: &crate::sim::movement::slope_transition::SlopeTransitionState,
    hasher: &mut impl Hasher,
) {

    let (previous_slope, current_slope, start_frame, transition_total) = state.hash_fields();
    previous_slope.hash(hasher);
    current_slope.hash(hasher);
    start_frame.hash(hasher);
    transition_total.hash(hasher);
}
