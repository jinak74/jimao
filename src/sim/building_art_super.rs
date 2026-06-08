use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::anim_class::AnimStore;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::world::Simulation;
use crate::util::native_x87::{NativeF32Bits, X87Chop53, X87Ordering};

const SUPER_ANIM: u8 = 14;
const SUPER_ANIM_OPENING: u8 = 15;
const SUPER_ANIM_OPEN: u8 = 16;
const SUPER_ANIM_CLOSING: u8 = 17;

const FRAMES_TO_MINUTES: NativeF32Bits = NativeF32Bits::from_bits(0x3A91_A2B4);

const CHARGED_ANIM_TIME_LIMIT: f32 = 990.0;

fn near_charged(remaining: i32, charged_anim_time: f32) -> bool {
    let minutes = X87Chop53::mul(
        X87Chop53::load_i32(remaining),
        X87Chop53::load_f32(FRAMES_TO_MINUTES).expect("finite native constant"),
    );
    if charged_anim_time.is_nan() {

        return true;
    }
    let Ok(limit) = X87Chop53::load_f32(NativeF32Bits::from_bits(charged_anim_time.to_bits()))
    else {

        return false;
    };
    X87Chop53::compare(minutes, limit) != X87Ordering::Greater
}

fn opens_charged(remaining: i32) -> bool {
    (remaining / 15).wrapping_mul(60) <= 4
}

fn super_weapon_index(object: &ObjectType, rules: &RuleSet) -> Option<i32> {
    object
        .super_weapon
        .as_deref()
        .and_then(|name| rules.super_weapon_index(name))
        .map(|index| index as i32)
}

fn own_charge_remaining(
    interner: &StringInterner,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    entity: &crate::sim::game_entity::GameEntity,
    object: &ObjectType,
) -> Option<i32> {
    if !object.super_weapon_per_building {
        return None;
    }
    let id = interner.get(object.super_weapon.as_deref()?)?;
    let instance = super_weapons.get(&entity.owner())?.get(&id)?;
    instance.building_charge_remaining(entity.stable_id(), binary_frame as i32)
}

impl Simulation {

    pub(crate) fn open_super_weapon_anims(
        &mut self,
        id: u64,
        damaged: bool,
        garrisoned: bool,
        rules: &RuleSet,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let remaining = if rules.ares_form() {

            let selected = crate::sim::superweapon::first_available_building_super(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.super_weapons,
                rules,
                entity,
            )
            .map(|instance| {
                let frame = self.session.binary_frame() as i32;

                instance
                    .building_charge_remaining(id, frame)
                    .unwrap_or_else(|| instance.charge_remaining(frame))
            });
            if let Some(remaining) = selected {
                vec![remaining]
            } else {
                let primary = self
                    .object_type(entity.type_ref(), rules)
                    .and_then(|object| super_weapon_index(object, rules))
                    .is_some();
                if primary {
                    set_building_anim_slot(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.building_upgrade_art_names,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.fog,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.expiry_listeners,
                        &mut self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.overlay_grid,
                        &mut self.smudge_grid,
                        &mut self.dirty_cells,
                        &self.power_states,
                        &mut self.alpha_shapes,
                        id,
                        SUPER_ANIM,
                        damaged,
                        garrisoned,
                        0,
                        rules,
                    );
                }
                return;
            }
        } else {
            let owner = entity.owner();
            let Some(object) = self.object_type(entity.type_ref(), rules) else {
                return;
            };
            let Some(index) = super_weapon_index(object, rules) else {
                return;
            };
            match own_charge_remaining(
                &self.interner,
                &self.super_weapons,
                self.session.binary_frame(),
                entity,
                object,
            ) {
                Some(remaining) => vec![remaining],
                None => crate::sim::superweapon::supers_of_kind_remaining(
                    &self.interner,
                    &self.super_weapons,
                    self.session.binary_frame(),
                    rules,
                    owner,
                    index,
                ),
            }
        };
        for remaining in remaining {
            let slot = if opens_charged(remaining) {
                SUPER_ANIM_OPEN
            } else {
                SUPER_ANIM
            };
            set_building_anim_slot(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                slot,
                damaged,
                garrisoned,
                0,
                rules,
            );
        }
    }

