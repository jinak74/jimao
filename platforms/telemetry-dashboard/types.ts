

export const SCHEMA_VERSION = 32;

export type EntityCategory = "Unit" | "Infantry" | "Aircraft" | "Structure";

export interface CategoryCounts {
  unit: number;
  infantry: number;
  aircraft: number;
  structure: number;
}

export interface HousePopulation {
  name: string;

  side_index: number;

  side_name: string | null;

  difficulty: string;
  is_human: boolean;

  passive: boolean;
  counts: CategoryCounts;

  color: [number, number, number] | null;

  credits: number;
  power_output: number;
  power_drain: number;
  low_power: boolean;

  spent: number;

  score: number;

  defeated: boolean;

  base_center: [number, number] | null;

  roster: TypeCount[];

  production: ProductionLine[];

  squads: AiSquad[];

  base_plan: BasePlanNodeReport[];
}


export interface ProductionLine {
  category: string;

  active_type: string | null;

  progress: number;
  on_hold: boolean;
  suspended: boolean;
  queue: string[];

  ready_to_place: string[];
}


export interface AiSquad {
  id: number;
  team_type: string | null;
  task_force: string | null;
  members: number;
  composition: TypeCount[];
  script_step: number;
  formed: boolean;
  under_strength: boolean;
  suspended: boolean;
}


export interface BasePlanNodeReport {
  x: number;
  y: number;
  building: string | null;
  is_base: boolean;
}


export interface TypeCount {
  type_name: string;
  category: EntityCategory;
  count: number;
}

export interface EntitySpot {
  x: number;
  y: number;
  z: number;
  category: EntityCategory;
  owner_index: number;
}


export interface TerrainGrid {
  width: number;
  height: number;
  levels: string;
  land_types: string;
  slope_types: string;
  deck_rises: string;
}

export interface NetworkSample {

  backlog_frames: number;
  catching_up: boolean;

  skipped_draws: number;

  relay_slowed: boolean;
}

export interface TimingSample {
  tick_ms: number;
  p50_ms: number;
  p99_ms: number;

  budget_ms: number | null;
  budget_utilization: number | null;

  fps: number;

  tick_hz: number;
}

export interface EntityDesc {
  type_name: string;
  category: string;
  owner: string;
  hp: number;
  max_hp: number;
}

export interface LandRow {
  speed_type: string;
  cost: number;
}

export interface PathStep {
  cell: [number, number];
  walkable: boolean;
  first: boolean;
}

export interface MinerDebug {
  kind: string;
  state: string;
  cargo: number;
  capacity: number;
  stage: number;
  rate: number;
  harvesting: boolean;
  archived_ore: [number, number] | null;
  teleport_active: boolean;
}

export interface SelectedDebug {
  stable_id: number;
  type_name: string;
  cell: [number, number];
  sub: [number, number];
  moving: boolean;
  path_steps_left: number;
  path_blocked: boolean;
  goal: [number, number] | null;
  path_preview: PathStep[];
  miner: MinerDebug | null;

  inspector_active?: boolean;
  events?: DebugEventEntry[];
}

export interface DebugEventEntry {
  tick: number;
  text: string;
}

export interface DebugPanel {
  cursor_cell: [number, number] | null;
  cursor_elevation: number;
  grid: [number, number] | null;
  cursor_walkable: boolean | null;
  land_rows: LandRow[];
  active_speed_type: string;
  vxl_sprites: number | null;
  entities_at_cursor: EntityDesc[];
  footprint: string | null;
  selected: SelectedDebug[];
  overlays: OverlayFlags;
}


export interface OverlayFlags {
  terrain_costs: boolean;
  heightmap: boolean;
  cell_grid: boolean;
  fog: boolean;
  foot_path: boolean;
  paused: boolean;
  unit_inspector?: boolean;
}


export interface CheatReport {
  infinite_money: boolean;
  money_target: number;
  infinite_power: boolean;
  instant_build: boolean;
  invincible: boolean;
  damage_scale: number;
  reveal_map: boolean;
  tech_all: boolean;
  tech_boost: boolean;
  build_anywhere: boolean;
  owner: string | null;
  power_forced: boolean;
}

export interface DebugToolsReport {

  enabled: boolean;
  unavailable_reason: string | null;

  session: number | null;
  cheats: CheatReport | null;
}


export interface ProcessStats {

  cpu_percent: number;
  cpu_cores: number;

  working_set_mb: number;

  peak_working_set_mb: number;
  threads: number;
  gpu_adapter: string | null;

  gpu_texture_mb: number;
}


export interface FrameProfileReport {

  frames: number;
  mean_frame_ms: number;
  peak_frame_ms: number;
  logic_ms: number;
  objects_ms: number;
  vision_ms: number;
  tail_ms: number;
  unmarked_ms: number;

  phases_ms: number[];
}


export interface MatchHistorySample {
  tick: number;
  tick_ms: number;
  peak_ms: number;
  entities: number;
  houses: number;
  path_batch: PathBatchStats | null;
}


export interface ReportHouseRow {
  name: string;
  is_human: boolean;
  passive: boolean;
  structures: number;
  credits: number;
  score: number;
}


export interface ReportPoint {
  tick: number;
  entities_total: number;
  map_width: number;
  map_height: number;
  houses: ReportHouseRow[];
  timing: TimingSample | null;
  profile: FrameProfileReport | null;
  render: RenderTimingReport | null;
  path_batch: PathBatchStats | null;
}


export interface PathBatchStats {

  waiting: number;

  searched: number;

  answered: number;

  left_out: number;

  capped: number;

  steps: number;

  urgency2_steps: number;

  urgency1_steps: number;

  largest_search: number;
  last_ms: number;
  mean_ms: number;
  peak_ms: number;

  samples: number;
}


export interface RenderTimingReport {
  frames: number;
  world_ms: number;
  debug_ms: number;
  shroud_ms: number;
  ui_ms: number;
  sidebar_ms: number;
  upload_ms: number;
  lights_ms: number;
  effects_ms: number;
  draw_calls_ms: number;
  handoff_ms: number;
  other_ms: number;
}


export interface LogRecord {
  seq: number;

  level: number;
  target: string;
  message: string;
  t_ms: number;
}


export interface LogBatch {

  dropped: number;
  lines: LogRecord[];
}


export interface SessionContext {
  map_name: string;

  game_mode: string;

  game_speed: number;

  local_owner: string | null;

  local_outcome: "Victory" | "Defeat" | null;

  build_stamp: string;
}

export interface TelemetrySnapshot {
  version: number;
  tick: number;
  binary_frame: number;
  map_width: number;
  map_height: number;
  session: SessionContext | null;

  terrain: TerrainGrid | null;
  entities_total: number;
  houses: HousePopulation[];
  spots: EntitySpot[];
  timing: TimingSample | null;
  debug: DebugPanel | null;
  process: ProcessStats | null;
  profile: FrameProfileReport | null;
  path_batch: PathBatchStats | null;

  history: MatchHistorySample[] | null;

  report_points: ReportPoint[] | null;

  report_point: ReportPoint | null;
  render: RenderTimingReport | null;
  logs: LogBatch | null;

  network: NetworkSample | null;

  debug_tools?: DebugToolsReport | null;
}
