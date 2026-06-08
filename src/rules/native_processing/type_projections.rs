use super::ProcessedRulesLayers;
use super::{
    AnimTypeReferences, AresExplicitFactory, AresFactoryOwners, ProcessedType, RulesTypeFamily,
    TechnoTypeReferences, UrbanTypeKind, VoxelAnimTypeReferences, WeaponSlots, WeaponState,
};
use crate::rules::aircraft_trailer::AircraftTrailer;
use crate::rules::ares_armor::AresWarheadVerses;
use crate::rules::armor::ArmorId;
use crate::rules::gunner_turrets::GunnerTurrets;
use crate::rules::ini_parser::IniSection;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_image::ObjectImageState;
use crate::rules::object_type::InfantryArt;
use crate::rules::object_type::InfantryInfiltration;
use crate::rules::object_type::InfantryPips;
use crate::rules::object_type::ObjectCategory;
use crate::rules::projectile_type::ProjectileArtState;
use crate::rules::rules_type_references::RulesTypeReferences;
use crate::rules::superweapon_type::AresSuperWeaponMetadata;
use crate::rules::superweapon_type::AresSuperWeaponPresentation;
#[cfg(feature = "phobos")]
use crate::rules::superweapon_type::PhobosSuperWeaponAvailability;
use crate::rules::superweapon_type::SuperWeaponBuildingRequirements;
use crate::rules::superweapon_type::UnitDeliveryRules;
use crate::util::native_x87::NativeF64Bits;

impl ProcessedRulesLayers {

    pub(crate) fn techno_type_states(&self) -> impl Iterator<Item = (ObjectCategory, &str, i32)> {
        self.native_type_construction_trace
            .registry_state()
            .techno_type_states()
    }

    pub(crate) fn anim_type_art_read_states(&self) -> impl Iterator<Item = (&str, bool)> {
        self.native_type_construction_trace
            .registry_state()
            .anim_type_art_read_states()
    }

    pub(crate) fn anim_type_image_states(&self) -> impl Iterator<Item = (&str, &ObjectImageState)> {
        self.member_states(RulesTypeFamily::Animation, |member| &member.object_image)
    }