    pub(crate) fn update_super_weapon_anims(&mut self, id: u64, rules: &RuleSet) {
        use crate::sim::mission::MissionType;
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let ares = rules.ares_form();
        let owner = entity.owner();
        let health = entity.health;
        if matches!(
            entity.mission.current().known(),
            Some(MissionType::Construction | MissionType::Selling)
        ) {
            return;
        }
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };

        let index = super_weapon_index(object, rules);
        if !ares && index.is_none() {
            return;
        }
        let charged_anim_time = object.charged_anim_time;
        if charged_anim_time > CHARGED_ANIM_TIME_LIMIT {
            return;
        }
        let strength = object.strength;
        let remaining = if ares {

            let Some(instance) = crate::sim::superweapon::first_available_building_super(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.super_weapons,
                rules,
                entity,
            ) else {
                return;
            };
            let frame = self.session.binary_frame() as i32;
            vec![
                object
                    .super_weapon_per_building
                    .then(|| instance.building_charge_remaining(id, frame))
                    .flatten()
                    .unwrap_or_else(|| instance.charge_remaining(frame)),
            ]
        } else {
            let Some(index) = index else {
                return;
            };
            match own_charge_remaining(
                &self.interner,
                &self.super_weapons,
                self.session.binary_frame(),
                entity,
                object,
            ) {
                Some(remaining) => vec![remaining],
                None => crate::sim::superweapon::supers_of_kind_remaining(
                    &self.interner,
                    &self.super_weapons,
                    self.session.binary_frame(),
                    rules,
                    owner,
                    index,
                ),
            }
        };
        for remaining in remaining {
            let (occupied, replacement) = if near_charged(remaining, charged_anim_time) {
                (SUPER_ANIM, SUPER_ANIM_OPENING)
            } else {
                (SUPER_ANIM_OPEN, SUPER_ANIM_CLOSING)
            };
            let present = self.substrate.entities.get(id).is_some_and(|entity| {
                entity.building_art.anim_slots[usize::from(occupied)].is_some()
            });
            if !present {
                continue;
            }
            clear_building_anim_slot(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.fog,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                id,
                occupied,
            );
            let damaged =
                super::requested_damage_state(health, strength, rules.general.condition_yellow);
            set_building_anim_slot(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                replacement,
                damaged,
                false,
                0,
                rules,
            );
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {

    use super::*;
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::superweapon::SuperWeaponInstance;
    use serde_json::Value;
    use std::collections::BTreeMap;

    const SLOT_KEYS: [(u8, &str); 4] = [
        (SUPER_ANIM, "SuperAnim"),
        (SUPER_ANIM_OPENING, "SuperAnimTwo"),
        (SUPER_ANIM_OPEN, "SuperAnimThree"),
        (SUPER_ANIM_CLOSING, "SuperAnimFour"),
    ];
    const VARIANTS: [&str; 3] = ["", "Damaged", "Garrisoned"];

    fn int(value: &Value) -> i32 {
        i32::try_from(value.as_i64().unwrap()).unwrap()
    }

    fn world(row: &Value, charged_anim_time: Option<f32>) -> (Simulation, RuleSet, u64) {
        let supers = row["supers"].as_array().unwrap();
        let names: BTreeMap<&str, &str> = row["names"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, name)| (key.as_str(), name.as_str().unwrap()))
            .collect();
        let mut text = String::from(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=SUPERB\n[SuperWeaponTypes]\n",
        );
        for index in 0..supers.len() {
            text += &format!("{index}=SW{index}\n");
        }
        for (index, row_super) in supers.iter().enumerate() {
            let kind = match int(&row_super[0]) {
                0 => "MultiMissile",
                2 => "LightningStorm",
                other => panic!("Type={other}"),
            };
            text += &format!("[SW{index}]\nType={kind}\n");
        }
        text += &format!("[SUPERB]\nStrength={}\n", int(&row["strength"]));
        if int(&row["kind"]) >= 0 {
            text += &format!("SuperWeapon=SW{}\n", int(&row["kind"]));
        }
        if let Some(minutes) = charged_anim_time {

            text += &format!("ChargedAnimTime={}\n", f64::from(minutes));
        }
        text += "[Animations]\n";
        for (index, name) in names.values().enumerate() {
            text += &format!("{index}={name}\n");
        }
        let mut art = String::from("[SUPERB]\nFoundation=1x1\n");
        for (slot, key) in SLOT_KEYS {
            for (variant, suffix) in VARIANTS.iter().enumerate() {
                if let Some(name) = names.get(format!("{slot}/{variant}").as_str()) {
                    art += &format!("{key}{suffix}={name}\n");
                }
            }
        }
        for name in names.values() {
            art += &format!("[{name}]\n");
        }
        let art = IniFile::from_str(&art);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(&text),
            &art,
        )
        .unwrap();

        let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
        for config in &mut registry.get_mut("SUPERB").unwrap().building_anims {
            let slot = config.native_slot;
            if !names.contains_key(format!("{slot}/1").as_str()) {
                config.damaged_variant = None;
            }
            if !names.contains_key(format!("{slot}/2").as_str()) {
                config.garrisoned_variant = None;
            }
        }
        rules.install_art_data(registry);
        if let Some(minutes) = charged_anim_time {
            assert_eq!(
                rules.object("SUPERB").unwrap().charged_anim_time.to_bits(),
                minutes.to_bits()
            );
        }
        let mut sim = Simulation::with_seed(9);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, true, 0, 10));
        *sim.resolved_terrain = Some(test_grid(16, 16, test_flat_cell));
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let id = sim
            .spawn_object_at_height("SUPERB", "Russians", 5, 5, 0, 0, &rules)
            .unwrap();

        for slot in SUPER_ANIM..=SUPER_ANIM_CLOSING {
            crate::sim::building_art::clear_building_anim_slot(
                &mut sim.substrate,
                &mut sim.terrain_objects,
                &mut sim.fog,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                sim.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                id,
                slot,
            );
        }
        let weapons = sim
            .super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default();
        weapons.clear();
        for (index, row_super) in supers.iter().enumerate() {
            let type_id = sim.interner.intern(&format!("SW{index}"));
            let mut instance = SuperWeaponInstance::new(type_id, owner, 0);
            instance.set_is_active_for_test(true);
            instance.set_charge_start_tick_for_test(int(&row_super[1]));
            instance.set_charge_duration_for_test(int(&row_super[2]));
            sim.super_weapons
                .map_mut_for_test()
                .get_mut(&owner)
                .unwrap()
                .insert(type_id, instance);
        }
        sim.session
            .set_binary_frame_for_test(u32::try_from(int(&row["frame"])).unwrap());
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(int(&row["health"]));
        (sim, rules, id)
    }

    fn slot_names(
        entities: &EntityStore,
        anims: &AnimStore,
        interner: &StringInterner,
        id: u64,
    ) -> BTreeMap<u8, String> {
        let entity = entities.get(id).unwrap();
        (SUPER_ANIM..=SUPER_ANIM_CLOSING)
            .filter_map(|slot| {
                let anim = entity.building_art.anim_slots[usize::from(slot)]?;
                let anim = anims.get(anim)?;
                Some((slot, interner.resolve(anim.type_id()).to_string()))
            })
            .collect()
    }

    fn native_slots(mut slots: BTreeMap<u8, String>, events: &Value) -> BTreeMap<u8, String> {
        for event in events.as_array().unwrap() {
            match event[0].as_str().unwrap() {
                "delete_slot" => {
                    slots.remove(&u8::try_from(int(&event[1])).unwrap());
                }
                "play" => {
                    let slot = u8::try_from(int(&event[2])).unwrap();
                    slots.insert(slot, event[1].as_str().unwrap().to_string());
                }
                other => panic!("event {other}"),
            }
        }
        slots
    }

    #[test]
    fn frames_to_minutes_constant_is_the_retail_float() {
        assert_eq!(f32::from_bits(FRAMES_TO_MINUTES.bits()), 1.0f32 / 900.0);
    }
}
