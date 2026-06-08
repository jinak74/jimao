use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

pub mod migration;
mod object_references;
pub(super) mod retired_driver;
mod saved_ids;
#[path = "snapshot/saved_local_view.rs"]
pub mod saved_local_view;
#[path = "snapshot/scenario_resources.rs"]
pub mod scenario_resources;
mod simulation_restore;
pub mod storage;

use saved_local_view::SavedLocalView;
use scenario_resources::{SavedScenarioResources, SavedScenarioResourcesRef};

use crate::map::resolved_terrain::SavedSharedCellDummy;
use crate::rules::compatibility::RulesCompatibility;
use crate::sim::anim_class::refresh_animated_tiberium_after_load;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::rebuild_lighting_sources_after_load;
use crate::sim::light_sources::reinitialize_lighting_after_user_load;
use crate::sim::occupancy::RawCellOccupation;
use crate::sim::pathfinding::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneLevelGraph};
use crate::sim::snapshot::simulation_restore::restore_object_timers_after_player_load;
use crate::sim::world::Simulation;
use crate::sim::world::bind_shared_cell_dummy;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::restore_snapshot_process_state;
use crate::sim::world::techno_ai_cloak::restart_cloak_progress_after_player_load;
use crate::util::save_codec;
pub(crate) use simulation_restore::retains_snapshot_continuation;
pub(crate) use simulation_restore::validate_ares_state_for_load;

