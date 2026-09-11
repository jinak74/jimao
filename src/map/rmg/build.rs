use crate::map::theater::TheaterData;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::terrain_rules::TerrainRules;

#[cfg(any(test, feature = "test-support"))]
use super::executed_stages;
use super::phases::shore::TileBlocks;
use super::phases::tech_buildings::TechType;
use super::phases::zones::OverlayZoneFacts;
use super::pipeline::{self, LAND_TYPES, PipelineInputs};
use super::rng::{RANGE_K_BITS, RmgRng};
use super::scratch::RmgScratch;
use super::tiles::TileIds;
use super::x87::{Gaussian, TruncF64};
use super::{GeneratedMap, MapGeometry, RmgOptions, RmgSettings, Stage, emit, grid};
use crate::rng_continuation::MapGenRngContinuation;
use crate::util::retail_trig::TrigTable;

pub fn wheel_impassable_from_rules(rules: &TerrainRules) -> [bool; LAND_TYPES] {
    std::array::from_fn(|land| {
        u8::try_from(land)
            .ok()
            .and_then(|land| rules.semantics_for_land_type(land))
            .and_then(|row| row.cost_for_speed_type(SpeedType::Wheel))
            .is_some_and(|wheel| {
                crate::rules::terrain_rules::compare_speed_to_one_percent(wheel)
                    != crate::util::native_x87::MaskedX87Ordering::Greater
            })
    })
}

#[derive(Debug, Clone)]
pub struct ResolvedTheaterInputs {

    pub ids: TileIds,
    pub wheel_impassable: [bool; LAND_TYPES],

    pub cliff_back_impassability: u8,

    pub overlay_zones: Vec<OverlayZoneFacts>,

    pub morphable: Vec<bool>,

    pub trig: Option<&'static TrigTable>,

    pub fences: [Option<i32>; 2],
}

impl ResolvedTheaterInputs {

    pub fn from_theater(
        theater: &TheaterData,
        rules: &TerrainRules,
        overlays: &OverlayTypeRegistry,
        cliff_back_impassability: u8,
        extras: &super::extras::ExtrasSettings,
    ) -> Self {
        let morphable = (0..theater.lookup.len())
            .map(|tile| theater.lookup.is_morphable(tile as u16))
            .collect();
        Self {
            ids: TileIds::resolve(theater),
            wheel_impassable: wheel_impassable_from_rules(rules),
            cliff_back_impassability,
            overlay_zones: OverlayZoneFacts::from_registry(overlays),
            morphable,
            trig: Some(TrigTable::embedded()),

            fences: [&extras.farm_fence, &extras.town_fence].map(|name| {
                overlays
                    .id_for_name(name)
                    .filter(|&id| id != u8::MAX)
                    .map(i32::from)
            }),
        }
    }

    fn is_morphable(&self, tile: i32) -> bool {
        tile >= 0 && (tile as usize) < self.morphable.len() && self.morphable[tile as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationPoint {

    Initial,

    After(Stage),
}

#[derive(Debug)]
pub struct GenerationSnapshot {
    pub map_file: crate::map::map_file::MapFile,
    pub start_waypoints: Vec<(u8, u16, u16)>,
}

pub struct GenerationPointView<'a> {
    point: GenerationPoint,
    options: &'a RmgOptions,
    geometry: MapGeometry,
    grid: &'a grid::RmgGrid,
    waypoints: &'a [(u8, u16, u16)],
    terrain: &'a [(String, i16, i16)],
}

impl GenerationPointView<'_> {
    pub fn point(&self) -> GenerationPoint {
        self.point
    }

    pub fn snapshot(&self) -> GenerationSnapshot {
        let mut map_file = emit::empty_map_from_geometry(self.options, self.geometry);
        emit::populate(&mut map_file, self.grid, self.terrain, &[], self.waypoints);
        GenerationSnapshot {
            map_file,
            start_waypoints: self.waypoints.to_vec(),
        }
    }
}

pub struct GenerationObjects<'a> {

    pub tech_types: &'a [TechType],

    pub urban_areas: Option<super::phases::urban_areas::UrbanInputs<'a>>,

    pub ares: bool,
}

impl<'a> GenerationObjects<'a> {

    pub fn tech(tech_types: &'a [TechType], ares: bool) -> Self {
        Self {
            tech_types,
            urban_areas: None,
            ares,
        }
    }
}

#[derive(Debug)]
pub struct GeneratedMapRun {
    map: GeneratedMap,
    continuation: MapGenRngContinuation,
}

impl GeneratedMapRun {
    pub fn map(&self) -> &GeneratedMap {
        &self.map
    }

    pub fn into_parts(self) -> (GeneratedMap, MapGenRngContinuation) {
        (self.map, self.continuation)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_parts_for_test(map: GeneratedMap, continuation: MapGenRngContinuation) -> Self {
        Self { map, continuation }
    }
}

pub fn generate_map(
    options: &RmgOptions,
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
) -> GeneratedMapRun {
    generate_map_observed(options, settings, resolved, blocks, objects, &mut |_| {})
}

const BRIDGE_ENABLE_CHANCE: f32 = 0.25;

fn draw_bridge_enable(rng: &mut RmgRng) -> bool {
    let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));
    let draw = TruncF64::from_f64(f64::from(rng.next_u32()));
    draw.mul(scale)
        .lt(TruncF64::from_f64(f64::from(BRIDGE_ENABLE_CHANCE)))
}

const JIM_URBAN_SALT: u16 = 0xB71D;

fn urban_inputs<'a>(
    options: &RmgOptions,
    objects: &'a GenerationObjects<'a>,
    jim: &'a super::phases::urban_areas::UrbanInputs<'a>,
) -> (
    Option<&'a super::phases::urban_areas::UrbanInputs<'a>>,
    i32,
    Option<i32>,
) {
    if objects.ares && options.urban_areas {
        if objects.urban_areas.is_none() {
            log::warn!("random map: urban areas requested without an urban catalog");
        }
        return (objects.urban_areas.as_ref(), options.urban_presence, None);
    }
    if options.urban_enabled && options.urban_presence > 0 {
        return (Some(jim), 1, Some(options.urban_presence.min(100)));
    }
    (None, options.urban_presence, None)
}

fn fair_start_attempts(options: &RmgOptions) -> u32 {
    let geometry = MapGeometry::from_options(options);
    match geometry.gen_w * geometry.gen_h {
        ..=14_400 => 6,
        14_401..=62_500 => 4,
        _ => 2,
    }
}

const FAIR_SEED_STEP: u32 = 7919;

