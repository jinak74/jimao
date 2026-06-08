use std::collections::BTreeSet;

use jimao_core::headless_scenario::{HeadlessScenario, battle_session};
use jimao_core::map::cell_index::CellGrid;
use jimao_core::map::entities::EntityCategory;
use jimao_core::rules::ruleset::RuleSet;
use jimao_core::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
use jimao_core::sim::combat::TargetKind;
use jimao_core::sim::command::{Command, CommandEnvelope};
use jimao_core::sim::intern::InternedId;
use jimao_core::sim::production::ProductionCategory;
use jimao_core::sim::runtime::SimRuntime;
use jimao_core::skirmish_launch::{AiDifficulty, LaunchCountry, SkirmishLaunchSession};

const SQUAD: usize = 30;

const HOME_GUARD: usize = 10;

const LAUNCH_SPREAD: u64 = 60;
const REORDER_EVERY: u64 = 225;
const FOCUS_EVERY: u64 = 60;
const REINFORCE_EVERY: u64 = 150;
const INFANTRY_EVERY: u64 = 30;
const VEHICLE_EVERY: u64 = 45;
const AIRCRAFT_EVERY: u64 = 225;

const QUEUE_DEPTH: usize = 4;

const CREDITS: i32 = 20_000;
const TECH_LEVEL: i32 = 10;

const STAGING_DIVISOR: i32 = 5;

const BASE_REACH: i32 = 24;

const ARMY_REACH: i32 = 48;

const ORE_REACH: i32 = 40;

const DEPLOY_PAD: i32 = 3;

const FRONTS: usize = 3;

pub(crate) const COMPUTERS: usize = jimao_core::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT - 1;

pub(crate) const TICKS: u64 = 1800;

pub(crate) const WARMUP: u64 = 150;

pub(crate) const COMPUTER_ROSTER: [(LaunchCountry, AiDifficulty); COMPUTERS] = {
    const COUNTRIES: [LaunchCountry; 10] = [
        LaunchCountry::Russia,
        LaunchCountry::France,
        LaunchCountry::Yuri,
        LaunchCountry::Iraq,
        LaunchCountry::Korea,
        LaunchCountry::Cuba,
        LaunchCountry::GreatBritain,
        LaunchCountry::America,
        LaunchCountry::Germany,
        LaunchCountry::Libya,
    ];
    const DIFFICULTIES: [AiDifficulty; 3] =
        [AiDifficulty::Hard, AiDifficulty::Normal, AiDifficulty::Easy];
    let mut roster = [(COUNTRIES[0], DIFFICULTIES[0]); COMPUTERS];
    let mut index = 0;
    while index < COMPUTERS {
        roster[index] = (COUNTRIES[index % 10], DIFFICULTIES[index % 3]);
        index += 1;
    }
    roster
};

pub(crate) const HUMAN_COUNTRIES: [LaunchCountry; 10] = [
    LaunchCountry::America,
    LaunchCountry::Russia,
    LaunchCountry::Yuri,
    LaunchCountry::Korea,
    LaunchCountry::Iraq,
    LaunchCountry::France,
    LaunchCountry::Cuba,
    LaunchCountry::Germany,
    LaunchCountry::Libya,
    LaunchCountry::GreatBritain,
];

struct Side {

    base: &'static [&'static str],

    refinery: &'static str,
    defenses: &'static [&'static str],
    barracks: &'static str,
    war_factory: &'static str,

    airfields: &'static [&'static str],
    planes: &'static [&'static str],

    harvester: Option<&'static str>,

    army: &'static [(&'static str, u32)],

    heroes: &'static [&'static str],
    infantry: &'static [&'static str],
    vehicles: &'static [&'static str],
}

static ALLIED: Side = Side {
    base: &[
        "GACNST", "GAPOWR", "GAPOWR", "GAPILE", "GAREFN", "GAWEAP", "GAPOWR", "GAREFN", "GAAIRC",
        "AMRADR", "GADEPT", "GATECH", "GAPOWR", "GAPOWR", "GAGAP", "GAPILL", "GAPILL", "NASAM",
        "NASAM", "ATESLA", "ATESLA", "GTGCAN",
    ],
    refinery: "GAREFN",
    defenses: &["GAPILL", "NASAM", "ATESLA", "GTGCAN"],
    barracks: "GAPILE",
    war_factory: "GAWEAP",
    airfields: &["GAAIRC", "AMRADR"],
    planes: &["ORCA", "BEAG"],
    harvester: Some("CMIN"),
    army: &[
        ("E1", 30),
        ("GGI", 8),
        ("ADOG", 2),
        ("ENGINEER", 1),
        ("JUMPJET", 5),
        ("CLEG", 2),
        ("SNIPE", 3),
        ("MTNK", 24),
        ("FV", 12),
        ("SREF", 6),
        ("MGTK", 4),
        ("TNKD", 6),
    ],
    heroes: &["TANY"],
    infantry: &["E1", "E1", "GGI", "E1", "JUMPJET", "ADOG", "SNIPE"],
    vehicles: &["MTNK", "FV", "MTNK", "SREF", "MGTK", "TNKD"],
};