fn snapshot_layout() -> u32 {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        env!("JIMAO_SNAPSHOT_LAYOUT")
            .parse()
            .expect("JIMAO_SNAPSHOT_LAYOUT is a snapshot layout id")
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        static LAYOUT: OnceLock<u32> = OnceLock::new();
        *LAYOUT.get_or_init(traced_on_a_game_stack)
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn traced_on_a_game_stack() -> u32 {
    std::thread::Builder::new()
        .name("snapshot layout".into())
        .stack_size(crate::util::GAME_STACK_BYTES)
        .spawn(traced_snapshot_layout)
        .ok()
        .and_then(|trace| trace.join().ok())
        .unwrap_or_else(traced_snapshot_layout)
}

pub fn traced_snapshot_layout() -> u32 {
    let description = save_codec::layout::describe::<GameSnapshot>()
        .unwrap_or_else(|error| panic!("cannot describe the snapshot layout: {error}"));
    let digest = crate::util::sha256::sha256_bytes(description.as_bytes());
    u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 0x8000_0000
}

const SNAPSHOT_PRODUCT_MAGIC: [u8; 8] = *b"JIMAO\0\0\0";
const SNAPSHOT_ENVELOPE_VERSION: u32 = 2;
const EXACT_OFFLINE_SNAPSHOT_VERSION: u32 = 3;
const PREVIOUS_STOCK_LAYOUT: u32 = 0xE6A7_17AC;
const PREVIOUS_STOCK_EMPTY_TAILS: &[(&str, usize)] = &[
    // An absent production override and an empty map of type overrides.
    ("ProductionState", 1 + 8),
    // Twelve empty collections in the retired trigger state.
    ("TriggerRuntime", 12 * 8),
    // Twenty empty collections, an absent INI, and a disabled flag.
    ("Simulation", 20 * 8 + 2),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SavedCameoId {
    Object(InternedId),
    SuperWeapon(InternedId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSidebarOrder {
    owner: InternedId,
    strips: [Vec<SavedCameoId>; 4],

    flash_deadlines: [Vec<i32>; 4],
    redraw_until: i32,
    request_states: [Vec<u8>; 4],
    factory_links: [Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4],
    prediction_categories: Vec<crate::sim::production::ProductionCategory>,

    active_tab: u8,

    #[cfg(feature = "phobos")]
    sw_sidebar_expanded: bool,
}

impl SavedSidebarOrder {
    pub fn new(owner: InternedId, strips: [Vec<SavedCameoId>; 4]) -> Self {
        let flash_deadlines = std::array::from_fn(|index| vec![0; strips[index].len()]);
        let request_states = std::array::from_fn(|index| vec![0; strips[index].len()]);
        let factory_links = std::array::from_fn(|index| vec![None; strips[index].len()]);
        Self {
            owner,
            strips,
            flash_deadlines,
            redraw_until: 0,
            request_states,
            factory_links,
            prediction_categories: Vec::new(),
            active_tab: 0,

            #[cfg(feature = "phobos")]
            sw_sidebar_expanded: true,
        }
    }

    #[cfg(feature = "phobos")]
    pub fn sw_sidebar_expanded(&self) -> bool {
        self.sw_sidebar_expanded
    }

    #[cfg(feature = "phobos")]
    pub fn set_sw_sidebar_expanded(&mut self, expanded: bool) {
        self.sw_sidebar_expanded = expanded;
    }

    pub fn with_flash(mut self, deadlines: [Vec<i32>; 4], redraw_until: i32) -> Self {
        self.flash_deadlines = deadlines;
        self.redraw_until = redraw_until;
        self
    }

    pub fn with_requests(mut self, states: [Vec<u8>; 4]) -> Self {
        self.request_states = states;
        self
    }

    pub fn requests(&self) -> &[Vec<u8>; 4] {
        &self.request_states
    }

    pub fn with_factory_links(
        mut self,
        links: [Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4],
    ) -> Self {
        self.factory_links = links;
        self
    }

    pub fn factory_links(
        &self,
    ) -> &[Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4] {
        &self.factory_links
    }

    pub fn with_prediction_categories(
        mut self,
        categories: Vec<crate::sim::production::ProductionCategory>,
    ) -> Self {
        self.prediction_categories = categories;
        self
    }

    pub fn prediction_categories(&self) -> &[crate::sim::production::ProductionCategory] {
        &self.prediction_categories
    }

    pub fn with_active_tab(mut self, index: u8) -> Self {
        self.active_tab = index;
        self
    }

    pub fn active_tab(&self) -> u8 {
        self.active_tab
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn strips(&self) -> &[Vec<SavedCameoId>; 4] {
        &self.strips
    }

    pub fn into_parts(self) -> SavedSidebarOrderParts {
        SavedSidebarOrderParts {
            owner: self.owner,
            strips: self.strips,
            flash_deadlines: self.flash_deadlines,
            redraw_until: self.redraw_until,
            request_states: self.request_states,
            factory_links: self.factory_links,
            prediction_categories: self.prediction_categories,
            active_tab: self.active_tab,
            #[cfg(feature = "phobos")]
            sw_sidebar_expanded: self.sw_sidebar_expanded,
        }
    }
}

pub struct SavedSidebarOrderParts {
    pub owner: InternedId,
    pub strips: [Vec<SavedCameoId>; 4],
    pub flash_deadlines: [Vec<i32>; 4],
    pub redraw_until: i32,
    pub request_states: [Vec<u8>; 4],
    pub factory_links: [Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4],
    pub prediction_categories: Vec<crate::sim::production::ProductionCategory>,
    pub active_tab: u8,
    #[cfg(feature = "phobos")]
    pub sw_sidebar_expanded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTacticalView {

    pub view_center_world_pixels: [f32; 2],
    pub zoom: f32,
    pub focus_start: [i32; 2],
    pub focus_target: [i32; 2],
    pub focus_rate_bits: u32,
    pub focus_progress_bits: u32,
    pub last_ai_frame: u32,
}

#[derive(Serialize, Deserialize)]
pub struct GameSnapshot {

    pub product_magic: [u8; 8],

    pub envelope_version: u32,

    pub layout: u32,

    pub description: String,

    pub map_hash: u64,

    pub rules_hash: u64,

    pub tick: u64,

    pub save_timestamp: u64,

    pub map_name: String,

    compatibility: RulesCompatibility,

    #[cfg(not(any(test, feature = "test-support")))]
    sim: Simulation,

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) sim: Simulation,

    pub sinking_waterlines: Vec<(u64, i16)>,

    pub anim_intensities: Vec<(u64, i32)>,

    sidebar_order: Option<SavedSidebarOrder>,
    tactical_view: Option<SavedTacticalView>,
    local_view: Option<SavedLocalView>,
    scenario_resources: Option<SavedScenarioResources>,
    continuation: Option<SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
    #[serde(skip)]
    exact_main_rng: Option<crate::sim::rng::SimRng>,
}

#[derive(Serialize, Deserialize)]
struct SnapshotContinuation<Hierarchy> {
    zone_levels: Option<Hierarchy>,
    fallback_cell: SavedSharedCellDummy,
    raw_occupation: RawCellOccupation,
    reservation_mask: u128,
    kamikaze_timer: crate::sim::timer::CdTimer,
}

fn supports_exact_snapshot(session: &crate::sim::scenario_session::ScenarioSession) -> bool {
    session.uses_jol_frames()
        || (!session.execution_topology().is_lockstep() && !retains_snapshot_continuation(session))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct GameSnapshotHeader {
    pub product_magic: [u8; 8],
    pub envelope_version: u32,
    pub layout: u32,
    pub description: String,
    pub map_hash: u64,
    pub rules_hash: u64,
    pub tick: u64,
    pub save_timestamp: u64,
    pub map_name: String,
    compatibility: RulesCompatibility,
}

#[derive(Deserialize)]
struct LegacyGameSnapshotHeader {
    product_magic: [u8; 8],
    envelope_version: u32,
    version: u32,
    description: String,
    map_hash: u64,
    rules_hash: u64,
    tick: u64,
    save_timestamp: u64,
    map_name: String,
}

#[derive(Serialize, Deserialize)]
struct GameSnapshotPreamble {
    product_magic: [u8; 8],
    envelope_version: u32,
    layout: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("save has no bound scenario resource inputs")]
    MissingScenarioResources,
    #[error("save has no retained local view")]
    MissingLocalView,
    #[error("snapshot contains an invalid simulation random number cursor")]
    InvalidRandomCursor,
    #[error("snapshot map continuation does not match the saved scenario rules and authority")]
    InvalidContinuation,
    #[error("snapshot product identity {found:?} is not a JIMAO save")]
    ProductMismatch { found: [u8; 8] },
    #[error("snapshot format version {found} is incompatible with this build's version {expected}")]
    EnvelopeVersionMismatch { expected: u32, found: u32 },
    #[error("save layout {found:#010x} does not match this build's {expected:#010x}")]
    LayoutMismatch { expected: u32, found: u32 },
    #[error("snapshot capability {found:?} does not match this build's {expected:?}")]
    CapabilityMismatch {
        expected: RulesCompatibility,
        found: RulesCompatibility,
    },
    #[error("map hash {found:#018x} does not match active map {expected:#018x}")]
    MapMismatch { expected: u64, found: u64 },
    #[error("rules hash {found:#018x} does not match active rules {expected:#018x}")]
    RulesMismatch { expected: u64, found: u64 },
    #[cfg(any(test, feature = "test-support"))]
    #[error("snapshot map name {found:?} does not match active map {expected:?}")]
    MapNameMismatch { expected: String, found: String },
    #[error(
        "snapshot header tick {header_tick} does not match serialized simulation tick {simulation_tick}"
    )]
    TickMetadataMismatch {
        header_tick: u64,
        simulation_tick: u64,
    },
    #[error(
        "snapshot header map name {header_map_name:?} does not match serialized session map name {simulation_map_name:?}"
    )]
    MapNameMetadataMismatch {
        header_map_name: String,
        simulation_map_name: String,
    },
    #[error("deserialization failed: {0}")]
    DeserializeFailed(#[from] save_codec::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotRestoreError {
    #[error(transparent)]
    Factory(#[from] crate::sim::production::FactoryRestoreError),
    #[error(transparent)]
    Tiberium(#[from] crate::rules::overlay_types::TiberiumImageError),
    #[error("object {object_id} has invalid attached stats: {reason}")]
    InvalidAttachedStatsState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid retained foundation for object {object_id}")]
    InvalidFoundation { object_id: u64 },
    #[error("invalid saved live Cell Land: {0}")]
    InvalidSavedCellLand(String),
    #[error("invalid UnitDelivery snapshot state: {0}")]
    InvalidUnitDelivery(&'static str),
    #[error("invalid paid two-stage selection: {0}")]
    InvalidPaidSuperWeaponSelection(&'static str),
    #[error("invalid superweapon launch history: {0}")]
    InvalidSuperWeaponLaunchHistory(&'static str),
    #[error("invalid detached Particle {object_id}: {reason}")]
    InvalidDetachedParticleState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid saved VoxelAnimType damage identity")]
    InvalidVoxelTypeDamage,
    #[error("invalid saved VoxelAnim {object_id} type identity")]
    InvalidVoxelAnimType { object_id: u64 },
    #[error("invalid saved TechnoType TechLevel state: {reason}")]
    InvalidTypeTechLevels { reason: String },
    #[error("invalid scalable Bullet runtime: {0}")]
    InvalidScalableProjectileRuntime(&'static str),
    #[error("invalid radiation site order: {0}")]
    InvalidRadiationSiteOrder(&'static str),
    #[error("invalid saved Spotlight {object_id}: {reason}")]
    InvalidSpotlightState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid saved DiskLaser {object_id}: {reason}")]
    InvalidDiskLaserState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("entity {object_id} has invalid Tesla charging state: {reason}")]
    InvalidTeslaChargingState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("entity {object_id} has invalid Unit follower state: {reason}")]
    InvalidUnitFollowerState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid saved planning graph: {reason}")]
    InvalidPlanningReferences { reason: &'static str },
    #[error("non-Building entity {owner_id} retains animation slot {slot}")]
    InvalidBuildingAnimSlotOwner { owner_id: u64, slot: u8 },
    #[error("Building {owner_id} slot {slot} references missing AnimStore object {anim_id}")]
    MissingBuildingSlotAnim {
        owner_id: u64,
        slot: u8,
        anim_id: u64,
    },
    #[error(
        "animation {anim_id} belongs to both Building {first_owner} slot {first_slot} and Building {second_owner} slot {second_slot}"
    )]
    DuplicateBuildingSlotAnim {
        anim_id: u64,
        first_owner: u64,
        first_slot: u8,
        second_owner: u64,
        second_slot: u8,
    },
    #[error("invalid saved Cell list: {reason}")]
    InvalidCellMembership { reason: String },
    #[error("saved current house {owner} is absent from the HouseClass registry")]
    InvalidCurrentHouse {
        owner: crate::sim::intern::InternedId,
    },
    #[error("invalid saved frame continuation: {reason}")]
    InvalidFrameContinuation { reason: &'static str },
    #[error("invalid saved multiplayer session: {reason}")]
    InvalidMultiplayerSession { reason: &'static str },
    #[error("invalid saved control authority: {0}")]
    InvalidControlAuthority(#[from] crate::sim::control_authority::ControlGrantError),
    #[error("invalid saved factory-source Country reference: {reason}")]
    InvalidFactoryCountry { reason: &'static str },
    #[error("entity {object_id} is a live infantryman with the dying mark")]
    InvalidInfantryDyingMark { object_id: u64 },
    #[error("house {owner} has invalid serialized outcome state: {reason}")]
    InvalidHouseOutcomeState {
        owner: crate::sim::intern::InternedId,
        reason: &'static str,
    },
    #[error("house {owner} has invalid produced history: {reason}")]
    InvalidHouseProductionHistory {
        owner: crate::sim::intern::InternedId,
        reason: &'static str,
    },
    #[error("house {owner} has invalid native scenario name state: {reason}")]
    InvalidHouseScenarioName {
        owner: crate::sim::intern::InternedId,
        reason: &'static str,
    },
    #[error("{registry} contains reserved object id 0")]
    ReservedObjectId { registry: &'static str },
    #[error(
        "{registry} registry key {registry_id} does not match the object's serialized id {object_id}"
    )]
    ObjectIdentityMismatch {
        registry: &'static str,
        registry_id: u64,
        object_id: u64,
    },
    #[error("object id {object_id} is registered by both {first_registry} and {second_registry}")]
    DuplicateObjectIdentity {
        object_id: u64,
        first_registry: &'static str,
        second_registry: &'static str,
    },
    #[error("next object id {next_id} is not after the highest restored object id {highest_id}")]
    ObjectIdCounterBehind { next_id: u64, highest_id: u64 },
    #[error("LogicVector contains duplicate object id {object_id}")]
    DuplicateLogicIdentity { object_id: u64 },
    #[error("LogicVector object id {object_id} has no restored registry identity")]
    MissingLogicIdentity { object_id: u64 },
    #[error("DisplayClass object id {object_id} has no restored registry identity")]
    MissingDisplayIdentity { object_id: u64 },
    #[error("saved Terrain {object_id} references unresolved type {type_name}")]
    MissingTerrainType { object_id: u64, type_name: String },
    #[error(
        "this save is damaged and cannot be loaded: its saved {registry} {object_id} field {field} \
         names interned id {id}, which the save's own name table does not hold"
    )]
    UnknownInternedId {
        registry: &'static str,
        object_id: u64,
        field: &'static str,
        id: u32,
    },
    #[error(transparent)]
    UnknownSavedId(#[from] saved_ids::SavedIdError),
    #[error("live {registry} object id {object_id} is absent from LogicVector")]
    MissingRequiredLogicIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("inactive {registry} object id {object_id} remains in LogicVector")]
    InactiveLogicIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("runtime Smudge {object_id} has not completed constructor UnInit")]
    InvalidSmudgeLifetime { object_id: u64 },
    #[error("terminal {registry} object id {object_id} is absent from PendingDeleteList")]
    MissingDeferredDeleteIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("PendingDeleteList {registry} object id {object_id} remains in LogicVector")]
    DeferredDeleteLogicIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("PendingDeleteList {registry} identity {identity} has no restored owner")]
    UnresolvedDeferredDeleteTicket {
        registry: &'static str,
        identity: u64,
    },
    #[error("this save is damaged and cannot be loaded: {reason}")]
    InvalidTeamState { reason: &'static str },
    #[error("restored trigger runtime is inconsistent: {reason}")]
    InvalidTriggerRuntime { reason: String },
    #[error(
        "{source_registry} object {source_id} field {field} references missing {target_registry} object {target_id}"
    )]
    UnresolvedObjectReference {
        source_registry: &'static str,
        source_id: u64,
        field: &'static str,
        target_registry: &'static str,
        target_id: u64,
    },
    #[error(
        "carrier {carrier_id} has {passenger_count} passengers but {size_count} saved Size entries"
    )]
    PassengerSizeCountMismatch {
        carrier_id: u64,
        passenger_count: usize,
        size_count: usize,
    },
    #[error(
        "carrier {carrier_id} saved CargoTotalSize {saved_total}, but its ordered passenger Sizes produce {computed_total}"
    )]
    PassengerSizeTotalMismatch {
        carrier_id: u64,
        saved_total: i32,
        computed_total: i32,
    },
    #[error("snapshot restore requires the {component}")]
    MissingMapAuthorityComponent { component: &'static str },
    #[error(
        "snapshot overlay grid is {overlay_width}x{overlay_height}, but restored terrain is {terrain_width}x{terrain_height}"
    )]
    MapAuthorityDimensionMismatch {
        overlay_width: u16,
        overlay_height: u16,
        terrain_width: u16,
        terrain_height: u16,
    },
    #[error(
        "snapshot overlay grid storage has {found} cells, but its dimensions require {expected}"
    )]
    MapAuthorityCellStorageMismatch { expected: usize, found: usize },
    #[error(
        "snapshot retained wall-neighbor storage has {found} cells, but its dimensions require {expected}"
    )]
    RetainedWallNeighborStorageMismatch { expected: usize, found: usize },
    #[error("snapshot navigation could not be published from retained map authority")]
    NavigationAuthorityPublicationFailed,
    #[error("snapshot custom map continuation is invalid: {0}")]
    InvalidCustomMapContinuation(&'static str),
    #[error("snapshot terrain assets could not be prepared: {reason}")]
    TerrainAssetPreparationFailed { reason: String },
    #[error("snapshot real-cell bridge flags do not match restored CellClass allocation")]
    RealCellBridgeFlagAuthorityMismatch,
    #[error(
        "snapshot dynamic terrain cell ({rx},{ry}) is absent from restored CellClass allocation"
    )]
    DynamicTerrainCellMissing { rx: u16, ry: u16 },
}

