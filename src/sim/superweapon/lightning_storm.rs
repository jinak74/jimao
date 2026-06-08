use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::{AnimId, AnimWorldCoord};
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback, get_cellclass_fallback_leptons};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::world::FrameEffects;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};

mod ares;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::anim_stage_and_frames;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::update_lighting;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::map_rect;
pub(crate) use ares::ares_bolt_explosion;
pub(super) use ares::{ares_abort_fire, ares_launch};

const EMPTY_CELL: (i16, i16) = (0, 0);

const APPROACHING_INTERVAL: i32 = 225;

const SCATTER_TRIES: i32 = 3;

const DEBRIS_LANDS: [i32; 4] = [1, 3, 4, 11];

const DEBRIS_COUNT: (i32, i32) = (2, 4);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LightningStorm {

    active: bool,

    time_to_end: bool,

    deferment: i32,

    duration: i32,

    start_frame: i32,

    cell: (i16, i16),

    owner: Option<InternedId>,

    clouds_present: Vec<AnimId>,

    clouds_manifesting: Vec<AnimId>,

    #[serde(default)]
    ares_super: Option<(InternedId, InternedId)>,

    #[serde(default)]
    ares_light: Option<crate::rules::superweapon_type::AresSuperWeaponLighting>,
}

impl std::hash::Hash for LightningStorm {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.active.hash(state);
        self.time_to_end.hash(state);
        self.deferment.hash(state);
        self.duration.hash(state);
        self.start_frame.hash(state);
        self.cell.hash(state);
        self.owner.hash(state);
        self.clouds_present.hash(state);
        self.clouds_manifesting.hash(state);
        if self.ares_super.is_some() || self.ares_light.is_some() {
            b"ares-lightning-storm-v1".hash(state);
            self.ares_super.hash(state);
            self.ares_light.hash(state);
        }
    }
}

impl Default for LightningStorm {
    fn default() -> Self {
        Self {
            active: false,
            time_to_end: false,
            deferment: 0,
            duration: -1,
            start_frame: -1,
            cell: EMPTY_CELL,
            owner: None,
            clouds_present: Vec::new(),
            clouds_manifesting: Vec::new(),
            ares_super: None,
            ares_light: None,
        }
    }
}

impl LightningStorm {

    pub(crate) fn owner(&self) -> Option<InternedId> {
        self.owner
    }

    pub(crate) fn ares_light(
        &self,
    ) -> Option<crate::rules::superweapon_type::AresSuperWeaponLighting> {
        self.ares_super.and(self.ares_light)
    }
}

pub(crate) fn has_deferment(
    lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm,
) -> bool {
    let storm = lightning_storm;
    storm.active || storm.deferment > 0
}

pub fn raging(lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm) -> bool {
    lightning_storm.active
}

pub(crate) fn request_end(lightning_storm: &mut LightningStorm) {
    if lightning_storm.active {
        lightning_storm.time_to_end = true;
    }
}

pub(super) fn launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    (rx, ry): (u16, u16),
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    start(
        playfield_bounds,
        playfield_size_height,
        interner,
        session,
        rng,
        alliances,
        sounds,
        lighting_sources,
        houses,
        terrain,
        power_states,
        lightning_storm,
        psychic_dominator,
        rules,
        rules.general.lightning_storm_duration,
        rules.general.lightning_deferment,
        (rx as i16, ry as i16),
        Some(owner),
    );

    let world = crate::sim::components::DriveCoord::cell(rx, ry, 0).into();
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
    true
}