static SOVIET: Side = Side {
    base: &[
        "NACNST", "NAPOWR", "NAPOWR", "NAHAND", "NAREFN", "NAWEAP", "NAPOWR", "NAREFN", "NARADR",
        "NADEPT", "NATECH", "NAPOWR", "NALASR", "NALASR", "NAFLAK", "NAFLAK", "TESLA", "TESLA",
    ],
    refinery: "NAREFN",
    defenses: &["NALASR", "NAFLAK", "TESLA"],
    barracks: "NAHAND",
    war_factory: "NAWEAP",
    airfields: &[],
    planes: &[],
    harvester: Some("HARV"),
    army: &[
        ("E2", 30),
        ("FLAKT", 8),
        ("DOG", 2),
        ("SENGINEER", 1),
        ("SHK", 5),
        ("IVAN", 2),
        ("DESO", 3),
        ("TERROR", 3),
        ("HTNK", 24),
        ("HTK", 8),
        ("V3", 4),
        ("DRON", 5),
        ("APOC", 5),
        ("TTNK", 6),
        ("DTRUCK", 2),
        ("SCHP", 3),
        ("ZEP", 1),
    ],
    heroes: &["BORIS"],
    infantry: &["E2", "E2", "FLAKT", "E2", "SHK", "DOG", "DESO", "TERROR"],
    vehicles: &[
        "HTNK", "HTK", "HTNK", "V3", "DRON", "APOC", "TTNK", "DTRUCK",
    ],
};

static YURI: Side = Side {
    base: &[
        "YACNST", "YAPOWR", "YAPOWR", "YABRCK", "YAREFN", "YAWEAP", "YAPOWR", "YAREFN", "NAPSIS",
        "YAGRND", "YATECH", "YAPOWR", "YAGGUN", "YAGGUN", "YAGGUN", "YAPSYT",
    ],
    refinery: "YAREFN",
    defenses: &["YAGGUN", "YAPSYT"],
    barracks: "YABRCK",
    war_factory: "YAWEAP",
    airfields: &[],
    planes: &[],
    harvester: None,
    army: &[
        ("INIT", 30),
        ("BRUTE", 10),
        ("YENGINEER", 1),
        ("VIRUS", 3),
        ("YURI", 4),
        ("LTNK", 26),
        ("YTNK", 10),
        ("CAOS", 4),
        ("TELE", 4),
        ("MIND", 2),
        ("DISK", 6),
    ],
    heroes: &["YURIPR"],
    infantry: &["INIT", "INIT", "BRUTE", "INIT", "VIRUS", "YURI"],
    vehicles: &["LTNK", "YTNK", "LTNK", "CAOS", "TELE", "DISK"],
};

const SLAVE: &str = "SLAV";

struct Arsenal {
    side: &'static Side,
    base: Vec<&'static str>,
    airfields: Vec<&'static str>,
    plane: Option<&'static str>,
    harvester: Option<&'static str>,
    army: Vec<(&'static str, u32)>,
    heroes: Vec<&'static str>,
    infantry: Vec<&'static str>,
    vehicles: Vec<&'static str>,
}

impl Arsenal {
    fn new(rules: &RuleSet, side_index: i32, country: &str, super_weapons: bool) -> Self {
        let side = *[&ALLIED, &SOVIET, &YURI]
            .get(usize::try_from(side_index).expect("benchmark requires a nonnegative stock side"))
            .expect("benchmark requires a stock side");
        let masks = CountryBuildMasks::for_country(rules, country);
        let ownable = |type_id: &str| {
            rules.object(type_id).is_some_and(|object| {
                candidate_allowed(object, masks, side_index, super_weapons, rules)
            })
        };
        let keep = |types: &[&'static str]| -> Vec<&'static str> {
            types
                .iter()
                .copied()
                .filter(|&type_id| ownable(type_id))
                .collect()
        };
        Self {
            side,
            base: keep(side.base),
            airfields: keep(side.airfields),
            plane: side.planes.iter().copied().find(|&plane| ownable(plane)),
            harvester: side.harvester.filter(|&harvester| ownable(harvester)),
            army: side
                .army
                .iter()
                .copied()
                .filter(|&(type_id, _)| ownable(type_id))
                .collect(),
            heroes: keep(side.heroes),
            infantry: keep(side.infantry),
            vehicles: keep(side.vehicles),
        }
    }
}

struct Squad {

    members: Vec<(u64, (i32, i32))>,

    target: usize,
    departs: u64,
}

struct House {
    id: InternedId,
    name: String,

    computer: bool,
    arsenal: Arsenal,
    home: (u16, u16),
    staging: (u16, u16),

    fronts: Vec<usize>,

