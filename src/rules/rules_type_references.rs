use std::collections::BTreeMap;

use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::{AnimRef, RuleSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct RulesTypeReferences {

    pointers: BTreeMap<String, String>,

    lists: BTreeMap<String, Vec<String>>,
}

impl RulesTypeReferences {

    pub(crate) fn read_pointer(&mut self, key: &str, resolved: Option<Option<String>>) {
        let Some(resolved) = resolved else {
            return;
        };
        if !kept_pointer(key) {
            return;
        }
        match resolved {
            Some(id) => {
                self.pointers.insert(key.to_owned(), id);
            }
            None => {
                self.pointers.remove(key);
            }
        }
    }

    pub(crate) fn read_list(&mut self, key: &str, resolved: Option<Vec<String>>) {
        if let Some(list) = resolved
            && LISTS.iter().any(|&(kept, _)| kept == key)
        {
            self.lists.insert(key.to_owned(), list);
        }
    }

    pub(crate) fn pointer(&self, key: &str) -> Option<&str> {
        self.pointers.get(key).map(String::as_str)
    }

    pub(crate) fn list(&self, key: &str) -> &[String] {
        self.lists.get(key).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn apply_to(&self, rules: &mut RuleSet) {
        for &(key, publish) in POINTERS
            .iter()
            .chain(&DEFAULT_PARTICLE_SYSTEMS)
            .chain(ares_pointers())
            .chain(NPATCH_POINTERS)
        {
            publish(rules, self.pointers.get(key).map_or("", String::as_str));
        }
        for &(key, publish) in LISTS {
            publish(rules, self.list(key));
        }
    }
}

type PublishPointer = fn(&mut RuleSet, &str);

type PublishList = fn(&mut RuleSet, &[String]);

fn named(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_owned())
}

fn ares_pointers() -> &'static [(&'static str, PublishPointer)] {
    if crate::rules::ares_switch::ares_way() {
        ARES_POINTERS
    } else {
        &[]
    }
}

fn kept_pointer(key: &str) -> bool {
    POINTERS
        .iter()
        .chain(&DEFAULT_PARTICLE_SYSTEMS)
        .chain(ares_pointers())
        .chain(NPATCH_POINTERS)
        .any(|&(kept, _)| kept == key)
}

