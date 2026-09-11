use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::projectile_type::ProjectileType;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cell_kernel::native_cell_own_coords;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::line_of_fire::{self, LineOfFireInputs};
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::movement::air_movement::{
    is_high_flying, is_high_flying_in_query, is_low_flying_in_query,
};
use crate::sim::movement::ground_pose::{
    object_center_xy, object_get_coords, object_world_z_leptons,
};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{LEPTONS_PER_LEVEL, WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS};
use crate::util::native_ballistics::{
    BallisticGravity, ballistic_can_reach, ballistic_launch_speed,
};
use crate::util::native_x87::{
    NativeF64Bits, X87Chop53, X87Ordering, sqrt_approx_f32, sqrt_approx_length,
};

fn cells_fixed_to_leptons(cells: SimFixed) -> i64 {
    (i64::from(cells.to_bits()) * 256) >> 16
}

fn reach_leptons(
    attacker: &GameEntity,
    target_flies_high: bool,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> i64 {
    let source =
        crate::sim::attach_effect::range_modifier_source(attacker, entities, rules, interner);
    let mut range_lep: i64 = i64::from(crate::sim::attach_effect::range_with_attach_effects(
        source,
        &weapon.id,
        weapon.range_leptons,
        rules,
    ));
    if target_flies_high
        && let Some(attacker_obj) = interner.object_type(attacker.type_ref(), rules)
        && let Some(air_bonus) = attacker_obj.air_range_bonus
    {
        range_lep += cells_fixed_to_leptons(air_bonus);
    }
    let mut range_lep = occupied_range_leptons(attacker, rules, interner).unwrap_or(range_lep);

    if attacker.category() != EntityCategory::Structure
        && attacker.bunker.link().installed_in().is_some()
    {
        range_lep = i64::from(
            (range_lep as i32).wrapping_add(
                rules
                    .garrison_rules
                    .bunker_weapon_range_bonus
                    .wrapping_shl(8),
            ),
        );
    }
    range_lep + open_topped_range_bonus_leptons(attacker, rules)
}

fn foundation_reach_leptons(
    target: &GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i64 {
    if target.category() != EntityCategory::Structure {
        return 0;
    }
    interner
        .object_type(target.type_ref(), rules)
        .map_or(0, |object| {
            let (width, height) = object.foundation.dimensions();
            (width as i64 + height as i64) * 0x40
        })
}

fn arcing_reaches(
    src: (i64, i64, i64),
    target: (i64, i64, i64),
    range: i64,
    projectile: &ProjectileType,
    rules: &RuleSet,
) -> bool {
    let distance = sqrt_approx_length([
        (target.0 as i32).wrapping_sub(src.0 as i32),
        (target.1 as i32).wrapping_sub(src.1 as i32),
    ]);
    if i64::from(distance) > range {
        return false;
    }
    let rise = (target.2 as i32).wrapping_sub(src.2 as i32);
    let gravity = match projectile.gravity() {
        Some(bits) => BallisticGravity::Value(bits),
        None => BallisticGravity::Rules(rules.general.gravity),
    };
    let speed = ballistic_launch_speed(range as i32, gravity, projectile.floater);
    ballistic_can_reach(speed, distance, rise, gravity, projectile.floater)
}

fn direct_reaches(src: (i64, i64, i64), target: (i64, i64, i64), range: i64, planar: bool) -> bool {
    let distance = if planar {
        crate::util::native_x87::sqrt_approx_length([
            (src.0 as i32).wrapping_sub(target.0 as i32),
            (src.1 as i32).wrapping_sub(target.1 as i32),
        ])
    } else {
        crate::util::native_x87::distance_3d_leptons(
            [src.0 as i32, src.1 as i32, src.2 as i32],
            [target.0 as i32, target.1 as i32, target.2 as i32],
        )
    };
    i64::from(distance) <= range
}

fn direct_reach_is_planar(attacker: &GameEntity, ares: bool) -> bool {
    ares && attacker.category() == EntityCategory::Aircraft
}

fn occupied_range_leptons(
    attacker: &GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Option<i64> {

    if attacker.category() != EntityCategory::Structure {
        return None;
    }
    let obj = interner.object_type(attacker.type_ref(), rules)?;
    combat_weapon::is_occupied(attacker, obj)
        .then(|| i64::from(combat_weapon::occupied_reach_cells(obj, rules).wrapping_shl(8)))
}

fn open_topped_range_bonus_leptons(attacker: &GameEntity, rules: &RuleSet) -> i64 {
    if attacker.passenger_role().in_open_transport() {
        i64::from(rules.garrison_rules.open_topped_range_bonus) << 8
    } else {
        0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ElevationArm {

    Direct,

    Arcing,
}

fn elevation_bonus_leptons(
    attacker: &GameEntity,
    target: RangeTarget<'_>,
    arm: ElevationArm,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
) -> i64 {
    if !is_low_flying_in_query(attacker, cells, Some((rules, interner))) {
        return 0;
    }
    let target_xy = match target {
        RangeTarget::Techno(target) => {
            if !is_low_flying_in_query(target, cells, Some((rules, interner))) {
                return 0;
            }
            object_center_xy(target)
        }
        RangeTarget::Terrain(target) => {
            if !target.is_low_flying_in_query(Some(cells)) {
                return 0;
            }
            let point = target.world_coord();
            [point.x, point.y]
        }
        RangeTarget::Cell(cell) => {
            if cells.terrain().native_cell_is_water_set_tile(cell) {
                return 0;
            }
            crate::sim::cell_kernel::native_cell_own_xy(cell, cells)
        }
        RangeTarget::Missing => return 0,
    };
    let height = |[x, y]: [i32; 2]| {
        let cell = cells.lookup(((x / 256) as i16, (y / 256) as i16));
        let view = crate::sim::map::bridge_topology::CellBridgeView::from_query(cells, cell);
        if view.is_anchor()
            && let Some(deck) = cells.terrain().corrected_high_bridge_deck_at(cell)
        {
            return i32::from(deck);
        }
        view.effective_height()
    };
    let firer_height = height(object_center_xy(attacker));
    let drop = firer_height.wrapping_sub(height(target_xy)).max(0);

    let model = &rules.elevation_model;

    let Some(steps) = drop.checked_div(model.increment) else {
        return 0;
    };
    let load = |bits: NativeF64Bits| X87Chop53::load_f64(bits).ok();
    let (Some(increment_bonus), Some(cap)) = (load(model.increment_bonus), load(model.bonus_cap))
    else {

        return 0;
    };
    let scaled = X87Chop53::mul(X87Chop53::load_i32(steps), increment_bonus);

    let capped = if X87Chop53::compare(scaled, cap) == X87Ordering::Less {
        scaled
    } else {
        cap
    };
    let bonus = X87Chop53::ftol_i32_low_masked(capped).wrapping_shl(8);
    let leptons = match arm {
        ElevationArm::Arcing => bonus,
        ElevationArm::Direct => {
            let rise = (LEPTONS_PER_LEVEL as i32).wrapping_mul(drop);
            let sum = bonus
                .wrapping_mul(bonus)
                .wrapping_add(rise.wrapping_mul(rise));
            let root = sqrt_approx_f32(X87Chop53::load_i32(sum))
                .expect("a finite int32 has a finite root");
            X87Chop53::ftol_i32_low_masked(
                X87Chop53::load_f32(root).expect("Sqrt_Approx returns a finite value"),
            )
        }
    };
    i64::from(leptons)
}

fn minimum_range_blocks(weapon: &WeaponType, src: (i64, i64, i64), tgt: (i64, i64, i64)) -> bool {
    if weapon.minimum_range_leptons == 0 {
        return false;
    }

    crate::util::native_x87::distance_3d_leptons(
        [src.0 as i32, src.1 as i32, src.2 as i32],
        [tgt.0 as i32, tgt.1 as i32, tgt.2 as i32],
    ) < weapon.minimum_range_leptons
}

pub fn compute_in_range(
    attacker: &GameEntity,
    src: (i64, i64, i64),
    target: &TargetKind,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: &ResolvedTerrainGrid,
    los: &LineOfFireInputs<'_>,
) -> bool {
    compute_in_range_in_query(
        attacker,
        src,
        target,
        weapon,
        rules,
        interner,
        entities,
        terrain_objects,
        &NativeCellQuery::canonical(terrain),
        los,
    )
}

pub(crate) fn compute_in_range_in_query(
    attacker: &GameEntity,
    src: (i64, i64, i64),
    target: &TargetKind,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
) -> bool {
    compute_range_target(
        attacker,
        src,
        RangeTarget::from_target(target, entities, terrain_objects, cells.terrain()),
        weapon,
        rules,
        interner,
        cells,
        los,
        Some(entities),
    )
}

#[derive(Clone, Copy)]
pub(crate) enum RangeTarget<'a> {
    Techno(&'a GameEntity),
    Terrain(&'a TerrainObjectState),
    Cell(NativeCellIdentity),

    Missing,
}

impl<'a> RangeTarget<'a> {
    fn from_target(
        target: &TargetKind,
        entities: &'a crate::sim::entity_store::EntityStore,
        terrain_objects: &'a TerrainObjectStore,
        terrain: &ResolvedTerrainGrid,
    ) -> Self {
        match *target {
            TargetKind::Entity(id) => entities
                .get(id)
                .map(Self::Techno)
                .or_else(|| terrain_objects.objects().get(&id).map(Self::Terrain))
                .unwrap_or(Self::Missing),
            TargetKind::Cell(..) => target
                .cell_identity(terrain)
                .map_or(Self::Missing, Self::Cell),
        }
    }
}

pub(crate) fn cell_target_in_range(
    attacker: &GameEntity,
    target: NativeCellIdentity,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: &ResolvedTerrainGrid,
    los: &LineOfFireInputs<'_>,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> Option<bool> {
    let cells = NativeCellQuery::canonical(terrain);
    let target = RangeTarget::Cell(target);
    let source = fire_source_for_target(attacker, target, weapon, &cells, (rules, interner))?;
    Some(compute_range_target(
        attacker, source, target, weapon, rules, interner, &cells, los, entities,
    ))
}

pub(crate) fn compute_range_target(
    attacker: &GameEntity,
    src: (i64, i64, i64),
    target: RangeTarget<'_>,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> bool {
    let source =
        crate::sim::attach_effect::range_modifier_source(attacker, entities, rules, interner);
    let weapon_range_lep: i64 = i64::from(crate::sim::attach_effect::range_with_attach_effects(
        source,
        &weapon.id,
        weapon.range_leptons,
        rules,
    ));

    if weapon_range_lep == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return true;
    }

    let target_flies_high = match target {
        RangeTarget::Techno(target) => {
            is_high_flying_in_query(target, cells, Some((rules, interner)))
        }
        RangeTarget::Terrain(target) => target.is_high_flying_in_query(Some(cells)),
        RangeTarget::Cell(_) | RangeTarget::Missing => false,
    };
    let initial_range_lep = reach_leptons(
        attacker,
        target_flies_high,
        weapon,
        rules,
        interner,
        entities,
    );

    let projectile = rules.weapon_projectile(weapon);
    let subject_to_elevation = projectile.is_some_and(|p| p.subject_to_elevation);
    let elevation_bonus = |arm| {
        if subject_to_elevation {
            elevation_bonus_leptons(attacker, target, arm, rules, interner, cells)
        } else {
            0
        }
    };

    let direct_range_lep = initial_range_lep + elevation_bonus(ElevationArm::Direct);

    let coords = range_target_coords_3d(target, rules, interner, cells);
    let Some((tx, ty, tz)) = coords else {
        return false;
    };

    if minimum_range_blocks(weapon, src, (tx, ty, tz)) {
        return false;
    }

    if let Some(projectile) = projectile.filter(|p| p.arcing) {
        let range = initial_range_lep + elevation_bonus(ElevationArm::Arcing);
        if !arcing_reaches(src, (tx, ty, tz), range, projectile, rules) {
            return false;
        }

        let rise = (tz as i32).wrapping_sub(src.2 as i32);
        let cell = cells.lookup_world(tx as i32, ty as i32);

        if !(rules.npatch_fixes() && !projectile.subject_to_cliffs)
            && cells.flags(cell) & 0x100 != 0
            && i64::from(rise) >= 3 * LEPTONS_PER_LEVEL
        {
            return false;
        }

        return line_of_fire_clear(
            attacker,
            target,
            src,
            (tx, ty, tz),
            weapon,
            rules,
            interner,
            cells,
            los,
        );
    }

    let mut max_range_lep = direct_range_lep;
    if let RangeTarget::Techno(entity) = target {
        max_range_lep += foundation_reach_leptons(entity, rules, interner);
    }
    if !direct_reaches(
        src,
        (tx, ty, tz),
        max_range_lep,
        direct_reach_is_planar(attacker, rules.ares()),
    ) {
        return false;
    }

    if native_source_under_bridge(src, tz, cells) {
        return false;
    }

    line_of_fire_clear(
        attacker,
        target,
        src,
        (tx, ty, tz),
        weapon,
        rules,
        interner,
        cells,
        los,
    )
}

fn line_of_fire_clear(
    attacker: &GameEntity,
    target: RangeTarget<'_>,
    src: (i64, i64, i64),
    target_xyz: (i64, i64, i64),
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
) -> bool {
    line_of_fire::line_of_fire_blocking_cell(
        src,
        target_xyz,
        weapon,
        line_of_fire::LineOfFireParties {
            firing_house: Some(attacker.owner()),
            source_object: Some(attacker.stable_id()),
            target_object: match target {
                RangeTarget::Techno(target) => Some(target.stable_id()),
                _ => None,
            },
        },
        rules,
        cells,
        interner,
        los,
    )
    .is_none()
}

pub(crate) fn resolve_target_coords_3d(
    target: &TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
) -> Option<(i64, i64, i64)> {
    range_target_coords_3d(
        RangeTarget::from_target(target, entities, terrain_objects, cells.terrain()),
        rules,
        interner,
        cells,
    )
}

fn range_target_coords_3d(
    target: RangeTarget<'_>,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
) -> Option<(i64, i64, i64)> {
    match target {
        RangeTarget::Techno(target) => {
            let (rx, ry, sub_x, sub_y) = super::target_coords(target);
            let tx = i64::from(rx) * 256 + sub_x.to_num::<i64>();
            let ty = i64::from(ry) * 256 + sub_y.to_num::<i64>();

            let own_z = i64::from(object_world_z_leptons(target, Some(cells.terrain())));
            let tz = if is_low_flying_in_query(target, cells, Some((rules, interner))) {
                native_ground_target_z(tx as i32, ty as i32, cells)?
            } else {
                own_z
            };
            Some((tx, ty, tz))
        }
        RangeTarget::Terrain(target) => {

            let point = target.world_coord();
            let z = if target.is_low_flying_in_query(Some(cells)) {
                native_ground_target_z(point.x, point.y, cells)?
            } else {
                i64::from(point.z)
            };
            Some((i64::from(point.x), i64::from(point.y), z))
        }
        RangeTarget::Cell(cell) => native_cell_range_coords(cell, cells),
        RangeTarget::Missing => None,
    }
}

pub(crate) fn native_cell_range_coords(
    cell: NativeCellIdentity,
    cells: &NativeCellQuery<'_>,
) -> Option<(i64, i64, i64)> {
    let (x, y, mut z) = native_cell_own_coords(cell, cells)?;

    if !cells.terrain().native_cell_is_water_set_tile(cell) {
        z = native_ground_target_z(x as i32, y as i32, cells)?;
    }
    Some((x, y, z))
}

pub(crate) fn native_ground_target_z(x: i32, y: i32, cells: &NativeCellQuery<'_>) -> Option<i64> {
    let ground = crate::sim::movement::ground_pose::query_ground_height(
        cells,
        crate::sim::components::DriveCoord { x, y, z: 0 },
    )
    .ok()?;
    let cell = cells.lookup_world(x, y);
    Some(i64::from(if cells.flags(cell) & 0x100 != 0 {
        crate::sim::movement::ground_pose::deck_surface_z(cells, cell, ground)
    } else {
        ground
    }))
}

fn native_source_under_bridge(
    src: (i64, i64, i64),
    target_z: i64,
    cells: &NativeCellQuery<'_>,
) -> bool {
    let cell = cells.lookup_world(src.0 as i32, src.1 as i32);
    if cells.flags(cell) & 0x100 == 0 {
        return false;
    }
    let Ok(ground) = crate::sim::movement::ground_pose::query_ground_height(
        cells,
        crate::sim::components::DriveCoord {
            x: src.0 as i32,
            y: src.1 as i32,
            z: 0,
        },
    ) else {
        return false;
    };
    let top = i64::from(crate::sim::movement::ground_pose::deck_surface_z(
        cells, cell, ground,
    ));
    src.2 < top && target_z >= top
}

fn target_own_z_leptons(target: RangeTarget<'_>, cells: &NativeCellQuery<'_>) -> Option<i64> {
    match target {
        RangeTarget::Techno(target) => Some(i64::from(object_world_z_leptons(
            target,
            Some(cells.terrain()),
        ))),
        RangeTarget::Terrain(target) => Some(i64::from(target.world_coord().z)),
        RangeTarget::Cell(cell) => native_cell_own_coords(cell, cells).map(|(_, _, z)| z),
        RangeTarget::Missing => None,
    }
}

pub fn fire_source_coords(
    attacker: &GameEntity,
    target: &TargetKind,
    weapon: &WeaponType,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: &ResolvedTerrainGrid,
    rules_context: (&RuleSet, &StringInterner),
) -> Option<(i64, i64, i64)> {
    fire_source_coords_in_query(
        attacker,
        target,
        weapon,
        entities,
        terrain_objects,
        &NativeCellQuery::canonical(terrain),
        rules_context,
    )
}

pub(crate) fn fire_source_coords_in_query(
    attacker: &GameEntity,
    target: &TargetKind,
    weapon: &WeaponType,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    cells: &NativeCellQuery<'_>,
    rules_context: (&RuleSet, &StringInterner),
) -> Option<(i64, i64, i64)> {
    fire_source_for_target(
        attacker,
        RangeTarget::from_target(target, entities, terrain_objects, cells.terrain()),
        weapon,
        cells,
        rules_context,
    )
}

pub(crate) fn fire_source_for_target(
    attacker: &GameEntity,
    target: RangeTarget<'_>,
    weapon: &WeaponType,
    cells: &NativeCellQuery<'_>,
    rules_context: (&RuleSet, &StringInterner),
) -> Option<(i64, i64, i64)> {
    let terrain = cells.terrain();

    let origin = object_get_coords(attacker, Some(terrain));
    let mut x = i64::from(origin.x);
    let mut y = i64::from(origin.y);
    let mut z = i64::from(origin.z);

    if weapon.cell_rangefinding {

        let cell = cells.lookup(((x / 256) as i16, (y / 256) as i16));
        let (cell_x, cell_y, cell_z) = native_cell_own_coords(cell, cells)?;
        x = cell_x;
        y = cell_y;
        z = if attacker.on_bridge() {
            i64::from(crate::sim::movement::ground_pose::deck_surface_z(
                cells,
                cell,
                cell_z as i32,
            ))
        } else {
            cell_z
        };
    }

    if is_high_flying_in_query(attacker, cells, Some(rules_context)) {
        z = target_own_z_leptons(target, cells)?;
    }

    Some((x, y, z))
}

pub(crate) fn is_on_bridge_for_firing(entity: &GameEntity, terrain: &ResolvedTerrainGrid) -> bool {
    if entity.on_bridge() {
        return false;
    }
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    let flags = |dx: i32, dy: i32| {
        let x = u16::try_from(i32::from(rx) + dx).ok()?;
        let y = u16::try_from(i32::from(ry) + dy).ok()?;
        terrain.cell(x, y).map(|cell| cell.bridge_facts.raw_flags)
    };
    let Some(own) = flags(0, 0) else {
        return false;
    };
    crate::map::bridge_facts::near_bridge(
        own,
        [flags(0, 1), flags(0, -1), flags(1, 0), flags(-1, 0)],
        crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL,
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "in_range_cell_tests.rs"]
mod cell_query_tests;

pub fn can_fire_at_target(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    terrain: &ResolvedTerrainGrid,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
) -> bool {
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    can_fire_at_target_in_query(
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        rules,
        interner,
        attacker_id,
        target,
        &cells,
        alliances,
        los,
        Some(target),
    )
}

pub(crate) fn assign_target_fire_teardown(
    occupancy: &OccupancyGrid,
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let Some(target) = entities
        .get(id)
        .filter(|entity| entity.seldom.fire_particle_system.system().is_some())
        .and_then(|entity| entity.attack_target.target())
    else {
        return;
    };
    if !techno_can_fire_at_target(
        occupancy,
        &*entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        binary_frame,
        id,
        target,
        rules,
        registry,
    ) && let Some(entity) = entities.get_mut(id)
    {
        entity.release_fire_particle_system();
    }
}

pub(crate) fn techno_can_fire_at_target(
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        can_fire_at_target(
            entities,
            terrain_objects,
            overlays,
            binary_frame,
            rules,
            interner,
            id,
            &target,
            terrain,
            Some(alliances),
            &LineOfFireInputs {
                overlay_grid: overlays,
                overlay_registry: registry,
                alliances: Some(alliances),
                buildings: Some(line_of_fire::CellBuildings::of(occupancy, entities)),
            },
        )
    })
}

pub fn can_fire_at_target_in_query(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
    selection_target: Option<&TargetKind>,
) -> bool {
    let Some(attacker) = entities.get(attacker_id) else {
        return false;
    };
    let Some(attacker_obj) = interner.object_type(attacker.type_ref(), rules) else {
        return false;
    };
    let Some((index, _)) = combat_weapon::select_weapon_against_in_query(
        rules,
        attacker,
        attacker_obj,
        &combat_weapon::attacker_facts(attacker, attacker_obj),
        selection_target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        Some(cells),
        alliances,
    ) else {
        return false;
    };

    let Some(weapon) =
        combat_weapon::get_weapon(attacker, attacker_obj, index, entities, rules, interner)
    else {
        return false;
    };
    let target = RangeTarget::from_target(target, entities, terrain_objects, cells.terrain());
    let Some(source) = fire_source_for_target(attacker, target, weapon, cells, (rules, interner))
    else {
        return false;
    };
    compute_range_target(
        attacker,
        source,
        target,
        weapon,
        rules,
        interner,
        cells,
        los,
        Some(entities),
    )
}

#[derive(Clone, Copy)]
pub enum MaplessTarget<'a> {

    Techno(&'a GameEntity),

    Point(DriveCoord),
}

pub fn mapless_in_range(
    attacker: &GameEntity,
    target: MaplessTarget<'_>,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> bool {
    if i64::from(weapon.range_leptons) == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return true;
    }
    let (techno, point) = match target {
        MaplessTarget::Techno(entity) => (Some(entity), object_get_coords(entity, None)),
        MaplessTarget::Point(point) => (None, point),
    };
    let flies_high =
        techno.is_some_and(|entity| is_high_flying(entity, None, Some((rules, interner))));
    let range = reach_leptons(attacker, flies_high, weapon, rules, interner, entities);
    let source = object_get_coords(attacker, None);
    let src = (
        i64::from(source.x),
        i64::from(source.y),
        i64::from(source.z),
    );
    let target = (i64::from(point.x), i64::from(point.y), i64::from(point.z));
    if minimum_range_blocks(weapon, src, target) {
        return false;
    }
    let projectile = rules.weapon_projectile(weapon);
    if let Some(projectile) = projectile.filter(|p| p.arcing) {
        return arcing_reaches(src, target, range, projectile, rules);
    }
    let foundation = techno.map_or(0, |entity| {
        foundation_reach_leptons(entity, rules, interner)
    });
    direct_reaches(
        src,
        target,
        range + foundation,
        direct_reach_is_planar(attacker, rules.ares()),
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::test_interner;
    use crate::sim::movement::air_movement::{is_high_flying, is_low_flying};
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::world::Simulation;
    use crate::util::fixed_math::{SIM_ZERO, SimFixed};
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    use crate::util::lepton::{HIGH_FLIGHT_THRESHOLD_LEPTONS, LEPTONS_PER_LEVEL};

    fn ground_entity_at_level(level: u8) -> GameEntity {
        let mut e = GameEntity::test_default(1, "MTNK", "Test", 10, 10);
        e.position.set_z_for_test(level);
        e.set_category_for_test(EntityCategory::Unit);
        e.lifecycle.set_cell_marked_for_test(true);
        e
    }

    fn aircraft_at_altitude(altitude_lep: i64) -> GameEntity {
        let mut e = GameEntity::test_default(2, "ORCA", "Test", 10, 10);
        e.set_category_for_test(EntityCategory::Aircraft);
        e.lifecycle.set_cell_marked_for_test(true);
        e.position
            .set_exact_z_leptons_for_test(Some(altitude_lep as i32));
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Fly);
        loco.set_speed_type_for_test(SpeedType::Winged);
        loco.set_movement_zone_for_test(MovementZone::Fly);
        e.locomotor = Some(loco);
        e
    }

    #[test]
    fn gsi_04_03b_world_z_uses_exact_sloped_subcell() {
        let mut entity = ground_entity_at_level(2);
        entity.position.set_sub_x_for_test(SimFixed::from_num(64));
        entity.position.set_sub_y_for_test(SimFixed::from_num(192));
        let mut terrain = flat_terrain(16, 16);
        let cell = &mut terrain.cells_mut_for_test()[10 * 16 + 10];
        cell.level = 2;
        cell.slope_type = 1;
        assert_eq!(
            crate::sim::movement::ground_pose::object_world_z_leptons(&entity, Some(&terrain)),
            234
        );
    }

    #[test]
    fn gsi_04_03b_world_z_uses_entity_on_bridge_not_cell_deck() {
        let mut entity = ground_entity_at_level(0);
        let mut terrain = flat_terrain(16, 16);
        terrain.cells_mut_for_test()[10 * 16 + 10].has_bridge_deck = true;

        assert_eq!(
            crate::sim::movement::ground_pose::object_world_z_leptons(&entity, Some(&terrain)),
            0
        );
        entity.set_on_bridge(true);
        assert_eq!(
            crate::sim::movement::ground_pose::object_world_z_leptons(&entity, Some(&terrain)),
            crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
        );
    }

    #[test]
    fn gsi_04_15_world_z_prefers_exact_signed_world_coordinate() {
        let mut entity = aircraft_at_altitude(1500);
        entity.position.set_rx_for_test(600);
        entity.position.set_ry_for_test(600);
        entity.position.set_z_for_test(9);
        entity.position.set_exact_z_leptons_for_test(Some(-137));
        entity.set_on_bridge(true);

        let terrain = flat_terrain(1, 1);
        assert_eq!(
            crate::sim::movement::ground_pose::object_world_z_leptons(&entity, Some(&terrain)),
            -137
        );
    }

    #[test]
    fn low_flight_includes_marked_ground_objects_below_the_native_threshold() {
        let ground = ground_entity_at_level(5);
        assert!(is_low_flying(&ground, None, None));

        let grounded_air = aircraft_at_altitude(0);
        assert!(is_low_flying(&grounded_air, None, None));

        let low = aircraft_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        assert!(is_low_flying(&low, None, None));

        let high = aircraft_at_altitude(1500);
        assert!(!is_low_flying(&high, None, None));
    }

    #[test]
    fn is_high_flying_inverse_threshold() {
        let just_below = aircraft_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        assert!(!is_high_flying(&just_below, None, None));

        let at_threshold = aircraft_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS);
        assert!(is_high_flying(&at_threshold, None, None));

        let cruise = aircraft_at_altitude(1500);
        assert!(is_high_flying(&cruise, None, None));

        let ground = ground_entity_at_level(5);
        assert!(!is_high_flying(&ground, None, None));
    }

    #[test]
    fn flight_predicates_are_not_scoped_to_the_aircraft_category() {
        let cruising = jumpjet_unit_at_altitude(KIROV_JUMPJET_HEIGHT_LEPTONS);
        assert_eq!(cruising.category(), EntityCategory::Unit);
        assert!(is_high_flying(&cruising, None, None));
        assert!(!is_low_flying(&cruising, None, None));

        let climbing = jumpjet_unit_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        assert!(is_low_flying(&climbing, None, None));
        assert!(!is_high_flying(&climbing, None, None));

        let landed = jumpjet_unit_at_altitude(0);
        assert!(is_low_flying(&landed, None, None));
        assert!(!is_high_flying(&landed, None, None));
    }

    pub(super) fn flat_terrain(w: u16, h: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(
            w,
            h,
            crate::map::resolved_terrain::test_filled_smudge_cell,
        )
    }

    fn assert_original_range_rows(rows: &serde_json::Value) {

        let projectile_ini = |bits: usize| {
            let flag = |bit: usize| if bits & bit != 0 { "yes" } else { "no" };
            format!(
                "Range=3\nProjectile=Bullet\nWarhead=WH\n[Bullet]\nArcing={}\n\
                     SubjectToElevation={}\nFloater={}\nSubjectToWalls=no\nSubjectToCliffs=no",
                flag(4),
                flag(2),
                flag(1)
            )
        };
        let mut variants: [RuleSet; 8] =
            std::array::from_fn(|bits| rules_with_weapon(&projectile_ini(bits), "", ""));

        for name in ["ATKR", "TGT", "Test"] {
            crate::sim::intern::test_intern(name);
        }
        let interner = test_interner();
        let entities = Simulation::new();
        for (index, row) in rows.as_array().unwrap().iter().enumerate() {
            let input = &row["input"];
            let bits = usize::from(input["arcing"] == true) * 4
                + usize::from(input["subject_to_elevation"] == true) * 2
                + usize::from(input["floater"] == true);
            let mut building_rules = input.get("building").map(|building| {
                let foundation = crate::rules::foundation::FOUNDATION_TABLE[
                    building["foundation_id"].as_u64().unwrap() as usize
                ];
                RuleSet::from_ini_with_fixed_art_for_test(
                    &IniFile::from_str(&format!(
                        "[BuildingTypes]\n0=ATKR\n[InfantryTypes]\n0=TGT\n\
                         [ATKR]\nPrimary=GUN\nCanBeOccupied={}\nCanOccupyFire={}\nAirRangeBonus={}\n\
                         [TGT]\nStrength=300\n[GUN]\n{}\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
                        building["can_be_occupied"].as_bool().unwrap_or(true),
                        building["can_occupy_fire"].as_bool().unwrap_or(true),
                        input["air_range_bonus"].as_i64().unwrap_or(0) / 256,
                        projectile_ini(bits),
                    )),
                    &IniFile::from_str(&format!("[ATKR]\nFoundation={}\n", foundation.name)),
                ).unwrap()
            });
            let mut mobile_rules = input.get("air_range_bonus").map(|bonus| {
                rules_with_weapon(
                    &projectile_ini(bits),
                    &format!("AirRangeBonus={}\n", bonus.as_i64().unwrap() / 256),
                    "",
                )
            });
            let rules = building_rules
                .as_mut()
                .or(mobile_rules.as_mut())
                .unwrap_or(&mut variants[bits]);
            rules.garrison_rules.bunker_weapon_range_bonus =
                input["bunker_bonus"].as_i64().unwrap_or(0) as i32;
            rules.general.gravity = input["gravity"].as_i64().unwrap_or(0) as i32;
            rules.garrison_rules.occupy_weapon_range =
                input["occupy_range"].as_i64().unwrap_or(5) as i32;
            rules.garrison_rules.open_topped_range_bonus =
                input["open_topped_bonus"].as_i64().unwrap_or(2) as i32;
            rules.elevation_model = input.get("elevation").map_or_else(
                crate::rules::ruleset::ElevationModel::default,
                |model| crate::rules::ruleset::ElevationModel {
                    increment: model[0].as_i64().unwrap() as i32,
                    increment_bonus: NativeF64Bits::from_bits(model[1].as_f64().unwrap().to_bits()),
                    bonus_cap: NativeF64Bits::from_bits(model[2].as_f64().unwrap().to_bits()),
                },
            );
            let rules = &*rules;
            let mut terrain = flat_terrain(32, 32);
            terrain
                .set_projectile_water_set_base(input["water_base"].as_i64().unwrap_or(314) as i32);
            let defaults = serde_json::json!([{"coord":[10,10]},{"coord":[11,10]}]);
            let cells = input.get("cells").unwrap_or(&defaults).as_array().unwrap();
            let mut allocated = Vec::with_capacity(cells.len());
            for cell in cells {
                let x = cell["coord"][0].as_u64().unwrap() as u16;
                let y = cell["coord"][1].as_u64().unwrap() as u16;
                allocated.push((x, y));
                let out = terrain.cell_mut_for_test(x, y).unwrap();
                out.level = cell["level"].as_i64().unwrap_or(0) as u8;
                out.slope_type = cell["slope"].as_u64().unwrap_or(0) as u8;
                out.final_tile_index = cell["tile"].as_i64().unwrap_or(0) as i32;
                out.bridge_facts.raw_flags = cell["flags"].as_u64().unwrap_or(0) as u32;
            }
            terrain.test_set_native_allocated_cells(&allocated);
            terrain.test_set_dummy_cell_level_slope(
                input["dummy"]["level"].as_i64().unwrap_or(0) as i8,
                input["dummy"]["slope"].as_u64().unwrap_or(0) as u8,
            );
            terrain
                .shared_cell_dummy()
                .write_raw_flags(input["dummy"]["flags"].as_u64().unwrap_or(0) as u32);
            terrain.stamp_dummy_cell_requested_coord(99, 98);
            let source = input
                .get("source")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([2624, 2624, 0]));
            let (x, y, z) = (
                source[0].as_i64().unwrap() as i32,
                source[1].as_i64().unwrap() as i32,
                source[2].as_i64().unwrap() as i32,
            );
            let mut actor =
                GameEntity::test_default(1, "ATKR", "Test", (x / 256) as u16, (y / 256) as u16);
            let category = if let Some(building) = input.get("building") {
                actor.seldom.type_facts.set_foundation_for_test(
                    rules.object("ATKR").unwrap().foundation.clone().into(),
                );
                actor
                    .passenger_role_mut_for_test()
                    .occupants_mut()
                    .set_ids_for_test(
                        (2..2 + building["occupants"].as_u64().unwrap_or(1))
                            .rev()
                            .collect(),
                    );
                EntityCategory::Structure
            } else if input["unit"] == true {
                EntityCategory::Unit
            } else {
                EntityCategory::Infantry
            };
            actor.set_category_for_test(category);
            if input["bunkered"] == true {
                actor.bunker.set_bunker_link_for_test(
                    crate::sim::docking::bunker_link::BunkerLink::Installed(3),
                );
            }
            actor
                .position
                .set_sub_x_for_test(SimFixed::from_num(x % 256));
            actor
                .position
                .set_sub_y_for_test(SimFixed::from_num(y % 256));
            actor.position.set_exact_z_leptons_for_test(Some(z));
            actor
                .lifecycle
                .set_cell_marked_for_test(input["marked"].as_bool().unwrap_or(false));
            actor.set_on_bridge(input["on_bridge"].as_bool().unwrap_or(false));
            if !row["source_geometry"].is_null() {
                let geometry = object_get_coords(&actor, Some(&terrain));
                assert_eq!(
                    serde_json::json!([geometry.x, geometry.y, geometry.z]),
                    row["source_geometry"],
                    "row {index}: GetCoords"
                );
            }
            if input["open_topped"] == true {
                actor.set_passenger_role_for_test(
                    crate::sim::passenger::PassengerRole::inside_for_test(2, true),
                );
            }
            let mut weapon = rules.weapon("GUN").unwrap().clone();
            weapon.range_leptons = input["range"].as_i64().unwrap_or(768) as i32;
            weapon.minimum_range_leptons = input["minimum"].as_i64().unwrap_or(0) as i32;
            weapon.cell_rangefinding = input["cell_rangefinding"].as_bool().unwrap_or(false);
            let native_source = row["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event[0] == "range")
                .unwrap();

            let assert_bonuses = |target: RangeTarget<'_>, cells: &NativeCellQuery<'_>| {
                for bonus in row["bonuses"].as_array().into_iter().flatten() {
                    let arm = match bonus[0].as_str().unwrap() {
                        "direct" => ElevationArm::Direct,
                        _ => ElevationArm::Arcing,
                    };
                    assert_eq!(
                        elevation_bonus_leptons(&actor, target, arm, rules, &interner, cells),
                        bonus[1].as_i64().unwrap(),
                        "row {index}: {} bonus",
                        bonus[0]
                    );
                }
            };
            if let Some(object) = input.get("target_object") {

                let at = |axis: usize| object["location"][axis].as_i64().unwrap() as i32;
                let mut target = GameEntity::test_default(
                    2,
                    "TGT",
                    "Test",
                    (at(0) / 256) as u16,
                    (at(1) / 256) as u16,
                );
                target.set_category_for_test(EntityCategory::Infantry);
                target
                    .position
                    .set_sub_x_for_test(SimFixed::from_num(at(0) % 256));
                target
                    .position
                    .set_sub_y_for_test(SimFixed::from_num(at(1) % 256));
                target.position.set_exact_z_leptons_for_test(Some(at(2)));
                target
                    .lifecycle
                    .set_cell_marked_for_test(object["marked"].as_bool().unwrap_or(true));
                let mut objects = Simulation::new();
                objects.substrate.entities.insert(target);
                let target = TargetKind::Entity(2);
                let cells = NativeCellQuery::canonical(&terrain);
                let source = fire_source_coords_in_query(
                    &actor,
                    &target,
                    &weapon,
                    &objects.substrate.entities,
                    &objects.terrain_objects,
                    &cells,
                    (rules, &interner),
                )
                .unwrap();
                assert_eq!(
                    serde_json::json!([source.0, source.1, source.2]),
                    native_source[1],
                    "row {index}: source"
                );
                let actual = compute_in_range_in_query(
                    &actor,
                    source,
                    &target,
                    &weapon,
                    rules,
                    &interner,
                    &objects.substrate.entities,
                    &objects.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only(),
                );
                assert_eq!(Some(actual), row["result"].as_bool(), "row {index}: object");
                let dummy = cells.dummy().snapshot().coord;
                assert_eq!(serde_json::json!([dummy.0, dummy.1]), row["dummy_coord"]);
                assert_bonuses(
                    RangeTarget::from_target(
                        &target,
                        &objects.substrate.entities,
                        &objects.terrain_objects,
                        &terrain,
                    ),
                    &cells,
                );
                continue;
            }
            let target = input
                .get("target")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([3036, 2780, 123]));
            let coord = (
                (target[0].as_i64().unwrap() / 256) as i16,
                (target[1].as_i64().unwrap() / 256) as i16,
            );
            let identity = terrain.native_cell_identity(coord);
            let range_target = RangeTarget::Cell(identity);
            let cells = NativeCellQuery::canonical(&terrain);
            let source =
                fire_source_for_target(&actor, range_target, &weapon, &cells, (rules, &interner))
                    .unwrap();
            assert_eq!(
                serde_json::json!([source.0, source.1, source.2]),
                native_source[1],
                "row {index}: source"
            );
            if !row["target_geometry"].is_null() {
                let geometry = native_cell_range_coords(identity, &cells).unwrap();
                assert_eq!(
                    serde_json::json!([geometry.0, geometry.1, geometry.2]),
                    row["target_geometry"],
                    "row {index}: target geometry"
                );
            }

            terrain.stamp_dummy_cell_requested_coord(99, 98);
            let identity = terrain.native_cell_identity(coord);
            let actual = cell_target_in_range(
                &actor,
                identity,
                &weapon,
                rules,
                &interner,
                &terrain,
                &LineOfFireInputs::terrain_only(),
                None,
            );
            assert_eq!(actual, row["result"].as_bool(), "row {index}: full range");
            let dummy = terrain.dummy_cell_requested_coord();
            assert_eq!(
                serde_json::json!([dummy.0, dummy.1]),
                row["dummy_coord"],
                "row {index}: final Dummy"
            );

            for isolated in [true, false] {
                terrain.stamp_dummy_cell_requested_coord(99, 98);
                let cells = if isolated {
                    NativeCellQuery::isolated(&terrain)
                } else {
                    NativeCellQuery::canonical(&terrain)
                };
                cells.lookup(coord);
                let target = TargetKind::Cell(coord.0 as u16, coord.1 as u16);
                let source = fire_source_coords_in_query(
                    &actor,
                    &target,
                    &weapon,
                    &entities.substrate.entities,
                    &entities.terrain_objects,
                    &cells,
                    (rules, &interner),
                )
                .unwrap();
                let actual = compute_in_range_in_query(
                    &actor,
                    source,
                    &target,
                    &weapon,
                    rules,
                    &interner,
                    &entities.substrate.entities,
                    &entities.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only(),
                );
                assert_eq!(
                    Some(actual),
                    row["result"].as_bool(),
                    "row {index}: ordinary isolated={isolated}"
                );
                let dummy = cells.dummy().snapshot().coord;
                assert_eq!(
                    serde_json::json!([dummy.0, dummy.1]),
                    row["dummy_coord"],
                    "row {index}: ordinary Dummy isolated={isolated}"
                );
                if isolated {
                    assert_eq!(terrain.dummy_cell_requested_coord(), (99, 98));
                }
            }
            terrain.stamp_dummy_cell_requested_coord(99, 98);
            let identity = terrain.native_cell_identity(coord);
            assert_bonuses(
                RangeTarget::Cell(identity),
                &NativeCellQuery::canonical(&terrain),
            );
        }
    }

    fn rules_with_weapon(weapon_ini: &str, attacker_ini: &str, target_ini: &str) -> RuleSet {
        let ini_str = format!(
            "[InfantryTypes]\n\n\
             [VehicleTypes]\n0=ATKR\n1=TGT\n\n\
             [AircraftTypes]\n\n\
             [BuildingTypes]\n\n\
             [ATKR]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n{attacker_ini}\n\n\
             [TGT]\nStrength=300\nArmor=heavy\nSpeed=6\n{target_ini}\n\n\
             [GUN]\n{weapon_ini}\n\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let ini = IniFile::from_str(&ini_str);
        RuleSet::from_ini(&ini).expect("rules parse")
    }

    fn ground_attacker(rx: u16, ry: u16, level: u8, type_ref: &str) -> GameEntity {
        let mut e = GameEntity::test_default(100, type_ref, "Attackers", rx, ry);
        e.position.set_z_for_test(level);
        e.set_category_for_test(EntityCategory::Unit);
        e.lifecycle.set_cell_marked_for_test(true);
        e
    }

    fn ground_target(rx: u16, ry: u16, level: u8, type_ref: &str) -> GameEntity {
        let mut e = GameEntity::test_default(200, type_ref, "Defenders", rx, ry);
        e.position.set_z_for_test(level);
        e.set_category_for_test(EntityCategory::Unit);
        e.lifecycle.set_cell_marked_for_test(true);
        e
    }

    fn aircraft_target(
        rx: u16,
        ry: u16,
        level: u8,
        altitude_lep: i64,
        type_ref: &str,
    ) -> GameEntity {
        let mut e = aircraft_at_altitude(altitude_lep);
        e.set_stable_id_for_test(200);
        e.position.set_rx_for_test(rx);
        e.position.set_ry_for_test(ry);
        e.position.set_z_for_test(level);
        e.set_type_ref_for_test(crate::sim::intern::test_intern(type_ref));
        e
    }

    const KIROV_JUMPJET_HEIGHT_LEPTONS: i64 = 750;

    fn jumpjet_unit_at_altitude(altitude_lep: i64) -> GameEntity {
        let mut e = aircraft_at_altitude(altitude_lep);
        e.set_category_for_test(EntityCategory::Unit);
        e
    }

    fn src_at_cell(rx: u16, ry: u16, level: u8) -> (i64, i64, i64) {
        (
            rx as i64 * 256 + 128,
            ry as i64 * 256 + 128,
            level as i64 * LEPTONS_PER_LEVEL,
        )
    }

    #[test]
    fn sentinel_always_in_range() {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=-2\nWarhead=WH", "", "");
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(5, 5, 0, "ATKR");
        let target = ground_target(50, 50, 0, "TGT");
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target);
        let interner = test_interner();
        let terrain = flat_terrain(64, 64);

        for target in [TargetKind::Entity(200), TargetKind::Entity(u64::MAX)] {
            assert!(
                compute_in_range(
                    &attacker,
                    src_at_cell(5, 5, 0),
                    &target,
                    weapon,
                    &rules,
                    &interner,
                    &entities.substrate.entities,
                    &entities.terrain_objects,
                    &terrain,
                    &LineOfFireInputs::terrain_only(),
                ),
                "InRange6F724E sentinel precedes live or missing Object reads: {target:?}"
            );
        }
    }

    #[test]
    fn a_long_range_mod_weapon_reaches_across_a_large_map() {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=300\nWarhead=WH", "", "");
        let weapon = rules.weapon("GUN").unwrap();

        let terrain = ResolvedTerrainGrid::from_cells(
            700,
            700,
            [(150, 250), (440, 250)]
                .map(|(x, y)| crate::map::resolved_terrain::test_filled_smudge_cell(x, y))
                .into(),
        );
        let attacker = ground_attacker(150, 250, 0, "ATKR");
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(440, 250, 0, "TGT"));
        assert!(compute_in_range(
            &attacker,
            src_at_cell(150, 250, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &test_interner(),
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        ));
    }

    #[test]
    fn max_range_inclusive_at_exact_boundary() {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=4\nWarhead=WH", "", "");
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(0, 0, 0, "ATKR");

        let target_at = ground_target(4, 0, 0, "TGT");
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target_at);
        let interner = test_interner();
        let terrain = flat_terrain(64, 64);

        let at_boundary = compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        );
        assert!(at_boundary, "exact-range boundary should be inclusive");

        let mut over = ground_target(4, 0, 0, "TGT");
        over.position.set_sub_x_for_test(SimFixed::from_num(129));
        let mut entities2 = Simulation::new();
        entities2.substrate.entities.insert(over);
        let one_past = compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities2.substrate.entities,
            &entities2.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        );

        assert!(one_past, "native approximate distance admits 1025 leptons");
        entities2
            .substrate
            .entities
            .get_mut(200)
            .unwrap()
            .position
            .set_sub_x_for_test(SimFixed::from_num(130));
        assert!(!compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities2.substrate.entities,
            &entities2.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        ));
    }

    #[test]
    fn min_range_strict_at_exact_boundary() {
        let rules = rules_with_weapon(
            "Damage=1\nROF=20\nRange=10\nMinimumRange=2\nWarhead=WH",
            "",
            "",
        );
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(0, 0, 0, "ATKR");
        let terrain = flat_terrain(64, 64);
        let interner = test_interner();

        let target = ground_target(2, 0, 0, "TGT");
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target);
        let at_min = compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        );
        assert!(
            at_min,
            "at min-range boundary should be in range (inclusive)"
        );

        let mut inside = ground_target(1, 0, 0, "TGT");
        inside.position.set_sub_x_for_test(SimFixed::from_num(255));
        let mut entities2 = Simulation::new();
        entities2.substrate.entities.insert(inside);
        let inside_min = compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities2.substrate.entities,
            &entities2.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        );
        assert!(
            !inside_min,
            "1 lep inside min-range should be rejected (strict <)"
        );
    }

    #[test]
    fn low_flying_target_z_snapped_to_ground() {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=4\nWarhead=WH", "", "");
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(0, 0, 0, "ATKR");

        let target = aircraft_target(4, 0, 0, HIGH_FLIGHT_THRESHOLD_LEPTONS - 1, "TGT");
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target);
        let interner = test_interner();
        let terrain = flat_terrain(64, 64);

        let in_range = compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        );
        assert!(
            in_range,
            "low-flying target should snap to ground for range check"
        );
    }

    #[test]
    fn gsi_04_03b_low_flight_snap_uses_exact_target_subcell() {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=4\nWarhead=WH", "", "");
        let mut target = aircraft_target(4, 0, 0, HIGH_FLIGHT_THRESHOLD_LEPTONS - 1, "TGT");
        target.position.set_sub_x_for_test(SimFixed::from_num(3));
        target.position.set_sub_y_for_test(SIM_ZERO);
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target);

        let interner = test_interner();
        let mut terrain = flat_terrain(8, 1);
        terrain.cells_mut_for_test()[4].slope_type = 1;

        let (_, _, target_z) = resolve_target_coords_3d(
            &TargetKind::Entity(200),
            &entities.substrate.entities,
            &entities.terrain_objects,
            &rules,
            &interner,
            &NativeCellQuery::canonical(&terrain),
        )
        .expect("supported target terrain");
        assert_eq!(target_z, 1, "slope 1 at local X=3 is one lepton high");
    }

    #[test]
    fn gsi_04_03b_low_flight_bridge_snap_requires_structural_flag() {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=4\nWarhead=WH", "", "");
        let target = aircraft_target(0, 0, 0, HIGH_FLIGHT_THRESHOLD_LEPTONS - 1, "TGT");
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target);

        let interner = test_interner();
        let mut terrain = flat_terrain(1, 1);
        terrain.cells_mut_for_test()[0].has_bridge_deck = true;

        let non_structural_z = resolve_target_coords_3d(
            &TargetKind::Entity(200),
            &entities.substrate.entities,
            &entities.terrain_objects,
            &rules,
            &interner,
            &NativeCellQuery::canonical(&terrain),
        )
        .expect("supported non-structural terrain")
        .2;
        assert_eq!(
            non_structural_z, 0,
            "generic or low deck state does not satisfy Cell+0x140 bit 0x100"
        );

        terrain.cells_mut_for_test()[0].bridge_facts.raw_flags =
            crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        let structural_z = resolve_target_coords_3d(
            &TargetKind::Entity(200),
            &entities.substrate.entities,
            &entities.terrain_objects,
            &rules,
            &interner,
            &NativeCellQuery::canonical(&terrain),
        )
        .expect("supported structural terrain")
        .2;
        assert_eq!(structural_z, i64::from(BRIDGE_DECK_HEIGHT_LEPTONS));
    }

    #[test]
    fn gsi_04_03b_cell_ground_z_uses_center_and_range_bridge_delta() {
        let mut terrain = flat_terrain(1, 1);
        terrain.set_projectile_water_set_base(314);
        terrain.cells_mut_for_test()[0].slope_type = 1;
        let cell = terrain.native_cell_identity((0, 0));
        assert_eq!(
            native_cell_range_coords(cell, &NativeCellQuery::canonical(&terrain)),
            Some((128, 128, 52))
        );
        terrain.cells_mut_for_test()[0].has_bridge_deck = true;
        assert_eq!(
            native_cell_range_coords(cell, &NativeCellQuery::canonical(&terrain)),
            Some((128, 128, 52))
        );
        terrain.cells_mut_for_test()[0].bridge_facts.raw_flags = 0x100;
        assert_eq!(
            native_cell_range_coords(cell, &NativeCellQuery::canonical(&terrain)),
            Some((128, 128, 52 + i64::from(BRIDGE_DECK_HEIGHT_LEPTONS)))
        );
    }

    fn kirov_rules(weapon_extra: &str) -> RuleSet {
        let ini_str = format!(
            "[InfantryTypes]\n\n\
             [VehicleTypes]\n0=ZEP\n1=TGT\n\n\
             [AircraftTypes]\n\n\
             [BuildingTypes]\n\n\
             [ZEP]\nStrength=2000\nArmor=medium\nSpeed=5\nPrimary=BlimpBomb\n\
             JumpjetHeight=750\nBalloonHover=yes\n\n\
             [TGT]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
             [BlimpBomb]\nDamage=250\nBurst=1\nROF=50\nRange=1.5\n{weapon_extra}\n\
             Speed=20\nWarhead=BlimpHE\nOmniFire=yes\n\n\
             [BlimpHE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let ini = IniFile::from_str(&ini_str);
        RuleSet::from_ini(&ini).expect("rules parse")
    }

    fn kirov_at(rx: u16, ry: u16, altitude_lep: i64) -> GameEntity {
        let mut e = jumpjet_unit_at_altitude(altitude_lep);
        e.set_stable_id_for_test(100);
        e.position.set_rx_for_test(rx);
        e.position.set_ry_for_test(ry);
        e.set_type_ref_for_test(crate::sim::intern::test_intern("ZEP"));
        e
    }

    fn kirov_can_engage(rules: &RuleSet, kirov: &GameEntity, target: GameEntity) -> bool {
        let interner = test_interner();
        let terrain = flat_terrain(64, 64);
        let mut entities = Simulation::new();
        entities.substrate.entities.insert(target);
        let weapon = rules.weapon("BlimpBomb").expect("weapon");
        let target = TargetKind::Entity(200);
        let src = fire_source_coords(
            kirov,
            &target,
            weapon,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            (rules, &test_interner()),
        )
        .expect("source coords");
        compute_in_range(
            kirov,
            src,
            &target,
            weapon,
            rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        )
    }

    #[test]
    fn stock_kirov_engages_a_ground_target_at_its_authored_range() {
        let rules = kirov_rules("CellRangefinding=yes");
        assert_eq!(
            rules.weapon("BlimpBomb").unwrap().range_leptons,
            384,
            "Range=1.5 is 384 leptons"
        );

        let kirov = kirov_at(5, 5, KIROV_JUMPJET_HEIGHT_LEPTONS);
        assert!(
            kirov_can_engage(&rules, &kirov, ground_target(6, 5, 0, "TGT")),
            "a cruising Kirov must be able to bomb the cell next to it"
        );

        let mut at_reach = ground_target(7, 5, 0, "TGT");
        at_reach.position.set_sub_x_for_test(SIM_ZERO);
        assert!(
            kirov_can_engage(&rules, &kirov, at_reach),
            "384 leptons of separation is inside 384 leptons of reach"
        );

        let mut past_reach = ground_target(7, 5, 0, "TGT");
        past_reach
            .position
            .set_sub_x_for_test(SimFixed::from_num(1));
        assert!(
            kirov_can_engage(&rules, &kirov, past_reach),
            "385 leptons truncates to384 in native's shared distance owner"
        );
        let mut past_reach = ground_target(7, 5, 0, "TGT");
        past_reach
            .position
            .set_sub_x_for_test(SimFixed::from_num(2));
        assert!(!kirov_can_engage(&rules, &kirov, past_reach));
    }

    #[test]
    fn cell_rangefinding_moves_the_shot_to_the_attackers_cell_centre() {
        let terrain = flat_terrain(64, 64);
        let entities = Simulation::new();
        let target = TargetKind::Cell(9, 9);

        let mut low = jumpjet_unit_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS - 8);
        low.position.set_rx_for_test(5);
        low.position.set_ry_for_test(5);
        low.position.set_sub_x_for_test(SimFixed::from_num(3));
        low.position.set_sub_y_for_test(SimFixed::from_num(250));

        let without = kirov_rules("");
        assert_eq!(
            fire_source_coords(
                &low,
                &target,
                without.weapon("BlimpBomb").unwrap(),
                &entities.substrate.entities,
                &entities.terrain_objects,
                &terrain,
                (&without, &test_interner()),
            ),
            Some((
                5 * 256 + 3,
                5 * 256 + 250,
                HIGH_FLIGHT_THRESHOLD_LEPTONS - 8
            )),
            "without the key the attacker's own world point is used"
        );

        let with = kirov_rules("CellRangefinding=yes");
        assert_eq!(
            fire_source_coords(
                &low,
                &target,
                with.weapon("BlimpBomb").unwrap(),
                &entities.substrate.entities,
                &entities.terrain_objects,
                &terrain,
                (&with, &test_interner()),
            ),
            Some((5 * 256 + 128, 5 * 256 + 128, 0)),
            "the key replaces X/Y with the cell centre and Z with the ground"
        );
    }

    #[test]
    fn cell_rangefinding_adds_the_deck_offset_from_the_attackers_own_flag() {
        let rules = kirov_rules("CellRangefinding=yes");
        let weapon = rules.weapon("BlimpBomb").unwrap();
        let entities = Simulation::new();
        let terrain = terrain_with_bridge_cells(&[(5, 5)]);
        let target = TargetKind::Cell(9, 9);

        let mut ground = jumpjet_unit_at_altitude(0);
        ground.position.set_rx_for_test(5);
        ground.position.set_ry_for_test(5);
        assert_eq!(
            fire_source_coords(
                &ground,
                &target,
                weapon,
                &entities.substrate.entities,
                &entities.terrain_objects,
                &terrain,
                (&rules, &test_interner()),
            )
            .map(|(_, _, z)| z),
            Some(0),
            "standing under the deck keeps ground Z"
        );

        ground.set_on_bridge(true);
        assert_eq!(
            fire_source_coords(
                &ground,
                &target,
                weapon,
                &entities.substrate.entities,
                &entities.terrain_objects,
                &terrain,
                (&rules, &test_interner()),
            )
            .map(|(_, _, z)| z),
            Some(i64::from(BRIDGE_DECK_HEIGHT_LEPTONS))
        );
    }

    #[test]
    fn a_high_flying_attacker_measures_from_the_targets_own_z() {
        let rules = kirov_rules("");
        let weapon = rules.weapon("BlimpBomb").unwrap();
        let interner = test_interner();

        let mut terrain = flat_terrain(64, 64);
        terrain.cells_mut_for_test()[5 * 64 + 5].level = 5;
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(6, 5, 0, "TGT"));
        let target = TargetKind::Entity(200);

        let mut cruising = kirov_at(5, 5, KIROV_JUMPJET_HEIGHT_LEPTONS);
        cruising.position.set_height(
            false,
            KIROV_JUMPJET_HEIGHT_LEPTONS as i32,
            Some(&terrain),
            None,
        );
        let src = fire_source_coords(
            &cruising,
            &target,
            weapon,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            (&rules, &test_interner()),
        )
        .unwrap();
        assert_eq!(
            src,
            (5 * 256 + 128, 5 * 256 + 128, 0),
            "Z becomes the target's own coordinate, not the 520 + 750 it stands at"
        );
        assert!(compute_in_range(
            &cruising,
            src,
            &target,
            weapon,
            &rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        ));

        let mut climbing = kirov_at(5, 5, HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        climbing.position.set_height(
            false,
            (HIGH_FLIGHT_THRESHOLD_LEPTONS - 1) as i32,
            Some(&terrain),
            None,
        );
        let climbing_src = fire_source_coords(
            &climbing,
            &target,
            weapon,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            (&rules, &test_interner()),
        )
        .unwrap();
        assert_eq!(climbing_src.2, 5 * 104 + HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        assert!(
            !compute_in_range(
                &climbing,
                climbing_src,
                &target,
                weapon,
                &rules,
                &interner,
                &entities.substrate.entities,
                &entities.terrain_objects,
                &terrain,
                &LineOfFireInputs::terrain_only(),
            ),
            "below the split the attacker's own height is still charged"
        );
    }

    #[test]
    fn min_range_is_3d_and_runs_before_the_arcing_split() {
        let ini_str = "[InfantryTypes]\n\n\
                       [VehicleTypes]\n0=ATKR\n1=TGT\n\n\
                       [AircraftTypes]\n\n\
                       [BuildingTypes]\n\n\
                       [ATKR]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\n\
                       [TGT]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
                       [GUN]\nDamage=1\nROF=20\nRange=10\nMinimumRange=2.34\n\
                       Warhead=WH\nProjectile=ARC\n\n\
                       [ARC]\nArcing=yes\n\n\
                       [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        let ini = IniFile::from_str(ini_str);
        let rules = RuleSet::from_ini(&ini).expect("rules parse");
        let weapon = rules.weapon("GUN").expect("weapon");
        assert_eq!(weapon.minimum_range_leptons, 599, "2.34 cells chopped");

        let attacker = ground_attacker(0, 0, 0, "ATKR");
        let interner = test_interner();
        let mut terrain = flat_terrain(64, 64);
        terrain.cells_mut_for_test()[5].level = 5;
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(5, 0, 5, "TGT"));

        assert!(compute_in_range(
            &attacker,
            src_at_cell(0, 0, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &terrain,
            &LineOfFireInputs::terrain_only(),
        ));

        let mut close = flat_terrain(64, 64);
        close.cells_mut_for_test()[2].level = 5;
        let mut close_entities = Simulation::new();
        close_entities
            .substrate
            .entities
            .insert(ground_target(2, 0, 5, "TGT"));
        assert!(
            compute_in_range(
                &attacker,
                src_at_cell(0, 0, 0),
                &TargetKind::Entity(200),
                weapon,
                &rules,
                &interner,
                &close_entities.substrate.entities,
                &close_entities.terrain_objects,
                &close,
                &LineOfFireInputs::terrain_only(),
            ),
            "a 2-D minimum-range test would have refused this arcing shot"
        );
    }

    fn terrain_with_bridge_cells(cells_on_bridge: &[(u16, u16)]) -> ResolvedTerrainGrid {
        let mut cells: Vec<ResolvedTerrainCell> = (0..16)
            .flat_map(|ry| {
                (0..16).map(move |rx| crate::map::resolved_terrain::test_filled_smudge_cell(rx, ry))
            })
            .collect();
        for &(rx, ry) in cells_on_bridge {
            let idx = ry as usize * 16 + rx as usize;
            cells[idx].has_bridge_deck = true;
            cells[idx].bridge_deck_level = 4;
            cells[idx].bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        }
        let mut terrain = ResolvedTerrainGrid::from_cells(16, 16, cells);
        terrain.set_projectile_water_set_base(314);
        terrain
    }

    fn in_range_at(
        attacker: &GameEntity,
        src: (i64, i64, i64),
        target: &TargetKind,
        terrain: &ResolvedTerrainGrid,
        entity_store: &crate::sim::entity_store::EntityStore,
        terrain_objects: &TerrainObjectStore,
    ) -> bool {
        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=6\nWarhead=WH", "", "");
        let weapon = rules.weapon("GUN").expect("weapon");
        let interner = test_interner();
        compute_in_range(
            attacker,
            src,
            target,
            weapon,
            &rules,
            &interner,
            entity_store,
            terrain_objects,
            terrain,
            &LineOfFireInputs::terrain_only(),
        )
    }

    #[test]
    fn inrange_bridge_gate_allows_attacker_at_or_above_the_deck_top() {
        let terrain = terrain_with_bridge_cells(&[(5, 5)]);
        let attacker = ground_attacker(5, 5, 0, "ATKR");
        let entities = Simulation::new();

        let on_deck = (
            5i64 * 256 + 128,
            5i64 * 256 + 128,
            i64::from(BRIDGE_DECK_HEIGHT_LEPTONS),
        );
        assert!(
            in_range_at(
                &attacker,
                on_deck,
                &TargetKind::Cell(5, 5),
                &terrain,
                &entities.substrate.entities,
                &entities.terrain_objects
            ),
            "attacker standing on the deck is above the strict source test"
        );
    }

    #[test]
    fn fixed_deck_below_native_rise_drives_aim_and_the_inrange_source_gate() {
        use crate::map::bridge_facts::{BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL};

        let mut terrain = terrain_with_bridge_cells(&[(5, 5)]);
        terrain.cell_mut_for_test(5, 5).unwrap().level = 6;
        let anchor = terrain.native_cell_identity((5, 5));
        terrain.write_native_cell_flags(anchor, BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_STRUCTURAL);
        terrain.set_authored_high_bridge_deck(anchor, 8);
        let aim = crate::sim::projectile::cell_target_coord(Some(&terrain), 5, 5);
        assert_eq!(aim.z, 832);

        let attacker = ground_attacker(5, 5, 6, "ATKR");
        let target = TargetKind::Cell(5, 5);
        let entities = Simulation::new();
        let src = |z| (i64::from(aim.x), i64::from(aim.y), z);
        assert!(!in_range_at(
            &attacker,
            src(831),
            &target,
            &terrain,
            &entities.substrate.entities,
            &entities.terrain_objects
        ));
        assert!(in_range_at(
            &attacker,
            src(832),
            &target,
            &terrain,
            &entities.substrate.entities,
            &entities.terrain_objects
        ));
    }

    #[test]
    fn inrange_bridge_gate_reads_only_the_attacker_cell() {
        let terrain = terrain_with_bridge_cells(&[(5, 6)]);
        let attacker = ground_attacker(5, 5, 0, "ATKR");
        let entities = Simulation::new();

        let src = (5i64 * 256 + 128, 5i64 * 256 + 128, 0i64);
        assert!(
            in_range_at(
                &attacker,
                src,
                &TargetKind::Cell(5, 6),
                &terrain,
                &entities.substrate.entities,
                &entities.terrain_objects
            ),
            "only the attacker's own cell is consulted at 0x006F7601"
        );
    }

    #[test]
    fn inrange_bridge_gate_follows_flag_0x100_not_the_overlay_deck() {
        let mut cells: Vec<ResolvedTerrainCell> = (0..16)
            .flat_map(|ry| {
                (0..16).map(move |rx| crate::map::resolved_terrain::test_filled_smudge_cell(rx, ry))
            })
            .collect();
        let idx = 5 * 16 + 5;
        cells[idx].has_bridge_deck = true;
        cells[idx].bridge_deck_level = 4;
        let terrain = ResolvedTerrainGrid::from_cells(16, 16, cells);

        let attacker = ground_attacker(5, 5, 0, "ATKR");
        let entities = Simulation::new();
        let under = (5i64 * 256 + 128, 5i64 * 256 + 128, 0i64);
        assert!(
            in_range_at(
                &attacker,
                under,
                &TargetKind::Cell(5, 5),
                &terrain,
                &entities.substrate.entities,
                &entities.terrain_objects
            ),
            "no 0x100 flag means no gate"
        );
    }

    #[test]
    fn inrange_bridge_gate_allows_target_below_the_deck_top() {
        let terrain = terrain_with_bridge_cells(&[(5, 5)]);
        let attacker = ground_attacker(5, 5, 0, "ATKR");
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(6, 5, 0, "TGT"));

        let under = (5i64 * 256 + 128, 5i64 * 256 + 128, 0i64);
        assert!(
            in_range_at(
                &attacker,
                under,
                &TargetKind::Entity(200),
                &terrain,
                &entities.substrate.entities,
                &entities.terrain_objects
            ),
            "ground target below the deck top is reachable"
        );
    }

    #[test]
    fn a_spawner_beside_a_span_along_that_side_is_on_bridge_for_firing() {
        use crate::map::bridge_facts::{BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL};
        let unit = GameEntity::test_default(1, "MTNK", "Test", 10, 10);
        let with = |cells: &[((u16, u16), u32)]| {
            let mut terrain = flat_terrain(16, 16);
            for &((rx, ry), flags) in cells {
                terrain.cells_mut_for_test()[ry as usize * 16 + rx as usize]
                    .bridge_facts
                    .raw_flags = flags;
            }
            terrain
        };
        let span = BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DIRECTION_ZERO;
        assert!(!is_on_bridge_for_firing(&unit, &with(&[])));
        assert!(is_on_bridge_for_firing(
            &unit,
            &with(&[((10, 10), BRIDGE_FLAG_STRUCTURAL)])
        ));
        for north_south in [(10, 11), (10, 9)] {
            assert!(is_on_bridge_for_firing(
                &unit,
                &with(&[(north_south, span)])
            ));
            assert!(!is_on_bridge_for_firing(
                &unit,
                &with(&[(north_south, BRIDGE_FLAG_STRUCTURAL)])
            ));
        }
        for east_west in [(11, 10), (9, 10)] {
            assert!(is_on_bridge_for_firing(
                &unit,
                &with(&[(east_west, BRIDGE_FLAG_STRUCTURAL)])
            ));
            assert!(!is_on_bridge_for_firing(&unit, &with(&[(east_west, span)])));
        }

        assert!(!is_on_bridge_for_firing(&unit, &with(&[((11, 11), span)])));
        let mut on_deck = unit.clone();
        on_deck.set_on_bridge(true);
        assert!(!is_on_bridge_for_firing(
            &on_deck,
            &with(&[((10, 10), BRIDGE_FLAG_STRUCTURAL)])
        ));
    }

    #[test]
    fn a_cliff_on_the_line_refuses_the_shot() {
        let rules = rules_with_weapon(
            "Damage=1\nROF=20\nRange=8\nWarhead=WH\nProjectile=SHELL\n\n\
             [SHELL]\nSubjectToCliffs=yes",
            "",
            "",
        );
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(2, 2, 0, "ATKR");
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(6, 2, 0, "TGT"));

        let interner = test_interner();

        let flat = flat_terrain(16, 16);
        assert!(
            compute_in_range(
                &attacker,
                src_at_cell(2, 2, 0),
                &TargetKind::Entity(200),
                weapon,
                &rules,
                &interner,
                &entities.substrate.entities,
                &entities.terrain_objects,
                &flat,
                &LineOfFireInputs::terrain_only(),
            ),
            "flat ground: nothing blocks, the shot is legal"
        );

        let mut ridged = flat_terrain(16, 16);
        for ry in 0..16u16 {
            ridged.cell_mut_for_test(4, ry).expect("ridge cell").level = 4;
        }
        assert!(
            !compute_in_range(
                &attacker,
                src_at_cell(2, 2, 0),
                &TargetKind::Entity(200),
                weapon,
                &rules,
                &interner,
                &entities.substrate.entities,
                &entities.terrain_objects,
                &ridged,
                &LineOfFireInputs::terrain_only(),
            ),
            "a four-Level ridge on the line refuses the shot (0x004CC3F7)"
        );
    }

    #[test]
    fn the_arcing_arm_runs_the_line_walk_too() {
        let rules = rules_with_weapon(
            "Damage=1\nROF=20\nRange=8\nWarhead=WH\nProjectile=SHELL\n\n\
             [SHELL]\nArcing=yes\nSubjectToCliffs=yes",
            "",
            "",
        );
        let weapon = rules.weapon("GUN").expect("weapon");
        assert!(
            rules.projectile("SHELL").expect("projectile").arcing,
            "the fixture must actually take the arcing arm"
        );
        let attacker = ground_attacker(2, 2, 0, "ATKR");
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(6, 2, 0, "TGT"));

        let interner = test_interner();

        let mut ridged = flat_terrain(16, 16);
        for ry in 0..16u16 {
            ridged.cell_mut_for_test(4, ry).expect("ridge cell").level = 4;
        }
        assert!(
            !compute_in_range(
                &attacker,
                src_at_cell(2, 2, 0),
                &TargetKind::Entity(200),
                weapon,
                &rules,
                &interner,
                &entities.substrate.entities,
                &entities.terrain_objects,
                &ridged,
                &LineOfFireInputs::terrain_only(),
            ),
            "the arcing arm must run the walk (0x006F7519 -> 0x006F763C)"
        );
    }

    #[test]
    fn ares_a_solid_building_refuses_shots_past_it_but_not_at_it() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=ATKR\n1=TGT\n[BuildingTypes]\n0=BLDG\n\
                 [ATKR]\nPrimary=GUN\n[TGT]\nStrength=300\n[BLDG]\nStrength=300\n\
                 [GUN]\nDamage=1\nROF=20\nRange=8\nWarhead=WH\nProjectile=SHOT\n\
                 [SHOT]\nSubjectToBuildings=yes\n[WH]\nVerses=100%\n",
            ),
            &IniFile::from_str("[BLDG]\nSolidHeight=2\n"),
        )
        .unwrap();
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(2, 2, 0, "ATKR");
        let mut world = Simulation::new();
        world
            .substrate
            .entities
            .insert(ground_target(6, 2, 0, "TGT"));
        world
            .substrate
            .entities
            .insert(GameEntity::test_default_of_category(
                300,
                "BLDG",
                "Defenders",
                4,
                2,
                EntityCategory::Structure,
            ));

        for rx in [3, 4] {
            world.substrate.occupancy.add(
                rx,
                2,
                300,
                MovementLayer::Ground,
                None,
                CellListInsertion::AppendBuilding,
            );
        }
        let interner = test_interner();
        let terrain = flat_terrain(16, 16);
        let in_range = |target| {
            compute_in_range(
                &attacker,
                src_at_cell(2, 2, 0),
                &TargetKind::Entity(target),
                weapon,
                &rules,
                &interner,
                &world.substrate.entities,
                &world.terrain_objects,
                &terrain,
                &LineOfFireInputs {
                    buildings: Some(line_of_fire::CellBuildings::of(
                        &world.substrate.occupancy,
                        &world.substrate.entities,
                    )),
                    ..Default::default()
                },
            )
        };
        assert!(!in_range(200), "the building between them refuses the shot");
        assert!(in_range(300), "a shot at the building itself");
    }

    #[test]
    fn the_always_in_range_sentinel_precedes_the_line_walk() {
        let rules = rules_with_weapon(
            "Damage=1\nROF=20\nRange=-2\nWarhead=WH\nProjectile=SHELL\n\n\
             [SHELL]\nSubjectToCliffs=yes",
            "",
            "",
        );
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(2, 2, 0, "ATKR");
        let mut entities = Simulation::new();
        entities
            .substrate
            .entities
            .insert(ground_target(6, 2, 0, "TGT"));

        let interner = test_interner();

        let mut ridged = flat_terrain(16, 16);
        for ry in 0..16u16 {
            ridged.cell_mut_for_test(4, ry).expect("ridge cell").level = 4;
        }
        assert!(compute_in_range(
            &attacker,
            src_at_cell(2, 2, 0),
            &TargetKind::Entity(200),
            weapon,
            &rules,
            &interner,
            &entities.substrate.entities,
            &entities.terrain_objects,
            &ridged,
            &LineOfFireInputs::terrain_only(),
        ));
    }

    #[test]
    fn mapless_range_keeps_the_sentinel_fractional_reach_and_minimum_range() {
        let attacker = ground_attacker(10, 10, 0, "ATKR");
        let target = ground_target(15, 10, 0, "TGT");
        let interner = test_interner();
        let source = object_get_coords(&attacker, None);
        let east = |leptons: i32| {
            MaplessTarget::Point(DriveCoord {
                x: source.x + leptons,
                ..source
            })
        };
        let reaches = |weapon_ini: &str, target: MaplessTarget<'_>| {
            let rules = rules_with_weapon(weapon_ini, "", "");
            let weapon = rules.weapon("GUN").expect("weapon");
            mapless_in_range(&attacker, target, weapon, &rules, &interner, None)
        };
        assert!(reaches("Damage=1\nRange=-2\nWarhead=WH", east(50 * 256)));
        let fractional = "Damage=1\nRange=5.5\nWarhead=WH";
        assert!(reaches(fractional, east(1344)));
        assert!(!reaches(fractional, east(1472)));
        let minimum = "Damage=1\nRange=6\nMinimumRange=2\nWarhead=WH";
        assert!(!reaches(minimum, east(384)));
        assert!(reaches(minimum, east(640)));

        assert!(reaches(fractional, MaplessTarget::Techno(&target)));
        assert!(!reaches(
            "Damage=1\nRange=4.5\nWarhead=WH",
            MaplessTarget::Techno(&target)
        ));
    }

    #[test]
    fn inrange_bridge_gate_target_boundary_is_inclusive() {
        let terrain = terrain_with_bridge_cells(&[(5, 5), (6, 5)]);
        let attacker = ground_attacker(5, 5, 0, "ATKR");
        let mut entities = Simulation::new();
        let mut target = ground_target(6, 5, 0, "TGT");
        target.set_on_bridge(true);
        target
            .position
            .set_exact_z_leptons_for_test(Some(BRIDGE_DECK_HEIGHT_LEPTONS));
        entities.substrate.entities.insert(target);

        let rules = rules_with_weapon("Damage=1\nROF=20\nRange=6\nWarhead=WH", "", "");
        let target_point = resolve_target_coords_3d(
            &TargetKind::Entity(200),
            &entities.substrate.entities,
            &entities.terrain_objects,
            &rules,
            &test_interner(),
            &NativeCellQuery::canonical(&terrain),
        )
        .unwrap();
        assert_eq!(target_point.2, i64::from(BRIDGE_DECK_HEIGHT_LEPTONS));

        let under = (5i64 * 256 + 128, 5i64 * 256 + 128, 0i64);
        assert!(
            !in_range_at(
                &attacker,
                under,
                &TargetKind::Entity(200),
                &terrain,
                &entities.substrate.entities,
                &entities.terrain_objects
            ),
            "a target sitting exactly at the deck top must be refused"
        );
    }

    #[test]
    fn in_range_preserves_resolved_target_z_and_isolated_line_domain() {
        for arcing in [false, true] {
            let rules = rules_with_weapon(
                &format!(
                    "Damage=1\nROF=20\nRange=8\nWarhead=WH\nProjectile=SHELL\n\n[SHELL]\nSubjectToCliffs=yes\nArcing={arcing}"
                ),
                "",
                "",
            );
            let weapon = rules.weapon("GUN").unwrap();
            let attacker = ground_attacker(2, 2, 0, "ATKR");
            let target = ground_target(6, 2, 0, "TGT");
            let mut entities = Simulation::new();
            entities.substrate.entities.insert(target);
            let interner = test_interner();
            let mut terrain = flat_terrain(16, 16);
            terrain
                .cell_mut_for_test(6, 2)
                .unwrap()
                .bridge_facts
                .raw_flags |= 0x100;
            let cells = NativeCellQuery::isolated(&terrain);
            let resolved = resolve_target_coords_3d(
                &TargetKind::Entity(200),
                &entities.substrate.entities,
                &entities.terrain_objects,
                &rules,
                &interner,
                &cells,
            )
            .unwrap();
            assert_eq!(resolved.2, 416);
            let source = (640, 640, 416);
            let (allowed, samples) = line_of_fire::trace_line_samples(|| {
                compute_in_range_in_query(
                    &attacker,
                    source,
                    &TargetKind::Entity(200),
                    weapon,
                    &rules,
                    &interner,
                    &entities.substrate.entities,
                    &entities.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only(),
                )
            });
            assert!(allowed);
            assert_eq!(samples.len(), 4);
            assert!(samples.iter().all(|point| i64::from(point.z) == resolved.2));
        }
    }
}
