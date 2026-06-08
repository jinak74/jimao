use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::projectile_type::ProjectileType;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cell_rect::{CellRef, get_cellclass_in_query};
use crate::sim::components::DriveCoord;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::fixed_deck_z_for_cell_ref;

const LEPTONS_PER_CELL: i32 = 256;

const CLIFF_STEP_LEVELS: i32 = 4;

#[derive(Clone, Copy, Default)]
pub struct LineOfFireInputs<'a> {
    pub overlay_grid: Option<&'a OverlayGrid>,
    pub overlay_registry: Option<&'a OverlayTypeRegistry>,
    pub alliances: Option<&'a HouseAlliances>,

    pub buildings: Option<CellBuildings<'a>>,
}

impl<'a> LineOfFireInputs<'a> {

    #[cfg(any(test, feature = "test-support"))]
    pub const fn terrain_only() -> Self {
        Self {
            overlay_grid: None,
            overlay_registry: None,
            alliances: None,
            buildings: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct CellBuildings<'a> {
    pub(crate) occupancy: &'a crate::sim::occupancy::OccupancyGrid,
    pub(crate) entities: &'a crate::sim::entity_store::EntityStore,
}

impl<'a> CellBuildings<'a> {

    pub fn of(
        occupancy: &'a crate::sim::occupancy::OccupancyGrid,
        entities: &'a crate::sim::entity_store::EntityStore,
    ) -> Self {
        Self {
            occupancy,
            entities,
        }
    }

    fn building(&self, cell: &CellRef<'_>) -> Option<&'a crate::sim::game_entity::GameEntity> {
        let CellRef::Real(cell) = cell else {
            return None;
        };
        let id = self.occupancy.first_building_on_layer(
            cell.rx,
            cell.ry,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )?;
        self.entities.get(id)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LineOfFireParties {
    pub firing_house: Option<InternedId>,
    pub source_object: Option<u64>,
    pub target_object: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LineOfFireShot {
    pub subject_to_cliffs: bool,
    pub subject_to_walls: bool,

    pub subject_to_solid: bool,
    pub parties: LineOfFireParties,
}

impl LineOfFireShot {

    pub(crate) fn of(
        projectile: Option<&ProjectileType>,
        parties: LineOfFireParties,
        ares: bool,
    ) -> Self {
        Self {
            subject_to_cliffs: projectile.is_some_and(|p| p.subject_to_cliffs),
            subject_to_walls: projectile.is_some_and(|p| p.subject_to_walls),
            subject_to_solid: ares
                && projectile.is_some_and(|p| p.bullet_type_ext.subject_to_solid),
            parties,
        }
    }

    fn subject_to_anything(&self) -> bool {
        self.subject_to_cliffs || self.subject_to_walls || self.subject_to_solid
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static LINE_SAMPLES: std::cell::RefCell<Option<Vec<DriveCoord>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn trace_line_samples<T>(run: impl FnOnce() -> T) -> (T, Vec<DriveCoord>) {
    LINE_SAMPLES.with_borrow_mut(|trace| {
        assert!(trace.is_none(), "nested line sample trace");
        *trace = Some(Vec::new());
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            LINE_SAMPLES.with_borrow_mut(|trace| *trace = None);
        }
    }
    let reset = Reset;
    let result = run();
    let samples = LINE_SAMPLES.with_borrow_mut(|trace| trace.take().unwrap());
    drop(reset);
    (result, samples)
}

pub(crate) struct CellObstructionProbe<'p, 'a> {
    pub source: &'p CellRef<'a>,
    pub target: &'p CellRef<'a>,
    pub previous: &'p CellRef<'a>,
    pub sample: DriveCoord,
    pub shot: LineOfFireShot,
}

fn overlay(cell: &CellRef<'_>, los: &LineOfFireInputs<'_>) -> (Option<u8>, Option<InternedId>) {
    match cell {
        CellRef::Real(cell) => los.overlay_grid.map_or((None, None), |grid| {
            let entry = grid.cell(cell.rx, cell.ry);
            (entry.overlay_id, entry.wall_owner)
        }),
        CellRef::Dummy { cell } => (cell.overlay_fields().0, None),
    }
}

fn wall(cell: &CellRef<'_>, los: &LineOfFireInputs<'_>) -> Option<Option<InternedId>> {
    let (id, owner) = overlay(cell, los);
    id.is_some_and(|id| {
        los.overlay_registry
            .and_then(|r| r.flags(id))
            .is_some_and(|f| f.wall)
    })
    .then_some(owner)
}

fn houses_allied(
    asker: Option<InternedId>,
    other: Option<InternedId>,
    interner: &StringInterner,
    los: &LineOfFireInputs<'_>,
) -> bool {
    let (Some(asker), Some(other), Some(alliances)) = (asker, other, los.alliances) else {
        return false;
    };
    interner.try_resolve(asker).is_some()
        && interner.try_resolve(other).is_some()
        && alliances.is_allied(interner, asker, other)
}

pub(crate) fn cell_blocks_line_of_fire<'a>(
    probe: CellObstructionProbe<'_, 'a>,
    interner: &StringInterner,
    rules: &RuleSet,
    los: &LineOfFireInputs<'_>,
    terrain: Option<&ResolvedTerrainGrid>,
    mut lookup: impl FnMut((i16, i16)) -> CellRef<'a>,
) -> Option<CellRef<'a>> {
    #[cfg(any(test, feature = "test-support"))]
    LINE_SAMPLES.with_borrow_mut(|trace| {
        if let Some(samples) = trace {
            samples.push(probe.sample);
        }
    });
    let packed = (
        (probe.sample.x / LEPTONS_PER_CELL) as i16,
        (probe.sample.y / LEPTONS_PER_CELL) as i16,
    );
    let cell = lookup(packed);
    if rules.ares() {
        ares_obstacle(&probe, cell, interner, rules, los, terrain)
    } else {
        native_obstacle(probe, cell, packed, interner, rules, los, terrain, lookup)
    }
}

fn native_obstacle<'a>(
    probe: CellObstructionProbe<'_, 'a>,
    cell: CellRef<'a>,
    packed: (i16, i16),
    interner: &StringInterner,
    rules: &RuleSet,
    los: &LineOfFireInputs<'_>,
    terrain: Option<&ResolvedTerrainGrid>,
    mut lookup: impl FnMut((i16, i16)) -> CellRef<'a>,
) -> Option<CellRef<'a>> {
    let effective = |cell: &CellRef<'_>| {
        let view = crate::sim::map::bridge_topology::CellBridgeView::from_cell_ref(cell);
        if view.is_anchor()
            && let Some(deck) = fixed_deck_z_for_cell_ref(terrain, cell)
        {
            return deck / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
        }
        view.effective_height()
    };
    let blocks = |cell: &CellRef<'_>| {
        if probe.shot.subject_to_cliffs
            && effective(cell).wrapping_sub(effective(probe.previous)) >= CLIFF_STEP_LEVELS
            && effective(cell) > effective(probe.source)
        {
            return true;
        }
        if !probe.shot.subject_to_walls
            || cell == probe.target
            || probe.source.signed_level() > probe.target.signed_level()
        {
            return false;
        }
        let Some(owner) = wall(cell, los) else {
            return false;
        };

        !(rules.allied_wall_transparency
            && houses_allied(owner, probe.shot.parties.firing_house, interner, los))
    };
    if !blocks(&cell) {
        return None;
    }
    let center = cell.center_coordinate().expect("Cell486840 slope");
    if crate::util::native_x87::distance_3d_leptons(
        [probe.sample.x, probe.sample.z, probe.sample.y],
        [center.x, center.z, center.y],
    ) <= 85
    {
        return Some(cell);
    }
    let source = probe
        .source
        .center_coordinate()
        .expect("source Cell486840 slope");
    let target = probe
        .target
        .center_coordinate()
        .expect("target Cell486840 slope");
    let major_x = source.x.wrapping_sub(target.x).wrapping_abs();
    let major_y = source.y.wrapping_sub(target.y).wrapping_abs();
    let off_x = probe.sample.x.wrapping_sub(center.x).wrapping_abs();
    let off_y = probe.sample.y.wrapping_sub(center.y).wrapping_abs();
    if (major_x > major_y && off_y > off_x) || (major_y > major_x && off_x > off_y) {
        let second = lookup(packed);
        if !blocks(&second) {
            return None;
        }
    }
    Some(cell)
}

fn ares_obstacle<'a>(
    probe: &CellObstructionProbe<'_, 'a>,
    cell: CellRef<'a>,
    interner: &StringInterner,
    rules: &RuleSet,
    los: &LineOfFireInputs<'_>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<CellRef<'a>> {
    let level = |cell: &CellRef<'_>| {
        if let Some(deck) = fixed_deck_z_for_cell_ref(terrain, cell) {
            return deck / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
        }
        let bridge = cell.bridge_flags_0x1180() & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        i32::from(cell.signed_level() as u8) + if bridge != 0 { 4 } else { 0 }
    };
    let shot = &probe.shot;
    let cliff = || {
        shot.subject_to_cliffs
            && level(&cell) - level(probe.previous) >= CLIFF_STEP_LEVELS
            && level(&cell) - level(probe.source) > 0
    };
    let wall = || {
        if !shot.subject_to_walls
            || &cell == probe.target
            || probe.source.signed_level() as u8 > probe.target.signed_level() as u8
        {
            return false;
        }
        let Some(owner) = wall(&cell, los) else {
            return false;
        };
        !(rules.allied_wall_transparency
            && houses_allied(owner, shot.parties.firing_house, interner, los))
    };
    let building = || {
        if !shot.subject_to_solid {
            return false;
        }
        let Some(building) = los
            .buildings
            .and_then(|buildings| buildings.building(&cell))
        else {
            return false;
        };
        let id = Some(building.stable_id());
        if id == shot.parties.source_object || id == shot.parties.target_object {
            return false;
        }

        if rules.ares_building_globals().allied_solid_transparency
            && houses_allied(
                Some(building.owner()),
                shot.parties.firing_house,
                interner,
                los,
            )
        {
            return false;
        }
        let Some(kind) = interner.object_type(building.type_ref(), rules) else {
            return false;
        };
        if kind.gate && building.is_open_gate() {
            return false;
        }
        let mut height = kind.building_type_ext().solid_height;
        if height == 0 {
            return false;
        }
        if height < 0 {

            height = rules.building_launch_height(kind);
        }
        let CellRef::Real(real) = &cell else {
            return false;
        };
        let floor = crate::util::lepton::ground_height_leptons(
            real.level,
            real.slope_type,
            probe.sample.x,
            probe.sample.y,
        )
        .expect("Map578080 requires a supported CellClass slope");
        probe.sample.z <= height.wrapping_shl(8).wrapping_add(floor)
    };
    (cliff() || wall() || building()).then_some(cell)
}

pub(crate) fn walk_line_for_blocking_cell<'a>(
    src: (i64, i64, i64),
    tgt: (i64, i64, i64),
    shot: LineOfFireShot,
    rules: &RuleSet,
    cells: &NativeCellQuery<'a>,
    interner: &StringInterner,
    los: &LineOfFireInputs<'_>,
) -> Option<CellRef<'a>> {
    if !shot.subject_to_anything() {
        return None;
    }
    let src = [src.0 as i32, src.1 as i32, src.2 as i32];
    let tgt = [tgt.0 as i32, tgt.1 as i32, tgt.2 as i32];
    let packed = |p: [i32; 3]| {
        (
            (p[0] / LEPTONS_PER_CELL) as i16,
            (p[1] / LEPTONS_PER_CELL) as i16,
        )
    };
    let (sx, sy) = packed(src);
    let (tx, ty) = packed(tgt);
    let steps = (i32::from(sx) - i32::from(tx))
        .abs()
        .max((i32::from(sy) - i32::from(ty)).abs());

    let delta = if steps == 0 {
        [0; 3]
    } else {
        std::array::from_fn(|i| tgt[i].wrapping_sub(src[i]) / steps)
    };
    let lookup = |(x, y): (i16, i16)| {
        get_cellclass_in_query(
            Some(cells.terrain()),
            i32::from(x),
            i32::from(y),
            Some(cells),
        )
    };

    let (source, target) = if rules.ares() {
        let target = lookup((tx, ty));
        (lookup((sx, sy)), target)
    } else {
        let source = lookup((sx, sy));
        (source, lookup((tx, ty)))
    };
    let mut previous = None;
    let mut offset = [0i32; 3];
    for _ in 0..steps {
        let sample = std::array::from_fn::<_, 3, _>(|i| src[i].wrapping_add(offset[i]));
        if let Some(hit) = cell_blocks_line_of_fire(
            CellObstructionProbe {
                source: &source,
                target: &target,

                previous: previous.as_ref().unwrap_or(&source),
                sample: DriveCoord {
                    x: sample[0],
                    y: sample[1],
                    z: sample[2],
                },
                shot,
            },
            interner,
            rules,
            los,
            Some(cells.terrain()),
            lookup,
        ) {
            return Some(hit);
        }

        previous = Some(lookup(packed(sample)));
        for i in 0..3 {
            offset[i] = offset[i].wrapping_add(delta[i]);
        }
    }
    None
}