pub(crate) fn start(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    duration: i32,
    deferment: i32,
    mut cell: (i16, i16),
    owner: Option<InternedId>,
) {
    if rules.ares_form()
        && let Some(storm) = ares::current(interner, &*lightning_storm, rules)
    {
        ares::start(
            playfield_bounds,
            playfield_size_height,
            interner,
            session,
            rng,
            alliances,
            sounds,
            lighting_sources,
            houses,
            terrain,
            power_states,
            lightning_storm,
            psychic_dominator,
            rules,
            storm,
            duration,
            deferment,
            cell,
            owner,
        );
        return;
    }
    if cell == EMPTY_CELL
        && !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell)
        && let Some([_, _, width, height]) = map_rect(playfield_bounds, playfield_size_height)
    {
        loop {
            let y = rng.next_range_i32_inclusive(0, height);
            let x = rng.next_range_i32_inclusive(0, width);
            cell = (x as i16, y as i16);
            if map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) {
                break;
            }
        }
    }
    let storm = &mut *lightning_storm;
    storm.cell = cell;
    storm.owner = owner;
    if storm.active {
        return;
    }
    if deferment != 0 {
        if storm.deferment == 0 || storm.deferment >= deferment {
            storm.deferment = deferment;
        }
        storm.duration = duration;
        return;
    }

    sounds.emit(SimSoundEvent::RadarEvent {
        radar: RadarEventRequest::new(RadarEventType::ImpactSilent, cell.0 as u16, cell.1 as u16),
    });
    let frame = session.binary_frame();
    let storm = &mut *lightning_storm;
    storm.duration = duration;
    storm.start_frame = frame as i32;
    storm.active = true;

    let local_player_defeated = !session.execution_topology().is_lockstep()
        && crate::sim::world::local_player_defeated(&*session, &*houses);

    for index in 0..houses.order().len() {
        let house = houses.order()[index];
        if let Some(owner) = owner
            && alliances.is_allied(interner, owner, house)
        {
            continue;
        }
        if houses.get(&house).is_none_or(|state| state.is_defeated()) || local_player_defeated {
            continue;
        }
        power_states
            .house_mut(house)
            .start_radar_outage(frame, duration);
    }
    recheck_viewer_radar(&*session, &mut *houses, &mut *power_states);
    update_lighting(
        session,
        lighting_sources,
        &*lightning_storm,
        psychic_dominator,
    );
    if rules.general.lightning_print_text {
        sounds.emit(SimSoundEvent::LightningStormBegan);
    }

}

fn recheck_viewer_radar(
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
) {
    let radar_viewers = if session.execution_topology().is_lockstep() {
        houses
            .order()
            .iter()
            .copied()
            .filter(|owner| houses.get(owner).is_some_and(|house| house.is_human()))
            .collect::<Vec<_>>()
    } else {
        session
            .current_house()
            .filter(|owner| houses.contains_key(owner))
            .into_iter()
            .collect()
    };
    for viewer in radar_viewers {
        power_states.house_mut(viewer).recheck_radar();
    }
}

pub(super) fn process(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let bridge_changed = if rules.ares_form() {
        ares::process_lists(sim, rules, overlay_registry, frame_effects)
    } else {
        process_lists(sim, rules, overlay_registry, frame_effects)
    };
    if rules.ares_form()
        && let Some(storm) = ares::current(&sim.interner, &sim.lightning_storm, rules)
    {
        ares::process(sim, rules, storm);
        return bridge_changed;
    }

    let frame = sim.session.binary_frame() as i32;
    let storm = &sim.lightning_storm;
    if storm.active && !storm.time_to_end {
        if storm.duration != -1 && storm.start_frame.wrapping_add(storm.duration) < frame {
            sim.lightning_storm.time_to_end = true;
            return bridge_changed;
        }
        let general = &rules.general;
        if frame.checked_rem(general.lightning_hit_delay) == Some(0) {
            let cell = sim.lightning_storm.cell;
            create_cloud_bolt(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.lightning_storm,
                &mut sim.alpha_shapes,
                rules,
                cell,
            );
        }
        if frame.checked_rem(general.lightning_scatter_delay) == Some(0) {
            scatter(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.lightning_storm,
                &mut sim.alpha_shapes,
                rules,
            );
        }
        return bridge_changed;
    }

    let storm = &mut sim.lightning_storm;
    if storm.deferment > 0 {
        storm.deferment -= 1;
        if storm.deferment == 0 {
            let (duration, cell, owner) = (storm.duration, storm.cell, storm.owner);
            start(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.interner,
                &mut sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.power_states,
                &mut sim.lightning_storm,
                &sim.psychic_dominator,
                rules,
                duration,
                0,
                cell,
                owner,
            );
        } else if storm.deferment % APPROACHING_INTERVAL == 0 && rules.general.lightning_print_text
        {
            sim.sound_events
                .emit(SimSoundEvent::LightningStormApproaching);
        }
    }
    bridge_changed
}

