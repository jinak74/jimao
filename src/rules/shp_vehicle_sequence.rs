use crate::rules::animation_sequence::{
    FacingSlots, FootBodyCadence, LoopMode, SequenceDef, SequenceKind, SequenceSet,
    ShpVehicleTurret,
};
use crate::rules::art_data::ArtEntry;
use crate::rules::ini_parser::IniSection;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct UnitShpReadState {
    walk_frames: i8,
    firing_frames: i8,
    standing_frames: i32,
    death_frames: i32,
    death_frame_rate: i32,
    facings: i32,
    start_stand_frame: i32,
    start_walk_frame: i32,
    start_firing_frame: i32,
    start_death_frame: i32,
    max_death_counter: i32,
}

impl Default for UnitShpReadState {
    fn default() -> Self {

        Self {
            walk_frames: 12,
            firing_frames: 0,
            standing_frames: 0,
            death_frames: 0,
            death_frame_rate: 1,
            facings: 8,
            start_stand_frame: -1,
            start_walk_frame: -1,
            start_firing_frame: -1,
            start_death_frame: -1,
            max_death_counter: -1,
        }
    }
}

impl UnitShpReadState {
    pub(crate) const fn firing_frames(&self) -> i8 {
        self.firing_frames
    }

    pub(crate) const fn death_frames(&self) -> i32 {
        self.death_frames
    }

    pub const fn facings(&self) -> i32 {
        self.facings
    }

    pub fn ares_turret_start_frame(&self) -> Option<u16> {
        u16::try_from(i32::from(self.walk_frames).wrapping_mul(self.facings)).ok()
    }

    pub(crate) const fn max_death_counter(&self) -> i32 {
        self.max_death_counter
    }

    pub(crate) const fn death_layout(
        &self,
    ) -> crate::rules::animation_sequence::ShpVehicleDeathFrames {
        crate::rules::animation_sequence::ShpVehicleDeathFrames::new(
            self.start_death_frame,
            self.death_frames,
            self.death_frame_rate,
        )
    }

    pub(crate) fn read_pass(&mut self, art: &IniSection, has_turret: bool) {

        self.walk_frames = art.read_int("WalkFrames", i32::from(self.walk_frames)) as i8;
        self.firing_frames = art.read_int("FiringFrames", i32::from(self.firing_frames)) as i8;
        if self.firing_frames > 0 {
            self.standing_frames = 1;
        }
        self.standing_frames = art.read_int("StandingFrames", self.standing_frames);
        self.death_frames = art.read_int("DeathFrames", self.death_frames);
        self.death_frame_rate = art.read_int("DeathFrameRate", self.death_frame_rate).max(1);

        if self.firing_frames == 0 && !has_turret {
            self.facings = 1;
        }
        self.facings = art.read_int("Facings", self.facings);

        if self.start_walk_frame == -1 {
            self.start_walk_frame = 0;
        }
        if self.start_stand_frame == -1 {
            self.start_stand_frame = if self.standing_frames == 0 {
                self.start_walk_frame
            } else {
                i32::from(self.walk_frames).wrapping_mul(self.facings)
            };
        }
        if self.start_firing_frame == -1 {
            self.start_firing_frame = if self.firing_frames == 0 {
                self.start_stand_frame
            } else {
                i32::from(self.walk_frames)
                    .wrapping_add(self.standing_frames)
                    .wrapping_mul(self.facings)
            };
        }
        if self.start_death_frame == -1 {
            self.start_death_frame = if self.death_frames == 0 {
                -1
            } else {
                i32::from(self.firing_frames)
                    .wrapping_add(i32::from(self.walk_frames))
                    .wrapping_add(1)
                    .wrapping_mul(self.facings)
            };
            self.max_death_counter = self.start_death_frame.wrapping_add(self.death_frames);
        }
        self.start_stand_frame = art.read_int("StartStandFrame", self.start_stand_frame);
        self.start_walk_frame = art.read_int("StartWalkFrame", self.start_walk_frame);
        self.start_firing_frame = art.read_int("StartFiringFrame", self.start_firing_frame);
        self.start_death_frame = art.read_int("StartDeathFrame", self.start_death_frame);
        self.max_death_counter = art.read_int("MaxDeathCounter", self.max_death_counter);
    }
}

const DEFAULT_WALK_FRAMES: u16 = 12;

fn implicit_standing_frames(firing_frames: u16) -> u16 {
    if firing_frames > 0 { 1 } else { 0 }
}