pub(crate) fn line_of_fire_blocking_cell<'a>(
    src: (i64, i64, i64),
    tgt: (i64, i64, i64),
    weapon: &WeaponType,
    parties: LineOfFireParties,
    rules: &RuleSet,
    cells: &NativeCellQuery<'a>,
    interner: &StringInterner,
    los: &LineOfFireInputs<'_>,
) -> Option<CellRef<'a>> {

    let projectile = rules.weapon_projectile(weapon);

    let hit = walk_line_for_blocking_cell(
        src,
        tgt,
        LineOfFireShot::of(projectile, parties, rules.ares()),
        rules,
        cells,
        interner,
        los,
    )?;

    if matches!(
        crate::sim::cell_kernel::wall_connection_step(
            overlay(&hit, los).0.map_or(-1, i32::from),
            -1,
            los.overlay_registry,
            rules.ares_form(),
        ),
        crate::sim::cell_kernel::WallConnectionStep::Return(true)
    ) {

        let warhead_breaks_walls = rules.weapon_warhead(weapon).is_some_and(|wh| wh.wall);
        return (!warhead_breaks_walls).then_some(hit);
    }

    if rules.ares()
        && let Some(building) = los.buildings.and_then(|buildings| buildings.building(&hit))
    {

        let allied = houses_allied(parties.firing_house, Some(building.owner()), interner, los);
        let building_level = interner
            .object_type(building.type_ref(), rules)
            .map_or(1, |kind| kind.building_type_ext().solid_level);
        if !allied && projectile.map_or(0, |p| p.bullet_type_ext.solid_level) >= building_level {
            return None;
        }
    }

    Some(hit)
}
#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;

    use crate::rules::ini_parser::IniFile;

    use crate::sim::intern::StringInterner;
    use crate::sim::overlay_grid::OverlayGrid;

    fn rules_ini(extra: &str) -> String {
        format!(
            "[OverlayTypes]\n1=GASAND\n2=CYCL\n3=GAWALL\n\n\
             [GASAND]\nWall=yes\n\n[CYCL]\n\n[GAWALL]\nWall=yes\n\n\
             [VehicleTypes]\n0=TANK\n\n\
             [TANK]\nStrength=100\nArmor=heavy\nPrimary=GUN\nSecondary=GUNWALL\n\n\
             [GUN]\nDamage=20\nROF=10\nRange=8\nSpeed=30\nProjectile=SHELL\nWarhead=WH\n\n\
             [GUNWALL]\nDamage=20\nROF=10\nRange=8\nSpeed=30\nProjectile=SHELL\nWarhead=WHWALL\n\n\
             {extra}\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\n\
             [WHWALL]\nWall=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )
    }

    fn overlay_registry(extra: &str) -> OverlayTypeRegistry {
        OverlayTypeRegistry::from_ini(&IniFile::from_str(&rules_ini(extra)), None)
    }

    #[test]
    fn ares_cliff_counts_the_bridge_bit() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let blocks = |flags| {
            let mut terrain = crate::map::resolved_terrain::test_grid(
                8,
                8,
                crate::map::resolved_terrain::test_flat_cell,
            );
            terrain
                .cell_mut_for_test(3, 1)
                .unwrap()
                .bridge_facts
                .raw_flags = flags;
            let query = NativeCellQuery::canonical(&terrain);
            walk_line_for_blocking_cell(
                (384, 384, 0),
                (7 * 256 + 128, 384, 0),
                LineOfFireShot {
                    subject_to_cliffs: true,
                    ..Default::default()
                },
                RuleSet::empty_for_test(),
                &query,
                &StringInterner::new(),
                &LineOfFireInputs::default(),
            )
            .is_some()
        };
        assert!(blocks(0x100));
        assert!(!blocks(0x80));
    }

    #[test]
    fn ares_solid_building_blocks_the_line_until_pierced() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::map::entities::EntityCategory;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::intern::{test_intern, test_interner};
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::{CellListInsertion, OccupancyGrid};

        let rules_for = |extra: &str| {
            RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str(&format!(
                    "[BuildingTypes]\n0=BLDG\n[BLDG]\nStrength=100\n\
                     [VehicleTypes]\n0=TANK\n[TANK]\nPrimary=GUN\nSecondary=PIERCE\n\
                     [GUN]\nDamage=1\nRange=8\nProjectile=SHOT\nWarhead=WH\n\
                     [PIERCE]\nDamage=1\nRange=8\nProjectile=PIERCER\nWarhead=WH\n\
                     [SHOT]\nSubjectToBuildings=yes\n\
                     [PIERCER]\nSubjectToBuildings=yes\nSolidLevel=1\n\
                     [WH]\nVerses=100%\n{extra}"
                )),
                &IniFile::from_str("[BLDG]\nSolidHeight=1\n"),
            )
            .unwrap()
        };
        let terrain = crate::map::resolved_terrain::test_grid(
            8,
            8,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let cells = NativeCellQuery::canonical(&terrain);
        let mut entities = crate::sim::entity_store::EntityStore::new();
        entities.insert(GameEntity::test_default_of_category(
            7,
            "BLDG",
            "Owner",
            4,
            1,
            EntityCategory::Structure,
        ));
        let mut occupancy = OccupancyGrid::new();
        occupancy.add(
            4,
            1,
            7,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        let firer = test_intern("Firer");
        let interner = test_interner();
        let allied = HouseAlliances::new(crate::map::houses::HouseAllianceMap::from([
            ("OWNER".into(), ["FIRER".into()].into()),
            ("FIRER".into(), ["OWNER".into()].into()),
        ]));
        let enemies = HouseAlliances::new(Default::default());
        let blocks = |rules: &RuleSet, weapon: &str, target: Option<u64>, alliances| {
            line_of_fire_blocking_cell(
                (256 + 128, 256 + 128, 0),
                (7 * 256 + 128, 256 + 128, 0),
                rules.weapon(weapon).unwrap(),
                LineOfFireParties {
                    firing_house: Some(firer),
                    source_object: Some(1),
                    target_object: target,
                },
                rules,
                &cells,
                &interner,
                &LineOfFireInputs {
                    alliances: Some(alliances),
                    buildings: Some(CellBuildings {
                        occupancy: &occupancy,
                        entities: &entities,
                    }),
                    ..Default::default()
                },
            )
            .map(|cell| match cell {
                CellRef::Real(cell) => (cell.rx, cell.ry),
                CellRef::Dummy { .. } => panic!("the building cell is real"),
            })
        };
        let rules = rules_for("");
        assert_eq!(blocks(&rules, "GUN", None, &enemies), Some((4, 1)));
        assert_eq!(
            blocks(&rules, "GUN", Some(7), &enemies),
            None,
            "its own target"
        );
        assert_eq!(
            blocks(&rules, "PIERCE", None, &enemies),
            None,
            "SolidLevel 1 >= 1"
        );
        assert_eq!(
            blocks(&rules, "PIERCE", None, &allied),
            Some((4, 1)),
            "no ally pierced"
        );
        let transparent = rules_for("[CombatDamage]\nAlliedSolidTransparency=yes\n");
        assert_eq!(blocks(&transparent, "GUN", None, &allied), None);
        assert_eq!(blocks(&transparent, "GUN", None, &enemies), Some((4, 1)));
    }
}