fn process_lists(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let mut bridge_changed = false;
    let mut index = sim.lightning_storm.clouds_manifesting.len();
    while index > 0 {
        index -= 1;
        let anim = sim.lightning_storm.clouds_manifesting[index];
        match cloud(
            &sim.substrate.entities,
            &sim.substrate.anims,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            rules,
            anim,
        ) {
            Some((stage, frames, coords)) => {
                if stage > frames / 2 {
                    bridge_changed |=
                        ground_strike(sim, rules, overlay_registry, coords, frame_effects);
                    sim.lightning_storm.clouds_manifesting.remove(index);
                }
            }
            None => {
                sim.lightning_storm.clouds_manifesting.remove(index);
            }
        }
    }

    if sim.lightning_storm.clouds_present.is_empty() {
        let storm = &mut sim.lightning_storm;
        if storm.time_to_end {
            if storm.active {
                storm.active = false;
                storm.owner = None;
                storm.cell = EMPTY_CELL;
                update_lighting(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
            sim.lightning_storm.time_to_end = false;
        }
    } else {
        let mut index = sim.lightning_storm.clouds_present.len();
        while index > 0 {
            index -= 1;
            let anim = sim.lightning_storm.clouds_present[index];
            if cloud(
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                rules,
                anim,
            )
            .is_none_or(|(stage, frames, _)| stage >= frames.wrapping_sub(1))
            {
                sim.lightning_storm.clouds_present.remove(index);
            }
        }
    }
    bridge_changed
}

fn cloud(
    entities: &EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: AnimId,
) -> Option<(i32, i32, [i32; 3])> {
    let (stage, frames) = anim_stage_and_frames(anims, interner, id, rules)?;
    let at = crate::sim::anim_class::anim_world_coords(anims.get(id)?, entities, terrain);
    Some((stage, frames, [at.x, at.y, at.z]))
}

fn scatter(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) {
    let half = rules.general.lightning_cell_spread >> 1;
    for _ in 0..SCATTER_TRIES {
        let centre = lightning_storm.cell;
        let dx = rng.next_range_i32_inclusive(-half, half);
        let dy = rng.next_range_i32_inclusive(-half, half);
        let cell = (
            centre.0.wrapping_add(dx as i16),
            centre.1.wrapping_add(dy as i16),
        );
        let too_close = lightning_storm
            .clouds_present
            .iter()
            .filter_map(|&anim| {
                cloud(
                    &substrate.entities,
                    &substrate.anims,
                    &*interner,
                    resolved_terrain.as_ref(),
                    rules,
                    anim,
                )
            })
            .any(|(_, _, [x, y, _])| {
                let distance = (i32::from(cell.0) - i32::from((x / 256) as i16)).abs()
                    + (i32::from(cell.1) - i32::from((y / 256) as i16)).abs();
                distance < rules.general.lightning_separation
            });
        if map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) && !too_close {
            create_cloud_bolt(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                lightning_storm,
                alpha_shapes,
                rules,
                cell,
            );
            return;
        }
    }
}

struct StormCell {
    coords: (i16, i16),
    level: i32,
    bridge: bool,
    real: bool,
}

impl StormCell {
    fn of(cell: &CellRef<'_>) -> Self {
        let (coords, real) = match cell {
            CellRef::Real(cell) => ((cell.rx as i16, cell.ry as i16), true),
            CellRef::Dummy { cell } => {
                let (x, y) = cell.snapshot().coord;
                ((x as i16, y as i16), false)
            }
        };
        Self {
            coords,
            level: i32::from(cell.signed_level()),
            bridge: cell.bridge_flags_0x1180() & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                != 0,
            real,
        }
    }

    fn surface_z(
        &self,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        ground: i32,
    ) -> i32 {
        if !self.bridge {
            return ground;
        }
        let deck = self
            .real
            .then(|| {
                terrain?
                    .corrected_high_bridge_deck_level((self.coords.0 as u16, self.coords.1 as u16))
            })
            .flatten();
        deck.map_or_else(
            || ground.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS),
            |level| i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS,
        )
    }

    fn centre(&self, z: i32) -> [i32; 3] {
        [
            i32::from(self.coords.0) * 256 + 128,
            i32::from(self.coords.1) * 256 + 128,
            z,
        ]
    }
}

