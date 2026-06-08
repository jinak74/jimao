use super::RulesPassProcessor;
use super::{
    RulesTypeFamily, SideRegisteredTypes, ares_country_index_of_name, house_type_mask_from_indices,
    read_member, read_nullable_type_vector, read_valueable_int_vector, read_valueable_type,
    read_valueable_type_vector,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::sound_ini::EvaRegistry;
use crate::rules::sound_ini::SoundRegistry;
use crate::rules::superweapon_type::DeliveryOwner;
use crate::rules::superweapon_type::DeliveryType;

impl RulesPassProcessor {
    pub(super) fn process_house_family(&mut self, pass: &IniFile, _primary_rules: bool) {
        let ares_way = crate::rules::ares_switch::ares_way();

        let mut index = 0;
        while index < self.family_len(RulesTypeFamily::Country) {
            if let Some(raw) = self.begin_rules_member_read(RulesTypeFamily::Country, index, pass) {
                let member = &mut self
                    .families
                    .get_mut(&RulesTypeFamily::Country)
                    .expect("the live Country exists")[index];

                member.country_parent =
                    raw.read_string("ParentCountry", &member.native_stored_id, 25);
                member.country_color_scheme = raw.read_color_scheme(
                    "Color",
                    member.country_color_scheme,
                    self.colors.iter().map(|(name, _)| name.as_str()),
                );

                for (key, family) in [
                    ("VeteranInfantry", RulesTypeFamily::Infantry),
                    ("VeteranUnits", RulesTypeFamily::Vehicle),
                    ("VeteranAircraft", RulesTypeFamily::Aircraft),
                ] {
                    let resolved = if ares_way {
                        self.resolve_existing_list_from(&raw, key, family, 0x800)
                    } else {
                        self.resolve_list_from(&raw, key, family, 0x80)
                    };
                    if let Some(resolved) = resolved {
                        let veteran =
                            &mut self.family_mut(RulesTypeFamily::Country)[index].country_veterancy;
                        match family {
                            RulesTypeFamily::Infantry => veteran.infantry = resolved,
                            RulesTypeFamily::Vehicle => veteran.units = resolved,
                            RulesTypeFamily::Aircraft => veteran.aircraft = resolved,
                            _ => unreachable!("Country starting-veterancy family"),
                        }
                    }
                }
                let current = self.families[&RulesTypeFamily::Country][index].country_side_index;
                let side = self.read_side_index(&raw, "Side", current);
                if let Ok(side) = usize::try_from(side) {
                    self.change_country_side(index, side);
                }
            }

            if ares_way {
                self.process_ares_country(index, pass, _primary_rules);
            }
            index += 1;
        }
    }

    pub(super) fn process_ares_country(
        &mut self,
        index: usize,
        pass: &IniFile,
        primary_rules: bool,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let country = &self.families[&RulesTypeFamily::Country][index];
        let phase = country.country_veterancy.ares.phase;
        if !(0..=2).contains(&phase) {
            return;
        }
        let id = country.native_stored_id.clone();
        let parent = country.country_parent.clone();
        let inherit = !country.country_veterancy.ares.parent_initialized
            && !parent.is_empty()
            && !parent.eq_ignore_ascii_case(&id);
        if phase == 0 {

            let mut loading = country.country_veterancy.ares.loading.clone();
            loading.initialize_color(country.country_side_index, |name| {
                self.loading_color_index(name)
            });
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .loading = loading;
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .phase = 1;
        }

        if primary_rules && let Some(section) = pass.section(&id) {
            let current = &mut self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares;
            current.loading.read_primary(section);
            current.presentation.read_primary(section);
        }
        if inherit {
            let inherited = ares_country_index_of_name(
                &parent,
                self.families[&RulesTypeFamily::Country]
                    .iter()
                    .map(|member| member.native_stored_id.as_str()),
            )
            .map(|index| {
                self.families[&RulesTypeFamily::Country][usize::from(index.0)]
                    .country_veterancy
                    .ares
                    .clone()
            });
            if let Some(inherited) = inherited {
                let current = &mut self.family_mut(RulesTypeFamily::Country)[index]
                    .country_veterancy
                    .ares;
                current.buildings = inherited.buildings;
                current.loading = inherited.loading;
                current.presentation.inherit_from(&inherited.presentation);
                current.paradrop.inherit_from(&inherited.paradrop);
                current.power_plants = inherited.power_plants;
                current.degrades = inherited.degrades;
            }

            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .parent_initialized = true;
        }

        if let Some(resolved) = pass.section(&id).and_then(|section| {
            self.resolve_existing_list_from(
                section,
                "AI.PowerPlants",
                RulesTypeFamily::Building,
                0x800,
            )
        }) {
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .power_plants = resolved;
        }

        if let Some(section) = pass.section(&id) {
            let types = SideRegisteredTypes::collect(&self.families);
            let paradrop = &mut self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .paradrop;
            paradrop.parachute_anim = read_valueable_type(
                section,
                "Parachute.Anim",
                &paradrop.parachute_anim,
                |name| SideRegisteredTypes::find(&types.animations, name),
            );
            paradrop.aircraft =
                read_valueable_type(section, "ParaDrop.Aircraft", &paradrop.aircraft, |name| {
                    SideRegisteredTypes::find(&types.aircraft, name)
                });
            paradrop.types =
                read_valueable_type_vector(section, "ParaDrop.Types", &paradrop.types, |name| {
                    types.techno(name)
                });
            paradrop.counts = read_valueable_int_vector(section, "ParaDrop.Num", &paradrop.counts);
        }

        if let Some(section) = pass.section(&id) {
            let mut loading = self.families[&RulesTypeFamily::Country][index]
                .country_veterancy
                .ares
                .loading
                .clone();
            loading.read_color(section, |name| self.loading_color_index(name));

            let degrades = self.families[&RulesTypeFamily::Country][index]
                .country_veterancy
                .ares
                .degrades;
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .degrades = section.read_ares_nullable_bool("Degrades", degrades);
            let current = self.families[&RulesTypeFamily::Country][index]
                .country_veterancy
                .ares
                .can_be_driven;
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .can_be_driven = section.read_ares_nullable_bool("CanBeDriven", current);
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .loading = loading;
        }

        if let Some(section) = pass.section(&id) {
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .presentation
                .read_common(section);
        }
        if let Some(resolved) = pass.section(&id).and_then(|section| {
            self.resolve_existing_list_from(
                section,
                "VeteranBuildings",
                RulesTypeFamily::Building,
                0x800,
            )
        }) {
            self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares
                .buildings = resolved;
        }
        if let Some(section) = pass.section(&id) {

            let types = read_nullable_type_vector(
                section,
                "StartInMultiplayer.Types",
                self.families[&RulesTypeFamily::Country][index]
                    .country_veterancy
                    .ares
                    .start_in_multiplayer_types
                    .as_ref(),
                |name| self.find_existing_techno_type(name),
            );
            let current = &mut self.family_mut(RulesTypeFamily::Country)[index]
                .country_veterancy
                .ares;
            current.start_in_multiplayer_types = types;
            current.start_in_multiplayer_with_const = section.read_ares_bool(
                "StartInMultiplayer.WithConst",
                current.start_in_multiplayer_with_const,
            );
            current.gives_bounty = section.read_ares_bool("GivesBounty", current.gives_bounty);
        }
        self.family_mut(RulesTypeFamily::Country)[index]
            .country_veterancy
            .ares
            .phase = 2;
    }

    pub(super) fn loading_color_index(&self, name: &str) -> Option<i32> {
        self.colors
            .iter()
            .position(|(id, _)| id.eq_ignore_ascii_case(name))
            .map(|index| (index as i32).wrapping_mul(2))
    }

    fn change_country_side(&mut self, country_index: usize, side_index: usize) {
        let side = i32::try_from(side_index).expect("native Side index exceeds i32");
        let country = &mut self
            .families
            .get_mut(&RulesTypeFamily::Country)
            .expect("the live Country exists")[country_index];
        let prior = country.country_side_index;
        country.country_side_index = side;
        if prior == side {
            return;
        }
        let sides = self
            .families
            .get_mut(&RulesTypeFamily::Side)
            .expect("the new Side exists");
        if prior != -1 {
            let prior = usize::try_from(prior).expect("a bound Country Side is nonnegative");
            let members = &mut sides[prior].side_country_members;
            if country_index < members.len() {
                members.remove(country_index);
            }
        }
        sides[side_index]
            .side_country_members
            .push(i32::try_from(country_index).expect("native Country index exceeds i32"));
    }

    pub(super) fn process_super_weapon_family(
        &mut self,
        pass: &IniFile,
        _fixed_eva: &EvaRegistry,
        _fixed_sounds: &SoundRegistry,
    ) {
        let ares_way = crate::rules::ares_switch::ares_way();
        let mut index = 0;
        while index < self.family_len(RulesTypeFamily::SuperWeapon) {
            if let Some(raw) =
                self.begin_rules_member_read(RulesTypeFamily::SuperWeapon, index, pass)
            {

                let kind = ares_way
                    .then(|| {
                        crate::rules::ares_switch::ares_read(|| {
                            self.families[&RulesTypeFamily::SuperWeapon][index]
                                .body
                                .read_name("Type", 0x28)
                                .map(str::to_owned)
                        })
                    })
                    .flatten();
                if let Some(weapon) =
                    self.resolve_scalar_from(&raw, "WeaponType", RulesTypeFamily::Weapon, 0x80)
                {
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index].super_weapon_weapon =
                        weapon;
                }
                if let Some(building) =
                    self.resolve_scalar_from(&raw, "AuxBuilding", RulesTypeFamily::Building, 0x80)
                {
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_aux_building = building;
                }
                #[cfg(feature = "phobos")]
                {

                    let mut availability = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_phobos_availability
                        .clone();
                    availability
                        .set_tech_level(raw.read_int("SW.TechLevel", availability.tech_level()));
                    if let Some(aux) =
                        self.resolve_existing_techno_list_from(&raw, "SW.AuxTechnos", 0x800)
                    {
                        availability.set_aux_technos(aux);
                    }
                    if let Some(neg) =
                        self.resolve_existing_techno_list_from(&raw, "SW.NegTechnos", 0x800)
                    {
                        availability.set_neg_technos(neg);
                    }
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_phobos_availability = availability;
                }
                if ares_way {
                    let _ares = crate::rules::ares_switch::ares_reads();

                    let kind = kind.as_deref().map(|kind| {
                        if kind.eq_ignore_ascii_case("IronCurtain") {
                            "Protect"
                        } else {
                            kind
                        }
                    });
                    let initialized = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_targeting
                        .read_pass(&raw, kind);
                    let presentation = &mut self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_presentation;
                    if initialized {
                        presentation.eva.initialize_for_kind(kind, _fixed_eva);
                        presentation.texts.initialize_for_kind(kind);

                        if kind.is_some_and(|kind| kind.eq_ignore_ascii_case("Protect")) {
                            presentation.height = 5;
                        }
                        presentation.messages.initialize_for_kind(kind);

                        if kind.is_some_and(|kind| kind.eq_ignore_ascii_case("GeneticConverter")) {
                            presentation.height = 5;
                        }

                        if kind.is_some_and(|kind| kind.eq_ignore_ascii_case("ChronoSphere")) {
                            presentation.height = 5;
                            presentation.visibility =
                                crate::rules::superweapon_targeting::HouseMask::TEAM;
                        }
                    }
                    presentation.eva.read_pass(&raw, _fixed_eva);

                    let cursors =
                        &mut read_member(&mut self.families, RulesTypeFamily::SuperWeapon, index)
                            .ares_super_weapon_cursors;
                    if initialized {
                        cursors.initialize_for_kind(kind);
                    }
                    cursors.read_pass(&raw, &self.ares_mouse_cursors);
                    let animation = self.resolve_existing_type_from(
                        &raw,
                        "SW.Animation",
                        RulesTypeFamily::Animation,
                    );

                    let message_color = raw.read_ares_color_scheme_index(
                        "Message.Color",
                        self.families[&RulesTypeFamily::SuperWeapon][index]
                            .super_weapon_presentation
                            .messages
                            .color_scheme(),
                        |name| self.loading_color_index(name),
                    );
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_presentation
                        .read_pass(&raw, animation, message_color);
                    let generic_warhead =
                        kind.is_some_and(|kind| kind.eq_ignore_ascii_case("GenericWarhead"));

                    let mut availability = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_availability
                        .clone();
                    availability.read_allowance_pass(&raw);
                    let designators =
                        self.resolve_existing_techno_type_list_from(&raw, "SW.Designators");
                    if let Some(designators) = designators {
                        self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                            .super_weapon_influence
                            .designators = designators;
                    }
                    let influence = &mut self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_influence;
                    influence.any_designator =
                        raw.read_ares_bool("SW.AnyDesignator", influence.any_designator);
                    let inhibitors =
                        self.resolve_existing_techno_type_list_from(&raw, "SW.Inhibitors");
                    if let Some(inhibitors) = inhibitors {
                        self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                            .super_weapon_influence
                            .inhibitors = inhibitors;
                    }
                    let influence = &mut self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_influence;
                    influence.any_inhibitor =
                        raw.read_ares_bool("SW.AnyInhibitor", influence.any_inhibitor);
                    availability.read_house_pass(|key, prior| {
                        raw.read_list(key, 128).map_or(prior, |tokens| {
                            house_type_mask_from_indices(
                                tokens
                                    .into_iter()
                                    .map(|token| self.country_index_of_name(token)),
                            )
                        })
                    });

                    let auxiliary = self.resolve_existing_list_from(
                        &raw,
                        "SW.AuxBuildings",
                        RulesTypeFamily::Building,
                        0x800,
                    );
                    let negative = self.resolve_existing_list_from(
                        &raw,
                        "SW.NegBuildings",
                        RulesTypeFamily::Building,
                        0x800,
                    );
                    if auxiliary.is_some() || negative.is_some() {
                        let requirements = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                            .super_weapon_building_requirements
                            .get_or_insert_default();
                        if let Some(auxiliary) = auxiliary {
                            requirements.auxiliary = auxiliary;
                        }
                        if let Some(negative) = negative {
                            requirements.negative = negative;
                        }
                    }

                    if kind.is_some_and(|kind| kind.eq_ignore_ascii_case("HunterSeeker")) {
                        let unit = self.resolve_existing_type_from(
                            &raw,
                            "HunterSeeker.Type",
                            RulesTypeFamily::Vehicle,
                        );
                        let buildings = self.resolve_existing_list_from(
                            &raw,
                            "HunterSeeker.Buildings",
                            RulesTypeFamily::Building,
                            2048,
                        );
                        let settings = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                            .hunter_seeker
                            .get_or_insert_default();
                        settings.max_count = raw.read_ares_int("SW.MaxCount", settings.max_count);
                        if let Some(unit) = unit {
                            settings.unit_type = unit;
                        }
                        settings.random_only =
                            raw.read_ares_bool("HunterSeeker.RandomOnly", settings.random_only);
                        if let Some(buildings) = buildings {
                            settings.buildings = buildings;
                        }
                    }
                    availability.read_shots_pass(&raw);

                    let is = |name: &str| kind.is_some_and(|kind| kind.eq_ignore_ascii_case(name));
                    let mut reads = crate::rules::superweapon_type::AresHandlerReads::default();
                    if is("Battery") {
                        reads.battery_keep_online = self.resolve_existing_list_from(
                            &raw,
                            "Battery.KeepOnline",
                            RulesTypeFamily::Building,
                            0x800,
                        );
                        reads.battery_overpower = self.resolve_existing_list_from(
                            &raw,
                            "Battery.Overpower",
                            RulesTypeFamily::Building,
                            0x800,
                        );
                    } else if is("ChronoSphere") {

                        reads.chrono_blasts = ["Chronosphere.BlastSrc", "Chronosphere.BlastDest"]
                            .map(|key| {
                                self.resolve_existing_type_from(
                                    &raw,
                                    key,
                                    RulesTypeFamily::Animation,
                                )
                            });
                    } else if is("PsychicDominator") {

                        reads.dominator_anims = [
                            "Dominator.FirstAnim",
                            "Dominator.SecondAnim",
                            "Dominator.ControlAnim",
                        ]
                        .map(|key| {
                            self.resolve_existing_type_from(&raw, key, RulesTypeFamily::Animation)
                        });
                    } else if is("MultiMissile") {

                        if initialized {
                            let payload = self
                                .find_or_allocate(RulesTypeFamily::Weapon, "NukePayload")
                                .map(|index| {
                                    self.resolved_type_key(RulesTypeFamily::Weapon, index)
                                });
                            let psi_warning = self
                                .find_existing(
                                    RulesTypeFamily::Animation,
                                    crate::rules::effect_asset_catalog::PSI_WARNING_ANIM,
                                )
                                .map(|index| {
                                    self.resolved_type_key(RulesTypeFamily::Animation, index)
                                });
                            reads.nuke_defaults = Some((payload, psi_warning));
                        }
                        reads.nuke = [
                            ("Nuke.Payload", RulesTypeFamily::Weapon),
                            ("Nuke.TakeOff", RulesTypeFamily::Animation),
                            ("Nuke.PsiWarning", RulesTypeFamily::Animation),
                        ]
                        .map(|(key, family)| self.resolve_existing_type_from(&raw, key, family));
                    } else if is("SpyPlane") {

                        if initialized {
                            reads.spy_plane_default =
                                Some(self.find_existing(RulesTypeFamily::Aircraft, "SPYP").map(
                                    |index| {
                                        self.resolved_type_key(RulesTypeFamily::Aircraft, index)
                                    },
                                ));
                        }
                        reads.spy_plane_type = self.resolve_existing_type_from(
                            &raw,
                            "SpyPlane.Type",
                            RulesTypeFamily::Aircraft,
                        );
                    } else if is("LightningStorm") {

                        reads.lightning.bolt_explosion = self.resolve_existing_type_from(
                            &raw,
                            "Lightning.BoltExplosion",
                            RulesTypeFamily::Animation,
                        );
                        let current = self.families[&RulesTypeFamily::SuperWeapon][index]
                            .super_weapon_launch
                            .lightning()
                            .clone();
                        let anims = |key, current: &Option<Vec<String>>| {
                            read_nullable_type_vector(&raw, key, current.as_ref(), |name| {
                                self.find_existing(RulesTypeFamily::Animation, name)
                                    .map(|index| {
                                        self.resolved_type_key(RulesTypeFamily::Animation, index)
                                    })
                            })
                        };
                        reads.lightning.lists = Some([
                            anims("Lightning.Clouds", &current.clouds),
                            anims("Lightning.Bolts", &current.bolts),
                            anims("Lightning.Debris", &current.debris),
                            read_nullable_type_vector(
                                &raw,
                                "Lightning.Sounds",
                                current.sounds.as_ref(),
                                |name| _fixed_sounds.get(name).map(|entry| entry.id.clone()),
                            ),
                        ]);
                    } else if is("EMPulse") {

                        reads.emp_pulse_ball = self.resolve_existing_type_from(
                            &raw,
                            "EMPulse.PulseBall",
                            RulesTypeFamily::Animation,
                        );
                        reads.emp_pulse_cannons = self.resolve_existing_list_from(
                            &raw,
                            "EMPulse.Cannons",
                            RulesTypeFamily::Building,
                            0x800,
                        );
                    } else if is("DropPod") {

                        reads.drop_pod_types =
                            self.resolve_existing_techno_type_list_from(&raw, "DropPod.Types");
                    } else if is("ParaDrop") || is("AmerParaDrop") {

                        let mut paradrop = self.families[&RulesTypeFamily::SuperWeapon][index]
                            .super_weapon_launch
                            .paradrop()
                            .clone();
                        if initialized && is("AmerParaDrop") {
                            let types = self.general_type_lists.paradrop_infantry[0]
                                .iter()
                                .map(|id| crate::rules::superweapon_type::TechnoTypeReference {
                                    category: ObjectCategory::Infantry,
                                    id: id.clone(),
                                })
                                .collect();
                            let counts = self
                                .ordinary
                                .as_ref()
                                .and_then(|ini| ini.section("General"))
                                .and_then(|general| {
                                    crate::rules::ares_switch::not_ares_read(|| {
                                        general.read_ares_int_list("AmerParaDropNum")
                                    })
                                })
                                .unwrap_or_default();
                            paradrop.initialize_american(types, counts);
                        }
                        let sides: Vec<String> = self
                            .families
                            .get(&RulesTypeFamily::Side)
                            .into_iter()
                            .flatten()
                            .map(|side| side.native_stored_id.clone())
                            .collect();
                        let countries: Vec<(String, i32)> = self
                            .families
                            .get(&RulesTypeFamily::Country)
                            .into_iter()
                            .flatten()
                            .map(|country| {
                                (country.native_stored_id.clone(), country.country_side_index)
                            })
                            .collect();
                        paradrop.read_pass(
                            &raw,
                            &sides,
                            &countries,
                            |key| {
                                self.resolve_existing_type_from(
                                    &raw,
                                    key,
                                    RulesTypeFamily::Aircraft,
                                )
                            },
                            |key| self.resolve_existing_techno_type_list_from(&raw, key),
                        );
                        reads.paradrop = Some(paradrop);
                    }

                    reads.warhead = self.resolve_scalar_from(
                        &raw,
                        "SW.Warhead",
                        RulesTypeFamily::Warhead,
                        0x80,
                    );
                    let generic_warhead_read = reads.warhead.clone();
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_launch
                        .read_pass(&raw, kind, initialized, reads);
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_charge
                        .read_pass(&raw);
                    self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                        .super_weapon_availability = availability;
                    if generic_warhead && let Some(warhead) = generic_warhead_read {
                        self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                            .generic_super_weapon_warhead = warhead;
                    }
                    if raw
                        .read_name("Type", 0x28)
                        .is_some_and(|kind| kind.eq_ignore_ascii_case("UnitDelivery"))
                        || self.families[&RulesTypeFamily::SuperWeapon][index]
                            .unit_delivery
                            .is_some()
                    {
                        let types = raw.read_list("Deliver.Types", 2048).map(|tokens| {
                            tokens
                                .into_iter()
                                .filter_map(|token| {
                                    let matches: Vec<_> = [
                                        (RulesTypeFamily::Infantry, ObjectCategory::Infantry),
                                        (RulesTypeFamily::Vehicle, ObjectCategory::Vehicle),
                                        (RulesTypeFamily::Aircraft, ObjectCategory::Aircraft),
                                        (RulesTypeFamily::Building, ObjectCategory::Building),
                                    ]
                                    .into_iter()
                                    .filter_map(|(family, category)| {
                                        self.find_existing(family, token).map(|index| {
                                            DeliveryType {
                                                category,
                                                id: self.families[&family][index]
                                                    .native_stored_id
                                                    .clone(),
                                            }
                                        })
                                    })
                                    .collect();

                                    (matches.len() == 1)
                                        .then(|| matches.into_iter().next().unwrap())
                                })
                                .collect()
                        });
                        let state = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                            .unit_delivery
                            .get_or_insert_default();
                        if let Some(types) = types {
                            state.types = types;
                        }
                        state.base_normal = raw.read_bool("Deliver.BaseNormal", state.base_normal);
                        if let Some(owner) = raw.read_name("Deliver.Owner", 2048) {
                            state.owner = match owner.to_ascii_lowercase().as_str() {
                                "invoker" => DeliveryOwner::Invoker,
                                "neutral" => DeliveryOwner::Neutral,
                                "special" => DeliveryOwner::Special,
                                "civilian" => DeliveryOwner::Civilian,
                                _ => state.owner,
                            };
                        }

                    }
                }
            } else if ares_way {
                self.family_mut(RulesTypeFamily::SuperWeapon)[index]
                    .super_weapon_targeting
                    .skip_pass();
            }
            index += 1;
        }
    }
}