#[derive(Debug)]
pub struct SnapshotMapRestoreOutput {
    pub occupied_overlays: Vec<crate::map::overlay::OverlayEntry>,
    pub native_tiberium_stats: crate::sim::ore_growth::NativeTiberiumRebuildStats,
}

pub type SnapshotTerrainAssetPreparation<'a> = dyn FnMut(
        &mut crate::map::resolved_terrain::ResolvedTerrainGrid,
        &mut crate::sim::rng::SimRng,
        i32,
    ) -> Result<(), String>
    + 'a;

pub enum PlayerSaveCells<'borrow, 'assets> {
    Saved {
        land: crate::map::resolved_terrain::SavedCellLandValues,
        prepare_assets: &'borrow mut SnapshotTerrainAssetPreparation<'assets>,
    },

    #[cfg(any(test, feature = "test-support"))]
    FixtureBaseline,
}

type SavedPresentationRef<'a> = (
    &'a [(u64, i16)],
    &'a [(u64, i32)],
    Option<&'a SavedSidebarOrder>,
    Option<&'a SavedTacticalView>,
    Option<&'a SavedLocalView>,
    Option<&'a SavedScenarioResourcesRef<'a>>,
);

#[derive(Serialize)]
struct GameSnapshotRef<'a> {
    product_magic: [u8; 8],
    envelope_version: u32,
    layout: u32,
    description: String,
    map_hash: u64,
    rules_hash: u64,
    tick: u64,
    save_timestamp: u64,
    map_name: String,
    compatibility: RulesCompatibility,
    sim: &'a Simulation,
    sinking_waterlines: &'a [(u64, i16)],
    anim_intensities: &'a [(u64, i32)],
    sidebar_order: Option<&'a SavedSidebarOrder>,
    tactical_view: Option<&'a SavedTacticalView>,
    local_view: Option<&'a SavedLocalView>,
    scenario_resources: Option<&'a SavedScenarioResourcesRef<'a>>,
    continuation: Option<SnapshotContinuation<&'a [ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
}