pub(crate) fn create_cloud_bolt(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    cell: (i16, i16),
) {
    if rules.ares_form()
        && let Some(storm) = ares::current(&*interner, &*lightning_storm, rules)
    {
        ares::create_cloud_bolt(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            lightning_storm,
            alpha_shapes,
            rules,
            storm,
            cell,
        );
        return;
    }
    let target = StormCell::of(&get_cellclass_fallback(
        resolved_terrain.as_ref(),
        i32::from(cell.0),
        i32::from(cell.1),
    ));
    let general = &rules.general;
    let image_height = general
        .weather_con_bolts
        .first()
        .and_then(|bolt| rules.art().anim_runtime_config(bolt))
        .and_then(|config| config.raw_shp_height)
        .unwrap_or(0);
    let ground = target.level.wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS);
    let z = target
        .surface_z(resolved_terrain.as_ref(), ground)
        .wrapping_add(crate::util::lepton::native_pixel_height_leptons(
            image_height / 2,
        ));
    let coords = [
        i32::from(cell.0) * 256 + 128,
        i32::from(cell.1) * 256 + 128,
        z,
    ];
    let clouds = &general.weather_con_clouds;
    if clouds.is_empty() {
        return;
    }
    let pick = rng.next_u32() % clouds.len() as u32;
    if let Some(anim) = super::spawn_super_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        &clouds[pick as usize],
        coords,
    ) {
        let storm = &mut *lightning_storm;
        storm.clouds_manifesting.push(anim);
        storm.clouds_present.push(anim);
    }
}

pub(super) fn ground_strike(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    [x, y, _]: [i32; 3],
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if rules.ares_form()
        && let Some(storm) = ares::current(&sim.interner, &sim.lightning_storm, rules)
    {
        return ares::ground_strike(sim, rules, overlay_registry, storm, [x, y], frame_effects);
    }
    let general = &rules.general;
    let (target, centre) = {
        let terrain = sim.resolved_terrain.as_ref();
        let cell = get_cellclass_fallback_leptons(terrain, x, y);
        let target = StormCell::of(&cell);
        let centre = match &cell {
            CellRef::Real(_) => crate::sim::projectile::cell_ground_coord(
                terrain,
                target.coords.0 as u16,
                target.coords.1 as u16,
            ),
            CellRef::Dummy { cell } => crate::sim::projectile::dummy_cell_ground_coord(cell),
        };
        (target, centre)
    };

    let bolts = &general.weather_con_bolts;
    if !bolts.is_empty() {
        let pick = sim.superweapon_rng().next_u32() % bolts.len() as u32;
        let _ = super::spawn_super_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            &bolts[pick as usize],
            [centre.x, centre.y, centre.z],
        );
    }

    let ground = target.level.wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS);
    let strike = target.centre(target.surface_z(sim.resolved_terrain.as_ref(), ground));
    let sounds = &general.lightning_sounds;
    if !sounds.is_empty() {
        let pick = sim.superweapon_rng().next_u32() % sounds.len() as u32;
        let (rx, ry, sub_x, sub_y, _) = AnimWorldCoord {
            x: strike[0],
            y: strike[1],
            z: strike[2],
        }
        .to_cell_sub_z();
        sim.sound_events.emit(SimSoundEvent::VocAt {
            sound_id: rules.sound_name(&sounds[pick as usize]),
            audible_to: None,
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: strike[2],
        });
    }

    let coordinate = ProjectileCoord::new(strike[0], strike[1], strike[2]);
    let warhead = rules.warhead(&general.lightning_warhead);
    if let Some(warhead) = warhead {
        let land = crate::sim::combat::detonation_anim::land_at(
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            coordinate,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut sim.interner,
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &sim.lightning_storm,
            rules,
            warhead,
            general.lightning_damage,
            land,
            coordinate,
            coordinate,
            false,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.houses,
                &sim.effect_anims,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                rules,
                effect,
            );
        }
    }

    let before = StrikeCell::read(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        &target,
        coordinate,
    );
    let mut bridge_changed = false;
    if let Some(warhead) = warhead {
        let warhead_ref = sim.interner.intern(&general.lightning_warhead);
        sim.combat_light_requests
            .emit(crate::sim::combat::CombatLightRequest::Impact {
                target_id: None,
                damage: general.lightning_damage,
                warhead_ref,
                coord: coordinate,
                force_create: false,
                flags: 0,
            });
        let house = sim.lightning_storm.owner;
        bridge_changed = crate::sim::combat::world_receiver::apply_area_damage(
            sim,
            rules,
            overlay_registry,
            coordinate,
            general.lightning_damage,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, house, warhead_ref),
            frame_effects,
        )
        .bridge_state_changed;
    } else {
        log::warn!(
            "Lightning warhead '{}' not found in rules",
            general.lightning_warhead
        );
    }
    let after = {
        let cell = get_cellclass_fallback_leptons(sim.resolved_terrain.as_ref(), x, y);
        StrikeCell::read(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &StormCell::of(&cell),
            coordinate,
        )
    };
    if !debris_due(&before, &after) {
        return bridge_changed;
    }

    let count = sim
        .superweapon_rng()
        .next_range_i32_inclusive(DEBRIS_COUNT.0, DEBRIS_COUNT.1);
    for _ in 0..count {
        let last = sim.metallic_debris().len() as i32 - 1;
        let pick = sim.superweapon_rng().next_range_i32_inclusive(0, last);
        let Some(&debris) = usize::try_from(pick)
            .ok()
            .and_then(|pick| sim.metallic_debris().get(pick))
        else {
            continue;
        };
        let _ = super::spawn_super_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            debris,
            strike,
        );
    }
    bridge_changed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StrikeCell {
    pub(super) building: Option<u64>,
    pub(super) nearest: Option<u64>,
    pub(super) nearest_is_infantry: bool,
    pub(super) level: i32,
    pub(super) land: i32,
}