const POINTERS: &[(&str, PublishPointer)] = &[

    ("EMPulseSparkles", |rules, id| {
        rules.bind_emp_sparkles(named(id))
    }),

    ("FlameDamage", |rules, id| {
        rules.combat_damage.bind_flame_damage(named(id));
    }),
    ("FlameDamage2", |rules, id| {
        rules.combat_damage.bind_flame_damage2(named(id));
    }),
    ("C4Warhead", |rules, id| {
        rules.bridge_warheads.c4_name = id.to_owned();
    }),
    ("CrushWarhead", |rules, id| {
        rules.bridge_warheads.crush_name = id.to_owned();
    }),
    ("IvanWarhead", |rules, id| {
        rules.combat_damage.ivan_warhead = named(id);
    }),
    ("DrainAnimationType", |rules, id| {
        rules.combat_damage.drain_animation_type = named(id);
    }),
    ("ControlledAnimationType", |rules, id| {
        rules.mind_control.controlled_anim = named(id);
    }),
    ("PermaControlledAnimationType", |rules, id| {
        rules.mind_control.perma_controlled_anim = named(id);
    }),

    ("RadSiteWarhead", |rules, id| {
        rules.radiation.site_warhead = id.to_owned();
    }),

    ("MutateWarhead", |rules, id| {
        rules.general.mutate_warhead = id.to_owned();
    }),
    ("MutateExplosionWarhead", |rules, id| {
        rules.general.mutate_explosion_warhead = id.to_owned();
    }),

    ("EMPulseWarhead", |rules, id| {
        rules.general.empulse_warhead = named(id);
    }),

    ("OreTwinkle", |rules, id| {
        rules.general.ore_twinkle = named(id);
    }),

    ("BarrelExplode", |rules, id| {
        rules.general.barrel_explode = named(id);
    }),
    ("BarrelParticle", |rules, id| {
        rules.general.barrel_particle = named(id);
    }),
    ("NukeTakeOff", |rules, id| {
        rules.general.nuke_take_off = id.to_owned();
    }),
    ("Wake", |rules, id| rules.general.wake = anim(id)),

    ("DominatorWarhead", |rules, id| {
        rules.general.dominator_warhead = id.to_owned();
    }),
    ("DominatorFirstAnim", |rules, id| {
        rules.general.dominator_first_anim = id.to_owned();
    }),
    ("DominatorSecondAnim", |rules, id| {
        rules.general.dominator_second_anim = id.to_owned();
    }),
    ("ChronoPlacement", |rules, id| {
        rules.general.chrono_placement_anim = id.to_owned();
    }),
    ("ChronoBlast", |rules, id| {
        rules.general.chrono_blast_anim = id.to_owned();
    }),
    ("ChronoBlastDest", |rules, id| {
        rules.general.chrono_blast_dest_anim = id.to_owned();
    }),

    ("Dig", |rules, id| rules.general.dig_anim = named(id)),

    ("WebbedInfantry", |rules, id| {
        rules.general.webbed_infantry = named(id);
    }),

    ("WarpIn", |rules, id| rules.general.warp_in = anim(id)),
    ("WarpOut", |rules, id| rules.general.warp_out = anim(id)),
    ("WarpAway", |rules, id| rules.general.warp_away = anim(id)),
    ("ChronoSparkle1", |rules, id| {
        rules.general.chrono_sparkle1 = anim(id);
    }),
    ("IronCurtainInvokeAnim", |rules, id| {
        rules.general.iron_curtain_invoke_anim = id.to_owned();
    }),
    ("ForceShieldInvokeAnim", |rules, id| {
        rules.general.force_shield_invoke_anim = id.to_owned();
    }),

    ("InfantryExplode", |rules, id| {
        rules.general.infantry_death_anims[3] = named(id);
    }),
    ("FlamingInfantry", |rules, id| {
        rules.general.infantry_death_anims[4] = named(id);
    }),
    ("InfantryHeadPop", |rules, id| {
        rules.general.infantry_death_anims[6] = named(id);
    }),
    ("InfantryNuked", |rules, id| {
        rules.general.infantry_death_anims[7] = named(id);
    }),
    ("InfantryVirus", |rules, id| {
        rules.general.infantry_death_anims[8] = named(id);
    }),
    ("InfantryMutate", |rules, id| {
        rules.general.infantry_death_anims[9] = named(id);
    }),
    ("InfantryBrute", |rules, id| {
        rules.general.infantry_death_anims[10] = named(id);
    }),

    ("MoveFlash", |rules, id| rules.general.move_flash = anim(id)),
    ("Parachute", |rules, id| {
        rules.general.parachute_shp = named(id).map(|id| id.to_ascii_uppercase());
    }),

    ("Engineer", |rules, id| {
        rules.general.engineer_infantry = named(id);
    }),
    ("Technician", |rules, id| {
        rules.general.technician = named(id);
    }),
    ("AlliedCrew", |rules, id| {
        rules.general.allied_crew = named(id);
    }),
    ("SovietCrew", |rules, id| {
        rules.general.soviet_crew = named(id);
    }),
    ("ThirdCrew", |rules, id| {
        rules.general.third_crew = named(id);
    }),
];

const ARES_POINTERS: &[(&str, PublishPointer)] = &[

    ("LargeVisceroid", |rules, id| {
        rules.general.large_visceroid = named(id);
    }),

    ("SmallVisceroid", |rules, id| {
        rules.general.small_visceroid = named(id);
    }),
];

const NPATCH_POINTERS: &[(&str, PublishPointer)] = &[

    ("VehicleParachute", |rules, id| {
        rules.general.vehicle_parachute = named(id).map(|id| id.to_ascii_uppercase());
    }),
];