    pub(crate) fn projectile_art_states(
        &self,
    ) -> impl Iterator<Item = (&str, &ProjectileArtState, &ObjectImageState)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Projectile)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    &member.projectile_art,
                    &member.object_image,
                )
            })
    }

    pub(crate) fn secret_lab_states(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::secret_lab::SecretLabRules)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), &member.secret_lab))
    }

    pub(crate) fn secret_lab_choices(&self) -> &[Vec<String>; 3] {
        &self.general_type_lists().secret_lab_choices
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn building_foundation_states(&self) -> impl Iterator<Item = (&str, u8)> {
        self.building_foundation_geometries()
            .map(|(name, foundation)| (name, foundation.selector()))
    }

    pub(crate) fn building_foundation_geometries(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::foundation::Foundation)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    &member.building_foundation,
                )
            })
    }

    pub(crate) fn building_spotlight_flags(&self) -> impl Iterator<Item = (&str, bool)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.building_has_spotlight,
                )
            })
    }

    pub(crate) fn building_light_states(
        &self,
    ) -> impl Iterator<Item = (&str, crate::rules::building_light::BuildingLightRules)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), member.building_light))
    }

    pub(crate) fn building_upgrade_states(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::building_upgrade::BuildingUpgradeRules)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), &member.building_upgrade))
    }

    pub(crate) fn building_extra_power_states(
        &self,
    ) -> impl Iterator<Item = (&str, crate::rules::building_extra_power::BuildingExtraPower)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.building_extra_power,
                )
            })
    }

    pub(crate) fn building_target_coord_offsets(&self) -> impl Iterator<Item = (&str, [i32; 3])> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.building_target_coord_offset,
                )
            })
    }

    pub(crate) fn building_half_damage_smoke_locations(
        &self,
    ) -> impl Iterator<Item = (&str, [i32; 3], [i32; 3])> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.building_half_damage_smoke_location1,
                    member.building_half_damage_smoke_location2,
                )
            })
    }

    pub(crate) fn unit_shp_read_states(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::shp_vehicle_sequence::UnitShpReadState)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Vehicle)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), &member.unit_shp))
    }

    pub(crate) fn unit_speed_type_states(&self) -> impl Iterator<Item = (&str, SpeedType)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Vehicle)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), member.unit_speed_type))
    }

    pub(crate) fn gunner_turret_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, &GunnerTurrets)> {
        let families = &self
            .native_type_construction_trace
            .registry_state()
            .families;
        [
            RulesTypeFamily::Building,
            RulesTypeFamily::Aircraft,
            RulesTypeFamily::Vehicle,
            RulesTypeFamily::Infantry,
        ]
        .into_iter()
        .flat_map(move |family| {
            let category = family.object_category().expect("TechnoType family");
            families
                .get(&family)
                .into_iter()
                .flatten()
                .map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        &member.gunner_turrets,
                    )
                })
        })
    }

    pub(crate) fn gattling_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            bool,
            &crate::rules::gattling_type::GattlingStages,
        ),
    > {
        let families = &self
            .native_type_construction_trace
            .registry_state()
            .families;
        [
            RulesTypeFamily::Building,
            RulesTypeFamily::Aircraft,
            RulesTypeFamily::Vehicle,
            RulesTypeFamily::Infantry,
        ]
        .into_iter()
        .flat_map(move |family| {
            let category = family.object_category().expect("TechnoType family");
            families
                .get(&family)
                .into_iter()
                .flatten()
                .map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        member.is_gattling,
                        &member.gattling_stages,
                    )
                })
        })
    }

    pub(crate) fn infantry_pip_states(&self) -> impl Iterator<Item = (&str, InfantryPips)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Infantry)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), member.infantry_pips))
    }

    pub(crate) fn infantry_civilian_states(&self) -> impl Iterator<Item = (&str, bool)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Infantry)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), member.infantry_civilian))
    }

    pub(crate) fn infantry_damage_spark_states(&self) -> impl Iterator<Item = (&str, bool)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Infantry)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.infantry_damage_sparks,
                )
            })
    }

    pub(crate) fn infantry_art_states(&self) -> impl Iterator<Item = (&str, InfantryArt)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Infantry)
            .into_iter()
            .flatten()
            .map(|member| (member.native_stored_id.as_str(), member.infantry_art))
    }

    pub(crate) fn infantry_sequence_banks(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::infantry_sequence::InfantrySequenceBank)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Infantry)
            .into_iter()
            .flatten()
            .filter_map(|member| {
                Some((
                    member.native_stored_id.as_str(),
                    member.infantry_sequence_bank.as_ref()?,
                ))
            })
    }

    pub(crate) fn infantry_infiltration_states(
        &self,
    ) -> impl Iterator<Item = (&str, InfantryInfiltration)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Infantry)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.infantry_infiltration,
                )
            })
    }

    pub(crate) fn recoil_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, crate::rules::recoil::RecoilConfig)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members
                    .iter()
                    .map(move |member| (category, member.native_stored_id.as_str(), member.recoil))
            })
    }

    pub(crate) fn airstrike_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::airstrike::AirstrikeSettings,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        &member.airstrike,
                    )
                })
            })
    }

    pub(crate) fn radial_fire_segments_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, i32)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        member.radial_fire_segments,
                    )
                })
            })
    }

    pub(crate) fn lepton_mind_control_offset_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, i32)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        member.lepton_mind_control_offset,
                    )
                })
            })
    }

    pub(crate) fn weapon_slot_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, &WeaponSlots)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        &member.weapon_slots,
                    )
                })
            })
    }

    pub(crate) fn techno_ares_insignia_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::insignia_type::AresInsignia,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        &member.ares_insignia,
                    )
                })
            })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn techno_insignia_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::insignia_type::PhobosInsignia,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        &member.phobos_insignia,
                    )
                })
            })
    }

    pub(crate) fn particle_type_projections(
        &self,
    ) -> impl Iterator<Item = crate::rules::particle_type::ParticleType> {
        use crate::rules::particle_type::{ParticleType, ParticleTypeId};
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Particle)
            .into_iter()
            .flatten()
            .map(|member| {
                ParticleType::from_read_state(
                    &member.native_stored_id,
                    &member.body,
                    &member.particle_read,
                    member
                        .particle_next
                        .map(|index| ParticleTypeId(index as u32)),
                    member.particle_warhead.clone(),
                )
            })
    }

    pub(crate) fn particle_system_type_projections(
        &self,
    ) -> impl Iterator<Item = crate::rules::particle_system_type::ParticleSystemType> {
        use crate::rules::{
            particle_system_type::ParticleSystemType, particle_type::ParticleTypeId,
        };
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::ParticleSystem)
            .into_iter()
            .flatten()
            .map(|member| {
                ParticleSystemType::from_read_state(
                    &member.native_stored_id,
                    &member.body,
                    member.particle_system_behavior,
                    member.holds_what.map(|index| ParticleTypeId(index as u32)),
                )
            })
    }

    pub(crate) fn weapon_states(&self) -> impl Iterator<Item = WeaponState<'_>> {
        let families = &self
            .native_type_construction_trace
            .registry_state()
            .families;
        families
            .get(&RulesTypeFamily::Weapon)
            .into_iter()
            .flatten()
            .map(move |member| {
                let name = |family: RulesTypeFamily, index: usize| {
                    families[&family][index].native_stored_id.as_str()
                };
                WeaponState {
                    id: member.native_stored_id.as_str(),
                    damage: member.weapon.damage,
                    speed: member.weapon.speed,
                    range_leptons: member.weapon.range_leptons,
                    projectile: member
                        .weapon
                        .projectile
                        .map(|index| name(RulesTypeFamily::Projectile, index)),
                    warhead: member
                        .weapon
                        .warhead
                        .map(|index| name(RulesTypeFamily::Warhead, index)),
                    anim: &member.weapon.anim,
                    assault_anim: member.weapon.assault_anim.as_deref(),
                    occupant_anim: member.weapon.occupant_anim.as_deref(),
                    open_topped_anim: member.weapon.open_topped_anim.as_deref(),
                    attached_particle_system: member.weapon.attached_particle_system.as_deref(),
                    ares_bolt_particle_system: &member.weapon.ares_bolt_particle_system,
                    ares_ivan_bomb_warhead: &member.weapon.ares_ivan_bomb_warhead,
                    ares_abductor_anim: member.weapon.ares_abductor_anim.as_deref(),
                    ares_cursors: member.weapon.ares_cursors,
                }
            })
    }

    pub(crate) fn voxel_model_plan(&self) -> &super::voxel_model_plan::VoxelModelPlan {
        &self.native_registry_state().model_plan
    }

    pub(crate) fn voxel_anim_type_projections(
        &self,
    ) -> impl Iterator<Item = crate::rules::voxel_anim_type::VoxelAnimType> {
        self.native_registry_state()
            .families
            .get(&RulesTypeFamily::VoxelAnimation)
            .into_iter()
            .flatten()
            .map(|member| {
                let mut kind = if member.voxel_anim_read {
                    crate::rules::voxel_anim_type::VoxelAnimType::from_ini_section(
                        &member.native_stored_id,
                        &member.body,
                    )
                } else {
                    crate::rules::voxel_anim_type::VoxelAnimType::with_defaults(
                        &member.native_stored_id,
                    )
                };
                kind.image = member.object_image.image().to_owned();
                [
                    kind.share_body_data,
                    kind.share_turret_data,
                    kind.share_barrel_data,
                ] = member.voxel_anim_share_flags;
                [kind.min_angular_velocity, kind.max_angular_velocity] =
                    member.voxel_anim_angular_velocities;
                kind.model_slots = member.object_image.model_slots.clone();
                kind
            })
    }

    pub(crate) fn techno_reference_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &TechnoTypeReferences,
            &ObjectImageState,
            Option<&str>,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        &member.techno_references,
                        &member.object_image,
                        member.object_crush_sound.as_deref(),
                    )
                })
            })
    }

    pub(crate) fn aircraft_trailer_states(&self) -> impl Iterator<Item = (&str, &AircraftTrailer)> {
        self.member_states(RulesTypeFamily::Aircraft, |member| &member.aircraft_trailer)
    }

    pub(crate) fn techno_type_read_section(
        &self,
        category: ObjectCategory,
        index: i32,
    ) -> Option<&IniSection> {
        self.native_registry_state()
            .families
            .get(&RulesTypeFamily::from_object_category(category))?
            .get(usize::try_from(index).ok()?)
            .map(|member| &member.body)
    }

    pub(crate) fn factory_owner_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, &AresFactoryOwners)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().filter_map(move |member| {
                    member
                        .factory_owners
                        .as_ref()
                        .map(|state| (category, member.native_stored_id.as_str(), state))
                })
            })
    }

    pub(crate) fn explicit_factory_states(
        &self,
    ) -> impl Iterator<Item = (&str, &AresExplicitFactory)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .filter_map(|member| {
                member
                    .explicit_factory
                    .as_ref()
                    .map(|state| (member.native_stored_id.as_str(), state))
            })
    }

    pub(crate) fn voxel_shadow_states(&self) -> impl Iterator<Item = (ObjectCategory, &str, i32)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        member.voxel_shadow_index,
                    )
                })
            })
    }

    pub(crate) fn super_weapon_reference_states(
        &self,
    ) -> impl Iterator<Item = (&str, (Option<&str>, Option<&str>))> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            (
                member.super_weapon_weapon.as_deref(),
                member.super_weapon_aux_building.as_deref(),
            )
        })
    }

    pub(crate) fn super_weapon_building_requirements(
        &self,
    ) -> impl Iterator<Item = (&str, Option<&SuperWeaponBuildingRequirements>)> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            member.super_weapon_building_requirements.as_ref()
        })
    }

    pub(crate) fn super_weapon_availability_states(
        &self,
    ) -> impl Iterator<Item = (&str, AresSuperWeaponMetadata)> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            AresSuperWeaponMetadata::project(
                &member.super_weapon_availability,
                member.super_weapon_aux_building.as_deref(),
                member.super_weapon_building_requirements.as_ref(),
                &member.super_weapon_charge,
                &member.super_weapon_influence,
                member.super_weapon_targeting,
                &member.super_weapon_launch,
            )
        })
    }

    pub(crate) fn super_weapon_presentation_states(
        &self,
    ) -> impl Iterator<Item = (&str, &AresSuperWeaponPresentation)> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            &member.super_weapon_presentation
        })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn phobos_super_weapon_availability_states(
        &self,
    ) -> impl Iterator<Item = (&str, PhobosSuperWeaponAvailability)> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            member.super_weapon_phobos_availability.clone()
        })
    }

    pub(crate) fn additional_super_weapon_states(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.member_states(RulesTypeFamily::Building, |member| {
            member.additional_super_weapons.as_slice()
        })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn ore_gathering_states(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::object_type::PhobosOreGathering)> {
        self.member_states(RulesTypeFamily::Vehicle, |member| &member.ore_gathering)
    }

    pub(crate) fn generic_super_weapon_warhead_states(
        &self,
    ) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            member.generic_super_weapon_warhead.as_deref()
        })
    }

    pub(crate) fn hunter_seeker_states(
        &self,
    ) -> impl Iterator<
        Item = (
            &str,
            Option<&crate::rules::hunter_seeker::HunterSeekerSettings>,
        ),
    > {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            member.hunter_seeker.as_ref()
        })
    }

    pub(crate) fn unit_delivery_states(
        &self,
    ) -> impl Iterator<Item = (&str, Option<&UnitDeliveryRules>)> {
        self.member_states(RulesTypeFamily::SuperWeapon, |member| {
            member.unit_delivery.as_ref()
        })
    }

    pub(crate) fn voxel_anim_reference_states(
        &self,
    ) -> impl Iterator<Item = (&str, &VoxelAnimTypeReferences, i32)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::VoxelAnimation)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    &member.voxel_anim_references,
                    member.voxel_anim_damage,
                )
            })
    }

    pub(crate) fn anim_type_reference_states(
        &self,
    ) -> impl Iterator<Item = (&str, &AnimTypeReferences)> {
        self.member_states(RulesTypeFamily::Animation, |member| &member.anim_references)
    }

    pub(crate) fn projectile_weapon_states(
        &self,
    ) -> impl Iterator<Item = (&str, (Option<&str>, Option<&str>))> {
        self.member_states(RulesTypeFamily::Projectile, |member| {
            (
                member.airburst_weapon.as_deref(),
                member.shrapnel_weapon.as_deref(),
            )
        })
    }

    pub(super) fn member_states<'a, T>(
        &'a self,
        family: RulesTypeFamily,
        state: impl Fn(&'a ProcessedType) -> T + 'a,
    ) -> impl Iterator<Item = (&'a str, T)> + 'a {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&family)
            .into_iter()
            .flatten()
            .map(move |member| (member.native_stored_id.as_str(), state(member)))
    }

    pub(crate) fn ammo_crate_damage(&self) -> i32 {
        self.native_type_construction_trace
            .registry_state()
            .rules_ammo_crate_damage
    }

    pub(crate) fn tiberium_explosion_damage(&self) -> i32 {
        self.native_type_construction_trace
            .registry_state()
            .rules_tiberium_explosion_damage
    }

    pub(crate) fn tiberium_read_states(
        &self,
    ) -> impl Iterator<
        Item = (
            &str,
            &IniSection,
            i32,
            &[String],
            crate::rules::tiberium_type::TiberiumImageState,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .tiberiums
            .iter()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    &member.body,
                    member.tiberium_color_scheme,
                    member.tiberium_debris.as_slice(),
                    member.tiberium_image,
                )
            })
    }

    pub(crate) fn tiberium_ext_states(
        &self,
    ) -> impl Iterator<Item = &crate::rules::ares_tiberium::TiberiumExtRules> {
        self.native_type_construction_trace
            .registry_state()
            .tiberiums
            .iter()
            .map(|member| &member.tiberium_ext)
    }

    pub(crate) fn combat_damage_death_weapon(&self) -> Option<&str> {
        self.native_type_construction_trace
            .registry_state()
            .rules_death_weapon
            .as_deref()
    }

    pub(crate) fn rules_type_references(&self) -> &RulesTypeReferences {
        &self
            .native_type_construction_trace
            .registry_state()
            .rules_type_references
    }

    pub fn neutral_tech_buildings(&self) -> &[String] {
        self.rules_type_references().list("NeutralTechBuildings")
    }

    pub(crate) fn registers_urban_type(&self, kind: UrbanTypeKind, name: &str) -> bool {
        let family = match kind {
            UrbanTypeKind::Building => RulesTypeFamily::Building,
            UrbanTypeKind::Infantry => RulesTypeFamily::Infantry,
            UrbanTypeKind::Vehicle => RulesTypeFamily::Vehicle,
        };
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&family)
            .is_some_and(|members| {
                members
                    .iter()
                    .any(|member| member.native_stored_id.eq_ignore_ascii_case(name))
            })
    }

    pub(crate) fn warhead_read_states(
        &self,
    ) -> impl Iterator<
        Item = (
            &str,
            bool,
            bool,
            bool,
            &[String],
            &[String],
            &[NativeF64Bits; 11],
            Option<&AresWarheadVerses>,
            Option<crate::rules::warhead_type::WarheadWeb>,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Warhead)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    &*member.native_stored_id,
                    member.warhead_anim.conventional,
                    member.warhead_anim.em_effect,
                    member.warhead_anim.sparky,
                    member.warhead_anim.anim_list.as_slice(),
                    member.warhead_anim.debris_types.as_slice(),
                    &member.warhead_verses,
                    member.ares_verses.as_ref(),
                    member.warhead_anim.web,
                )
            })
    }

    pub(crate) fn warhead_particle_states(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Warhead)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.warhead_particle.as_deref(),
                )
            })
    }

    pub(crate) fn ares_spotlight_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            bool,
            crate::rules::ares_spotlight::SpotlightTypeRules,
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        member.building_has_spotlight,
                        member.spotlight,
                    )
                })
            })
    }

    pub(crate) fn selection_group_states(
        &self,
    ) -> impl Iterator<Item = (ObjectCategory, &str, &str)> {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                member.selection_group.as_str(),
            )
        })
    }

    pub(crate) fn driver_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_driver::DriverTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.driver,
            )
        })
    }

    pub(crate) fn bounty_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_bounty::BountyTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.bounty,
            )
        })
    }

    pub(crate) fn cloak_power_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_cloak_power::CloakPowerTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.cloak_power,
            )
        })
    }

    pub(crate) fn crew_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_crew::CrewTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.crew,
            )
        })
    }

    pub(crate) fn techno_combat_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_techno_type::AresTechnoTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.techno_combat,
            )
        })
    }

    pub(crate) fn veterancy_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_veterancy::VeterancyTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.veterancy,
            )
        })
    }

    pub(crate) fn production_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::ares_production::ProductionTypeRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.production,
            )
        })
    }

    pub(crate) fn academy_states(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::rules::ares_veterancy::AcademyTypeRules)> {
        self.member_states(RulesTypeFamily::Building, |member| &member.academy)
    }

    pub(crate) fn infiltration_states(
        &self,
    ) -> impl Iterator<
        Item = (
            &str,
            &crate::rules::ares_infiltration::InfiltrationTypeRules,
        ),
    > {
        self.member_states(RulesTypeFamily::Building, |member| &member.infiltration)
    }

    pub(crate) fn building_type_ext_states(
        &self,
    ) -> impl Iterator<
        Item = (
            &str,
            &crate::rules::ares_building_type::BuildingTypeExtRules,
        ),
    > {
        self.member_states(RulesTypeFamily::Building, |member| {
            &member.building_type_ext
        })
    }

    pub(crate) fn ares_techno_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            Option<&crate::rules::ares_emp::EmpTypeRules>,
            Option<&crate::rules::ares_abilities::PromotionAbilities>,
            Option<&crate::rules::ares_warhead::AttachEffectRules>,
            bool,
            Option<i32>,
            Option<bool>,
            [NativeF64Bits; 2],
        ),
    > {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter_map(|(family, members)| {
                family.object_category().map(|category| (category, members))
            })
            .flat_map(|(category, members)| {
                members.iter().map(move |member| {
                    (
                        category,
                        member.native_stored_id.as_str(),
                        member.emp_type.as_ref(),

                        member.promotion_abilities.as_ref(),
                        member.self_attach_effect.as_ref(),
                        member.cloak_allowed,
                        member.turret_rot_override,
                        member.aircraft_crashable,
                        member.curtain_modifiers,
                    )
                })
            })
    }

    pub(crate) fn super_weapon_techno_states(
        &self,
    ) -> impl Iterator<
        Item = (
            ObjectCategory,
            &str,
            &crate::rules::superweapon_influence::TechnoSuperWeaponRules,
        ),
    > {
        let registry = self.native_type_construction_trace.registry_state();
        registry.techno_type_order.iter().map(|&(family, index)| {
            let member = &registry.families[&family][index];
            (
                family.object_category().expect("TechnoType category"),
                member.native_stored_id.as_str(),
                &member.super_weapon_techno,
            )
        })
    }

    pub(crate) fn ares_warhead_states(
        &self,
    ) -> impl Iterator<Item = (&str, Option<&crate::rules::ares_warhead::AresWarheadRules>)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .get(&RulesTypeFamily::Warhead)
            .into_iter()
            .flatten()
            .map(|member| {
                (
                    member.native_stored_id.as_str(),
                    member.ares_warhead.as_ref(),
                )
            })
    }

    pub(crate) fn object_armor_states(
        &self,
    ) -> impl Iterator<Item = (Option<ObjectCategory>, &str, ArmorId)> {
        self.native_type_construction_trace
            .registry_state()
            .families
            .iter()
            .filter(|(family, _)| {
                family.object_category().is_some() || **family == RulesTypeFamily::Terrain
            })
            .flat_map(|(&family, members)| {
                members.iter().map(move |member| {
                    (
                        family.object_category(),
                        member.native_stored_id.as_str(),
                        member.armor_id,
                    )
                })
            })
    }
}