impl StrikeCell {
    fn read(
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        cell: &StormCell,
        coordinate: ProjectileCoord,
    ) -> Self {
        let (building, nearest) = if cell.real {
            let at = (cell.coords.0 as u16, cell.coords.1 as u16);
            (
                occupancy.first_building_on_layer(at.0, at.1, MovementLayer::Ground),
                nearest_cell_object(occupancy, entities, at, MovementLayer::Ground, None),
            )
        } else {
            (None, None)
        };
        Self {
            building,
            nearest,
            nearest_is_infantry: nearest
                .and_then(|id| entities.get(id))
                .is_some_and(|object| {
                    object.category() == crate::map::entities::EntityCategory::Infantry
                }),
            level: cell.level,
            land: crate::sim::combat::detonation_anim::land_at(
                terrain,
                shared_cell_dummy,
                coordinate,
            ),
        }
    }
}

pub(super) fn debris_due(before: &StrikeCell, after: &StrikeCell) -> bool {
    if before.nearest_is_infantry {
        return false;
    }
    let changed = after.building != before.building
        || after.nearest != before.nearest
        || after.level != before.level;
    changed
        || (before.building.is_none()
            && before.nearest.is_none()
            && DEBRIS_LANDS.contains(&before.land))
}

#[cfg(any(test, feature = "test-support"))]
impl LightningStorm {

    pub fn raging_for_test(owner: InternedId, cell: (i16, i16)) -> Self {
        Self {
            active: true,
            owner: Some(owner),
            cell,
            ..Self::default()
        }
    }

    pub(crate) fn for_test(
        active: bool,
        time_to_end: bool,
        deferment: i32,
        duration: i32,
        start_frame: i32,
        cell: (i16, i16),
        owner: Option<InternedId>,
    ) -> Self {
        Self {
            active,
            time_to_end,
            deferment,
            duration,
            start_frame,
            cell,
            owner,
            ..Self::default()
        }
    }

    pub(crate) fn globals_for_test(
        &self,
    ) -> (bool, bool, i32, i32, i32, (i16, i16), Option<InternedId>) {
        (
            self.active,
            self.time_to_end,
            self.deferment,
            self.duration,
            self.start_frame,
            self.cell,
            self.owner,
        )
    }

    pub(crate) fn clouds_for_test(&self) -> (&[AnimId], &[AnimId]) {
        (&self.clouds_present, &self.clouds_manifesting)
    }

    pub(crate) fn set_clouds_for_test(&mut self, present: Vec<AnimId>, manifesting: Vec<AnimId>) {
        self.clouds_present = present;
        self.clouds_manifesting = manifesting;
    }
}