pub(crate) fn build_shp_vehicle_sequences(
    art: &ArtEntry,
    cadence: FootBodyCadence,
    retained: Option<&UnitShpReadState>,
    has_turret: bool,
) -> SequenceSet {
    let mut set = SequenceSet::new();
    set.set_shp_vehicle_cadence(cadence);
    if let Some(retained) = retained {
        set.set_shp_vehicle_death(retained.death_layout());
    }
    let (
        facings,
        walk_frames,
        firing_frames,
        standing_frames,
        start_walk_frame,
        start_stand_frame,
        start_firing_frame,
    ) = if let Some(retained) = retained {
        let (
            Ok(facings),
            Ok(walk),
            Ok(fire),
            Ok(stand),
            Ok(start_walk),
            Ok(start_stand),
            Ok(start_fire),
        ) = (
            u8::try_from(retained.facings),
            u16::try_from(retained.walk_frames),
            u16::try_from(retained.firing_frames),
            u16::try_from(retained.standing_frames),
            u16::try_from(retained.start_walk_frame),
            u16::try_from(retained.start_stand_frame),
            u16::try_from(retained.start_firing_frame),
        )
        else {

            return set;
        };
        (
            facings,
            walk,
            fire,
            stand,
            start_walk,
            start_stand,
            start_fire,
        )
    } else {

        let facings = art.shp_facings.max(1);
        let walk = art.walk_frames.unwrap_or(DEFAULT_WALK_FRAMES);
        let fire = art.firing_frames.unwrap_or(0);
        let stand = art
            .standing_frames
            .unwrap_or_else(|| implicit_standing_frames(fire));

        let start_stand = if stand > 0 {
            walk.checked_mul(u16::from(facings))
        } else {
            Some(0)
        };
        let start_fire = if fire > 0 {
            walk.checked_add(stand)
                .and_then(|frames| frames.checked_mul(u16::from(facings)))
        } else {
            start_stand
        };
        let (Some(start_stand), Some(start_fire)) = (start_stand, start_fire) else {
            return set;
        };
        (facings, walk, fire, stand, 0, start_stand, start_fire)
    };

    set.set_shp_vehicle_fire(crate::rules::animation_sequence::ShpVehicleFireFrames::new(
        i32::from(start_firing_frame),
        i32::from(firing_frames),
    ));
    if walk_frames > 0 {
        set.insert(
            SequenceKind::Walk,
            SequenceDef {
                start_frame: start_walk_frame,
                frame_count: walk_frames,
                facings,
                facing_multiplier: walk_frames,

                frame_delay: 1,
                normalized: false,
                completion_facing: None,
                loop_mode: LoopMode::Loop,
                facing_slots: FacingSlots::VehicleOctant,
            },
        );
    }

    let (stand_count, stand_stride, stand_start): (u16, u16, u16) = if standing_frames > 0 {
        (standing_frames, standing_frames, start_stand_frame)
    } else {

        (1, walk_frames, start_walk_frame)
    };
    set.insert(
        SequenceKind::Stand,
        SequenceDef {
            start_frame: stand_start,
            frame_count: stand_count,
            facings,
            facing_multiplier: stand_stride,
            frame_delay: 1,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::Loop,
            facing_slots: FacingSlots::VehicleOctant,
        },
    );

    if firing_frames > 0 {
        set.insert(
            SequenceKind::Attack,
            SequenceDef {
                start_frame: start_firing_frame,
                frame_count: firing_frames,
                facings,
                facing_multiplier: firing_frames,

                frame_delay: if retained.is_some() { 2 } else { 1 },
                normalized: false,
                completion_facing: None,
                loop_mode: LoopMode::TransitionTo(SequenceKind::Stand),
                facing_slots: FacingSlots::VehicleOctant,
            },
        );
    }

    if has_turret {
        let start = u32::from(walk_frames).wrapping_mul(8);
        if let Ok(start_frame) = u16::try_from(start) {
            set.set_shp_vehicle_turret(ShpVehicleTurret {
                start_frame,
                facings: crate::rules::art_data::SHP_TURRET_FACING_FRAMES,
            });
        }
    }

    set
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::mirage_disguise_tests::cached_sections;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    const TEST_CADENCE: FootBodyCadence = FootBodyCadence {
        walk_rate: 3,
        idle_rate: 1,
    };

    #[test]
    fn mirage_unit_art_retains_defaults_across_turret_image_and_absent_body_passes() {
        let art = IniFile::from_str("[FIRST]\nVoxel=yes\n[SECOND]\nVoxel=yes\n");
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nImage=FIRST\nTurret=no\n",
        ));
        let first = layers.process_with_fixed_art(&art).unwrap();
        let first_state = *first.unit_shp_read_states().next().unwrap().1;
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[UNIT]\nImage=SECOND\nTurret=yes\n"),
        );
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Other]\nKey=1\n"),
        );
        let final_pass = layers.process_with_fixed_art(&art).unwrap();
        assert_eq!(
            final_pass.unit_shp_read_states().next().unwrap().1,
            &first_state,
            "later turret and omitted ART keys retain current defaults; absent Rules body skips ART"
        );
    }

    fn build_test(art: &ArtEntry) -> SequenceSet {
        build_test_with_turret(art, false)
    }

    fn build_test_with_turret(art: &ArtEntry, has_turret: bool) -> SequenceSet {
        let mut source = format!("[IMAGE]\nFacings={}\n", art.shp_facings);
        for (key, value) in [
            ("WalkFrames", art.walk_frames),
            ("FiringFrames", art.firing_frames),
            ("StandingFrames", art.standing_frames),
        ] {
            if let Some(value) = value {
                source.push_str(&format!("{key}={value}\n"));
            }
        }
        let ini = IniFile::from_str(&source);
        let mut native = UnitShpReadState::default();
        native.read_pass(ini.section_or_empty("IMAGE"), has_turret);
        build_shp_vehicle_sequences(art, TEST_CADENCE, Some(&native), has_turret)
    }

    #[test]
    fn a_turreted_shp_unit_appends_its_thirty_two_facing_frames() {

        let walker = make_art_entry(Some(22), None);
        let turreted = build_test_with_turret(&walker, true);
        assert_eq!(
            turreted.shp_vehicle_turret(),
            Some(ShpVehicleTurret {
                start_frame: 176,
                facings: 32,
            })
        );

        assert_eq!(build_test(&walker).shp_vehicle_turret(), None);
        let mut with_standing = make_art_entry(Some(22), None);
        with_standing.standing_frames = Some(4);
        assert_eq!(
            build_test_with_turret(&with_standing, true)
                .shp_vehicle_turret()
                .map(|turret| turret.start_frame),
            Some(176),
            "the ring starts at WalkFrames * 8 whatever else the layout holds"
        );
    }

    #[test]
    fn a_firing_counter_past_the_block_still_draws() {
        let image = |set: &SequenceSet| {
            crate::sim::animation::resolve_shp_vehicle_body_frame(set, 2, 0, 3, -1, false, true)
        };

        assert_eq!(
            image(&build_test(&make_art_entry(Some(1), Some(1)))),
            Some(16 + 2 + 1)
        );

        assert_eq!(image(&build_test(&make_art_entry(Some(1), None))), Some(1));
    }

    #[test]
    fn a_still_body_off_its_occupation_draws_the_bare_bucket() {
        let mut set = build_test(&make_art_entry(Some(2), None));

        set.set_shp_vehicle_cadence(FootBodyCadence {
            walk_rate: 3,
            idle_rate: 0,
        });
        let image = |occupation| {
            crate::sim::animation::resolve_shp_vehicle_body_frame(
                &set, 3, 0, -1, -1, false, occupation,
            )
        };
        assert_eq!(
            image(true),
            Some(6),
            "Stand: StartWalkFrame + WalkFrames * bucket"
        );
        assert_eq!(image(false), Some(3));
    }

    fn make_art_entry(walk: Option<u16>, firing: Option<u16>) -> ArtEntry {
        ArtEntry {
            picture: None,
            picture_size: None,
            model: None,
            image: None,
            cameo: None,
            alt_cameo: None,
            cameo_pcx: None,
            alt_cameo_pcx: None,
            cameo_picture: None,
            alt_cameo_picture: None,
            cameo_palette: None,
            new_theater: false,
            theater: false,
            scorch: false,
            crater: false,
            force_big_craters: false,
            frame_width: 30,
            frame_height: 30,
            voxel: false,
            turret_offset: 0,
            y_draw_offset: 0,
            x_draw_offset: 0,
            building_anims: Vec::new(),
            building_anim_power: [Default::default(); 21],
            building_gate_stages: 9,
            building_body_ranges: [[0, 1, 0]; 4],
            buildup: None,
            foundation: None,
            bib_shape: None,
            factory_door: Default::default(),
            palette: None,
            sequence: None,
            second_spawn_offset: Default::default(),
            primary_fire_pixel_offset: None,
            secondary_fire_pixel_offset: None,
            primary_fire_dual_offset: false,
            is_anim_delayed_fire: false,
            silo_damage: false,
            delayed_fire_delay: 0,
            walk_frames: walk,
            firing_frames: firing,
            standing_frames: None,
            shp_facings: 8,
            extra_light: 0,
            terrain_palette: false,
            use_buffer: false,
            disable_voxel_cache: false,
            disable_shadow_cache: false,
            can_be_hidden: true,
            queueing_cell: [0, 0],
            pads: Vec::new(),
            damage_fire_offsets: Vec::new(),
            height: 0,
            muzzle_flash_positions: Vec::new(),
            add_occupy: [None; crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT],
            remove_occupy: [None; crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT],
            deploy_frames: None,
            undeploy_frames: None,
            deployed_fire_frames: None,
            z_shape_point_move: (0, 0),
            normal_z_adjust: 0,
            building_double_thick: false,
        }
    }

    fn body_frames_used(set: &SequenceSet, facings: u16) -> u16 {
        let block_end = |kind: &SequenceKind| {
            set.get(kind)
                .map(|d| d.start_frame + d.facing_multiplier * facings)
                .unwrap_or(0)
        };
        block_end(&SequenceKind::Walk)
            .max(block_end(&SequenceKind::Stand))
            .max(block_end(&SequenceKind::Attack))
    }

    #[test]
    fn test_dolphin_sequences() {

        let art = make_art_entry(Some(6), Some(6));
        let set = build_test(&art);
        assert_eq!(set.shp_vehicle_cadence(), Some(TEST_CADENCE));

        let walk = set.get(&SequenceKind::Walk).expect("Walk");
        assert_eq!(walk.start_frame, 0, "walk block must occupy frame 0");
        assert_eq!(walk.frame_count, 6);
        assert_eq!(walk.facing_multiplier, 6);
        assert_eq!(walk.facings, 8);
        assert_eq!(walk.frame_delay, 1);

        let stand = set.get(&SequenceKind::Stand).expect("Stand");
        assert_eq!(stand.start_frame, 48, "WalkFrames * Facings");
        assert_eq!(stand.frame_count, 1);
        assert_eq!(stand.facing_multiplier, 1);
        assert_eq!(stand.frame_delay, 1);

        let attack = set.get(&SequenceKind::Attack).expect("Attack");
        assert_eq!(
            attack.start_frame, 56,
            "(WalkFrames + StandingFrames) * Facings"
        );
        assert_eq!(attack.frame_count, 6);
        assert_eq!(attack.facing_multiplier, 6);

        assert_eq!(body_frames_used(&set, 8), 104, "native StartDeathFrame");
    }

    #[test]
    fn test_explicit_standing_frames_overrides_the_forced_one() {

        let mut art = make_art_entry(Some(6), Some(4));
        art.standing_frames = Some(2);
        let set = build_test(&art);

        let stand = set.get(&SequenceKind::Stand).expect("Stand");
        assert_eq!(stand.start_frame, 48, "WalkFrames * Facings");
        assert_eq!(stand.frame_count, 2);
        assert_eq!(stand.facing_multiplier, 2);

        let attack = set.get(&SequenceKind::Attack).expect("Attack");
        assert_eq!(attack.start_frame, 64, "(6 + 2) * 8");
    }

    #[test]
    fn test_non_firing_body_gets_no_standing_block() {

        let art = make_art_entry(Some(4), None);
        let set = build_test(&art);

        let stand = set.get(&SequenceKind::Stand).expect("Stand");
        assert_eq!(stand.start_frame, 0);
        assert_eq!(stand.frame_count, 1);
        assert_eq!(stand.facing_multiplier, 4, "strides by WalkFrames");
        assert!(set.get(&SequenceKind::Walk).is_some());
        assert!(set.get(&SequenceKind::Attack).is_none());
    }

    #[test]
    fn an_aircraft_layout_past_u16_is_refused() {
        let mut art = make_art_entry(Some(3000), Some(1));
        art.shp_facings = 32;
        let set = build_shp_vehicle_sequences(&art, TEST_CADENCE, None, false);
        assert!(set.is_empty());
    }

    #[test]
    fn test_walk_frames_absent_uses_native_default() {

        let art = make_art_entry(None, Some(4));
        let set = build_test(&art);

        let walk = set.get(&SequenceKind::Walk).expect("Walk");
        assert_eq!(walk.frame_count, 12);
        assert_eq!(
            set.get(&SequenceKind::Stand).expect("Stand").start_frame,
            96
        );
        assert_eq!(
            set.get(&SequenceKind::Attack).expect("Attack").start_frame,
            104
        );
    }
}