impl GameSnapshot {
    fn serialize(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        map_name: &str,
        description: &str,
        save_timestamp: u64,
        presentation: SavedPresentationRef<'_>,
    ) -> Result<Vec<u8>, save_codec::Error> {

        let (
            sinking_waterlines,
            anim_intensities,
            sidebar_order,
            tactical_view,
            local_view,
            scenario_resources,
        ) = presentation;
        let exact = scenario_resources.is_some() && supports_exact_snapshot(&sim.session);
        let snapshot = GameSnapshotRef {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: if exact {
                EXACT_OFFLINE_SNAPSHOT_VERSION
            } else {
                SNAPSHOT_ENVELOPE_VERSION
            },
            layout: snapshot_layout(),
            description: description.to_string(),
            map_hash,
            rules_hash,
            tick: sim.session.tick(),
            save_timestamp,
            map_name: map_name.to_string(),
            compatibility: scenario_resources
                .map_or_else(RulesCompatibility::default, |resources| {
                    resources.compatibility()
                }),
            sim,
            sinking_waterlines,
            anim_intensities,
            sidebar_order,
            tactical_view,
            local_view,
            scenario_resources,
            continuation: (exact || retains_snapshot_continuation(&sim.session)).then(|| {
                SnapshotContinuation {
                    zone_levels: sim.zone_grid.as_ref().map(|zones| zones.saved_hierarchy()),
                    fallback_cell: effective_shared_cell_dummy(
                        sim.resolved_terrain.as_ref(),
                        &sim.shared_cell_dummy,
                    )
                    .saved_continuation(),
                    raw_occupation: sim.substrate.raw_cell_occupation.saved_fallback_cell(),
                    reservation_mask: sim.substrate.base_reservations.dummy_mask(),
                    kamikaze_timer: sim.kamikaze.saved_continuation_timer(),
                }
            }),
        };
        let mut bytes = save_codec::serialize(&snapshot)?;
        if exact {
            // 기존 본문 레이아웃을 유지하면서 이어서 사용할 난수 커서를 끝에 덧붙인다.
            bytes.extend_from_slice(&save_codec::serialize(&*sim.main_rng)?);
        }
        Ok(bytes)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save_validated(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        description: &str,
        save_timestamp: u64,
    ) -> Vec<u8> {
        Self::save_validated_with_presentation(
            sim,
            map_hash,
            rules_hash,
            description,
            save_timestamp,
            &[],
            &[],
            None,
            None,
            None,
            None,
        )
        .expect("serialize snapshot fixture")
    }

    pub fn save_validated_with_presentation(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        description: &str,
        save_timestamp: u64,
        sinking_waterlines: &[(u64, i16)],
        anim_intensities: &[(u64, i32)],
        sidebar_order: Option<&SavedSidebarOrder>,
        tactical_view: Option<&SavedTacticalView>,
        local_view: Option<&SavedLocalView>,
        scenario_resources: Option<&SavedScenarioResourcesRef<'_>>,
    ) -> Result<Vec<u8>, save_codec::Error> {
        Self::serialize(
            sim,
            map_hash,
            rules_hash,
            sim.session.map_name(),
            description,
            save_timestamp,
            (
                sinking_waterlines,
                anim_intensities,
                sidebar_order,
                tactical_view,
                local_view,
                scenario_resources,
            ),
        )
    }

    pub fn session(&self) -> &crate::sim::scenario_session::ScenarioSession {
        self.sim.session()
    }

    pub fn has_pending_game_speed_input(&self) -> bool {
        self.sim.pending_command_snapshot().iter().any(|command| {
            matches!(
                command.payload,
                crate::sim::command::Command::SetGameSpeed { .. }
            )
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn into_simulation_for_test(self) -> Simulation {
        self.sim
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_references_for_test(self) -> Result<Simulation, SnapshotRestoreError> {
        let mut simulation = self.sim;
        simulation.restore_after_snapshot_load()?;
        Ok(simulation)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_checkpoint_map_for_test(
        self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        terrain: crate::map::resolved_terrain::ResolvedTerrainGrid,
        speed: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    ) -> Result<Simulation, SnapshotRestoreError> {
        let mut simulation = self.restore_references_for_test()?;
        simulation.rebuild_caches_after_load(terrain, speed, rules);
        simulation.restore_map_authority_after_snapshot_load(rules, overlay_registry, None)?;
        Ok(simulation)
    }

    pub fn restore_player_world(
        self,
        process: crate::sim::world::SnapshotProcessState<'_>,
        rules: &crate::rules::ruleset::RuleSet,
        terrain_template: crate::map::resolved_terrain::ResolvedTerrainGrid,
        terrain_speed_config: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
        cells: PlayerSaveCells<'_, '_>,
    ) -> Result<(Simulation, SnapshotMapRestoreOutput), SnapshotRestoreError> {
        let overlay_registry = rules.overlay_registry();
        let mut simulation = self.sim;
        let exact_main_rng = self.exact_main_rng;
        let exact_resume = exact_main_rng.is_some();
        let retain_continuation = exact_resume || retains_snapshot_continuation(&simulation.session);
        if retain_continuation != self.continuation.is_some() {
            return Err(SnapshotRestoreError::InvalidCustomMapContinuation(
                "presence differs from the saved scenario rules and authority",
            ));
        }
        simulation.validate_saved_interned_ids()?;

        let interned = simulation.interner.len();
        saved_ids::check_saved_interned_ids(&self.sidebar_order, interned)?;
        saved_ids::check_saved_interned_ids(&self.continuation, interned)?;
        restore_snapshot_process_state(
            &mut simulation.substrate.raw_cell_occupation,
            &mut simulation.session,
            &mut simulation.main_rng,
            &mut simulation.mapgen_rng,
            &mut simulation.resolved_terrain,
            &mut simulation.shared_cell_dummy,
            process,
            retain_continuation,
        );

        bind_shared_cell_dummy(
            &mut simulation.resolved_terrain,
            &mut simulation.shared_cell_dummy,
            crate::map::resolved_terrain::SharedCellDummy::fresh(),
        );
        if !retain_continuation {
            reconstruct_cellclass_dummy_for_map_resize(
                &mut simulation.substrate.raw_cell_occupation,
                &mut simulation.substrate.base_reservations,
                simulation.resolved_terrain.as_ref(),
                &simulation.shared_cell_dummy,
                &mut simulation.trigger_runtime,
            );

            restart_cloak_progress_after_player_load(
                &mut simulation.substrate,
                simulation.session.binary_frame(),
            );
            restore_object_timers_after_player_load(
                &mut simulation.substrate,
                simulation.session.binary_frame(),
            );
        }
        validate_ares_state_for_load(
            &simulation.substrate.entities,
            &simulation.super_weapons,
            &simulation.unit_deliveries,
            rules.ares(),
        )?;
        simulation.restore_snapshot_references(retain_continuation)?;
        crate::sim::production::validate_restored_factory_state(
            &simulation.substrate.entities,
            &simulation.interner,
            &simulation.production,
            rules,
        )?;
        simulation.rebuild_caches_after_load(terrain_template, terrain_speed_config, rules);

        let map_restore = match cells {
            PlayerSaveCells::Saved {
                land,
                prepare_assets,
            } => simulation.restore_map_authority_after_user_load(
                rules,
                overlay_registry,
                Some(prepare_assets),
                land,
                retain_continuation,
                exact_resume,
            )?,
            #[cfg(any(test, feature = "test-support"))]
            PlayerSaveCells::FixtureBaseline => simulation
                .restore_map_authority_after_snapshot_load(rules, overlay_registry, None)?,
        };

        intern_rule_type_ids(&mut simulation.interner, rules);
        simulation.resolve_type_handles(rules);
        rebuild_lighting_sources_after_load(
            &simulation.substrate.entities,
            &simulation.interner,
            &simulation.session,
            &mut simulation.lighting_sources,
            rules,
        );

        if !retain_continuation {
            reinitialize_lighting_after_user_load(
                &mut simulation.session,
                &mut simulation.lighting_sources,
                &simulation.lightning_storm,
                &simulation.psychic_dominator,
            );
            refresh_animated_tiberium_after_load(
                &mut simulation.substrate.anims,
                &simulation.interner,
                &simulation.resolved_terrain,
                &simulation.shared_cell_dummy,
                simulation.overlay_grid.as_ref(),
                rules,
                overlay_registry,
            )?;
        }
        if let Some(continuation) = self.continuation {
            continuation.restore(&mut simulation)?;
        }
        if let Some(main_rng) = exact_main_rng {
            // 지형 그림을 다시 결합할 때 사용한 난수는 대국의 다음 입력에 영향을 주지 않는다.
            *simulation.main_rng = main_rng;
        }

        Ok((simulation, map_restore))
    }

    pub fn sidebar_order(&self) -> Option<&SavedSidebarOrder> {
        self.sidebar_order.as_ref()
    }

    pub fn tactical_view(&self) -> Option<&SavedTacticalView> {
        self.tactical_view.as_ref()
    }

    pub fn take_local_view(&mut self) -> Option<SavedLocalView> {
        self.local_view.take()
    }

    pub fn take_scenario_resources(&mut self) -> Option<SavedScenarioResources> {
        self.scenario_resources.take()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        map_name: &str,
        save_timestamp: u64,
    ) -> Vec<u8> {
        Self::serialize(
            sim,
            map_hash,
            rules_hash,
            map_name,
            map_name,
            save_timestamp,
            (&[], &[], None, None, None, None),
        )
        .expect("serialize snapshot fixture")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn load_unchecked(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        let _ = Self::read_header(bytes)?;
        Self::decode_payload(bytes)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn load(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        Self::load_unchecked(bytes)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn load_validated(
        bytes: &[u8],
        expected_map_hash: u64,
        expected_rules_hash: u64,
        expected_map_name: &str,
    ) -> Result<GameSnapshot, SnapshotError> {
        let header = Self::read_header(bytes)?;
        if header.map_hash != expected_map_hash {
            return Err(SnapshotError::MapMismatch {
                expected: expected_map_hash,
                found: header.map_hash,
            });
        }
        if header.rules_hash != expected_rules_hash {
            return Err(SnapshotError::RulesMismatch {
                expected: expected_rules_hash,
                found: header.rules_hash,
            });
        }
        if header.map_name != expected_map_name {
            return Err(SnapshotError::MapNameMismatch {
                expected: expected_map_name.to_string(),
                found: header.map_name,
            });
        }

        Self::deserialize_admitted(bytes)
    }

    pub fn load_with_resources(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        Self::read_header(bytes)?;
        let snapshot = Self::deserialize_admitted(bytes)?;
        snapshot.require_player_resources()?;
        Ok(snapshot)
    }

    fn require_player_resources(&self) -> Result<&SavedScenarioResources, SnapshotError> {
        let resources = self
            .scenario_resources
            .as_ref()
            .ok_or(SnapshotError::MissingScenarioResources)?;
        if resources.map().map_hash() != self.map_hash {
            return Err(SnapshotError::MapMismatch {
                expected: resources.map().map_hash(),
                found: self.map_hash,
            });
        }
        if self.local_view.is_none() {
            return Err(SnapshotError::MissingLocalView);
        }
        Ok(resources)
    }

    fn deserialize_admitted(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        let mut snapshot = Self::decode_payload(bytes)?;
        Self::validate_admitted(&mut snapshot)?;
        Ok(snapshot)
    }

    fn decode_payload(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;
        let (mut snapshot, remainder) = if preamble.layout == PREVIOUS_STOCK_LAYOUT {
            save_codec::deserialize_with_retired_empty_tails::<Self>(bytes, PREVIOUS_STOCK_EMPTY_TAILS)?
        } else {
            save_codec::deserialize_with_remainder::<Self>(bytes)?
        };
        if snapshot.envelope_version == EXACT_OFFLINE_SNAPSHOT_VERSION {
            let (rng, unexpected) = save_codec::deserialize_with_remainder(remainder)?;
            if !supports_exact_snapshot(&snapshot.sim.session) || !unexpected.is_empty() {
                return Err(SnapshotError::InvalidContinuation);
            }
            snapshot.exact_main_rng = Some(rng);
        } else if snapshot.sim.session.uses_jol_frames() {
            return Err(SnapshotError::InvalidContinuation);
        } else if !retains_snapshot_continuation(&snapshot.sim.session) {
            *snapshot.sim.scenario_rng = crate::sim::rng::SimRng::new(0);
            *snapshot.sim.mapgen_rng = crate::sim::rng::SimRng::new(0);
        }
        Ok(snapshot)
    }

    fn validate_admitted(snapshot: &mut GameSnapshot) -> Result<(), SnapshotError> {

        if snapshot.tick != snapshot.sim.session.tick() {
            return Err(SnapshotError::TickMetadataMismatch {
                header_tick: snapshot.tick,
                simulation_tick: snapshot.sim.session.tick(),
            });
        }
        if snapshot.map_name != snapshot.sim.session.map_name() {
            return Err(SnapshotError::MapNameMetadataMismatch {
                header_map_name: snapshot.map_name.clone(),
                simulation_map_name: snapshot.sim.session.map_name().to_owned(),
            });
        }

        let retain_continuation = snapshot.exact_main_rng.is_some()
            || retains_snapshot_continuation(&snapshot.sim.session);
        if retain_continuation != snapshot.continuation.is_some() {
            return Err(SnapshotError::InvalidContinuation);
        }
        if retain_continuation {
            if !snapshot.sim.scenario_rng.valid_checkpoint()
                || !snapshot.sim.mapgen_rng.valid_checkpoint()
                || snapshot
                    .exact_main_rng
                    .as_ref()
                    .is_some_and(|rng| !rng.valid_checkpoint())
            {
                return Err(SnapshotError::InvalidRandomCursor);
            }
        } else {
            snapshot.sim.reset_planning_after_player_load();
        }
        Ok(())
    }

    pub fn read_header(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;
        Self::validate_version(preamble.envelope_version)?;
        if !supported_layout(preamble.layout) {
            return Err(SnapshotError::LayoutMismatch {
                expected: snapshot_layout(),
                found: preamble.layout,
            });
        }
        Self::read_compatible_header(bytes)
    }

    fn read_compatible_header(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
        let header: GameSnapshotHeader = save_codec::deserialize(bytes)?;
        if !header.compatibility.matches_build() {
            return Err(SnapshotError::CapabilityMismatch {
                expected: RulesCompatibility::default(),
                found: header.compatibility,
            });
        }
        Ok(header)
    }

    pub fn read_metadata(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;

        if preamble.envelope_version != 1 {
            Self::validate_version(preamble.envelope_version)?;
        }

        if preamble.envelope_version == 1 && preamble.layout < 459 {
            let header: LegacyGameSnapshotHeader = save_codec::deserialize(bytes)?;
            return Ok(GameSnapshotHeader {
                product_magic: header.product_magic,
                envelope_version: header.envelope_version,
                layout: header.version,
                description: header.description,
                map_hash: header.map_hash,
                rules_hash: header.rules_hash,
                tick: header.tick,
                save_timestamp: header.save_timestamp,
                map_name: header.map_name,

                compatibility: RulesCompatibility::Retail,
            });
        }
        Ok(save_codec::deserialize(bytes)?)
    }

    fn read_preamble(bytes: &[u8]) -> Result<GameSnapshotPreamble, SnapshotError> {
        let preamble: GameSnapshotPreamble = save_codec::deserialize(bytes)?;
        if preamble.product_magic != SNAPSHOT_PRODUCT_MAGIC {
            return Err(SnapshotError::ProductMismatch {
                found: preamble.product_magic,
            });
        }
        Ok(preamble)
    }

    fn validate_version(found: u32) -> Result<(), SnapshotError> {
        if !matches!(found, SNAPSHOT_ENVELOPE_VERSION | EXACT_OFFLINE_SNAPSHOT_VERSION) {
            return Err(SnapshotError::EnvelopeVersionMismatch {
                expected: EXACT_OFFLINE_SNAPSHOT_VERSION,
                found,
            });
        }
        Ok(())
    }
}

impl SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]> {
    fn restore(self, sim: &mut Simulation) -> Result<(), SnapshotRestoreError> {
        use SnapshotRestoreError::InvalidCustomMapContinuation;

        match (sim.zone_grid.as_mut(), self.zone_levels) {
            (Some(zones), Some(levels)) => zones
                .restore_saved_hierarchy(levels)
                .map_err(InvalidCustomMapContinuation)?,
            (None, None) => {}
            _ => {
                return Err(InvalidCustomMapContinuation(
                    "zone history is missing or unexpected",
                ));
            }
        }
        let terrain = sim
            .resolved_terrain
            .as_ref()
            .ok_or(InvalidCustomMapContinuation("bound map terrain is missing"))?;

        effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
            .restore_saved_continuation(self.fallback_cell, terrain)
            .map_err(InvalidCustomMapContinuation)?;
        sim.substrate
            .raw_cell_occupation
            .restore_saved_fallback_cell(self.raw_occupation, &sim.houses)
            .map_err(InvalidCustomMapContinuation)?;
        sim.substrate
            .base_reservations
            .restore_saved_dummy_mask(self.reservation_mask);
        sim.kamikaze.restore_continuation_timer(self.kamikaze_timer);
        Ok(())
    }
}

fn supported_layout(layout: u32) -> bool {
    layout == snapshot_layout() || layout == PREVIOUS_STOCK_LAYOUT
}

impl GameSnapshotHeader {
    pub fn compatibility(&self) -> RulesCompatibility {
        self.compatibility
    }

    pub fn is_compatible(&self) -> bool {
        matches!(self.envelope_version, SNAPSHOT_ENVELOPE_VERSION | EXACT_OFFLINE_SNAPSHOT_VERSION)
            && supported_layout(self.layout)
            && self.compatibility.matches_build()
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests;
