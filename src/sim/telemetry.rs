use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::cheat_flags;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::trainer_available;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::trainer_owner;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::trainer_power_forced;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::trainer_unavailable_reason;
use crate::sim::intern::InternedId;
use crate::sim::movement::path_batch::path_batch_stats;
use crate::sim::production::PRODUCTION_STEPS;
use crate::sim::world::Simulation;

pub const TELEMETRY_SCHEMA_VERSION: u32 = 32;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReportHouseRow {
    pub name: String,
    pub is_human: bool,
    pub passive: bool,
    pub structures: u32,
    pub credits: i32,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReportPoint {
    pub tick: u64,
    pub entities_total: u32,
    pub map_width: u16,
    pub map_height: u16,
    pub houses: Vec<ReportHouseRow>,
    pub timing: Option<TimingSample>,
    pub profile: Option<crate::sim::frame_profile::FrameProfileReport>,
    pub render: Option<crate::sim::telemetry::RenderTimingReport>,
    pub path_batch: Option<crate::sim::movement::PathBatchStats>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MatchHistorySample {
    pub tick: u64,

    pub tick_ms: f32,
    pub peak_ms: f32,
    pub entities: u32,
    pub houses: u32,

    pub path_batch: Option<crate::sim::movement::PathBatchStats>,
}

pub const TELEMETRY_MAX_SPOTS: usize = 20_000;

pub const TELEMETRY_MAX_ROSTER: usize = 16;

pub const TELEMETRY_MAX_HOUSES: usize = 32;
pub const TELEMETRY_MAX_PRODUCTION: usize = 8;
pub const TELEMETRY_MAX_QUEUE: usize = 8;
pub const TELEMETRY_MAX_SQUADS: usize = 16;
pub const TELEMETRY_MAX_COMPOSITION: usize = 8;
pub const TELEMETRY_MAX_BASE_PLAN: usize = 32;

pub const TELEMETRY_MAX_NAME_BYTES: usize = 64;

#[cfg(all(test, tests_sim_t_z))]
#[path = "telemetry_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CategoryCounts {
    pub unit: u32,
    pub infantry: u32,
    pub aircraft: u32,
    pub structure: u32,
}

impl CategoryCounts {

    pub fn total(&self) -> u32 {
        self.unit
            .saturating_add(self.infantry)
            .saturating_add(self.aircraft)
            .saturating_add(self.structure)
    }

    pub(crate) fn add(&mut self, category: EntityCategory) {
        match category {
            EntityCategory::Unit => self.unit = self.unit.saturating_add(1),
            EntityCategory::Infantry => self.infantry = self.infantry.saturating_add(1),
            EntityCategory::Aircraft => self.aircraft = self.aircraft.saturating_add(1),
            EntityCategory::Structure => self.structure = self.structure.saturating_add(1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HousePopulation {

    pub name: String,

    pub side_index: i32,

    pub side_name: Option<String>,

    pub difficulty: String,
    pub is_human: bool,

    pub passive: bool,
    pub counts: CategoryCounts,

    pub color: Option<[u8; 3]>,

    pub credits: i32,

    pub power_output: i32,

    pub power_drain: i32,

    pub low_power: bool,

    pub spent: i32,

    pub score: i32,

    pub defeated: bool,

    pub base_center: Option<(u16, u16)>,

    pub roster: Vec<TypeCount>,

    pub production: Vec<ProductionLine>,

    pub squads: Vec<AiSquad>,

    pub base_plan: Vec<BasePlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TypeCount {

    pub type_name: String,
    pub category: EntityCategory,
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EntitySpot {

    pub x: f32,

    pub y: f32,

    pub z: u8,
    pub category: EntityCategory,

    pub owner_index: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainGrid {
    pub width: u16,
    pub height: u16,

    pub levels: String,

    pub land_types: String,

    pub slope_types: String,

    pub deck_rises: String,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NetworkSample {

    pub backlog_frames: u32,

    pub catching_up: bool,

    pub skipped_draws: u64,

    pub relay_slowed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TimingSample {

    pub tick_ms: f32,

    pub p50_ms: f32,

    pub p99_ms: f32,

    pub budget_ms: Option<f32>,

    pub budget_utilization: Option<f32>,

    pub fps: f32,

    pub tick_hz: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EntityDesc {
    pub type_name: String,

    pub category: String,
    pub owner: String,
    pub hp: i32,
    pub max_hp: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LandRow {
    pub speed_type: String,
    pub cost: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PathStep {
    pub cell: (u16, u16),
    pub walkable: bool,

    pub first: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MinerDebug {
    pub kind: String,
    pub state: String,
    pub cargo: u32,
    pub capacity: u32,
    pub stage: i32,
    pub rate: i32,
    pub harvesting: bool,
    pub archived_ore: Option<(u16, u16)>,
    pub teleport_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelectedDebug {
    pub stable_id: u64,
    pub type_name: String,
    pub cell: (u16, u16),

    pub sub: (u16, u16),
    pub moving: bool,
    pub path_steps_left: u32,
    pub path_blocked: bool,
    pub goal: Option<(u16, u16)>,

    pub path_preview: Vec<PathStep>,
    pub miner: Option<MinerDebug>,
    #[cfg(feature = "debug-tools")]
    #[serde(default)]
    pub inspector_active: bool,
    #[cfg(feature = "debug-tools")]
    #[serde(default)]
    pub events: Vec<DebugEventReport>,
}

#[cfg(feature = "debug-tools")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DebugEventReport {
    pub tick: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DebugPanel {

    pub cursor_cell: Option<(u16, u16)>,

    pub cursor_elevation: u8,

    pub grid: Option<(u16, u16)>,

    pub cursor_walkable: Option<bool>,

    pub land_rows: Vec<LandRow>,

    pub active_speed_type: String,

    pub vxl_sprites: Option<u32>,

    pub entities_at_cursor: Vec<EntityDesc>,

    pub footprint: Option<String>,

    pub selected: Vec<SelectedDebug>,

    pub overlays: OverlayFlags,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OverlayFlags {

    pub terrain_costs: bool,

    pub heightmap: bool,

    pub cell_grid: bool,

    pub fog: bool,

    pub foot_path: bool,

    pub paused: bool,
    #[cfg(feature = "debug-tools")]
    #[serde(default)]
    pub unit_inspector: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProcessStats {

    pub cpu_percent: f32,

    pub cpu_cores: u32,

    pub working_set_mb: f64,

    pub peak_working_set_mb: f64,

    pub threads: u32,

    pub gpu_adapter: Option<String>,

    pub gpu_texture_mb: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RenderTimingReport {

    pub frames: u32,

    pub world_ms: f32,

    pub debug_ms: f32,

    pub shroud_ms: f32,

    pub ui_ms: f32,

    pub sidebar_ms: f32,

    pub upload_ms: f32,

    pub lights_ms: f32,

    pub effects_ms: f32,

    pub draw_calls_ms: f32,

    pub handoff_ms: f32,

    pub other_ms: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProductionLine {

    pub category: String,

    pub active_type: Option<String>,

    pub progress: u16,

    pub on_hold: bool,
    pub suspended: bool,

    pub queue: Vec<String>,

    pub ready_to_place: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiSquad {

    pub id: u64,

    pub team_type: Option<String>,

    pub task_force: Option<String>,

    pub members: u32,
    pub composition: Vec<TypeCount>,

    pub script_step: i32,

    pub formed: bool,

    pub under_strength: bool,

    pub suspended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BasePlan {

    pub x: u16,
    pub y: u16,

    pub building: Option<String>,

    pub is_base: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LogRecord {

    pub seq: u64,

    pub level: u8,
    pub target: String,
    pub message: String,

    pub t_ms: u64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LogBatch {

    pub dropped: u64,
    pub lines: Vec<LogRecord>,
}

#[cfg(feature = "debug-tools")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DebugToolsReport {
    pub enabled: bool,
    pub unavailable_reason: Option<String>,

    pub session: Option<u64>,
    pub cheats: Option<CheatReport>,
}

#[cfg(feature = "debug-tools")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CheatReport {
    pub infinite_money: bool,
    pub money_target: i32,
    pub infinite_power: bool,
    pub instant_build: bool,
    pub invincible: bool,
    pub damage_scale: u16,
    pub reveal_map: bool,
    pub tech_all: bool,
    pub tech_boost: bool,
    pub build_anywhere: bool,
    pub owner: Option<String>,
    pub power_forced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionContext {

    pub map_name: String,

    pub game_mode: String,

    pub game_speed: u8,

    pub local_owner: Option<String>,

    pub local_outcome: Option<crate::sim::house_state::HouseOutcomeKind>,

    pub build_stamp: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TelemetrySnapshot {
    pub version: u32,

    pub tick: u64,

    pub binary_frame: u32,

    pub map_width: u16,
    pub map_height: u16,

    pub session: Option<SessionContext>,

    pub terrain: Option<TerrainGrid>,

    pub entities_total: u32,

    pub houses: Vec<HousePopulation>,

    pub spots: Vec<EntitySpot>,

    pub timing: Option<TimingSample>,

    pub debug: Option<DebugPanel>,

    pub process: Option<ProcessStats>,

    pub profile: Option<crate::sim::frame_profile::FrameProfileReport>,

    pub path_batch: Option<crate::sim::movement::PathBatchStats>,

    pub history: Option<Vec<MatchHistorySample>>,

    pub report_points: Option<Vec<ReportPoint>>,

    pub report_point: Option<ReportPoint>,

    pub render: Option<RenderTimingReport>,

    pub logs: Option<LogBatch>,

    pub network: Option<NetworkSample>,
    #[cfg(feature = "debug-tools")]
    pub debug_tools: DebugToolsReport,
}

fn bounded_name(value: &str) -> String {
    let mut end = value.len().min(TELEMETRY_MAX_NAME_BYTES);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

fn category_order(category: EntityCategory) -> u8 {
    match category {
        EntityCategory::Unit => 0,
        EntityCategory::Infantry => 1,
        EntityCategory::Aircraft => 2,
        EntityCategory::Structure => 3,
    }
}

fn type_counts(
    counts: &BTreeMap<(u8, InternedId), (EntityCategory, u32)>,
    interner: &crate::sim::intern::StringInterner,
    limit: usize,
) -> Vec<TypeCount> {
    let mut rows: Vec<_> = counts.iter().collect();
    rows.sort_by(
        |((category_a, type_a), (_, count_a)), ((category_b, type_b), (_, count_b))| {
            count_b
                .cmp(count_a)
                .then_with(|| interner.resolve(*type_a).cmp(interner.resolve(*type_b)))
                .then_with(|| category_a.cmp(category_b))
        },
    );
    rows.into_iter()
        .take(limit)
        .map(|((_, id), (category, count))| TypeCount {
            type_name: bounded_name(interner.resolve(*id)),
            category: *category,
            count: *count,
        })
        .collect()
}

impl Simulation {

    pub fn telemetry_snapshot(&self) -> TelemetrySnapshot {
        let mut owner_index = BTreeMap::new();
        let mut houses: Vec<HousePopulation> =
            Vec::with_capacity(self.houses.len().min(TELEMETRY_MAX_HOUSES));
        for (index, (owner, house)) in self.houses.iter().take(TELEMETRY_MAX_HOUSES).enumerate() {
            owner_index.insert(*owner, index);
            let difficulty = match house.difficulty() {
                crate::sim::house_state::HouseDifficulty::Hard => "hard",
                crate::sim::house_state::HouseDifficulty::Normal => "normal",
                crate::sim::house_state::HouseDifficulty::Easy => "easy",
            };
            houses.push(HousePopulation {
                name: bounded_name(self.interner.resolve(house.name())),
                side_index: house.side_index(),
                side_name: None,
                difficulty: difficulty.to_owned(),
                is_human: house.is_human(),
                passive: house.multiplay_passive(),
                counts: CategoryCounts::default(),
                color: None,
                credits: house.economy().credits(),
                power_output: self
                    .power_states
                    .get(owner)
                    .map_or(0, |power| power.total_output()),
                power_drain: self
                    .power_states
                    .get(owner)
                    .map_or(0, |power| power.total_drain()),
                low_power: self
                    .power_states
                    .get(owner)
                    .is_some_and(|power| power.is_low_power()),
                spent: house.economy().spent_credits(),
                score: house.economy().score(),
                defeated: house.is_defeated(),
                base_center: house.base_center(),
                roster: Vec::new(),
                production: Vec::new(),
                squads: Vec::new(),
                base_plan: Vec::new(),
            });
        }
        let mut rosters = vec![BTreeMap::new(); houses.len()];
        let mut spots = Vec::with_capacity(self.entities().len().min(TELEMETRY_MAX_SPOTS));
        let mut entities_total = 0u32;
        for entity in self.entities().values() {
            entities_total = entities_total.saturating_add(1);
            let index = owner_index.get(&entity.owner()).copied();
            let category = entity.category();
            if let Some(index) = index {
                houses[index].counts.add(category);
                let row = rosters[index]
                    .entry((category_order(category), entity.type_ref()))
                    .or_insert((category, 0u32));
                row.1 = row.1.saturating_add(1);
            }
            if spots.len() < TELEMETRY_MAX_SPOTS {
                let position = &entity.position;
                spots.push(EntitySpot {
                    x: f32::from(position.rx()) + position.sub_x().to_num::<f32>() / SUB_CELL_UNITS,
                    y: f32::from(position.ry()) + position.sub_y().to_num::<f32>() / SUB_CELL_UNITS,
                    z: position.z(),
                    category,
                    owner_index: index.map_or(u16::MAX, |index| index as u16),
                });
            }
        }
        for (house, counts) in houses.iter_mut().zip(&rosters) {
            house.roster = type_counts(counts, &self.interner, TELEMETRY_MAX_ROSTER);
        }

        for factory in self.production.factories().iter_insertion_ordered() {
            let Some(&index) = owner_index.get(&factory.owner()) else {
                continue;
            };
            let rows = &mut houses[index].production;
            if rows.len() == TELEMETRY_MAX_PRODUCTION {
                continue;
            }
            let type_name = |id| bounded_name(self.interner.resolve(id));
            let (active_type, ready_to_place) = match factory.object() {
                Some(object) if factory.progress() >= PRODUCTION_STEPS => {
                    (None, vec![type_name(object.type_id)])
                }
                Some(object) => (Some(type_name(object.type_id)), Vec::new()),
                None => (None, Vec::new()),
            };
            rows.push(ProductionLine {
                category: factory.category().label().to_owned(),
                active_type,
                progress: factory.progress(),
                on_hold: factory.on_hold(),
                suspended: factory.suspended(),
                queue: factory
                    .queue()
                    .iter()
                    .take(TELEMETRY_MAX_QUEUE)
                    .map(|entry| type_name(entry.type_id))
                    .collect(),
                ready_to_place,
            });
        }

        for team in self.team_script_vm.teams_in_order() {
            let Some(&index) = owner_index.get(&team.owner()) else {
                continue;
            };
            let rows = &mut houses[index].squads;
            if rows.len() == TELEMETRY_MAX_SQUADS {
                continue;
            }
            let mut counts = BTreeMap::new();
            let mut members = 0u32;
            for member in team.members() {
                members = members.saturating_add(1);
                if let Some(entity) = self.entities().get(member) {
                    let category = entity.category();
                    let row = counts
                        .entry((category_order(category), entity.type_ref()))
                        .or_insert((category, 0u32));
                    row.1 = row.1.saturating_add(1);
                }
            }
            rows.push(AiSquad {
                id: team.id(),
                team_type: team
                    .team_type_id()
                    .map(|id| bounded_name(self.interner.resolve(id))),
                task_force: team
                    .task_force_id()
                    .map(|id| bounded_name(self.interner.resolve(id))),
                members,
                composition: type_counts(&counts, &self.interner, TELEMETRY_MAX_COMPOSITION),
                script_step: team.cursor(),
                formed: team.formed(),
                under_strength: team.under_strength(),
                suspended: team.is_suspended(),
            });
        }

        for (owner, index) in &owner_index {
            let source = &self.houses[owner];
            houses[*index].base_plan = source
                .base_plan()
                .nodes()
                .iter()
                .filter(|node| node.packed_cell != 0)
                .take(TELEMETRY_MAX_BASE_PLAN)
                .map(|node| BasePlan {
                    x: (node.packed_cell & 0xffff) as u16,
                    y: (node.packed_cell >> 16) as u16,
                    building: None,
                    is_base: !node.filled,
                })
                .collect();
        }

        TelemetrySnapshot {
            version: TELEMETRY_SCHEMA_VERSION,
            tick: self.session.tick(),
            binary_frame: self.session.binary_frame(),
            map_width: self.session.map_width(),
            map_height: self.session.map_height(),
            session: None,
            terrain: None,
            entities_total,
            houses,
            spots,
            timing: None,
            debug: None,
            process: None,
            profile: self.frame_profile().report(),
            path_batch: path_batch_stats(self.path_batch.as_ref()),
            history: None,
            report_points: None,
            report_point: None,
            render: None,
            logs: None,
            network: None,
            #[cfg(feature = "debug-tools")]
            debug_tools: {
                let flags = cheat_flags(&self.debug_tools);
                DebugToolsReport {
                    enabled: trainer_available(&self.session, &self.debug_tools, &self.houses),
                    unavailable_reason: trainer_unavailable_reason(
                        &self.session,
                        &self.debug_tools,
                        &self.houses,
                    )
                    .map(str::to_owned),
                    session: None,
                    cheats: trainer_available(&self.session, &self.debug_tools, &self.houses).then(
                        || CheatReport {
                            infinite_money: flags.infinite_money,
                            money_target: flags.money_target,
                            infinite_power: flags.infinite_power,
                            instant_build: flags.instant_build,
                            invincible: flags.invincible,
                            damage_scale: flags.damage_scale,
                            reveal_map: flags.reveal_map,
                            tech_all: flags.tech_all,
                            tech_boost: flags.tech_boost,
                            build_anywhere: flags.build_anywhere,
                            owner: trainer_owner(&self.debug_tools)
                                .map(|owner| bounded_name(self.interner.resolve(owner))),
                            power_forced: trainer_power_forced(
                                &self.debug_tools,
                                &self.power_states,
                            ),
                        },
                    ),
                }
            },
        }
    }

    pub fn report_point(&self) -> ReportPoint {
        let rows: Vec<ReportHouseRow> = self
            .houses
            .iter()
            .take(TELEMETRY_MAX_HOUSES)
            .map(|(_, house)| ReportHouseRow {
                name: bounded_name(self.interner.resolve(house.name())),
                is_human: house.is_human(),
                passive: house.multiplay_passive(),
                structures: 0,
                credits: house.economy().credits(),
                score: house.economy().score(),
            })
            .collect();
        let index: BTreeMap<InternedId, usize> = self
            .houses
            .keys()
            .take(TELEMETRY_MAX_HOUSES)
            .enumerate()
            .map(|(row, owner)| (*owner, row))
            .collect();
        let mut rows = rows;
        let mut entities_total = 0u32;
        for entity in self.entities().values() {
            entities_total = entities_total.saturating_add(1);
            if entity.category() == EntityCategory::Structure
                && let Some(&row) = index.get(&entity.owner())
            {
                rows[row].structures = rows[row].structures.saturating_add(1);
            }
        }
        ReportPoint {
            tick: self.session.tick(),
            entities_total,
            map_width: self.session.map_width(),
            map_height: self.session.map_height(),
            houses: rows,
            timing: None,
            profile: self.frame_profile().report(),
            render: None,
            path_batch: path_batch_stats(self.path_batch.as_ref()),
        }
    }
}

const SUB_CELL_UNITS: f32 = 256.0;