    buildings: Vec<(u64, &'static str)>,
    squads: Vec<Squad>,

    aircraft: Vec<u64>,

    known: BTreeSet<u64>,
    infantry: Vec<InternedId>,
    vehicles: Vec<InternedId>,
    plane: Option<InternedId>,
    queued: [usize; 2],
    next_focus: usize,
}

pub(crate) struct MatchScenario {
    houses: Vec<House>,
    pub(crate) spawned: usize,
    reinforcements: usize,
}

struct CellSet(Vec<bool>);
const CLAIM_SIDE: usize = jimao_core::map::cell_index::MAX_CELL_SIDE as usize;

impl CellSet {
    fn new() -> Self {
        Self(vec![false; CLAIM_SIDE * CLAIM_SIDE])
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        (0..CLAIM_SIDE as i32).contains(&x)
            && (0..CLAIM_SIDE as i32).contains(&y)
            && self.0[y as usize * CLAIM_SIDE + x as usize]
    }
    fn insert(&mut self, x: i32, y: i32) {
        if (0..CLAIM_SIDE as i32).contains(&x) && (0..CLAIM_SIDE as i32).contains(&y) {
            self.0[y as usize * CLAIM_SIDE + x as usize] = true;
        }
    }
}

struct Ground {
    cells: CellSet,
    ore: CellSet,
    reserved: CellSet,
}

impl Ground {

    fn open(&self, x: i32, y: i32) -> bool {
        self.cells.contains(x, y) && !self.ore.contains(x, y) && !self.reserved.contains(x, y)
    }

