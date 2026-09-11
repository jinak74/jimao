use super::{
    GameSnapshot, GameSnapshotHeader, GameSnapshotPreamble, SNAPSHOT_ENVELOPE_VERSION,
    SNAPSHOT_PRODUCT_MAGIC, SnapshotError, save_codec, snapshot_layout,
};

const MIGRATION_ENVELOPE_VERSION: u32 = 2;

const V0_3_8_AND_0_3_9: u32 = 0xFD30_A463;
const V0_4_0: u32 = 0x9BB2_0D64;

const ALPHA_SHAPE_LISTENER: u32 = 0xFD54_FFFF;

const ALTERNATE_THEATER_ART: u32 = 0xCB54_5137;

const BRIDGE_DECK_AND_FLY_SPIN: u32 = 0xCADF_6067;

const HOUSE_DEGRADES: u32 = 0xD6C7_5D57;

const TS_ICE: u32 = 0xAFC7_F643;

const TERRAIN_DENT: u32 = 0x82C3_2EA4;

const TS_LIMPETS: u32 = 0xF612_7DC1;

const TS_ANIM_SOUNDS: u32 = 0x9441_E8D8;

const KRATOS_FLH: u32 = 0x9F1B_D701;

const TS_WEBS: u32 = 0xF215_BF3A;

const RUNTIME_STATE_LAYOUT: u32 = 0xE18E_A373;

const CONTROL_POINTS: u32 = 0x919A_B3CD;

const ART_IMAGE_SWAP: u32 = 0x8C73_B1B3;

const MODULES_AND_IMAGE_SWAP: u32 = 0xB65C_0664;

const NPATCH_INPUTS: u32 = 0xE527_9FB2;

const MODULES_SWAP_AND_NPATCH: u32 = 0xBA51_A42C;

const CONTROL_POINTS_SWAP_AND_NPATCH: u32 = 0xC66C_E753;

const CLIENT_MESSAGES: u32 = 0x9909_B4E7;

const HELD_ANIMS: u32 = 0xED16_B100;
const HELD_DOORS: u32 = 0x9593_BB1E;
const HELD_IMAGES: u32 = 0xAA20_1352;

const DRIVER_POLICY: u32 = 0xD5A9_6CCA;

const SHARED_WARP_OUT: u32 = 0xC0BB_86C8;

const NPATCH_SETTING: u32 = 0xA4F1_2FAC;

const NPATCH_SETTING_AND_SHARED_WARP_OUT: u32 = 0xC347_5E7D;

const HOUSE_PRODUCTION_AND_SENSOR_CENTERS: u32 = 0x990D_EC1E;

const NO_HARVESTER_AUTO_ATTACK: u32 = 0xD9EF_86C1;

const SPARSE_BUILDING_FACTS: u32 = 0xE033_4F41;

