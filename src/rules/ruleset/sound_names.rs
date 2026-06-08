use super::RuleSet;
use crate::util::lookup_hash::LookupMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SoundNameId {

    table: u64,
    index: u32,
}

impl SoundNameId {

    pub fn generation(self) -> u64 {
        self.table
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SoundName {

    Listed(SoundNameId),

    Static(&'static str),

    Unlisted(Box<str>),
}

impl SoundName {

    pub fn resolve<'a>(&'a self, names: Option<&'a SoundNames>) -> Option<&'a str> {
        match self {
            Self::Listed(id) => names.and_then(|names| names.name_of(*id)),
            Self::Static(name) => Some(name),
            Self::Unlisted(name) => Some(name),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SoundName {

    pub fn name_in<'a>(&'a self, rules: &'a RuleSet) -> &'a str {
        self.resolve(Some(rules.sound_names())).unwrap_or_default()
    }
}

#[derive(Debug, Default)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct SoundNames {

    table: u64,
    names: Vec<Box<str>>,

    index: LookupMap<Box<str>, u32>,
}

impl SoundNames {
    fn build<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut table = Self {
            table: super::next_rule_set_serial(),
            ..Self::default()
        };
        for name in names {
            if table.index.contains_key(name) {
                continue;
            }

            let Ok(index) = u32::try_from(table.names.len()) else {
                break;
            };
            table.names.push(name.into());
            table.index.insert(name.into(), index);
        }
        table
    }

    pub fn name(&self, name: &str) -> SoundName {
        match self.index.get(name) {
            Some(&index) => SoundName::Listed(SoundNameId {
                table: self.table,
                index,
            }),
            None => SoundName::Unlisted(name.into()),
        }
    }

    fn name_of(&self, id: SoundNameId) -> Option<&str> {
        if id.table != self.table {
            return None;
        }
        self.names.get(id.index as usize).map(|name| &**name)
    }

    pub fn generation(&self) -> u64 {
        self.table
    }

    pub fn holds(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }
}

impl RuleSet {

    pub fn sound_names(&self) -> &SoundNames {
        &self.sound_names
    }

    pub fn sound_name(&self, name: &str) -> SoundName {
        self.sound_names.name(name)
    }

    pub(crate) fn rebuild_sound_names(&mut self) {
        let general = self.general.sound_names();
        let objects = self
            .object_list
            .iter()
            .flat_map(|object| object.sound_names());
        let weapons = self
            .weapon_types
            .iter()
            .flat_map(|weapon| weapon.report.iter().chain(&weapon.down_report))
            .map(String::as_str);
        let anims = self.art_registry.iter_entries().flat_map(|(name, _)| {
            self.art_registry
                .anim_runtime_config(name)
                .into_iter()
                .flat_map(|config| {
                    [
                        &config.start_sound,
                        &config.stop_sound,
                        &config.bounce_sound,
                        &config.expire_sound,
                    ]
                })
                .flatten()
                .map(String::as_str)
        });
        let voxel_anims = self
            .voxel_anim_types
            .iter()
            .flat_map(|anim| {
                [
                    &anim.start_sound,
                    &anim.stop_sound,
                    &anim.bounce_sound,
                    &anim.expire_sound,
                ]
            })
            .flatten()
            .map(String::as_str);
        let super_weapons = self.super_weapon_order.iter().flat_map(|id| {
            self.super_weapons
                .get(id)
                .into_iter()
                .flat_map(|sw| {
                    [&sw.special_sound, &sw.start_sound]
                        .into_iter()
                        .chain(&sw.presentation.activation_sound)
                })
                .flatten()
                .map(String::as_str)
        });
        let mind_control = [
            &self.mind_control.mind_control_sound,
            &self.mind_control.mind_cleared_sound,
            &self.mind_control.overload_sound,
        ];
        let others = mind_control
            .into_iter()
            .chain([
                &self.bridge_rules.repair_sound,
                &self.crate_rules.heal_crate_sound,
            ])
            .flatten()
            .map(String::as_str);
        let overlays = (0..=u8::MAX)
            .filter_map(|id| self.overlay_registry.flags(id))
            .filter_map(|overlay| overlay.crush_sound.as_deref());
        self.sound_names = SoundNames::build(
            general
                .chain(objects)
                .chain(weapons)
                .chain(anims)
                .chain(voxel_anims)
                .chain(super_weapons)
                .chain(others)
                .chain(overlays),
        );
    }
}

impl super::GeneralRules {

    fn sound_names(&self) -> impl Iterator<Item = &str> {
        let scalars = [
            &self.cloak_sound,
            &self.leave_bio_reactor_sound,
            &self.enter_bio_reactor_sound,
            &self.enter_grinder_sound,
            &self.upgrade_veteran_sound,
            &self.upgrade_elite_sound,
            &self.slaves_free_sound,
            &self.crate_money_sound,
            &self.crate_reveal_sound,
            &self.crate_fire_sound,
            &self.crate_armour_sound,
            &self.crate_speed_sound,
            &self.crate_unit_sound,
            &self.crate_promote_sound,
            &self.airstrike_abort_sound,
            &self.airstrike_attack_voice,
            &self.building_garrisoned_sound,
            &self.building_abandoned_sound,
            &self.sell_sound,
            &self.base_under_attack_sound,
            &self.building_die_sound,
            &self.building_damage_sound,
            &self.create_unit_sound,
            &self.create_infantry_sound,
            &self.create_aircraft_sound,
            &self.disk_laser_charge_up,
            &self.storm_sound,
            &self.dig_sound,
            &self.psychic_dominator_activate_sound,
            &self.genetic_mutator_activate_sound,
            &self.psychic_reveal_activate_sound,
            &self.spy_plane_camera,
            &self.chute_sound,
            &self.gui_main_button_sound,
            &self.gui_move_in_sound,
            &self.gui_move_out_sound,
            &self.shell_button_slide_sound,
            &self.generic_click_sound,
            &self.guard_sound,
            &self.stop_sound,
            &self.radar_on,
            &self.radar_off,
            &self.spy_sat_activation_sound,
            &self.spy_sat_deactivation_sound,
            &self.voice_ifv_repair,
            &self.start_planning_mode_sound,
            &self.end_planning_mode_sound,
            &self.add_planning_mode_command_sound,
            &self.place_beacon_sound,
            &self.scatter_sound,
            &self.scold_sound,
            &self.generic_beep_sound,
            &self.gui_checkbox_sound,
            &self.gui_build_sound,
            &self.building_slam,
            &self.gui_tab_sound,
            &self.incoming_message_sound,
            &self.message_char_typed_sound,
            &self.system_error_sound,
            &self.options_changed_sound,
            &self.player_left_sound,
            &self.player_joined_sound,
            &self.game_forming_sound,
            &self.game_closed_sound,
            &self.gui_combo_open_sound,
            &self.gui_combo_close_sound,
            &self.gui_open_sound,
            &self.gui_close_sound,
            &self.bunker_walls_down_sound,
            &self.bunker_walls_up_sound,
            &self.chrono_in_sound,
            &self.chrono_out_sound,
            &self.time_warp_out_sound,
            &self.time_warp_in_sound,
            &self.cheer_sound,
            &self.impact_water_sound,
            &self.impact_land_sound,
            &self.sinking_sound,
            &self.score_anim_sound,
            &self.construction_sound,
            &self.building_repaired_sound,
            &self.bomb_ticking_sound,
            &self.bomb_attach_sound,
        ];
        scalars
            .into_iter()
            .chain(&self.gate_sounds)
            .chain(self.ares_decloak_sound.iter())
            .filter_map(|name| name.as_deref())
            .chain(
                self.lightning_sounds
                    .iter()
                    .chain(&self.credit_ticks)
                    .chain(&self.ice.crack_sounds)
                    .map(String::as_str),
            )
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "sound_names_tests.rs"]
mod tests;