    fn reserve(&mut self, centre: (u16, u16), reach: i32) {
        for y in i32::from(centre.1) - reach..=i32::from(centre.1) + reach {
            for x in i32::from(centre.0) - reach..=i32::from(centre.0) + reach {
                self.reserved.insert(x, y);
            }
        }
    }
}

fn spiral(reach: i32) -> Vec<(i32, i32)> {
    let mut offsets: Vec<(i32, i32)> = (-reach..=reach)
        .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
        .filter(|&(dx, dy)| dx * dx + dy * dy <= reach * reach)
        .collect();
    offsets.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx));
    offsets
}

fn army_types(mix: &[(&'static str, u32)], count: usize) -> Vec<&'static str> {
    let total: i64 = mix.iter().map(|&(_, weight)| i64::from(weight)).sum();
    let mut credit = vec![0i64; mix.len()];
    (0..if mix.is_empty() { 0 } else { count })
        .map(|_| {
            for (credit, &(_, weight)) in credit.iter_mut().zip(mix) {
                *credit += i64::from(weight);
            }
            let pick = (0..mix.len())
                .max_by_key(|&i| (credit[i], std::cmp::Reverse(i)))
                .unwrap();
            credit[pick] -= total;
            mix[pick].0
        })
        .collect()
}

pub(crate) fn offset_cell(cell: (u16, u16), offset: (i32, i32), grid: CellGrid) -> (u16, u16) {
    let max = i32::from(grid.side() - 1);
    (
        (i32::from(cell.0) + offset.0).clamp(0, max) as u16,
        (i32::from(cell.1) + offset.1).clamp(0, max) as u16,
    )
}

fn squared_distance(a: (u16, u16), b: (u16, u16)) -> i64 {
    let (dx, dy) = (
        i64::from(a.0) - i64::from(b.0),
        i64::from(a.1) - i64::from(b.1),
    );
    dx * dx + dy * dy
}

fn place_building(
    runtime: &mut SimRuntime,
    ground: &mut Ground,
    offsets: &[(i32, i32)],
    type_id: &str,
    owner: &str,
    anchor: (u16, u16),
) -> Option<u64> {
    let (width, height) = runtime
        .resources
        .rules
        .object(type_id)
        .map(|object| object.foundation.dimensions())?;
    let (width, height) = (i32::from(width), i32::from(height));
    for &(dx, dy) in offsets {
        let x = i32::from(anchor.0) + dx - width / 2;
        let y = i32::from(anchor.1) + dy - height / 2;
        let lane_open =
            (y - 1..=y + height).all(|cy| (x - 1..=x + width).all(|cx| ground.open(cx, cy)));
        if !lane_open {
            continue;
        }
        let SimRuntime {
            simulation,
            resources,
        } = &mut *runtime;
        if let Some(id) = simulation.spawn_object_with_map_overlays(
            type_id,
            owner,
            x as u16,
            y as u16,
            0,
            &resources.rules,
        ) {
            for cy in y - 1..=y + height {
                for cx in x - 1..=x + width {
                    ground.reserved.insert(cx, cy);
                }
            }
            return Some(id);
        }
    }
    None
}

fn place_mobile(
    runtime: &mut SimRuntime,
    ground: &Ground,
    offsets: &[(i32, i32)],
    next: &mut usize,
    type_id: &str,
    owner: &str,
    centre: (u16, u16),
) -> Option<(u64, (i32, i32))> {
    while let Some(&(dx, dy)) = offsets.get(*next) {
        *next += 1;
        let (x, y) = (i32::from(centre.0) + dx, i32::from(centre.1) + dy);
        if !ground.open(x, y) {
            continue;
        }
        let SimRuntime {
            simulation,
            resources,
        } = &mut *runtime;
        if let Some(id) = simulation.spawn_object_with_map_overlays(
            type_id,
            owner,
            x as u16,
            y as u16,
            0,
            &resources.rules,
        ) {
            return Some((id, (dx, dy)));
        }
    }
    None
}

pub(crate) fn session(map: &str, computers: usize) -> SkirmishLaunchSession {
    let mut session = battle_session(map, &COMPUTER_ROSTER[..computers]);
    session.options.starting_credits = CREDITS;
    session.options.tech_level = TECH_LEVEL;
    session.options.unit_count = 0;
    session
}

impl MatchScenario {

    pub(crate) fn setup(
        scenario: &mut HeadlessScenario,
        houses: Option<usize>,
        units: usize,
    ) -> Result<Self, String> {
        let starts: Vec<(u16, u16)> = (0..)
            .map_while(|index| scenario.map.waypoints.get(&index))
            .map(|waypoint| (waypoint.rx, waypoint.ry))
            .collect();
        let sim = &mut scenario.runtime.simulation;
        let local = sim.session().current_house();
        let local_home =
            local.and_then(|id| sim.houses().get(&id)?.base_center().map(|home| (id, home)));
        let mut taken: Vec<_> = local_home.iter().map(|&(_, home)| home).collect();
        let computers: Vec<(InternedId, (u16, u16))> = sim
            .houses()
            .order()
            .iter()
            .filter_map(|&id| {
                let house = sim.houses().get(&id)?;
                (!house.is_human() && !house.multiplay_passive())
                    .then_some((id, house.base_center()?))
            })
            .collect();
        taken.extend(computers.iter().map(|&(_, home)| home));
        let free: Vec<(u16, u16)> = starts
            .iter()
            .copied()
            .filter(|start| !taken.contains(start))
            .collect();
        let playing = houses.unwrap_or(computers.len() + free.len());
        let local_plays = local_home.is_some() && playing == computers.len() + free.len() + 1;
        let seated = computers.len() + usize::from(local_plays);
        if playing < seated.max(2) || playing - seated > free.len() {
            return Err(format!(
                "{playing} houses on {} start waypoints: the launch took {} for itself and {} \
                 computer houses, and a match needs two houses",
                starts.len(),
                taken.len(),
                computers.len()
            ));
        }
        if !local_plays && let Some(local) = local {
            sim.make_house_multiplay_passive(local);
        }
        let humans = playing - seated;

        let mut players: Vec<(InternedId, (u16, u16), bool)> = computers
            .iter()
            .map(|&(id, home)| (id, home, true))
            .collect();
        if local_plays {
            let (id, home) = local_home.expect("local seat checked above");
            players.push((id, home, false));
        }
        for (index, &home) in free.iter().take(humans).enumerate() {
            let country = HUMAN_COUNTRIES[index % HUMAN_COUNTRIES.len()];
            let id = scenario.add_human_house(&format!("Bench{index:02}"), country);
            players.push((id, home, false));
        }

        let grid = scenario.map.header.cell_grid();
        let runtime = &mut scenario.runtime;
        let mut ground = Ground {
            cells: CellSet::new(),
            ore: CellSet::new(),
            reserved: CellSet::new(),
        };
        let sim = &runtime.simulation;
        for terrain in sim.resolved_terrain().iter() {
            for cell in terrain.iter() {
                let (x, y) = (i32::from(cell.rx), i32::from(cell.ry));
                ground.cells.insert(x, y);
                let ore = sim
                    .overlay_grid()
                    .and_then(|grid| grid.cell(cell.rx, cell.ry).overlay_id)
                    .and_then(|id| runtime.resources.rules.overlay_registry().flags(id))
                    .is_some_and(|flags| flags.tiberium);
                if ore {
                    ground.ore.insert(x, y);
                }
            }
        }
        let base_offsets = spiral(BASE_REACH);
        let army_offsets = spiral(ARMY_REACH);
        let ore_offsets = spiral(ORE_REACH);

        let homes: Vec<(u16, u16)> = players.iter().map(|&(_, home, _)| home).collect();
        let super_weapons = runtime.simulation.session().game_options().super_weapons;
        let mut houses = Vec::with_capacity(players.len());
        for (index, &(id, home, computer)) in players.iter().enumerate() {
            let sim = &mut runtime.simulation;
            let state = &sim.houses()[&id];
            let side_index = state.side_index();
            let country = state
                .country()
                .map(|country| sim.interner().resolve(country).to_string())
                .unwrap_or_default();
            let arsenal = Arsenal::new(
                &runtime.resources.rules,
                side_index,
                &country,
                super_weapons,
            );
            let mut fronts: Vec<usize> = (0..homes.len()).filter(|&other| other != index).collect();
            fronts.sort_by_key(|&other| (squared_distance(homes[other], home), other));
            let toward = homes[fronts[0]];
            let raw = (
                i32::from(home.0) + (i32::from(toward.0) - i32::from(home.0)) / STAGING_DIVISOR,
                i32::from(home.1) + (i32::from(toward.1) - i32::from(home.1)) / STAGING_DIVISOR,
            );
            let staging = army_offsets
                .iter()
                .map(|&(dx, dy)| (raw.0 + dx, raw.1 + dy))
                .find(|&(x, y)| ground.open(x, y))
                .map_or(home, |(x, y)| (x as u16, y as u16));
            let mut intern = |types: &[&'static str]| -> Vec<InternedId> {
                types.iter().map(|name| sim.intern(name)).collect()
            };
            let infantry = intern(&arsenal.infantry);
            let vehicles = intern(&arsenal.vehicles);
            let plane = intern(arsenal.plane.as_slice()).first().copied();
            houses.push(House {
                id,
                name: sim.interner().resolve(id).to_string(),
                computer,
                arsenal,
                home,
                staging,
                fronts,
                buildings: Vec::new(),
                squads: Vec::new(),
                aircraft: Vec::new(),
                known: BTreeSet::new(),
                infantry,
                vehicles,
                plane,
                queued: [0; 2],
                next_focus: 0,
            });
        }

        let mut spawned = 0;

        for house in houses.iter().filter(|house| house.computer) {
            ground.reserve(house.home, DEPLOY_PAD);
        }
        for house in houses.iter_mut() {
            let owner = house.name.clone();
            let side = house.arsenal.side;
            let toward_ore = ore_offsets
                .iter()
                .map(|&offset| offset_cell(house.home, offset, grid))
                .find(|&(x, y)| ground.ore.contains(i32::from(x), i32::from(y)))
                .unwrap_or(house.home);
            let front = offset_cell(
                house.home,
                (
                    (i32::from(house.staging.0) - i32::from(house.home.0)) * 3 / 5,
                    (i32::from(house.staging.1) - i32::from(house.home.1)) * 3 / 5,
                ),
                grid,
            );

            let base = &house.arsenal.base[usize::from(house.computer)..];
            for &type_id in base {
                let anchor = if type_id == side.refinery {
                    toward_ore
                } else if side.defenses.contains(&type_id) {
                    front
                } else {
                    house.home
                };
                match place_building(runtime, &mut ground, &base_offsets, type_id, &owner, anchor) {
                    Some(id) => {
                        house.buildings.push((id, type_id));
                        house.known.insert(id);
                    }
                    None => eprintln!("house {owner}: no room for {type_id}"),
                }
            }
            spawned += house.buildings.len();

            let extras: Vec<(&'static str, (u16, u16), usize)> = house
                .buildings
                .iter()
                .filter_map(|&(_, type_id)| {
                    if house.arsenal.airfields.contains(&type_id) {
                        house.arsenal.plane.map(|plane| (plane, house.home, 4))
                    } else if type_id == side.refinery {
                        house
                            .arsenal
                            .harvester
                            .map(|harvester| (harvester, toward_ore, 1))
                    } else {
                        None
                    }
                })
                .collect();
            for (type_id, centre, count) in extras {
                let mut next = 0;
                for _ in 0..count {
                    let Some((id, _)) = place_mobile(
                        runtime,
                        &ground,
                        &army_offsets,
                        &mut next,
                        type_id,
                        &owner,
                        centre,
                    ) else {
                        continue;
                    };
                    house.known.insert(id);
                    let aircraft = runtime
                        .simulation
                        .entities()
                        .get(id)
                        .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
                    if aircraft {
                        house.aircraft.push(id);
                    }
                    spawned += 1;
                }
            }
        }

        let quota = units / houses.len();
        let count = houses.len();
        for (index, house) in houses.iter_mut().enumerate() {
            let owner = house.name.clone();
            let share = quota + usize::from(index < units % count);
            let heroes = house.arsenal.heroes.len().min(share);
            let mut types = army_types(&house.arsenal.army, share - heroes);
            types.extend(house.arsenal.heroes.iter().copied().take(heroes));
            let mut next = 0;
            let mut army = Vec::with_capacity(types.len());
            for type_id in types {
                match place_mobile(
                    runtime,
                    &ground,
                    &army_offsets,
                    &mut next,
                    type_id,
                    &owner,
                    house.staging,
                ) {
                    Some(member) => army.push(member),
                    None => {
                        eprintln!("house {owner}: no room for {type_id}");
                        break;
                    }
                }
            }
            spawned += army.len();
            house.known.extend(army.iter().map(|&(id, _)| id));
            if house.computer {
                continue;
            }
            let entities = runtime.simulation.entities();
            let (aircraft, marching): (Vec<_>, Vec<_>) = army.into_iter().partition(|&(id, _)| {
                entities
                    .get(id)
                    .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
            });
            house.aircraft.extend(aircraft.iter().map(|&(id, _)| id));
            let marching: Vec<_> = marching
                .into_iter()
                .enumerate()
                .filter(|(position, _)| position % HOME_GUARD != HOME_GUARD - 1)
                .map(|(_, member)| member)
                .collect();
            let fronts = house.fronts.len().min(FRONTS);
            house.squads = marching
                .chunks(SQUAD)
                .enumerate()
                .map(|(squad, members)| Squad {
                    members: members.to_vec(),
                    target: house.fronts[squad % fronts],
                    departs: 1 + (index as u64 * 7 + squad as u64 * 3) % LAUNCH_SPREAD,
                })
                .collect();
        }
        runtime
            .simulation
            .resolve_type_handles(&runtime.resources.rules);
        Ok(Self {
            houses,
            spawned,
            reinforcements: 0,
        })
    }

    pub(crate) fn houses(&self) -> usize {
        self.houses.len()
    }

    pub(crate) fn computers(&self) -> usize {
        self.houses.iter().filter(|house| house.computer).count()
    }

    fn defeated(runtime: &SimRuntime, id: InternedId) -> bool {
        runtime
            .simulation
            .houses()
            .get(&id)
            .is_none_or(|house| house.is_defeated())
    }

    fn alive(runtime: &SimRuntime, id: u64) -> bool {
        runtime
            .simulation
            .entities()
            .get(id)
            .is_some_and(|entity| entity.is_alive() && !entity.in_limbo())
    }

    fn front(&self, runtime: &SimRuntime, house: usize, nth: usize) -> Option<usize> {
        let living: Vec<usize> = self.houses[house]
            .fronts
            .iter()
            .copied()
            .filter(|&other| !Self::defeated(runtime, self.houses[other].id))
            .take(FRONTS)
            .collect();
        (!living.is_empty()).then(|| living[nth % living.len()])
    }

    fn target_building(&self, runtime: &SimRuntime, house: usize) -> Option<u64> {
        self.houses[house]
            .buildings
            .iter()
            .rev()
            .map(|&(id, _)| id)
            .find(|&id| Self::alive(runtime, id))
    }

    fn attack_move(
        orders: &mut Vec<CommandEnvelope>,
        runtime: &SimRuntime,
        owner: InternedId,
        at: u64,
        members: &[(u64, (i32, i32))],
        destination: (u16, u16),
    ) {
        let grid = runtime
            .simulation
            .resolved_terrain()
            .map_or(CellGrid::Retail, |terrain| terrain.cell_grid());
        for &(id, offset) in members {
            if !Self::alive(runtime, id) {
                continue;
            }
            let (x, y) = offset_cell(destination, offset, grid);
            orders.push(CommandEnvelope::new(
                owner,
                at,
                Command::AttackMove {
                    entity_id: id,
                    target: None,
                    destination: Some(TargetKind::Cell(x, y)),
                },
            ));
        }
    }

    fn attack(
        orders: &mut Vec<CommandEnvelope>,
        runtime: &SimRuntime,
        owner: InternedId,
        at: u64,
        attackers: impl IntoIterator<Item = u64>,
        target: u64,
    ) {
        for attacker in attackers {
            if Self::alive(runtime, attacker) {
                orders.push(CommandEnvelope::new(
                    owner,
                    at,
                    Command::Attack {
                        attacker_id: attacker,
                        target_id: target,
                    },
                ));
            }
        }
    }

    pub(crate) fn orders(&mut self, runtime: &SimRuntime, tick: u64) -> Vec<CommandEnvelope> {
        let at = runtime.simulation.session().tick() + 1;
        let mut orders = Vec::new();
        for index in 0..self.houses.len() {
            let (id, stagger) = (self.houses[index].id, index as u64);
            if self.houses[index].computer || Self::defeated(runtime, id) {
                continue;
            }
            if tick == 0 {
                let house = &self.houses[index];
                let side = house.arsenal.side;
                let producers: Vec<u64> = house
                    .buildings
                    .iter()
                    .filter(|&&(_, type_id)| {
                        type_id == side.barracks
                            || type_id == side.war_factory
                            || house.arsenal.airfields.contains(&type_id)
                    })
                    .map(|&(id, _)| id)
                    .collect();
                orders.push(CommandEnvelope::new(
                    id,
                    at,
                    Command::SetRally {
                        rx: house.staging.0,
                        ry: house.staging.1,
                        producer_ids: producers,
                    },
                ));
            }

            for squad in 0..self.houses[index].squads.len() {
                let departs = self.houses[index].squads[squad].departs;
                if tick < departs || !(tick - departs).is_multiple_of(REORDER_EVERY) {
                    continue;
                }
                let mut target = self.houses[index].squads[squad].target;
                if Self::defeated(runtime, self.houses[target].id) {
                    let Some(next) = self.front(runtime, index, squad) else {
                        continue;
                    };
                    target = next;
                    self.houses[index].squads[squad].target = target;
                }
                Self::attack_move(
                    &mut orders,
                    runtime,
                    id,
                    at,
                    &self.houses[index].squads[squad].members,
                    self.houses[target].home,
                );
            }

            if tick >= LAUNCH_SPREAD && (tick + stagger * 13).is_multiple_of(FOCUS_EVERY) {
                let squads = self.houses[index].squads.len();
                for step in 0..squads {
                    let squad = (self.houses[index].next_focus + step) % squads;
                    let Squad {
                        members, target, ..
                    } = &self.houses[index].squads[squad];
                    if !members.iter().any(|&(id, _)| Self::alive(runtime, id)) {
                        continue;
                    }
                    if let Some(building) = self.target_building(runtime, *target) {
                        let attackers = members.iter().map(|&(id, _)| id);
                        Self::attack(&mut orders, runtime, id, at, attackers, building);
                    }
                    self.houses[index].next_focus = squad + 1;
                    break;
                }
            }

            if tick >= LAUNCH_SPREAD
                && (tick + stagger * 17).is_multiple_of(REORDER_EVERY)
                && let Some(building) = self
                    .front(runtime, index, 0)
                    .and_then(|target| self.target_building(runtime, target))
            {
                let entities = runtime.simulation.entities();
                self.houses[index]
                    .aircraft
                    .retain(|&plane| entities.get(plane).is_some_and(|plane| plane.is_alive()));
                let planes = self.houses[index].aircraft.iter().copied();
                Self::attack(&mut orders, runtime, id, at, planes, building);
            }

            let house = &self.houses[index];
            let standing = |type_id: &str| {
                house
                    .buildings
                    .iter()
                    .any(|&(id, built)| built == type_id && Self::alive(runtime, id))
            };
            let room = |category| {
                runtime
                    .simulation
                    .production()
                    .factories()
                    .view(id, category)
                    .is_none_or(|factory| factory.queue.len() < QUEUE_DEPTH)
            };
            let mut queue = Vec::new();
            if !house.infantry.is_empty()
                && (tick + stagger * 3).is_multiple_of(INFANTRY_EVERY)
                && standing(house.arsenal.side.barracks)
                && room(ProductionCategory::Infantry)
            {
                queue.push((0, house.infantry[house.queued[0] % house.infantry.len()]));
            }
            if !house.vehicles.is_empty()
                && (tick + stagger * 5).is_multiple_of(VEHICLE_EVERY)
                && standing(house.arsenal.side.war_factory)
                && room(ProductionCategory::Vehicle)
            {
                queue.push((1, house.vehicles[house.queued[1] % house.vehicles.len()]));
            }
            if let Some(plane) = house.plane
                && (tick + stagger * 7).is_multiple_of(AIRCRAFT_EVERY)
                && house
                    .arsenal
                    .airfields
                    .iter()
                    .any(|&airfield| standing(airfield))
                && room(ProductionCategory::Aircraft)
            {
                queue.push((2, plane));
            }
            for (list, type_id) in queue {
                orders.push(CommandEnvelope::new(
                    id,
                    at,
                    Command::QueueProduction { type_id },
                ));
                if list < 2 {
                    self.houses[index].queued[list] += 1;
                }
            }

            if tick > 0 && (tick + stagger * 11).is_multiple_of(REINFORCE_EVERY) {
                let sim = &runtime.simulation;
                let slave = sim.interner().get(SLAVE);
                let house = &self.houses[index];
                let selectable = |type_ref: InternedId| {
                    sim.interner()
                        .object_type(type_ref, &runtime.resources.rules)
                        .is_some_and(|object| object.selectable)
                };
                let fresh: Vec<(u64, bool)> = sim
                    .entities()
                    .values()
                    .filter(|entity| {
                        entity.owner() == id
                            && entity.is_alive()
                            && !entity.in_limbo()
                            && entity.category() != EntityCategory::Structure
                            && !entity.is_harvester()
                            && Some(entity.type_ref()) != slave
                            && !house.known.contains(&entity.stable_id())
                            && selectable(entity.type_ref())
                    })
                    .map(|entity| {
                        (
                            entity.stable_id(),
                            entity.category() == EntityCategory::Aircraft,
                        )
                    })
                    .collect();
                if !fresh.is_empty() {
                    self.reinforcements += fresh.len();
                    let house = &mut self.houses[index];
                    house.known.extend(fresh.iter().map(|&(id, _)| id));
                    house.aircraft.extend(
                        fresh
                            .iter()
                            .filter(|&&(_, aircraft)| aircraft)
                            .map(|&(id, _)| id),
                    );
                    let members: Vec<(u64, (i32, i32))> = fresh
                        .iter()
                        .filter(|&&(_, aircraft)| !aircraft)
                        .enumerate()
                        .map(|(position, &(id, _))| {
                            let side = 5;
                            let position = position as i32;
                            (id, (position % side - side / 2, position / side - side / 2))
                        })
                        .collect();
                    if !members.is_empty()
                        && let Some(target) = self.front(runtime, index, 0)
                    {
                        Self::attack_move(
                            &mut orders,
                            runtime,
                            id,
                            at,
                            &members,
                            self.houses[target].home,
                        );
                        self.houses[index].squads.push(Squad {
                            members,
                            target,
                            departs: tick,
                        });
                    }
                }
            }
        }
        orders
    }

    pub(crate) fn progress(&self, runtime: &SimRuntime) -> String {
        let sim = &runtime.simulation;
        let ids: BTreeSet<InternedId> = self.houses.iter().map(|house| house.id).collect();
        let mut counts = [0usize; 4];
        for entity in sim.entities().values() {
            if entity.is_alive() && !entity.in_limbo() && ids.contains(&entity.owner()) {
                counts[match entity.category() {
                    EntityCategory::Infantry => 0,
                    EntityCategory::Unit => 1,
                    EntityCategory::Aircraft => 2,
                    EntityCategory::Structure => 3,
                }] += 1;
            }
        }
        let (mut credits, mut spent, mut defeated) = (0i64, 0i64, 0usize);

        let (mut factories, mut queued, mut held, mut low_power) = ([0usize; 3], 0usize, 0, 0);
        for house in &self.houses {
            if let Some(state) = sim.houses().get(&house.id) {
                credits += i64::from(state.economy().credits());
                spent += i64::from(state.economy().spent_credits());
                defeated += usize::from(state.is_defeated());
            }
            let (output, drain) = jimao_core::sim::production::power_balance_for_owner(
                sim,
                &runtime.resources.rules,
                &house.name,
            );
            low_power += usize::from(output < drain);
            for category in [
                ProductionCategory::Infantry,
                ProductionCategory::Vehicle,
                ProductionCategory::Aircraft,
            ] {
                if let Some(factory) = sim.production().factories().view(house.id, category) {
                    queued += factory.queue.len();
                    held += usize::from(factory.on_hold || factory.suspended);
                    factories[if factory.complete_object().is_some() {
                        1
                    } else if factory.object.is_some() {
                        0
                    } else {
                        2
                    }] += 1;
                }
            }
        }
        format!(
            "infantry={} vehicles={} aircraft={} buildings={} reinforcements={} credits={credits} spent={spent} defeated={defeated} factories_building={} factories_done={} factories_idle={} factories_held={held} queued={queued} low_power={low_power}",
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            self.reinforcements,
            factories[0],
            factories[1],
            factories[2]
        )
    }
}

#[cfg(test)]
mod scale_target_tests {
    use super::*;

    #[test]
    fn client_timing_is_opt_in_and_uses_the_client_step() {
        let parse = |extra: &[&str]| {
            crate::parse_args_from(
                ["--ra2-dir", "unused"]
                    .into_iter()
                    .chain(extra.iter().copied())
                    .map(str::to_owned),
            )
            .expect("benchmark arguments")
        };
        assert_eq!(parse(&[]).tick_ms(), 66);
        assert_eq!(parse(&["--client-timing"]).tick_ms(), 22);
    }

    #[test]
    fn offsets_keep_extended_coordinates() {
        assert_eq!(
            offset_cell((700, 700), (6, -2), CellGrid::Extended),
            (706, 698)
        );
        assert_eq!(
            offset_cell((510, 510), (6, -2), CellGrid::Retail),
            (511, 508)
        );
        assert_eq!(
            offset_cell((1020, 1), (6, -2), CellGrid::Extended),
            (1023, 0)
        );
    }

    #[test]
    #[ignore = "requires RA2_DIR and JIMAO_PERF_MAP pointing to a 500-cell map with 30 starts"]
    fn full_capacity_match_uses_the_local_house_as_a_player() {
        let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("retail assets"));
        let map = std::env::var("JIMAO_PERF_MAP").expect("generated scale map");
        let mut scenario = jimao_core::headless_scenario::load_session(
            &retail,
            &map,
            0x5EED0001,
            session(&map, 0),
        )
        .expect("load retail map");
        assert_eq!(
            (scenario.map.header.width, scenario.map.header.height),
            (500, 500)
        );
        let local = scenario
            .sim()
            .session()
            .current_house()
            .expect("local player");
        let initial_houses = scenario.sim().houses().len();
        let script = MatchScenario::setup(&mut scenario, Some(30), 60).expect("all 30 starts play");
        assert_eq!(script.houses(), 30);
        assert_eq!(scenario.sim().houses().len(), initial_houses + 29);
        assert!(script.houses.iter().any(|house| house.id == local));
        assert!(
            script
                .houses
                .iter()
                .all(|house| !scenario.sim().houses()[&house.id].multiplay_passive())
        );
        assert!(
            script
                .houses
                .iter()
                .any(|house| house.home.0 > 511 && house.home.1 > 511)
        );
    }
}