pub const CONVERTED_RULES_HASH: u64 = 0;

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("this build cannot write the audited migration target (layout {0:#010x})")]
    UnsupportedTarget(u32),
    #[error("the save uses an unsupported source layout {0:#010x}")]
    UnsupportedSource(u32),
    #[error("the save is already in the current layout")]
    AlreadyCurrent,
    #[error("unexpected bytes after the saved world")]
    TrailingBytes,
    #[error("entity {0} has an invalid saved map tunnel or path cursor")]
    InvalidTunnelTransit(u64),
    #[error(transparent)]
    HeaderOrState(#[from] SnapshotError),
    #[error(transparent)]
    Decode(#[from] save_codec::Error),
}

pub fn supports(header: &GameSnapshotHeader) -> bool {
    header.product_magic == SNAPSHOT_PRODUCT_MAGIC
        && header.envelope_version == MIGRATION_ENVELOPE_VERSION
        && previous_layout(header.layout).is_some()
        && header.compatibility().matches_build()
        && SNAPSHOT_ENVELOPE_VERSION == MIGRATION_ENVELOPE_VERSION
        && snapshot_layout() == SPARSE_BUILDING_FACTS
}

fn previous_layout(source: u32) -> Option<save_codec::PreviousLayout> {
    const IMAGE_FLAGS: (&str, &[&str]) = ("ObjectImageState", &["alternate_theater_art"]);
    const ALPHA_LISTENER: (&str, &[&str]) = ("AlphaShape", &["anim_listener"]);
    const DECK: (&str, &[&str]) = ("BridgeCellFacts", &["fixed_deck_level"]);

    const PENDING_DECK: (&str, &[&str]) = ("PendingBridgeCell", &["corrected_deck_level"]);
    const SPIN: (&str, &[&str]) = ("FlyRuntime", &["spinning", "spin_rate"]);
    const DEGRADES: (&str, &[&str]) = ("HouseState", &["ares_degrades"]);
    const ICE_TIMER: (&str, &[&str]) = ("ScenarioSession", &["ice_growth_timer"]);
    const ICE_CRACKS: (&str, &[&str]) = ("Simulation", &["ice_cracks"]);
    const ICE_SINK: (&str, &[&str]) = ("SinkingState", &["ice"]);
    const DENT: (&str, &[&str]) = ("Simulation", &["terrain_dent"]);
    const LIMPETS: (&str, &[&str]) = ("Seldom", &["limpets"]);
    const LIMPETED: (&str, &[&str]) = ("FootSpeedState", &["limpeted"]);
    const ANIM_SOUNDS: (&str, &[&str]) = ("AnimTypeReferences", &["bounce_sound", "expire_sound"]);
    const KRATOS_INPUTS: (&str, &[&str]) = ("ProcessedRulesLayers", &["kratos_inputs"]);
    const KRATOS_OFFSETS: (&str, &[&str]) = ("WeaponOffsets", &["crawling", "elite_crawling"]);
    const WEB: (&str, &[&str]) = ("InfantryRuntime", &["webbed"]);
    const WEB_TIMER: (&str, &[&str]) = ("Seldom", &["web"]);
    const WARHEAD_WEB: (&str, &[&str]) = ("WarheadAnimReadState", &["web"]);
    const STRUGGLE: (&str, &[&str]) = ("InfantrySequenceBank", &["struggle"]);
    const IMAGE_SWAP: (&str, &[&str]) = ("ObjectImageState", &["image_swap"]);

    const NPATCH_KEYS: (&str, &[&str]) = ("ProcessedRulesLayers", &["npatch_inputs"]);

    const NPATCH_SETTING_FIELD: (&str, &[&str]) = ("NPatchInputs", &["setting"]);

    const NPATCH_MODIFIER: (&str, &[&str]) = ("PrismSupportRules", &["npatch_modifier"]);
    const POLICY: (&str, &[&str]) = ("HouseState", &["driver_policy"]);
    const WARP_OUT: (&str, &[&str]) = ("GameEntity", &["being_warped_out"]);

    const SENSOR_CENTERS: (&str, &[&str]) = ("FogState", &["unit_sensor_centers"]);

    const HARVESTER_OPTION: (&str, &[&str]) = ("GameOptions", &["no_harvester_auto_attack"]);
    let absent_fields: &'static [_] = match source {
        V0_3_8_AND_0_3_9 | V0_4_0 => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            IMAGE_FLAGS,
            ALPHA_LISTENER,
            DECK,
            PENDING_DECK,
            SPIN,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        ALPHA_SHAPE_LISTENER => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            IMAGE_FLAGS,
            DECK,
            PENDING_DECK,
            SPIN,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        ALTERNATE_THEATER_ART => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            DECK,
            PENDING_DECK,
            SPIN,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        BRIDGE_DECK_AND_FLY_SPIN => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        HOUSE_DEGRADES => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        TS_ICE => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        TERRAIN_DENT => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        TS_LIMPETS => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        TS_ANIM_SOUNDS => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        KRATOS_FLH => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        TS_WEBS => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        RUNTIME_STATE_LAYOUT => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        ART_IMAGE_SWAP => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        MODULES_AND_IMAGE_SWAP => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        CONTROL_POINTS => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            IMAGE_SWAP,
            NPATCH_KEYS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        NPATCH_INPUTS => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            NPATCH_SETTING_FIELD,
            IMAGE_SWAP,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        MODULES_SWAP_AND_NPATCH => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            NPATCH_SETTING_FIELD,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        CONTROL_POINTS_SWAP_AND_NPATCH => &[
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            NPATCH_SETTING_FIELD,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        CLIENT_MESSAGES => &[
            WARP_OUT,
            POLICY,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        HELD_ANIMS => &[
            WARP_OUT,
            POLICY,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        HELD_DOORS => &[
            WARP_OUT,
            POLICY,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        HELD_IMAGES => &[
            WARP_OUT,
            POLICY,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        DRIVER_POLICY => &[
            WARP_OUT,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        SHARED_WARP_OUT => &[
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        NPATCH_SETTING => &[
            WARP_OUT,
            POLICY,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        NPATCH_SETTING_AND_SHARED_WARP_OUT => &[
            SENSOR_CENTERS,
            HARVESTER_OPTION,
        ],
        HOUSE_PRODUCTION_AND_SENSOR_CENTERS => &[HARVESTER_OPTION],
        NO_HARVESTER_AUTO_ATTACK => &[],
        _ => return None,
    };
    Some(save_codec::PreviousLayout {
        absent_fields,

        absent_variant: (source == V0_3_8_AND_0_3_9).then_some(("LocomotorKind", "Mech")),
    })
}

pub fn migrate(bytes: &mut Vec<u8>) -> Result<(), MigrationError> {
    let target = snapshot_layout();
    if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION || target != SPARSE_BUILDING_FACTS {
        return Err(MigrationError::UnsupportedTarget(target));
    }

    let preamble = GameSnapshot::read_preamble(bytes)?;
    if preamble.envelope_version != MIGRATION_ENVELOPE_VERSION {
        return Err(SnapshotError::EnvelopeVersionMismatch {
            expected: MIGRATION_ENVELOPE_VERSION,
            found: preamble.envelope_version,
        }
        .into());
    }
    if preamble.layout == target {
        return Err(MigrationError::AlreadyCurrent);
    }
    let previous = previous_layout(preamble.layout)
        .ok_or(MigrationError::UnsupportedSource(preamble.layout))?;
    GameSnapshot::read_compatible_header(bytes)?;

    let mut missing_fields = Vec::new();
    {
        let (mut snapshot, remainder): (GameSnapshot, _) =
            save_codec::deserialize_previous(bytes, previous, &mut missing_fields)?;
        if !remainder.is_empty() {
            return Err(MigrationError::TrailingBytes);
        }
        GameSnapshot::validate_admitted(&mut snapshot)?;
        let resources = snapshot.require_player_resources()?;
        if preamble.layout == V0_3_8_AND_0_3_9 {
            for (id, entity) in snapshot.sim.substrate.entities.iter_sorted() {
                if let Some(transit) = entity.low_bridge_tube_state
                    && !valid_old_transit(transit, resources.terrain())
                {
                    return Err(MigrationError::InvalidTunnelTransit(id));
                }
            }
        }
    }

    let target_preamble = save_codec::serialize(&GameSnapshotPreamble {
        layout: target,
        ..preamble
    })?;

    let added: usize = missing_fields.iter().map(|&(_, width)| width).sum();
    let mut end = bytes.len();
    bytes
        .try_reserve_exact(added)
        .map_err(|error| save_codec::Error::Custom(error.to_string()))?;
    bytes.resize(end + added, 0);

    let mut shift = added;
    for &(offset, width) in missing_fields.iter().rev() {
        bytes.copy_within(offset..end, offset + shift);
        shift -= width;
        bytes[offset + shift..offset + shift + width].fill(0);
        end = offset;
    }
    bytes
        .get_mut(..target_preamble.len())
        .ok_or(save_codec::Error::UnexpectedEnd)?
        .copy_from_slice(&target_preamble);
    Ok(())
}

pub fn migrate_named(mut bytes: Vec<u8>, description: &str) -> Result<Vec<u8>, MigrationError> {
    migrate(&mut bytes)?;
    let (mut header, world): (GameSnapshotHeader, _) =
        save_codec::deserialize_with_remainder(&bytes)?;
    let header_len = bytes.len() - world.len();
    header.description = description.to_owned();
    header.rules_hash = CONVERTED_RULES_HASH;
    let replacement = save_codec::serialize(&header)?;

    bytes.reserve_exact(replacement.len().saturating_sub(header_len));
    bytes.splice(..header_len, replacement);
    Ok(bytes)
}

fn valid_old_transit(
    state: crate::sim::movement::tube_movement::LowBridgeTubeMovementState,
    terrain: &crate::map::resolved_terrain::SavedTerrainTemplate,
) -> bool {
    state.tube_id().0 <= i8::MAX as u16
        && terrain.tube(state.tube_id()).is_some_and(|tube| {
            tube.source == crate::map::tube_facts::TubeSource::ExplicitMap
                && tube.path_len() > 0
                && usize::from(state.cursor()) <= tube.path_len()
        })
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::world::Simulation;

    #[test]
    fn old_tunnel_cursor_may_wait_at_the_exit_but_not_pass_it() {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_loader_clear_cell};
        use crate::map::tube_facts::{TubeFact, TubeId};
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

        let terrain = ResolvedTerrainGrid::from_cells_with_tubes(
            2,
            1,
            vec![test_loader_clear_cell(0, 0), test_loader_clear_cell(1, 0)],
            vec![TubeFact::explicit((0, 0), (1, 0), 2, vec![2])],
        )
        .capture_saved_template()
        .unwrap();
        let target = DriveCoord::cell(1, 0, 0);
        let state = |id, cursor| LowBridgeTubeMovementState::for_test(TubeId(id), cursor, target);
        assert!(valid_old_transit(state(0, 1), &terrain));
        assert!(!valid_old_transit(state(0, 2), &terrain));
        assert!(!valid_old_transit(state(1, 0), &terrain));
    }

    #[test]
    fn the_current_writer_uses_a_new_layout_for_native_state() {
        let layout = snapshot_layout();
        assert_ne!(layout, SPARSE_BUILDING_FACTS);
        assert_ne!(layout, super::super::PREVIOUS_STOCK_LAYOUT);

        let bytes = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "current", 0);
        let header = GameSnapshot::read_header(&bytes).unwrap();
        assert_eq!(header.layout, layout);
        assert!(header.is_compatible());
    }

    #[test]
    fn inline_building_facts_saves_read_the_nested_facts_from_the_same_bytes() {
        use crate::map::entities::EntityCategory;
        use crate::sim::world::TypeFacts;

        let previous =
            previous_layout(NO_HARVESTER_AUTO_ATTACK).expect("the last inline-facts writer");
        assert!(previous.absent_fields.is_empty());

        let facts = TypeFacts::new(EntityCategory::Structure);
        let current = save_codec::serialize(&facts).unwrap();
        assert_eq!(
            save_codec::serialize_previous(&facts, &previous).unwrap(),
            current
        );
        let mut missing = Vec::new();
        let (restored, rest) =
            save_codec::deserialize_previous::<TypeFacts>(&current, previous, &mut missing)
                .unwrap();
        assert!(rest.is_empty());
        assert!(missing.is_empty());
        assert_eq!(save_codec::serialize(&restored).unwrap(), current);
    }

    #[test]
    fn the_shared_warp_out_layout_reads_the_missing_npatch_setting_as_auto() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};

        let processed = RulesLayerStack::new(IniFile::from_str("[General]\n"))
            .process()
            .unwrap();
        let previous = previous_layout(SHARED_WARP_OUT).unwrap();
        let bytes = save_codec::serialize_previous(&processed, &previous).unwrap();
        let (restored, rest) = save_codec::deserialize_previous::<ProcessedRulesLayers>(
            &bytes,
            previous,
            &mut Vec::new(),
        )
        .unwrap();
        assert!(rest.is_empty());
        save_codec::serialize(&restored).unwrap();
    }

    #[test]
    fn migration_leaves_unsupported_and_invalid_snapshots_byte_exact() {
        let wrong_layout = V0_3_8_AND_0_3_9 ^ 1;
        let mut bytes = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: wrong_layout,
        })
        .unwrap();
        let original = bytes.clone();
        let error = migrate(&mut bytes).unwrap_err();
        assert_eq!(bytes, original);
        if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION
            || snapshot_layout() != SPARSE_BUILDING_FACTS
        {
            assert!(matches!(error, MigrationError::UnsupportedTarget(_)));
            return;
        }
        assert!(
            matches!(error, MigrationError::UnsupportedSource(layout) if layout == wrong_layout)
        );

        let current = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "migration", 0);
        let snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let mut bytes =
            save_codec::serialize_previous(&snapshot, &previous_layout(V0_3_8_AND_0_3_9).unwrap())
                .unwrap();
        let old_preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: V0_3_8_AND_0_3_9,
        })
        .unwrap();
        bytes[..old_preamble.len()].copy_from_slice(&old_preamble);
        let before = bytes.clone();
        assert!(supports(&GameSnapshot::read_metadata(&before).unwrap()));
        assert!(matches!(
            migrate(&mut bytes),
            Err(MigrationError::HeaderOrState(
                SnapshotError::MissingScenarioResources
            ))
        ));
        assert_eq!(bytes, before);

        bytes.push(0);
        let before = bytes.clone();
        assert!(matches!(
            migrate(&mut bytes),
            Err(MigrationError::TrailingBytes)
        ));
        assert_eq!(bytes, before);
    }

    #[test]
    fn pre_overlap_player_save_restores_warp_out_from_its_temporal_head() {
        use crate::sim::game_entity::GameEntity;
        use crate::sim::temporal::TemporalState;

        let mut objects = crate::sim::entity_store::EntityStore::default();
        let mut target = GameEntity::test_default(1, "MTNK", "Americans", 5, 6);
        let head = 2;
        target.set_temporal_for_test(TemporalState::warped_by_for_test(head));
        objects.insert(target);
        objects.insert(GameEntity::test_default(head, "CLEG", "Russians", 5, 7));

        let previous = previous_layout(DRIVER_POLICY).expect("pre-overlap save layout");
        let bytes = save_codec::serialize_previous(&objects, &previous).unwrap();
        let (restored, rest) = save_codec::deserialize_previous::<
            crate::sim::entity_store::EntityStore,
        >(&bytes, previous, &mut Vec::new())
        .unwrap();
        assert!(rest.is_empty());
        let target = restored.get(1).unwrap();
        assert_eq!(target.temporal.chain_head(), Some(head));
        assert!(target.is_warped_out());
        assert!(!restored.get(head).unwrap().is_warped_out());
    }

    #[test]
    fn retired_driver_saves_resume_with_ordinary_computer_control() {
        use crate::sim::house_state::HouseState;

        let computer = HouseState::new(Default::default(), 0, None, false, 500, 10);
        let neutral = save_codec::serialize(&computer).unwrap();
        let mut old =
            save_codec::serialize_previous(&computer, &previous_layout(HELD_IMAGES).unwrap())
                .unwrap();
        let mut added = Vec::new();
        save_codec::deserialize_previous::<HouseState>(
            &old,
            previous_layout(HELD_IMAGES).unwrap(),
            &mut added,
        )
        .unwrap();
        let &[(policy_offset, 4)] = added.as_slice() else {
            panic!("the old house lacks only its four neutral policy bytes");
        };

        old[policy_offset - 1] = 1;
        let (before_policy, rest) = save_codec::deserialize_previous::<HouseState>(
            &old,
            previous_layout(HELD_IMAGES).unwrap(),
            &mut Vec::new(),
        )
        .unwrap();
        assert!(rest.is_empty());

        let policy = save_codec::serialize(&(
            true,
            Some((75_i32, 12_u32)),
            Some(0x3f00_0000_u32),
            Some(2000_i32),
        ))
        .unwrap();
        old.splice(policy_offset..policy_offset, policy);
        let (with_policy, rest) =
            save_codec::deserialize_with_remainder::<HouseState>(&old).unwrap();
        assert!(rest.is_empty());

        for restored in [before_policy, with_policy] {
            assert!(!restored.event_dispatch_eligible());
            assert_eq!(restored.economy().credits(), 500);
            assert_eq!(save_codec::serialize(&restored).unwrap(), neutral);
        }
    }

    #[test]
    fn old_image_keeps_the_arctic_setting_and_applied_latch() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::object_image::{ImageTheater, ObjectImageKind, ObjectImageState};

        let ini = IniFile::from_str("[TREE]\nAlternateArcticArt=yes\n");
        let mut image = ObjectImageState::new("TREE");
        image.read_ini(
            ini.section("TREE").unwrap(),
            &ini,
            ObjectImageKind::Ordinary,
            ImageTheater::Snow,
        );
        assert_eq!(image.image(), "TREEA");

        let mut bytes = save_codec::serialize(&image).unwrap();
        let after_image = 8 + image.image().len();
        assert_eq!(&bytes[after_image..after_image + 3], &[1, 0, 1]);
        bytes.remove(after_image + 1);

        let slots_size = save_codec::serialize(&image.model_slots).unwrap().len();
        let image_swap = bytes.len() - slots_size - 1;
        assert_eq!(bytes.remove(image_swap), 0);
        let mut offsets = Vec::with_capacity(image_swap);
        let (restored, rest) = save_codec::deserialize_previous::<ObjectImageState>(
            &bytes,
            previous_layout(ALPHA_SHAPE_LISTENER).unwrap(),
            &mut offsets,
        )
        .unwrap();
        assert_eq!(restored, image);
        assert!(rest.is_empty());
        assert_eq!(offsets, [(after_image + 1, 1), (image_swap, 1)]);
    }

    #[test]
    fn spin_fields_insert_a_false_byte_and_a_zero_rate() {
        use crate::sim::movement::fly_height::FlyRuntime;

        let fly = FlyRuntime::default();
        let mut bytes = save_codec::serialize(&fly).unwrap();
        let speeds = bytes.len() - 16;
        assert_eq!(&bytes[speeds - 5..speeds], &[0; 5]);
        bytes.drain(speeds - 5..speeds);
        let mut fields = Vec::new();
        let (restored, rest) = save_codec::deserialize_previous::<FlyRuntime>(
            &bytes,
            previous_layout(ALTERNATE_THEATER_ART).unwrap(),
            &mut fields,
        )
        .unwrap();
        assert_eq!(restored, fly);
        assert!(rest.is_empty());
        assert_eq!(fields, [(speeds - 5, 1), (speeds - 5, 4)]);
    }

    #[test]
    fn mech_tag_is_valid_only_from_v0_4_0() {
        use crate::rules::locomotor_type::LocomotorKind;
        let bytes = save_codec::serialize(&LocomotorKind::Mech).unwrap();
        let decode = |layout| {
            save_codec::deserialize_previous::<LocomotorKind>(
                &bytes,
                previous_layout(layout).unwrap(),
                &mut Vec::new(),
            )
        };
        assert!(decode(V0_3_8_AND_0_3_9).is_err());
        assert_eq!(decode(V0_4_0).unwrap(), (LocomotorKind::Mech, &[][..]));
    }
}