pub fn generate_map_observed(
    options: &RmgOptions,
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
    observe: &mut dyn FnMut(GenerationPointView<'_>),
) -> GeneratedMapRun {
    let mut options = options.clone();
    options.normalize();

    use super::extras::Extra;
    let searches = options.fair_starts
        || options.extras.get(Extra::SeaAccess) != 0
        || options.extras.get(Extra::BaseRoom) != 0;
    if !searches {
        return generate_once(&options, settings, resolved, blocks, objects, observe);
    }
    let candidates: Vec<RmgOptions> = (0..fair_start_attempts(&options))
        .map(|attempt| RmgOptions {
            seed: ((u32::from(options.seed_u16()) + attempt * FAIR_SEED_STEP) & 0xFFFF) as i32,
            ..options.clone()
        })
        .collect();
    let mut best = None;
    for run in fair_candidates(&candidates, settings, resolved, blocks, objects, observe) {
        let report = run.map().fairness.unwrap_or_default();
        if report.is_fair() {
            return run;
        }
        let score = report.score();
        if best.as_ref().is_none_or(|(prior, _)| score > *prior) {
            best = Some((score, run));
        }
    }
    best.expect("Fair Starts includes the original seed").1
}

fn fair_candidates(
    candidates: &[RmgOptions],
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
    observe: &mut dyn FnMut(GenerationPointView<'_>),
) -> Vec<GeneratedMapRun> {
    let Some((first, others)) = candidates.split_first() else {
        return Vec::new();
    };
    #[cfg(not(target_arch = "wasm32"))]
    if objects.urban_areas.is_none() && !others.is_empty() {
        let (tech_types, ares) = (objects.tech_types, objects.ares);
        return std::thread::scope(|scope| {
            let runs: Vec<_> = others
                .iter()
                .map(|candidate| {
                    scope.spawn(move || {
                        let objects = GenerationObjects::tech(tech_types, ares);
                        generate_once(candidate, settings, resolved, blocks, &objects, &mut |_| {})
                    })
                })
                .collect();
            let mut maps = vec![generate_once(
                first, settings, resolved, blocks, objects, observe,
            )];
            for run in runs {
                match run.join() {
                    Ok(map) => maps.push(map),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            maps
        });
    }
    let mut maps = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let run = generate_once(candidate, settings, resolved, blocks, objects, observe);
        let fair = run.map().fairness.unwrap_or_default().is_fair();
        maps.push(run);
        if fair {
            break;
        }
    }
    maps
}

const RUINS_SALT: u16 = 0xD4A6;

const RUINED_PERCENT: [i32; 2] = [35, 75];
const RUINED_HEALTH: (i32, i32) = (51, 153);

fn war_damage(
    map_file: &mut crate::map::map_file::MapFile,
    first_urban: usize,
    urban: &[super::phases::urban_areas::UrbanObject],
    tech: &[super::phases::tech_buildings::TechType],
    value: u8,
    seed: u16,
) {
    let Some(&percent) = usize::from(value)
        .checked_sub(1)
        .and_then(|index| RUINED_PERCENT.get(index))
    else {
        return;
    };
    let mut rng = RmgRng::new(seed ^ RUINS_SALT);
    for (index, object) in urban.iter().enumerate() {
        if object.category != crate::map::entities::EntityCategory::Structure
            || tech
                .iter()
                .any(|kind| kind.name.eq_ignore_ascii_case(&object.name))
        {
            continue;
        }
        let harmed = rng.uniform(0, 99) < percent;
        let health = rng.uniform(RUINED_HEALTH.0, RUINED_HEALTH.1);
        if harmed && let Some(entity) = map_file.entities.get_mut(first_urban + index) {
            entity.health = health;
        }
    }
}

const DAMAGE_SALT: u16 = 0x2C93;

fn apply_derelicts_and_damage(
    map_file: &mut crate::map::map_file::MapFile,
    structure_count: usize,
    urban: &[super::phases::urban_areas::UrbanObject],
    derelict_amount: i32,
    damage_amount: i32,
    seed: u16,
) {
    if derelict_amount <= 0 && damage_amount <= 0 {
        return;
    }
    let mut rng = RmgRng::new(seed ^ DAMAGE_SALT);
    const DAMAGED_MAX: i32 = 200;
    const RUINED_MIN: i32 = 34;

    if derelict_amount > 0 {
        for (index, object) in urban.iter().enumerate() {
            if !object.derelict {
                continue;
            }
            if let Some(entity) = map_file.entities.get_mut(structure_count + index) {
                entity.structure_online = false;
                entity.health = entity.health.min(rng.uniform(RUINED_MIN, DAMAGED_MAX));
            }
        }
    }

    if damage_amount > 0 {
        let share = damage_amount.clamp(0, 100);
        let ceiling = DAMAGED_MAX - (DAMAGED_MAX - RUINED_MIN) * share / 100;
        for entity in map_file.entities.iter_mut() {
            if entity.category != crate::map::entities::EntityCategory::Structure {
                continue;
            }
            if rng.uniform(0, 99) < share {
                entity.health = entity
                    .health
                    .min(rng.uniform(RUINED_MIN, ceiling.max(RUINED_MIN)));
            }
        }
    }
}

fn generate_once(
    options: &RmgOptions,
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
    observe: &mut dyn FnMut(GenerationPointView<'_>),
) -> GeneratedMapRun {
    let options = options.clone();

    let jim_draws = std::cell::RefCell::new(RmgRng::new(options.seed_u16() ^ JIM_URBAN_SALT));
    let jim_draw = || jim_draws.borrow_mut().next_u32();
    let jim_urban = super::phases::urban_areas::UrbanInputs {
        catalog: &settings.jim_urban,
        main_draw: &jim_draw,
    };
    let (urban, urban_presence, urban_fill) = urban_inputs(&options, objects, &jim_urban);

    let geometry = MapGeometry::from_options(&options);
    let mut rng = RmgRng::new(options.seed_u16());
    let bridge_enabled = draw_bridge_enable(&mut rng);
    let mut scratch = RmgScratch::from_geometry(geometry);
    let mut grid = grid::RmgGrid::from_geometry(geometry);
    let mut gauss = Gaussian::default();

    let morphable = |tile: i32| resolved.is_morphable(tile);
    let inputs = PipelineInputs {
        ids: &resolved.ids,
        blocks,
        morphable: &morphable,
        wheel_impassable: resolved.wheel_impassable,
        cliff_back_impassability: resolved.cliff_back_impassability,
        overlay_zones: &resolved.overlay_zones,
        tech_types: objects.tech_types,
        trig: resolved.trig,
        map_type: options.map_type,
        accessibility: options.accessibility,
        region_size: options.region_size,
        theater: options.theater,
        num_players: options.num_players,
        bridge_enabled,
        water_percent: options.water_amount,
        resources: options.resources,
        tib_option: options.tiberium,
        min_tib: settings.min_tiberium,
        max_tib: settings.max_tiberium,
        tiberium_layout: options.tiberium_layout,
        ruggedness: options.ruggedness,
        vegetation: options.vegetation,

        width: options.width,
        max_trees: settings.max_trees,
        fair_starts: options.fair_starts,
        seed: options.seed_u16(),
        ore_variant: options.extras.get(super::extras::Extra::OreVariant),
        town_variant: options.extras.get(super::extras::Extra::TownVariant),
        embellish: {
            use super::extras::Extra;
            let value = |extra| options.extras.get(extra);
            super::embellish::EmbellishArgs {
                base_room: value(Extra::BaseRoom),
                roads: value(Extra::Roads),
                fair_tech: value(Extra::FairTech),
                landmark: value(Extra::Landmark),
                centre_gems: value(Extra::CentreGems),
                countryside: value(Extra::Countryside),
                fences: value(Extra::Fences),
                tech_building_amount: options.tech_building_amount,
                derelict_amount: options.derelict_amount,
                civilian_amount: options.civilian_amount,
                animal_amount: options.animal_amount,
                wild_amount: options.wild_amount,
                seed: options.seed_u16(),
                fair_tech_type: &settings.extras.fair_tech,
                farm_fence: resolved.fences[0],
                town_fence: resolved.fences[1],
            }
        },
        jim_catalog: &settings.jim_urban,
        sea_access: options.extras.get(super::extras::Extra::SeaAccess) != 0,
        urban_presence,
        urban_fill,
        urban_areas: urban,
        ares: objects.ares,
    };

    observe(GenerationPointView {
        point: GenerationPoint::Initial,
        options: &options,
        geometry,
        grid: &grid,
        waypoints: &[],
        terrain: &[],
    });

    let mut on_stage = |stage: Stage,
                        grid: &grid::RmgGrid,
                        waypoints: &[(u8, u16, u16)],
                        terrain: &[(String, i16, i16)]| {
        observe(GenerationPointView {
            point: GenerationPoint::After(stage),
            options: &options,
            geometry,
            grid,
            waypoints,
            terrain,
        });
    };
    let mut output = pipeline::run_pipeline(
        &mut grid,
        &mut scratch,
        &mut rng,
        &mut gauss,
        &geometry,
        &inputs,
        &mut on_stage,
    );

    output.construction_trace.lighting = settings.generated_lighting_override(&options);
    let mut map_file = emit::empty_map_from_geometry(&options, geometry);
    if let Some(lighting) = settings.generated_lighting_ini(&options) {
        map_file.ini = lighting;
    }
    emit::populate(
        &mut map_file,
        &grid,
        &output.terrain,
        &output.structures,
        &output.waypoints,
    );
    emit::populate_urban(&mut map_file, &output.urban_areas);
    war_damage(
        &mut map_file,
        output.structures.len(),
        &output.urban_areas,
        objects.tech_types,
        options.extras.get(super::extras::Extra::Ruins),
        options.seed_u16(),
    );
    apply_derelicts_and_damage(
        &mut map_file,
        output.structures.len(),
        &output.urban_areas,
        options.derelict_amount,
        options.damage_amount,
        options.seed_u16(),
    );

    let map = GeneratedMap {
        map_file,
        construction_trace: output.construction_trace,
        start_waypoints: output.waypoints,
        #[cfg(any(test, feature = "test-support"))]
        stages_run: executed_stages(&options, objects.ares),
        unfilled_start_slots: output.unfilled_start_slots,
        fairness: output.fairness,
    };
    GeneratedMapRun {
        map,
        continuation: rng.into_continuation(),
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::RmgConstructionOutcome;
    use crate::map::rmg::STAGE_ORDER;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock};
    use crate::map::theater::TheaterCliffRanges;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::terrain_rules::LandType;

    struct OneByOne(TileBlock);
    impl TileBlocks for OneByOne {
        fn block(&self, _tile: i32) -> Option<&TileBlock> {
            Some(&self.0)
        }
    }

    fn one_by_one() -> OneByOne {
        OneByOne(TileBlock {
            width: 1,
            height: 1,
            subtiles: vec![Some(SubTile::default())],
        })
    }

    fn ids() -> TileIds {
        TileIds {
            clear: 0,
            ramp_base: 600,
            ramp_smooth: 620,
            slope_set_pieces: -1,
            rough: 700,
            sand: 800,
            green: 100,
            rough_lat: 710,
            sand_lat: 810,
            green_lat: 110,
            pave_lat: -1,
            pave: -1,
            water_base: 500,
            shore: 400,
            water_bridge: -1,
            misc_pave: -1,
            paved_roads: -1,
            paved_road_ends: -1,
            medians: -1,
            cliffs: TheaterCliffRanges::default(),
        }
    }

    fn resolved() -> ResolvedTheaterInputs {
        ResolvedTheaterInputs {
            trig: None,
            ids: ids(),
            wheel_impassable: {
                let mut w = [false; LAND_TYPES];
                w[3] = true;
                w
            },
            cliff_back_impassability: 2,
            overlay_zones: Vec::new(),
            morphable: Vec::new(),
            fences: [None; 2],
        }
    }

    #[test]
    fn gsi_04_04_wheel_table_uses_canonical_land_indices() {
        let rules = TerrainRules::from_ini(&IniFile::from_str(
            "[Clear]\nWheel=100%\n\
             [Road]\nWheel=100%\n\
             [Rough]\nWheel=60%\n\
             [Rock]\nWheel=0%\n\
             [Water]\nWheel=0%\n\
             [Ice]\nWheel=100%\n",
        ));
        let wheel = wheel_impassable_from_rules(&rules);
        assert!(wheel[LandType::Water.as_index() as usize]);
        assert!(wheel[LandType::Rock.as_index() as usize]);
        assert!(!wheel[LandType::Clear.as_index() as usize]);
        assert!(!wheel[LandType::Road.as_index() as usize]);
        assert!(!wheel[LandType::Rough.as_index() as usize]);
        assert!(!wheel[LandType::Ice.as_index() as usize]);
    }

    #[test]
    fn missing_wheel_key_is_passable_but_missing_section_is_not() {

        let rules = TerrainRules::from_ini(&IniFile::from_str("[Clear]\nBuildable=yes\n"));
        let wheel = wheel_impassable_from_rules(&rules);
        for land in LandType::ALL {
            assert_eq!(
                wheel[land.as_index() as usize],
                land != LandType::Clear,
                "{}",
                land.section_name()
            );
        }
        assert!(wheel[LandType::ALL.len()..].iter().all(|&blocked| !blocked));
    }

    fn options(map_type: i32, theater: i32) -> RmgOptions {
        RmgOptions {
            num_players: 4,
            map_type,
            theater,
            water_amount: 30,
            tiberium: 50,
            vegetation: 50,
            ruggedness: 20,
            ..Default::default()
        }
    }

    fn shared_run(map_type: i32, theater: i32) -> std::sync::Arc<GeneratedMap> {
        crate::test_fixture::once_per_process(("generated map", map_type, theater), || {
            let options = options(map_type, theater);
            let (generated, _) = generate_map(
                &options,
                &RmgSettings::default(),
                &resolved(),
                &one_by_one(),
                &GenerationObjects::tech(&[], false),
            )
            .into_parts();
            Some(std::sync::Arc::new(generated))
        })
        .expect("generated map")
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn urban_objects_follow_the_structures_with_matching_trace_rows() {
        use crate::map::rmg::RmgConstructionPhase;
        use crate::map::rmg::phases::urban_areas::{UrbanCatalog, UrbanFoot, UrbanInputs};
        let foot = |name: &str| UrbanFoot {
            name: name.into(),
            known: true,
        };
        let catalog = UrbanCatalog {
            structures: Vec::new(),
            infantry: vec![foot("CIV1")],
            vehicles: vec![foot("TRUCKA")],
            ..Default::default()
        };
        let draws = std::cell::Cell::new(0u32);
        let main_draw = || {
            draws.set(draws.get() + 1);
            draws.get()
        };
        let objects = GenerationObjects {
            tech_types: &[],
            urban_areas: Some(UrbanInputs {
                catalog: &catalog,
                main_draw: &main_draw,
            }),
            ares: true,
        };
        let mut placed = 0;
        for seed in 1..=8 {
            let options = RmgOptions {
                urban_areas: true,
                urban_presence: 60,
                civilian_amount: 50,
                num_players: 2,
                water_amount: 0,
                seed,
                ..options(1, 0)
            };
            let (generated, _) = generate_map(
                &options,
                &RmgSettings::default(),
                &resolved(),
                &one_by_one(),
                &objects,
            )
            .into_parts();
            assert!(generated.stages_run.contains(&Stage::UrbanAreas));
            for event in &generated.construction_trace.events {
                if event.phase != RmgConstructionPhase::UrbanAreas {
                    continue;
                }
                if let RmgConstructionOutcome::Emitted { entity_index, cell } = &event.outcome {
                    let entity = &generated.map_file.entities[*entity_index];
                    assert_eq!(entity.type_id, event.techno_type);
                    assert_eq!((entity.cell_x, entity.cell_y), *cell);
                    assert_eq!(entity.owner, "Neutral");
                    placed += 1;
                }
            }
        }
        assert!(placed > 0, "some seed's urban area placed foots");
        assert!(draws.get() > 0, "each foot pick draws Main");
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_thirty_player_map_places_every_start() {
        let options = RmgOptions {
            num_players: 30,
            ..options(1, 0)
        };
        let (generated, _) = generate_map(
            &options,
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        )
        .into_parts();
        assert_eq!(generated.unfilled_start_slots, 0);
        let mut slots: Vec<u8> = generated.start_waypoints.iter().map(|w| w.0).collect();
        slots.sort_unstable();
        assert_eq!(slots, (0..30).collect::<Vec<u8>>());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_one_hundred_twenty_player_map_places_every_start() {
        let options = RmgOptions {
            num_players: 120,
            width: crate::map::rmg::MAX_SIZE_OPTION,
            height: crate::map::rmg::MAX_SIZE_OPTION,
            ..options(1, 0)
        };
        let (generated, _) = generate_map(
            &options,
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        )
        .into_parts();
        assert_eq!(generated.unfilled_start_slots, 0);
        let mut slots: Vec<u8> = generated.start_waypoints.iter().map(|w| w.0).collect();
        slots.sort_unstable();
        assert_eq!(slots, (0..120).collect::<Vec<u8>>());
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn thirty_player_archipelagos_place_every_start() {
        let Some((settings, resolved, blocks)) = retail_inputs() else {
            return;
        };
        for size in [0, crate::map::rmg::MAX_SIZE_OPTION] {
            let options = RmgOptions {
                num_players: 30,
                width: size,
                height: size,
                ..options(0, 0)
            };
            let (generated, _) = generate_map(
                &options,
                &settings,
                &resolved,
                &blocks,
                &GenerationObjects::tech(&[], false),
            )
            .into_parts();
            assert_eq!(
                (
                    generated.unfilled_start_slots,
                    generated.start_waypoints.len()
                ),
                (0, 30),
                "size option {size}"
            );
        }
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn a_colossal_thirty_player_map_generates_at_500() {
        let options = RmgOptions {
            num_players: 30,
            width: crate::map::rmg::MAX_SIZE_OPTION,
            height: crate::map::rmg::MAX_SIZE_OPTION,
            ..options(1, 0)
        };
        let (generated, _) = generate_map(
            &options,
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        )
        .into_parts();
        assert_eq!(generated.unfilled_start_slots, 0);
        assert_eq!(generated.start_waypoints.len(), 30);
        assert_eq!(
            (
                generated.map_file.header.width,
                generated.map_file.header.height
            ),
            (504, 512)
        );
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn the_added_theaters_and_archipelago_generate_from_retail_data() {
        for (theater, name) in [(2, "URBAN"), (3, "DESERT")] {
            let Some((settings, resolved, blocks)) = retail_inputs_for(name) else {
                return;
            };
            if name == "DESERT" {
                assert_eq!(resolved.ids.cliffs.waterfall_bases(), [-1; 4]);
            } else {
                assert!(
                    resolved
                        .ids
                        .cliffs
                        .waterfall_bases()
                        .iter()
                        .all(|&b| b >= 0)
                );
            }
            for map_type in [0, 1, 4] {
                let options = RmgOptions {
                    num_players: 8,
                    ..options(map_type, theater)
                };
                let (generated, _) = generate_map(
                    &options,
                    &settings,
                    &resolved,
                    &blocks,
                    &GenerationObjects::tech(&[], false),
                )
                .into_parts();
                assert_eq!(
                    (
                        generated.unfilled_start_slots,
                        generated.start_waypoints.len()
                    ),
                    (0, 8),
                    "{name} map type {map_type}"
                );
            }
        }
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn opted_in_urban_presence_builds_paved_districts() {
        let Some((mut settings, resolved, blocks)) = retail_inputs() else {
            return;
        };
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets().expect("retail");
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").expect("TEMPERATE");
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
            .expect("retail rules");
        let art = crate::rules::retail_ini_fixture::retail_ini("artmd.ini").expect("art");
        settings.jim_urban = crate::map::rmg::tech_catalog::resolve_jim_urban(
            &rules,
            &art,
            &[],
            &settings.extras,
            "tem",
            "TEMPERATE",
            4242,
            |file| assets.contains(file),
        );
        assert!(!settings.jim_urban.structures.is_empty());
        assert!(!settings.jim_urban.infantry.is_empty());
        assert!(
            !settings
                .jim_urban
                .structures
                .iter()
                .any(|entry| entry.name == "CALOND06"),
            "Temperate draws CALOND06 as Westwood's placeholder cube"
        );

        let base = RmgOptions {
            num_players: 4,
            width: 2,
            height: 2,
            urban_presence: 80,
            water_amount: 15,
            seed: 4242,
            ..options(1, 0)
        };
        let objects = GenerationObjects::tech(&[], false);
        let (plain, _) = generate_map(&base, &settings, &resolved, &blocks, &objects).into_parts();
        assert!(!plain.stages_run.contains(&Stage::UrbanAreas));
        let (urban, _) = generate_map(
            &RmgOptions {
                urban_enabled: true,
                ..base.clone()
            },
            &settings,
            &resolved,
            &blocks,
            &objects,
        )
        .into_parts();
        assert!(urban.stages_run.contains(&Stage::UrbanAreas));
        let roads = urban
            .map_file
            .cells
            .iter()
            .filter(|cell| resolved.ids.is_paved_road(cell.tile_index))
            .count();
        assert!(roads > 0, "the district has paved roads");

        let paved = |presence: i32| {
            let (map, _) = generate_map(
                &RmgOptions {
                    urban_enabled: true,
                    urban_presence: presence,
                    ..base.clone()
                },
                &settings,
                &resolved,
                &blocks,
                &objects,
            )
            .into_parts();
            map.map_file
                .cells
                .iter()
                .filter(|cell| cell.tile_index == resolved.ids.pave)
                .count()
        };
        let (least, most) = (paved(1), paved(100));
        assert!(
            most > least * 3 / 2,
            "Buildings 100 paves {most} cells, 1 paves {least}"
        );
        assert!(
            urban.map_file.entities.len() > plain.map_file.entities.len() + 4,
            "the district adds buildings: {} vs {}",
            urban.map_file.entities.len(),
            plain.map_file.entities.len()
        );
        for (index, entity) in urban.map_file.entities.iter().enumerate() {
            let traced = urban.construction_trace.events.iter().any(|event| {
                event.outcome
                    == crate::map::rmg::RmgConstructionOutcome::Emitted {
                        entity_index: index,
                        cell: (entity.cell_x, entity.cell_y),
                    }
            });
            assert!(
                traced,
                "entity {index} {} has no constructor",
                entity.type_id
            );
        }

        let props = &settings.jim_urban.props;
        assert!(!props.is_empty() && !settings.jim_urban.trees.is_empty());
        let tile_at = |x: u16, y: u16| {
            urban
                .map_file
                .cells
                .iter()
                .find(|cell| (cell.rx, cell.ry) == (x, y))
                .map_or(-1, |cell| cell.tile_index)
        };
        let placed: Vec<_> = urban
            .map_file
            .entities
            .iter()
            .filter(|entity| props.iter().any(|prop| prop.name == entity.type_id))
            .collect();
        assert!(!placed.is_empty(), "the districts have street furniture");
        for prop in placed {
            let (x, y) = (prop.cell_x, prop.cell_y);
            let by_road = [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]
                .into_iter()
                .any(|(nx, ny)| resolved.ids.is_paved_road(tile_at(nx, ny)));
            assert!(by_road, "{} at {x},{y} stands off the road", prop.type_id);
        }
        let street_trees = urban
            .map_file
            .terrain_objects
            .iter()
            .filter(|tree| {
                let tile = tile_at(tree.rx, tree.ry);
                resolved.ids.is_pave(tile) || resolved.ids.is_misc_pave(tile)
            })
            .count();
        assert!(street_trees > 0, "trees stand on the pavement");

        let (largest, _) = generate_map(
            &RmgOptions {
                urban_enabled: true,
                urban_presence: 100,
                width: 8,
                height: 8,
                ..base.clone()
            },
            &settings,
            &resolved,
            &blocks,
            &objects,
        )
        .into_parts();
        let buildings = largest
            .map_file
            .entities
            .iter()
            .filter(|entity| entity.category == crate::map::entities::EntityCategory::Structure)
            .count();
        assert!(
            (1500..3000).contains(&buildings),
            "{buildings} buildings on the largest map"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn the_extras_add_to_the_finished_map() {
        use crate::map::rmg::extras::Extra;
        use crate::map::rmg::phases::urban_areas::{UrbanCatalog, UrbanStructure};
        let blocks = one_by_one();
        let mut resolved = resolved();
        resolved.ids.pave = 900;
        resolved.fences = [Some(203), Some(204)];
        let square = [(0, 0), (1, 0), (0, 1), (1, 1)];
        let building = |name: &str, footprint: &[(i16, i16)]| UrbanStructure {
            name: name.into(),
            footprint: Some(footprint.to_vec()),
        };
        let settings = RmgSettings {
            jim_urban: UrbanCatalog {
                farms: vec![
                    building("CAFARM01", &square),
                    building("CAFARM02", &[(0, 0)]),
                ],
                landmarks: vec![building("CAWSH12", &square)],
                ..Default::default()
            },
            ..Default::default()
        };
        let derrick = [TechType {
            name: "CAOILD".into(),
            footprint: square.to_vec(),
        }];
        let objects = GenerationObjects::tech(&derrick, false);
        let (plain, _) =
            generate_map(&options(1, 0), &settings, &resolved, &blocks, &objects).into_parts();
        let decked = || {
            let mut options = options(1, 0);
            for extra in [
                Extra::Roads,
                Extra::FairTech,
                Extra::Landmark,
                Extra::CentreGems,
            ] {
                options.extras.set(extra, 1);
            }
            options.extras.set(Extra::Countryside, 2);
            options.extras.set(Extra::Ruins, 2);
            generate_map(&options, &settings, &resolved, &blocks, &objects)
                .into_parts()
                .0
        };
        let map = decked();
        assert_eq!(map.start_waypoints, plain.start_waypoints);
        let count = |map: &GeneratedMap, name: &str| {
            map.map_file
                .entities
                .iter()
                .filter(|entity| entity.type_id == name)
                .count()
        };
        assert_eq!(
            count(&map, "CAOILD"),
            count(&plain, "CAOILD") + plain.start_waypoints.len(),
            "a derrick to every start"
        );
        assert_eq!(count(&map, "CAWSH12"), 1);
        assert!(count(&map, "CAFARM01") >= 2);

        let emitted = map
            .construction_trace
            .events
            .iter()
            .filter(|event| matches!(event.outcome, RmgConstructionOutcome::Emitted { .. }))
            .count();
        assert_eq!(emitted, map.map_file.entities.len());

        assert!(
            map.map_file
                .entities
                .iter()
                .any(|entity| entity.type_id.starts_with("CAFARM") && entity.health < 256)
        );
        assert!(
            map.map_file
                .entities
                .iter()
                .all(|entity| entity.type_id != "CAOILD" || entity.health == 256)
        );
        let gems = |map: &GeneratedMap| {
            map.map_file
                .overlays
                .iter()
                .filter(|overlay| (27..39).contains(&overlay.overlay_id))
                .count()
        };
        assert!(gems(&map) >= gems(&plain) + 30, "a gem field at the middle");
        let paved = map
            .map_file
            .cells
            .iter()
            .filter(|cell| cell.tile_index == 900)
            .count();
        assert!(paved > 20, "{paved} cells of road");

        assert!(
            map.map_file
                .overlays
                .iter()
                .any(|overlay| overlay.overlay_id == 203 && overlay.frame != 0)
        );

        let state = |map: &GeneratedMap| {
            let entities: Vec<(String, u16, u16, i32)> = map
                .map_file
                .entities
                .iter()
                .map(|e| (e.type_id.clone(), e.cell_x, e.cell_y, e.health))
                .collect();
            let overlays: Vec<(u16, u16, u8, u8)> = map
                .map_file
                .overlays
                .iter()
                .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
                .collect();
            (entities, overlays)
        };
        assert_eq!(state(&map), state(&decked()));

        let mut roomy = options(1, 0);
        roomy.extras.set(Extra::BaseRoom, 1);
        let (roomy, _) = generate_map(&roomy, &settings, &resolved, &blocks, &objects).into_parts();
        assert!(roomy.fairness.is_some_and(|report| report.room_wanted));
        for tree in &roomy.map_file.terrain_objects {
            let near = roomy.start_waypoints.iter().any(|&(_, x, y)| {
                (i32::from(x) - i32::from(tree.rx)).abs() <= 9
                    && (i32::from(y) - i32::from(tree.ry)).abs() <= 9
            });
            assert!(!(near && tree.name.starts_with("TREE")), "{tree:?}");
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn the_advanced_building_sliders_change_the_map() {
        use crate::map::rmg::phases::urban_areas::{UrbanCatalog, UrbanStructure};
        let blocks = one_by_one();
        let resolved = resolved();
        let square: Vec<(i16, i16)> = vec![(0, 0), (1, 0), (0, 1), (1, 1)];
        let building = |name: &str| UrbanStructure {
            name: name.into(),
            footprint: Some(square.clone()),
        };
        let settings = RmgSettings {
            jim_urban: UrbanCatalog {
                derelicts: vec![building("GARAD"), building("GAREF"), building("GAWEAP")],
                ..Default::default()
            },
            ..Default::default()
        };
        let tech = [
            TechType {
                name: "CAOILD".into(),
                footprint: square.clone(),
            },
            TechType {
                name: "CAAIRP".into(),
                footprint: square.clone(),
            },
        ];
        let objects = GenerationObjects::tech(&tech, false);
        let (plain, _) =
            generate_map(&options(1, 0), &settings, &resolved, &blocks, &objects).into_parts();

        let mut steered = options(1, 0);
        steered.tech_building_amount = 90;
        steered.derelict_amount = 100;
        steered.damage_amount = 100;
        let (changed, _) =
            generate_map(&steered, &settings, &resolved, &blocks, &objects).into_parts();

        let count_tech = |map: &GeneratedMap| {
            map.map_file
                .entities
                .iter()
                .filter(|e| e.type_id == "CAOILD" || e.type_id == "CAAIRP")
                .count()
        };
        assert!(
            count_tech(&changed) > count_tech(&plain),
            "the Tech Buildings slider seats more: {} -> {}",
            count_tech(&plain),
            count_tech(&changed)
        );

        assert!(
            changed
                .map_file
                .entities
                .iter()
                .filter(|e| tech.iter().any(|kind| kind.name == e.type_id))
                .all(|e| e.structure_online),
            "tech buildings keep their stock power flag"
        );
        let derelicts: Vec<_> = changed
            .map_file
            .entities
            .iter()
            .filter(|e| e.type_id == "GARAD" || e.type_id == "GAREF" || e.type_id == "GAWEAP")
            .collect();
        assert!(
            !derelicts.is_empty(),
            "the Derelicts slider stands buildings"
        );
        assert!(
            derelicts.iter().all(|e| !e.structure_online),
            "every derelict is unpowered"
        );
        assert!(
            derelicts.iter().all(|e| e.health < 256),
            "every derelict is damaged"
        );

        let wrecked = |map: &GeneratedMap| {
            map.map_file
                .entities
                .iter()
                .filter(|e| {
                    e.category == crate::map::entities::EntityCategory::Structure && e.health < 256
                })
                .count()
        };
        assert!(
            wrecked(&changed) > wrecked(&plain),
            "the Damage slider wrecks more buildings: {} -> {}",
            wrecked(&plain),
            wrecked(&changed)
        );

        assert_eq!(
            changed.map_file.entities.len(),
            generate_map(&steered, &settings, &resolved, &blocks, &objects)
                .map()
                .map_file
                .entities
                .len()
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn the_tech_slider_preserves_seeded_ore_and_starts() {
        let tech = [TechType {
            name: "CAOILD".into(),
            footprint: vec![(0, 0), (0, 1)],
        }];
        let generate = |amount| {
            generate_map(
                &RmgOptions {
                    tech_building_amount: amount,
                    fair_starts: true,
                    ..options(1, 0)
                },
                &RmgSettings::default(),
                &resolved(),
                &one_by_one(),
                &GenerationObjects::tech(&tech, false),
            )
        };
        let (stock, stock_cursor) = generate(0).into_parts();
        let (extra, extra_cursor) = generate(100).into_parts();
        assert!(extra.map_file.entities.len() > stock.map_file.entities.len());
        let overlays = |map: &GeneratedMap| {
            map.map_file
                .overlays
                .iter()
                .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
                .collect::<Vec<_>>()
        };
        assert!(!stock.map_file.overlays.is_empty());
        assert_eq!(stock.start_waypoints, extra.start_waypoints);
        assert!(overlays(&stock) == overlays(&extra), "the seed's ore moved");
        assert_eq!(
            stock_cursor.into_native_parts(),
            extra_cursor.into_native_parts()
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_type_two_map_with_no_fitting_tech_foundation_finishes() {
        let tech = [TechType {
            name: "Oversized".into(),
            footprint: vec![(0, 0), (1024, 0)],
        }];
        let (generated, _) = generate_map(
            &RmgOptions {
                tech_building_amount: 100,
                ..options(2, 0)
            },
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&tech, false),
        )
        .into_parts();
        assert!(!generated.start_waypoints.is_empty());
        assert!(
            !generated
                .map_file
                .entities
                .iter()
                .any(|e| e.type_id == "Oversized")
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn the_neutral_foot_sliders_change_the_map() {
        use crate::map::entities::EntityCategory;
        use crate::map::rmg::phases::urban_areas::{SpawnFoots, UrbanCatalog};
        let blocks = one_by_one();
        let resolved = resolved();
        let objects = GenerationObjects::tech(&[], false);
        let settings = RmgSettings {
            jim_urban: UrbanCatalog {
                civilians: SpawnFoots {
                    infantry: vec!["CIV1".into()],
                    vehicles: vec!["BUS".into()],
                    ..Default::default()
                },
                animals: SpawnFoots {
                    infantry: vec!["COW".into()],
                    vehicles: vec!["DNOA".into()],
                    ..Default::default()
                },
                wild: SpawnFoots {
                    infantry: vec!["E1".into(), "GI".into()],
                    vehicles: vec!["MTNK".into()],
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };

        let (plain, _) =
            generate_map(&options(1, 0), &settings, &resolved, &blocks, &objects).into_parts();
        let mut steered = options(1, 0);
        steered.civilian_amount = 100;
        steered.animal_amount = 100;
        steered.wild_amount = 100;
        let (changed, _) =
            generate_map(&steered, &settings, &resolved, &blocks, &objects).into_parts();

        let owned = |map: &GeneratedMap, name: &str| {
            map.map_file
                .entities
                .iter()
                .filter(|e| e.type_id == name)
                .all(|e| e.owner == "Neutral")
        };
        for name in ["CIV1", "BUS", "COW", "DNOA", "E1", "GI", "MTNK"] {
            assert!(
                changed.map_file.entities.iter().any(|e| e.type_id == name),
                "the matching slider places {name}"
            );
            assert!(owned(&changed, name), "{name} stands on Neutral");
        }
        let category = |map: &GeneratedMap, name: &str| {
            map.map_file
                .entities
                .iter()
                .find(|e| e.type_id == name)
                .map(|e| e.category)
        };
        assert_eq!(category(&changed, "CIV1"), Some(EntityCategory::Infantry));
        assert_eq!(category(&changed, "BUS"), Some(EntityCategory::Unit));
        assert_eq!(category(&changed, "COW"), Some(EntityCategory::Infantry));
        assert_eq!(category(&changed, "DNOA"), Some(EntityCategory::Unit));
        assert_eq!(category(&changed, "E1"), Some(EntityCategory::Infantry));
        assert_eq!(category(&changed, "MTNK"), Some(EntityCategory::Unit));

        for name in ["CIV1", "BUS", "COW", "DNOA", "E1", "MTNK"] {
            assert!(
                !plain.map_file.entities.iter().any(|e| e.type_id == name),
                "at 0 no {name} is added"
            );
        }
        assert_eq!(
            changed.map_file.entities.len(),
            generate_map(&steered, &settings, &resolved, &blocks, &objects)
                .map()
                .map_file
                .entities
                .len()
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn water_types_spawn_on_water_and_land_types_on_land() {
        use crate::map::rmg::phases::urban_areas::{SpawnFoots, UrbanCatalog};
        let blocks = one_by_one();
        let resolved = resolved();
        let objects = GenerationObjects::tech(&[], false);
        let settings = RmgSettings {
            jim_urban: UrbanCatalog {
                animals: SpawnFoots {
                    water_vehicles: vec!["DNOB".into()],
                    ..Default::default()
                },
                wild: SpawnFoots {
                    infantry: vec!["E1".into()],
                    water_vehicles: vec!["DEST".into()],
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut steered = options(1, 0);
        steered.animal_amount = 100;
        steered.wild_amount = 100;
        let (map, _) = generate_map(&steered, &settings, &resolved, &blocks, &objects).into_parts();

        let water_at = |x: u16, y: u16| {
            map.map_file
                .cells
                .iter()
                .find(|cell| cell.rx == x && cell.ry == y)
                .is_some_and(|cell| resolved.ids.is_water(cell.tile_index))
        };
        let (mut sea, mut land) = (0, 0);
        for entity in &map.map_file.entities {
            let here = water_at(entity.cell_x, entity.cell_y);
            match entity.type_id.as_str() {
                "DNOB" | "DEST" => {
                    assert!(
                        here,
                        "{} stands on land at {},{}",
                        entity.type_id, entity.cell_x, entity.cell_y
                    );
                    sea += 1;
                }
                "E1" => {
                    assert!(
                        !here,
                        "E1 stands on water at {},{}",
                        entity.cell_x, entity.cell_y
                    );
                    land += 1;
                }
                _ => {}
            }
        }
        assert!(sea > 0, "the water types reach the sea");
        assert!(land > 0, "the land types stay on land");
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn an_ore_variant_redraws_only_the_ore() {
        use crate::map::rmg::extras::Extra;
        let (settings, resolved, blocks) = (RmgSettings::default(), resolved(), one_by_one());
        let objects = GenerationObjects::tech(&[], false);
        let variant = |value: u8| {
            let mut options = options(1, 0);
            options.extras.set(Extra::OreVariant, value);
            generate_map(&options, &settings, &resolved, &blocks, &objects)
                .into_parts()
                .0
        };
        let tiles = |map: &GeneratedMap| -> Vec<(i32, u8)> {
            map.map_file
                .cells
                .iter()
                .map(|cell| (cell.tile_index, cell.z))
                .collect()
        };
        let ore = |map: &GeneratedMap| -> Vec<(u16, u16, u8, u8)> {
            map.map_file
                .overlays
                .iter()
                .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
                .collect()
        };
        let (plain, first, second) = (variant(0), variant(1), variant(2));

        let (ground, same) = (tiles(&first), tiles(&plain));
        let retiled = ground.iter().zip(&same).filter(|(a, b)| a.0 != b.0).count();
        let relevelled = ground.iter().zip(&same).filter(|(a, b)| a.1 != b.1).count();
        assert!(
            retiled * 4 <= ground.len() && relevelled * 4 <= ground.len(),
            "{retiled} retiled and {relevelled} relevelled of {} cells",
            ground.len()
        );
        assert_eq!(first.start_waypoints, plain.start_waypoints);
        assert!(!ore(&plain).is_empty());
        assert_ne!(ore(&first), ore(&plain));
        assert_ne!(ore(&first), ore(&second));
        assert_eq!(ore(&first), ore(&variant(1)));
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn exported_map_text_reads_back_the_generated_map() {
        let (generated, _) = generate_map(
            &options(1, 0),
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        )
        .into_parts();
        let map = &generated.map_file;
        let thumbnail: Vec<u8> = (0..6 * 4 * 4).map(|byte| byte as u8 | 3).collect();
        let starts = crate::map::preview::PreviewSourceBounds {
            origin_x: 3,
            origin_y: 5,
            width: 40,
            height: 30,
            start_points: vec![
                crate::map::preview::PreviewStartPoint { x: 10, y: 12 },
                crate::map::preview::PreviewStartPoint { x: 30, y: 25 },
            ],
        };
        let text = crate::map::map_export::multiplayer_map_text(
            map,
            "Exported",
            2,
            4,
            Some(crate::map::map_export::ExportPreview {
                width: 6,
                height: 4,
                rgba: &thumbnail,
            }),
            Some(&starts),
        );
        assert_eq!(
            crate::map::scenario_menu::preview_source_bounds_from_verified_source(
                &crate::rules::ini_parser::IniFile::from_str(&text)
            ),
            Some(starts.clone()),
            "the map list reads the start markers back"
        );
        let read = crate::map::map_file::MapFile::from_bytes(text.as_bytes()).expect("parses");
        let shown = crate::map::preview::decode_preview_image_from_ini(&read.ini)
            .expect("the thumbnail decodes")
            .expect("the map carries a thumbnail");
        assert_eq!((shown.width, shown.height), (6, 4));
        let rgb = |rgba: &[u8]| -> Vec<u8> {
            rgba.chunks_exact(4)
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect()
        };
        assert_eq!(rgb(&shown.rgba), rgb(&thumbnail));

        assert_eq!(read.basic.name.as_deref(), Some("Exported"));
        assert_eq!(read.header.theater, map.header.theater);
        assert_eq!(
            (read.header.width, read.header.local_width),
            (map.header.width, map.header.local_width)
        );
        let cells = |m: &crate::map::map_file::MapFile| {
            let mut cells: Vec<_> = m
                .cells
                .iter()
                .map(|c| (c.rx, c.ry, c.tile_index, c.sub_tile, c.z))
                .collect();
            cells.sort_unstable();
            cells
        };
        assert!(!map.cells.is_empty());
        assert_eq!(cells(&read), cells(map));
        let overlays = |m: &crate::map::map_file::MapFile| {
            let mut overlays: Vec<_> = m
                .overlays
                .iter()
                .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
                .collect();
            overlays.sort_unstable();
            overlays
        };
        assert!(!map.overlays.is_empty());
        assert_eq!(overlays(&read), overlays(map));
        let objects = |m: &crate::map::map_file::MapFile| {
            let mut objects: Vec<_> = m
                .entities
                .iter()
                .map(|e| (e.type_id.clone(), e.cell_x, e.cell_y, e.facing))
                .chain(
                    m.terrain_objects
                        .iter()
                        .map(|t| (t.name.clone(), t.rx, t.ry, 0)),
                )
                .collect();
            objects.sort_unstable();
            objects
        };
        assert_eq!(objects(&read), objects(map));
        assert_eq!(read.waypoints.len(), generated.start_waypoints.len());
        for (slot, x, y) in &generated.start_waypoints {
            let waypoint = &read.waypoints[&u32::from(*slot)];
            assert_eq!((waypoint.rx, waypoint.ry), (*x, *y));
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn fair_starts_even_the_ore_and_repeat() {
        let (settings, resolved, blocks) = (RmgSettings::default(), resolved(), one_by_one());
        let objects = GenerationObjects::tech(&[], false);
        let fair = RmgOptions {
            fair_starts: true,
            ..options(1, 0)
        };
        let (plain, _) =
            generate_map(&options(1, 0), &settings, &resolved, &blocks, &objects).into_parts();
        let (first, _) =
            generate_once(&fair, &settings, &resolved, &blocks, &objects, &mut |_| {}).into_parts();
        let report = first.fairness.expect("Fair Starts measures the map");
        let tiles = |map: &GeneratedMap| -> Vec<(i32, u8)> {
            map.map_file
                .cells
                .iter()
                .map(|cell| (cell.tile_index, cell.z))
                .collect()
        };
        assert_eq!(
            tiles(&first),
            tiles(&plain),
            "the pass runs after every stage"
        );
        assert_eq!(first.start_waypoints, plain.start_waypoints);
        assert!(report.ore_max > 0, "the starts have ore");
        assert!(
            report.ore_min * 100 >= report.ore_max * 95,
            "ore near the starts is even: {report:?}"
        );
        assert!(
            report.expansion_min > 0 && report.expansion_min * 100 >= report.expansion_max * 90,
            "every start has an expansion field of about the same ore: {report:?}"
        );

        let fair = RmgOptions { seed: 4242, ..fair };
        let winner = RmgOptions {
            seed: 12161,
            ..fair.clone()
        };
        let (winner, winner_cursor) = generate_once(
            &winner,
            &settings,
            &resolved,
            &blocks,
            &objects,
            &mut |_| {},
        )
        .into_parts();
        let want_map = projection(&winner);
        let want_cursor = winner_cursor.into_native_parts();
        for _ in 0..2 {
            let (searched, cursor) =
                generate_map(&fair, &settings, &resolved, &blocks, &objects).into_parts();
            assert_eq!(projection(&searched), want_map);
            assert_eq!(searched.construction_trace, winner.construction_trace);
            assert_eq!(cursor.into_native_parts(), want_cursor);
        }

        let catalog = super::super::phases::urban_areas::UrbanCatalog::default();
        let (one_by_one, serial_cursor) = generate_map(
            &fair,
            &settings,
            &resolved,
            &blocks,
            &GenerationObjects {
                tech_types: &[],
                urban_areas: Some(super::super::phases::urban_areas::UrbanInputs {
                    catalog: &catalog,
                    main_draw: &|| 0,
                }),
                ares: false,
            },
        )
        .into_parts();
        assert_eq!(projection(&one_by_one), want_map);
        assert_eq!(one_by_one.construction_trace, winner.construction_trace);
        assert_eq!(serial_cursor.into_native_parts(), want_cursor);
    }

    #[test]
    fn generate_map_is_deterministic() {
        let resolved = resolved();
        let blocks = one_by_one();
        let settings = RmgSettings::default();
        let options = options(1, 0);
        let snapshot = || {
            let (g, cursor) = generate_map(
                &options,
                &settings,
                &resolved,
                &blocks,
                &GenerationObjects::tech(&[], false),
            )
            .into_parts();
            let tiles: Vec<i32> = g.map_file.cells.iter().map(|c| c.tile_index).collect();
            let overlays: Vec<(u16, u16, u8)> = g
                .map_file
                .overlays
                .iter()
                .map(|o| (o.rx, o.ry, o.overlay_id))
                .collect();
            let mapgen = cursor.into_native_parts();
            (tiles, overlays, g.start_waypoints, mapgen)
        };
        let first = snapshot();
        let second = snapshot();
        assert_eq!(first, second);
        assert_ne!(
            first.3,
            RmgRng::new(options.seed_u16())
                .into_continuation()
                .into_native_parts(),
            "generation must carry an advanced MapGen cursor into the map receipt"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn generated_construction_trace_binds_exact_final_entities() {
        let resolved = resolved();
        let blocks = one_by_one();
        let settings = RmgSettings::default();
        let types = [TechType {
            name: "CATECH".to_string(),
            footprint: vec![(0, 0)],
        }];
        let mut chosen = None;
        for seed in 1..=8 {
            let mut options = options(1, 0);
            options.seed = seed;
            let (generated, _) = generate_map(
                &options,
                &settings,
                &resolved,
                &blocks,
                &GenerationObjects::tech(&types, false),
            )
            .into_parts();
            if !generated.construction_trace.events.is_empty() {
                chosen = Some(generated);
                break;
            }
        }
        let generated = chosen.expect("bounded fixture reaches a constructed neutral type");
        for (ordinal, event) in generated.construction_trace.events.iter().enumerate() {
            assert_eq!(event.ordinal, ordinal);
            match &event.outcome {
                RmgConstructionOutcome::Discarded => {}
                RmgConstructionOutcome::Emitted { entity_index, cell } => {
                    let entity = &generated.map_file.entities[*entity_index];
                    assert_eq!(entity.type_id, event.techno_type);
                    assert_eq!((entity.cell_x, entity.cell_y), *cell);
                }
            }
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn map_type_zero_places_tech_at_start_flips() {
        let Some((settings, resolved, blocks)) = retail_inputs() else {
            return;
        };
        let types = [TechType {
            name: "CATECH".to_string(),
            footprint: vec![(0, 0)],
        }];
        let placed = (1..=8).find_map(|seed| {
            let mut options = options(0, 0);
            options.seed = seed;
            let (generated, _) = generate_map(
                &options,
                &settings,
                &resolved,
                &blocks,
                &GenerationObjects::tech(&types, false),
            )
            .into_parts();
            let emitted =
                generated
                    .construction_trace
                    .events
                    .iter()
                    .find_map(|event| match event.outcome {
                        RmgConstructionOutcome::Emitted { entity_index, cell } => {
                            Some((entity_index, cell))
                        }
                        RmgConstructionOutcome::Discarded => None,
                    })?;
            Some((generated, emitted))
        });
        let (generated, (entity_index, cell)) =
            placed.expect("a map-type-0 seed wins a flip and places");
        let entity = &generated.map_file.entities[entity_index];
        assert_eq!(entity.type_id, "CATECH");
        assert_eq!((entity.cell_x, entity.cell_y), cell);
    }

    type Projection = (Vec<i32>, Vec<(u16, u16, u8, u8)>, Vec<(u8, u16, u16)>);

    fn projection(generated: &GeneratedMap) -> Projection {
        let tiles = generated
            .map_file
            .cells
            .iter()
            .map(|cell| cell.tile_index)
            .collect();
        let overlays = generated
            .map_file
            .overlays
            .iter()
            .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
            .collect();
        (tiles, overlays, generated.start_waypoints.clone())
    }

    type ObservedRun = (GeneratedMap, Vec<GenerationPoint>, Vec<GenerationSnapshot>);

    fn observe_run(options: &RmgOptions) -> ObservedRun {
        observe_run_with(options, &RmgSettings::default(), &resolved(), &one_by_one())
    }

    fn observe_run_with(
        options: &RmgOptions,
        settings: &RmgSettings,
        resolved: &ResolvedTheaterInputs,
        blocks: &(dyn TileBlocks + Sync),
    ) -> ObservedRun {
        let mut points = Vec::new();
        let mut snapshots = Vec::new();
        let (generated, _) = generate_map_observed(
            options,
            settings,
            resolved,
            blocks,
            &GenerationObjects::tech(&[], false),
            &mut |view| {
                points.push(view.point());
                snapshots.push(view.snapshot());
            },
        )
        .into_parts();
        (generated, points, snapshots)
    }

    fn retail_inputs() -> Option<(
        RmgSettings,
        ResolvedTheaterInputs,
        crate::map::rmg::theater_blocks::TheaterTileBlocks,
    )> {
        retail_inputs_for("TEMPERATE")
    }

    fn retail_inputs_for(
        theater_name: &str,
    ) -> Option<(
        RmgSettings,
        ResolvedTheaterInputs,
        crate::map::rmg::theater_blocks::TheaterTileBlocks,
    )> {
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
        let rules = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini")?;
        let theater = crate::map::theater::load_theater(&mut assets, theater_name)
            .unwrap_or_else(|| panic!("retail {theater_name} theater"));
        let ruleset = crate::rules::ruleset::RuleSet::from_ini(&rules).expect("retail rules");
        let settings = RmgSettings::load(&assets);
        let resolved = ResolvedTheaterInputs::from_theater(
            &theater,
            &TerrainRules::from_ini(&rules),
            ruleset.overlay_registry(),
            ruleset.general.cliff_back_impassability,
            &settings.extras,
        );
        let blocks =
            crate::map::rmg::theater_blocks::TheaterTileBlocks::build(&theater.lookup, |name| {
                assets.get_ref(name)
            });
        Some((settings, resolved, blocks))
    }

    #[test]
    fn retail_theaters_hold_every_cliff_set_piece() {
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        for theater_name in (0..5).map(crate::map::rmg::emit::theater_name) {
            let theater = crate::map::theater::load_theater(&mut assets, theater_name)
                .unwrap_or_else(|| panic!("retail {theater_name} theater"));
            let blocks = crate::map::rmg::theater_blocks::TheaterTileBlocks::build(
                &theater.lookup,
                |name| assets.get_ref(name),
            );
            assert_eq!(
                blocks.missing_cliff_tile(&theater.lookup, theater.cliff_ranges.cliff_set),
                None,
                "{theater_name}"
            );
        }
    }

    fn shared_observed_run(map_type: i32, theater: i32) -> std::sync::Arc<ObservedRun> {
        crate::test_fixture::once_per_process(("observed run", map_type, theater), || {
            Some(std::sync::Arc::new(observe_run(&options(
                map_type, theater,
            ))))
        })
        .expect("observed run")
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn observing_a_run_does_not_change_what_it_generates() {
        let plain = shared_run(1, 0);

        let observed = shared_observed_run(1, 0);
        let (observed, _, _) = &*observed;

        assert_eq!(plain.stages_run, observed.stages_run);
        assert_eq!(projection(&plain), projection(observed));
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn every_boundary_is_reported_once_in_pipeline_order() {

        let expected: Vec<GenerationPoint> = std::iter::once(GenerationPoint::Initial)
            .chain(
                STAGE_ORDER
                    .iter()
                    .filter(|stage| **stage != Stage::Emit)
                    .map(|stage| GenerationPoint::After(*stage)),
            )
            .collect();
        let run = shared_observed_run(1, 0);
        let (_, points, _) = &*run;
        assert_eq!(*points, expected);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_skipped_stage_still_reports_its_boundary() {

        let (generated, points, _) = observe_run(&options(1, 1));
        assert!(!generated.stages_run.contains(&Stage::Rocks));
        assert!(points.contains(&GenerationPoint::After(Stage::Rocks)));
    }

    #[test]
    fn snapshots_share_the_final_maps_dimensions() {

        let run = shared_observed_run(1, 0);
        let (generated, _, snapshots) = &*run;
        let final_header = &generated.map_file.header;
        for snapshot in snapshots {
            let header = &snapshot.map_file.header;
            assert_eq!(
                (
                    header.width,
                    header.height,
                    header.local_left,
                    header.local_top,
                    header.local_width,
                    header.local_height
                ),
                (
                    final_header.width,
                    final_header.height,
                    final_header.local_left,
                    final_header.local_top,
                    final_header.local_width,
                    final_header.local_height
                ),
            );
            assert_eq!(
                snapshot.map_file.cells.len(),
                generated.map_file.cells.len()
            );
        }
    }

    #[test]
    fn start_positions_appear_from_the_starts_boundary_onwards() {
        let run = shared_observed_run(1, 0);
        let (generated, points, snapshots) = &*run;
        assert!(
            !generated.start_waypoints.is_empty(),
            "the run placed starts"
        );
        let first_with_starts = points
            .iter()
            .zip(snapshots)
            .position(|(_, snapshot)| !snapshot.start_waypoints.is_empty())
            .expect("some snapshot carries the starts");
        assert_eq!(
            points[first_with_starts],
            GenerationPoint::After(Stage::Starts)
        );

        assert!(
            snapshots[first_with_starts..]
                .iter()
                .all(|snapshot| snapshot.start_waypoints == generated.start_waypoints)
        );
    }

    const MATRIX_SEEDS: [i32; 5] = [0, 1, 4242, 30011, 0xFFFF];

    const DIALOG_MAP_TYPES: [i32; 4] = [1, 2, 3, 4];
    const DIALOG_THEATERS: [i32; 2] = [0, 1];

    const SED_ONLY_MAP_TYPE: i32 = 0;
    const SED_ONLY_THEATERS: [i32; 3] = [2, 3, 4];

    const ROCK_OVERLAYS: std::ops::RangeInclusive<u8> = 168..=177;

    fn matrix_options(map_type: i32, theater: i32, seed: i32) -> RmgOptions {
        RmgOptions {
            seed,
            ..options(map_type, theater)
        }
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn accessibility_moves_island_maps_and_leaves_the_others_alone() {
        let Some((settings, resolved, blocks)) = retail_inputs() else {
            return;
        };
        let cells = |options: &RmgOptions| {
            generate_map(
                options,
                &settings,
                &resolved,
                &blocks,
                &GenerationObjects::tech(&[], false),
            )
            .map()
            .map_file
            .cells
            .iter()
            .map(|c| c.tile_index)
            .collect::<Vec<_>>()
        };
        let differs = |map_type, seed| {
            let mut low = matrix_options(map_type, 0, seed);
            low.accessibility = 0;
            let mut high = matrix_options(map_type, 0, seed);
            high.accessibility = 100;
            cells(&low) != cells(&high)
        };

        for map_type in [3, 4] {
            assert!(
                MATRIX_SEEDS.into_iter().any(|seed| differs(map_type, seed)),
                "map type {map_type}: the bounded seed matrix must witness accessibility"
            );
        }
        for map_type in [0, 2] {
            for seed in MATRIX_SEEDS {
                assert!(
                    !differs(map_type, seed),
                    "map type {map_type} seed {seed}: accessibility must not leak outside island maps"
                );
            }
        }
    }

    fn run_cell(options: &RmgOptions) -> GeneratedMap {
        generate_map(
            options,
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        )
        .into_parts()
        .0
    }

    fn rock_overlay_count(generated: &GeneratedMap) -> usize {
        generated
            .map_file
            .overlays
            .iter()
            .filter(|o| ROCK_OVERLAYS.contains(&o.overlay_id))
            .count()
    }

    #[must_use]
    fn assert_cell_generates(map_type: i32, theater: i32, seed: i32) -> usize {
        let generated = run_cell(&matrix_options(map_type, theater, seed));
        let cell = format!("map_type={map_type} theater={theater} seed={seed}");

        assert!(
            !generated.map_file.cells.is_empty(),
            "{cell}: emitted no cells"
        );
        assert!(
            generated.map_file.cells.iter().any(|c| c.tile_index != -1),
            "{cell}: every emitted cell is no-tile"
        );

        let rocks = rock_overlay_count(&generated);
        if theater != 0 {
            assert_eq!(rocks, 0, "{cell}: only the temperate branch paints rocks");
        }
        rocks
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn dialog_reachable_matrix_generates() {
        let mut temperate_rocks = 0usize;
        for map_type in DIALOG_MAP_TYPES {
            for theater in DIALOG_THEATERS {
                for seed in MATRIX_SEEDS {
                    temperate_rocks += assert_cell_generates(map_type, theater, seed);
                }
            }
        }

        assert!(
            temperate_rocks > 0,
            "no dialog-reachable temperate configuration painted any rock"
        );
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn sed_only_matrix_generates() {
        let mut temperate_rocks = 0usize;
        for theater in DIALOG_THEATERS {
            for seed in MATRIX_SEEDS {
                temperate_rocks += assert_cell_generates(SED_ONLY_MAP_TYPE, theater, seed);
            }
        }
        for map_type in DIALOG_MAP_TYPES.iter().copied().chain([SED_ONLY_MAP_TYPE]) {
            for theater in SED_ONLY_THEATERS {
                for seed in MATRIX_SEEDS {
                    let rocks = assert_cell_generates(map_type, theater, seed);
                    debug_assert_eq!(rocks, 0, "non-temperate tier paints no rocks");
                }
            }
        }
        assert!(
            temperate_rocks > 0,
            "archipelago painted no rock on any temperate seed"
        );
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn matrix_generation_is_deterministic() {
        for map_type in 0..=4 {
            for theater in [0, 1] {
                for seed in [0, 4242, 0xFFFF] {
                    let options = matrix_options(map_type, theater, seed);
                    assert_eq!(
                        projection(&run_cell(&options)),
                        projection(&run_cell(&options)),
                        "map_type={map_type} theater={theater} seed={seed}"
                    );
                }
            }
        }
    }

    fn snapshot_projection(snapshot: &GenerationSnapshot) -> Projection {
        let tiles = snapshot
            .map_file
            .cells
            .iter()
            .map(|cell| cell.tile_index)
            .collect();
        let overlays = snapshot
            .map_file
            .overlays
            .iter()
            .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
            .collect();
        (tiles, overlays, snapshot.start_waypoints.clone())
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn island_passes_reshape_only_the_island_map_types() {
        let Some((settings, resolved, blocks)) = retail_inputs() else {
            return;
        };
        let changed = |map_type, seed| {
            let (_, points, snapshots) = observe_run_with(
                &matrix_options(map_type, 0, seed),
                &settings,
                &resolved,
                &blocks,
            );
            let index_of = |point: GenerationPoint| {
                points
                    .iter()
                    .position(|candidate| *candidate == point)
                    .unwrap_or_else(|| panic!("{point:?} was never reported"))
            };
            let before =
                snapshot_projection(&snapshots[index_of(GenerationPoint::After(Stage::Regions))]);
            let after = snapshot_projection(
                &snapshots[index_of(GenerationPoint::After(Stage::IslandPasses))],
            );
            before != after
        };

        for map_type in [3, 4] {
            assert!(
                MATRIX_SEEDS.into_iter().any(|seed| changed(map_type, seed)),
                "map type {map_type}: the bounded seed matrix must witness IslandPasses"
            );
        }
        for map_type in [0, 2] {
            for seed in MATRIX_SEEDS {
                assert!(
                    !changed(map_type, seed),
                    "map type {map_type} seed {seed}: IslandPasses must remain island-only"
                );
            }
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn accepted_generated_map_uses_retail_night_lighting() {
        use crate::map::lighting::parse_lighting_profiles;
        let mut settings = RmgSettings::default();

        settings.apply(&IniFile::from_str(
            "[General]\nTemperateAmbientLight=75,100,75,35\n\
             SnowAmbientLight=75,100,75,55\nRMGLevelLightSettings=3,3,3,3\n\
             TemperateAmbientRed=109,108,71,51\nTemperateAmbientGreen=80,94,81,46\n\
             TemperateAmbientBlue=49,68,119,141\nSnowAmbientRed=112,99,106,76\n\
             SnowAmbientGreen=80,104,107,74\nSnowAmbientBlue=133,107,154,118\n",
        ));
        for (theater, ambient) in [(0, 35), (1, 55)] {
            let options = RmgOptions {
                theater,
                time: 3,
                ..options(1, theater)
            };
            let mut preview_has_no_synthetic_lighting = false;
            let (generated, _) = generate_map_observed(
                &options,
                &settings,
                &resolved(),
                &one_by_one(),
                &GenerationObjects::tech(&[], false),
                &mut |view| {
                    if view.point() == GenerationPoint::Initial {
                        preview_has_no_synthetic_lighting = view.snapshot().map_file.ini.is_empty();
                    }
                },
            )
            .into_parts();
            assert!(preview_has_no_synthetic_lighting);
            let section = generated.map_file.ini.section("Lighting").unwrap();
            assert_eq!(section.entry_count(), 12);
            assert_eq!(section.get_for_test("RedTint"), Some("1.000000"));
            let profiles = parse_lighting_profiles(&generated.map_file.ini);
            assert_eq!(profiles.normal.ambient_percent, ambient);
            assert_eq!(profiles.normal.ground_units, 0);
            assert_eq!(profiles.normal.level_units, 0);
            let descriptor = crate::sim::scenario_session::ScenarioDescriptor {
                lighting: crate::sim::scenario_session::ScenarioLightingState::from_map(&profiles),
                ..Default::default()
            };
            let mut simulation = crate::sim::world::Simulation::from_descriptor(&descriptor);

            assert!(generated.construction_trace.events.is_empty());
            let rng_before = simulation.rng_state();
            simulation
                .replay_staged_generated_construction_trace(&generated.construction_trace)
                .unwrap();
            assert_eq!(simulation.rng_state(), rng_before);
            let lighting = simulation.session().lighting();
            assert_eq!(
                (lighting.current_ambient(), lighting.target_ambient()),
                (ambient, ambient)
            );
            assert_eq!(lighting.normal().level_units, 3);
            let expected_rgb = if theater == 0 {
                [51, 46, 141]
            } else {
                [76, 74, 118]
            };
            let normal = lighting.normal();
            assert_eq!(
                [
                    normal.red_percent,
                    normal.green_percent,
                    normal.blue_percent
                ],
                expected_rgb
            );
            assert_eq!(normal.ground_units, 0);
            assert_eq!(lighting.ion().level_units, 0);
            assert_eq!(profiles.ion.ambient_percent, ambient);
            assert_eq!(
                [
                    profiles.ion.red_percent,
                    profiles.ion.green_percent,
                    profiles.ion.blue_percent
                ],
                [30, 40, 75]
            );
            assert_eq!(
                (profiles.ion.ground_units, profiles.ion.level_units),
                (0, 0)
            );
        }
    }
}

#[cfg(all(test, tests_map))]
mod bridge_enable_coin_tests {
    use super::*;

    #[test]
    fn the_coin_consumes_exactly_one_draw() {
        for seed in [0u16, 1, 4242, 30011, 0xFFFF] {
            let mut coined = RmgRng::new(seed);
            let _ = draw_bridge_enable(&mut coined);

            let mut manual = RmgRng::new(seed);
            manual.next_u32();

            for index in 0..8 {
                assert_eq!(
                    coined.next_u32(),
                    manual.next_u32(),
                    "seed {seed}: the coin did not leave the cursor exactly one \
                     draw in, diverging at {index}"
                );
            }
        }
    }
}

#[cfg(all(test, tests_map))]
mod send_check {

    #[test]
    fn generator_inputs_and_output_are_send() {
        const fn assert_send<T: Send>() {}
        assert_send::<crate::map::rmg::RmgOptions>();
        assert_send::<crate::map::rmg::RmgSettings>();
        assert_send::<super::ResolvedTheaterInputs>();
        assert_send::<crate::map::rmg::theater_blocks::TheaterTileBlocks>();
        assert_send::<crate::map::rmg::GeneratedMapRun>();

        assert_send::<super::GenerationSnapshot>();
    }
}