pub(crate) const DEFAULT_PARTICLE_SYSTEMS: [(&str, PublishPointer); 9] = [
    ("DefaultLargeGreySmokeSystem", |rules, id| {
        rules.combat_damage.default_large_grey_smoke_system = named(id);
    }),
    ("DefaultSmallGreySmokeSystem", |rules, id| {
        rules.combat_damage.default_small_grey_smoke_system = named(id);
    }),
    ("DefaultSparkSystem", |rules, id| {
        rules.combat_damage.default_spark_system = named(id);
    }),
    ("DefaultLargeRedSmokeSystem", |rules, id| {
        rules.combat_damage.default_large_red_smoke_system = named(id);
    }),
    ("DefaultSmallRedSmokeSystem", |rules, id| {
        rules.combat_damage.default_small_red_smoke_system = named(id);
    }),
    ("DefaultDebrisSmokeSystem", |rules, id| {
        rules.combat_damage.default_debris_smoke_system = named(id);
    }),
    ("DefaultFireStreamSystem", |rules, id| {
        rules.combat_damage.default_fire_stream_system = named(id);
    }),
    ("DefaultTestParticleSystem", |rules, id| {
        rules.combat_damage.default_test_particle_system = named(id);
    }),
    ("DefaultRepairParticleSystem", |rules, id| {
        rules.combat_damage.default_repair_particle_system = named(id);
    }),
];

const LISTS: &[(&str, PublishList)] = &[

    ("OnFire", |rules, ids| {
        rules.general.on_fire = ids.to_vec();
    }),

    ("BarrelDebris", |rules, ids| {
        rules.general.barrel_debris = ids.to_vec();
    }),

    ("RepairBay", |rules, ids| {
        rules.repair_bay_types = ids.to_vec()
    }),

    ("DamageFireTypes", |rules, ids| {
        rules.general.damage_fire_types = ids
            .iter()
            .map(|id| AnimRef {
                name: id.to_ascii_uppercase(),
            })
            .collect();
    }),
    ("DeadBodies", |rules, ids| {
        rules.general.dead_bodies = ids.to_vec();
    }),

    ("Shipyard", |rules, ids| rules.shipyard_types = ids.to_vec()),
    ("BaseUnit", |rules, ids| {
        rules.general.base_unit_types = ids.iter().map(|id| id.to_ascii_uppercase()).collect();
    }),
    ("HarvesterUnit", |rules, ids| {
        rules.harvester_unit_types = rules.ids_with_objects(ids, ObjectCategory::Vehicle);
    }),
    ("PadAircraft", |rules, ids| {
        rules.general.pad_aircraft_types = ids.iter().map(|id| id.to_ascii_uppercase()).collect();
    }),

    ("BuildConst", |rules, ids| rules.set_build_const_types(ids)),
    ("BuildPower", |rules, ids| {
        rules.build_power_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("BuildRefinery", |rules, ids| {
        rules.build_refinery_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("BuildBarracks", |rules, ids| {
        rules.build_barracks_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("BuildTech", |rules, ids| {
        rules.build_tech_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("BuildWeapons", |rules, ids| {
        rules.build_weapons_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("AlliedBaseDefenses", |rules, ids| {
        rules.allied_base_defense_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("SovietBaseDefenses", |rules, ids| {
        rules.soviet_base_defense_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("ThirdBaseDefenses", |rules, ids| {
        rules.third_base_defense_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("BuildRadar", |rules, ids| {
        rules.build_radar_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("ConcreteWalls", |rules, ids| {
        rules.concrete_wall_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),

    ("NSGates", |rules, ids| {
        rules.ns_gate_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),
    ("EWGates", |rules, ids| {
        rules.ew_gate_types = rules.ids_with_objects(ids, ObjectCategory::Building);
    }),

    ("NeutralTechBuildings", |_, _| {}),
];

fn anim(id: &str) -> AnimRef {
    AnimRef {
        name: id.to_owned(),
    }
}
