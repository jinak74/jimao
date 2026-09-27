use super::{EntityDamageEvent, TerrainDamageEvent, cell_spread};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::map::bridge_topology::{CellBridgeView, ListLayer};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::WallMutation;
use crate::sim::overlay_grid::{
    OverlayGrid, WallDamageTransactionHost, WallDirtyStep, WallPointerTarget,
    damage_wall_overlay_with_runtime_host,
};
use crate::sim::pathfinding::zone_incremental::ZoneRepairKind;
use crate::sim::rng::SimRng;
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{CELL_CENTER_LEPTON, LEPTONS_PER_LEVEL, ground_height_leptons};
use crate::util::native_x87::distance_3d_leptons;

const BUILDING_CENTER_HEIGHT_ALLOWANCE_LEPTONS: i32 = 2 * LEPTONS_PER_LEVEL as i32;

#[derive(Default)]
pub(crate) struct AoELayerContext<'a> {
    pub occupancy: Option<&'a OccupancyGrid>,
    pub terrain: Option<&'a mut ResolvedTerrainGrid>,
    pub overlay_grid: Option<&'a mut OverlayGrid>,
    pub overlay_registry: Option<&'a OverlayTypeRegistry>,
    pub scenario_rng: Option<&'a mut SimRng>,

    pub air_impact: Option<AoEAirImpact>,
    pub impact_z: i32,
}

pub(crate) trait AoECellPrelude {
    fn before_cell(
        &mut self,
        rx: u16,
        ry: u16,
        overlay_grid: Option<&mut OverlayGrid>,
        overlay_registry: Option<&OverlayTypeRegistry>,
        terrain: Option<&mut ResolvedTerrainGrid>,
        scenario_rng: Option<&mut SimRng>,
        occupancy: Option<&OccupancyGrid>,
    );

    fn wall_navigation_step(
        &mut self,
        _terrain: &ResolvedTerrainGrid,
        _overlays: &OverlayGrid,
        _cell: (u16, u16),
        _navigation_changed: bool,
        _repair: ZoneRepairKind,
    ) {
    }

    fn wall_dirty_step(&mut self, _step: WallDirtyStep, _packed_coord: (u16, u16)) {}
}

struct AoEWallDamageHost<'borrow, 'prelude> {
    prelude: &'borrow mut Option<&'prelude mut dyn AoECellPrelude>,
}

impl WallDamageTransactionHost for AoEWallDamageHost<'_, '_> {
    fn dirty_step(&mut self, step: WallDirtyStep, packed_coord: (u16, u16)) {
        if let Some(prelude) = self.prelude.as_deref_mut() {
            prelude.wall_dirty_step(step, packed_coord);
        }
    }

    fn navigation_step(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        overlays: &OverlayGrid,
        cell: (u16, u16),
        navigation_changed: bool,
        repair: ZoneRepairKind,
    ) {
        if let Some(prelude) = self.prelude.as_deref_mut() {
            prelude.wall_navigation_step(terrain, overlays, cell, navigation_changed, repair);
        }
    }

    fn pointer_expired(&mut self, _target: WallPointerTarget) {}
}

pub(crate) fn tiberium_reduction_cell_admitted(
    overlay_grid: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    rx: u16,
    ry: u16,
) -> bool {
    let (Some(grid), Some(registry)) = (overlay_grid, overlay_registry) else {
        return false;
    };
    grid.cell(rx, ry)
        .overlay_id
        .and_then(|overlay_id| registry.flags(overlay_id))
        .is_some_and(|flags| flags.tiberium && flags.chain_reaction)
}

#[cfg(test)]
pub fn techno_triggers_cell_inset(
    entities: &EntityStore,
    voxel_anims: &crate::sim::voxel_anim::VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    techno_id: u64,
    target: super::TargetKind,
    rules: &RuleSet,
) -> bool {
    let Some(techno) = entities.get(techno_id) else {
        return false;
    };
    let Some(object_type) = interner.object_type(techno.type_ref(), rules) else {
        return false;
    };
    let (_, deployed) = super::combat_weapon::deploy_weapon(object_type, techno.veterancy.rank());
    let Some((weapon_id, _)) = deployed else {
        return false;
    };
    let Some(weapon) = rules.weapon(weapon_id) else {
        return false;
    };
    if !weapon.area_fire {
        return false;
    }
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return false;
    };

    let cells = terrain.map(NativeCellQuery::canonical);
    let Some(techno_coords) = crate::sim::movement::ground_pose::target_get_coords(
        super::TargetKind::Entity(techno_id),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    ) else {
        return false;
    };
    let Some(target_coords) = crate::sim::movement::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    ) else {
        return false;
    };
    let techno_x = crate::util::lepton::lepton_to_cell_packed(techno_coords.x);
    let techno_y = crate::util::lepton::lepton_to_cell_packed(techno_coords.y);
    let target_x = crate::util::lepton::lepton_to_cell_packed(target_coords.x);
    let target_y = crate::util::lepton::lepton_to_cell_packed(target_coords.y);
    let dx = target_x.wrapping_sub(techno_x);
    let dy = target_y.wrapping_sub(techno_y);
    let distance =
        crate::util::native_x87::sqrt_approx_length([i32::from(dx), i32::from(dy)]) as i16;

    let threshold = warhead.cell_spread_f64 as f32 - warhead.cell_inset_f32;
    cell_inset_distance_within_threshold(distance, threshold)
}

fn cell_inset_distance_within_threshold(distance: i16, threshold: f32) -> bool {
    if threshold.is_nan() {

        return true;
    }
    if threshold >= 32767.0 {
        return true;
    }
    if threshold < -32768.0 {
        return false;
    }

    let nearest = SimFixed::from_num(threshold);
    let threshold_fixed = if nearest.to_num::<f32>() > threshold {
        SimFixed::from_bits(nearest.to_bits() - 1)
    } else {
        nearest
    };
    SimFixed::from_num(i32::from(distance)) <= threshold_fixed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AoEAirImpact {
    pub sub_x: SimFixed,
    pub sub_y: SimFixed,
    pub z_leptons: i32,
}

impl AoEAirImpact {

    fn world_point(self, impact_rx: u16, impact_ry: u16) -> crate::sim::components::DriveCoord {
        crate::sim::components::DriveCoord {
            x: crate::util::lepton::absolute_lepton_axis(impact_rx, self.sub_x),
            y: crate::util::lepton::absolute_lepton_axis(impact_ry, self.sub_y),
            z: self.z_leptons,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AoEDamageOrigin {
    pub source_id: u64,
    pub source_house: Option<crate::sim::intern::InternedId>,
    pub warhead_ref: crate::sim::intern::InternedId,
}

impl From<(u64, crate::sim::intern::InternedId)> for AoEDamageOrigin {
    fn from((source_id, warhead_ref): (u64, crate::sim::intern::InternedId)) -> Self {
        Self {
            source_id,
            source_house: None,
            warhead_ref,
        }
    }
}

impl
    From<(
        u64,
        Option<crate::sim::intern::InternedId>,
        crate::sim::intern::InternedId,
    )> for AoEDamageOrigin
{
    fn from(
        (source_id, source_house, warhead_ref): (
            u64,
            Option<crate::sim::intern::InternedId>,
            crate::sim::intern::InternedId,
        ),
    ) -> Self {
        Self {
            source_id,
            source_house,
            warhead_ref,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl From<&str> for AoEDamageOrigin {
    fn from(_legacy_owner_fixture: &str) -> Self {
        Self {
            source_id: super::RAD_NO_ATTACKER,
            source_house: None,
            warhead_ref: crate::sim::intern::InternedId::default(),
        }
    }
}

pub(crate) fn area_damage_enters(
    damage: i32,
    warhead: &WarheadType,
    scenario_no_damage: bool,
    ares: bool,
) -> bool {
    let zero_admitted = warhead.webby().is_some()
        || ares
            && warhead
                .ares_combat()
                .is_some_and(|combat| combat.allow_zero_damage());
    !scenario_no_damage && (damage != 0 || zero_admitted)
}

fn air_impact_from_layer_z(
    terrain: Option<&ResolvedTerrainGrid>,
    impact_rx: u16,
    impact_ry: u16,
    sub_x: SimFixed,
    sub_y: SimFixed,
    impact_z: i32,
) -> Option<AoEAirImpact> {
    let cells = NativeCellQuery::canonical(terrain?);
    let cell = cells.lookup((impact_rx as i16, impact_ry as i16));
    let level = cells.ground_fields(cell).0;
    let mut impact = AoEAirImpact {
        sub_x,
        sub_y,
        z_leptons: 0,
    };
    let ground_z = crate::sim::movement::ground_pose::query_ground_height(
        &cells,
        impact.world_point(impact_rx, impact_ry),
    )
    .ok()?;
    let level_delta = impact_z.wrapping_sub(i32::from(level as i8));
    impact.z_leptons = ground_z.wrapping_add(level_delta.wrapping_mul(LEPTONS_PER_LEVEL as i32));
    Some(impact)
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellTargetDetach {
    pub listener_id: u64,
    pub restored: bool,
    pub cleared: bool,
}

#[derive(Debug, Default)]
pub(crate) struct AoEDamageResult {

    pub object_list_layer: ListLayer,
    pub receivers: Vec<AreaDamageReceiver>,

    #[cfg(any(test, feature = "test-support"))]
    pub hits: Vec<EntityDamageEvent>,
    #[cfg(any(test, feature = "test-support"))]
    pub wall_mutations: Vec<WallMutation>,
    #[cfg(any(test, feature = "test-support"))]
    pub cell_target_detaches: Vec<CellTargetDetach>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AreaDamageReceiver {
    Entity(EntityDamageEvent),
    Terrain(TerrainDamageEvent),
}

#[derive(Clone, Copy)]
pub(crate) struct TerrainCollectionView<'a> {
    pub store: &'a crate::sim::terrain_object::TerrainObjectStore,
}

impl AoEDamageResult {
    fn push_entity(&mut self, event: EntityDamageEvent) {
        #[cfg(any(test, feature = "test-support"))]
        self.hits.push(event);
        self.receivers.push(AreaDamageReceiver::Entity(event));
    }

    fn push_terrain(&mut self, event: TerrainDamageEvent) {
        self.receivers.push(AreaDamageReceiver::Terrain(event));
    }
}

fn finalize_receiver_isolation_metadata(
    mut result: AoEDamageResult,
    warhead: &WarheadType,
) -> AoEDamageResult {

    if warhead.cell_spread_f64 <= 0.5 {
        for receiver in &mut result.receivers {
            match receiver {
                AreaDamageReceiver::Entity(event) => {
                    event.near_center_ic_isolation_eligible = true;
                }
                AreaDamageReceiver::Terrain(event) => {
                    event.near_center_ic_isolation_eligible = true;
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        for event in &mut result.hits {
            event.near_center_ic_isolation_eligible = true;
        }
    }
    result
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn apply_aoe_damage<O: Into<AoEDamageOrigin>>(
    entities: &mut EntityStore,
    impact_rx: u16,
    impact_ry: u16,
    base_damage: i32,
    warhead: &WarheadType,
    rules: &RuleSet,
    interner: &mut StringInterner,
    origin: O,
    layer_context: AoELayerContext<'_>,
) -> AoEDamageResult {
    apply_aoe_damage_with_terrain(
        entities,
        impact_rx,
        impact_ry,
        base_damage,
        warhead,
        rules,
        interner,
        origin,
        layer_context,
        None,
    )
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn apply_aoe_damage_with_terrain<O: Into<AoEDamageOrigin>>(
    entities: &mut EntityStore,
    impact_rx: u16,
    impact_ry: u16,
    base_damage: i32,
    warhead: &WarheadType,
    rules: &RuleSet,
    interner: &mut StringInterner,
    origin: O,
    layer_context: AoELayerContext<'_>,
    terrain_objects: Option<TerrainCollectionView<'_>>,
) -> AoEDamageResult {
    let handles = Some(crate::sim::type_handle_table::ResolvedRuleHandles::resolve(
        rules, interner,
    ));
    apply_aoe_damage_with_terrain_and_scenario(
        entities,
        impact_rx,
        impact_ry,
        base_damage,
        warhead,
        rules,
        interner,
        handles,
        origin,
        layer_context,
        terrain_objects,
        false,
        None,
    )
}

pub(crate) struct AoECollector {
    impact_rx: u16,
    impact_ry: u16,
    base_damage: i32,
    origin: AoEDamageOrigin,
    ground_source_admitted: bool,
    spread_leptons: i64,
    exact_impact: AoEAirImpact,
    native_occupancy: bool,

    ares: bool,

    truce_harvesters: Vec<crate::sim::intern::InternedId>,
    pub result: AoEDamageResult,
}

pub(crate) struct AoESpreadCell {
    identity: Option<NativeCellIdentity>,
    real_coord: Option<(u16, u16)>,
    requested: (u16, u16),
    target: WallPointerTarget,
    initial_overlay_present: bool,
    center: bool,
}

impl AoESpreadCell {

    pub fn detached_cell(&self, context: &AoELayerContext<'_>) -> Option<(u16, u16)> {
        (self.initial_overlay_present && retained_overlay(self.target, context).is_none())

            .then_some(self.real_coord.unwrap_or(self.requested))
    }
}

fn retained_overlay(target: WallPointerTarget, context: &AoELayerContext<'_>) -> Option<u8> {
    match target {
        WallPointerTarget::Real(rx, ry) => context.overlay_grid.as_deref()?.cell(rx, ry).overlay_id,
        WallPointerTarget::SharedDummy => u8::try_from(
            context
                .terrain
                .as_deref()?
                .shared_cell_dummy()
                .overlay_identity_state()
                .0,
        )
        .ok(),
    }
}

impl AoECollector {
    pub fn begin(
        entities: &EntityStore,
        impact_rx: u16,
        impact_ry: u16,
        base_damage: i32,
        warhead: &WarheadType,
        rules: &RuleSet,
        interner: &StringInterner,
        handles: Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
        origin: AoEDamageOrigin,
        layer_context: &AoELayerContext<'_>,
        scenario_no_damage: bool,
        truce_harvesters: Vec<crate::sim::intern::InternedId>,
    ) -> Option<Self> {

        if !area_damage_enters(base_damage, warhead, scenario_no_damage, rules.ares()) {
            return None;
        }

        let source_damage_self = entities
            .get(origin.source_id)
            .and_then(|source| interner.object_type(source.type_ref(), rules))
            .is_some_and(|source_type| source_type.damage_self);
        let ground_source_admitted = handles
            .is_some_and(|handles| handles.is_crush(origin.warhead_ref))
            || source_damage_self
            || rules.allow_damage_on_self_for(warhead);

        #[cfg(feature = "phobos")]
        let air_source_admitted = source_damage_self || rules.allow_damage_on_self_for(warhead);
        #[cfg(not(feature = "phobos"))]
        let air_source_admitted = true;

        let cell_spread = warhead.cell_spread_f64;

        let spread_leptons = cell_spread::splash_threshold_leptons(cell_spread);

        let mut result = AoEDamageResult::default();
        let exact_impact = layer_context
            .air_impact
            .or_else(|| {
                air_impact_from_layer_z(
                    layer_context.terrain.as_deref(),
                    impact_rx,
                    impact_ry,
                    CELL_CENTER_LEPTON,
                    CELL_CENTER_LEPTON,
                    layer_context.impact_z,
                )
            })
            .unwrap_or(AoEAirImpact {
                sub_x: CELL_CENTER_LEPTON,
                sub_y: CELL_CENTER_LEPTON,
                z_leptons: layer_context
                    .impact_z
                    .wrapping_mul(LEPTONS_PER_LEVEL as i32),
            });

        result.object_list_layer = layer_context
            .terrain
            .as_deref()
            .map_or(ListLayer::Ground, |terrain| {
                select_object_damage_layer(terrain, impact_rx, impact_ry, exact_impact)
            });

        let native_occupancy = layer_context
            .occupancy
            .filter(|_| layer_context.terrain.is_some());
        if native_occupancy.is_some() {

            if let Some(air_impact) = layer_context.air_impact
                && layer_context.terrain.as_deref().is_some_and(|terrain| {
                    impact_is_above_ground(
                        terrain, impact_rx, impact_ry, air_impact, warhead, rules,
                    )
                })
            {

                let center = crate::sim::cell_rect::get_cellclass_fallback(
                    layer_context.terrain.as_deref(),
                    i32::from(impact_rx as i16),
                    i32::from(impact_ry as i16),
                );
                for entity_id in entities.airborne_in_query_order(
                    &center,
                    cell_spread::whole_cells(cell_spread),
                    layer_context
                        .terrain
                        .as_deref()
                        .map(|terrain| (terrain.width(), terrain.height()))
                        .expect("checked terrain Apply_area_damage context"),
                ) {
                    let terrain = layer_context
                        .terrain
                        .as_deref()
                        .expect("checked terrain Apply_area_damage context");
                    push_airborne_aoe_damage(
                        &mut result,
                        entities,
                        entity_id,
                        impact_rx,
                        impact_ry,
                        air_impact,
                        terrain,
                        spread_leptons,
                        base_damage,
                        origin.source_id,
                        origin.source_house,
                        origin.warhead_ref,
                        air_source_admitted,
                        rules,
                        interner,
                    );
                }
            }
        }

        Some(Self {
            impact_rx,
            impact_ry,
            base_damage,
            origin,
            ground_source_admitted,
            spread_leptons,
            exact_impact,
            native_occupancy: native_occupancy.is_some(),
            ares: rules.ares(),
            truce_harvesters,
            result,
        })
    }

    pub fn prepare_cell(
        &mut self,
        dx: i16,
        dy: i16,
        warhead: &WarheadType,
        layer_context: &mut AoELayerContext<'_>,
        cell_prelude: &mut Option<&mut dyn AoECellPrelude>,
    ) -> AoESpreadCell {
        let requested = (
            (self.impact_rx as i16).wrapping_add(dx),
            (self.impact_ry as i16).wrapping_add(dy),
        );
        let cell = layer_context
            .terrain
            .as_deref()
            .map(|terrain| NativeCellQuery::canonical(terrain).lookup(requested));
        let real_coord = match cell {
            Some(real @ NativeCellIdentity::Real(_)) => {
                let cells = NativeCellQuery::canonical(layer_context.terrain.as_deref().unwrap());
                let coord = cells.coord(real);
                Some((coord.0 as u16, coord.1 as u16))
            }
            Some(NativeCellIdentity::Dummy) => None,

            None => Some((requested.0 as u16, requested.1 as u16)),
        };
        let target = real_coord.map_or(WallPointerTarget::SharedDummy, |(rx, ry)| {
            WallPointerTarget::Real(rx, ry)
        });

        let initial_overlay = retained_overlay(target, layer_context);
        let initial_wall = initial_overlay.and_then(|id| {
            layer_context
                .overlay_registry?
                .flags(id)
                .map(|flags| (flags.wall, flags.armor_is_wood))
        });
        if let Some((rx, ry)) = real_coord
            && let Some(prelude) = cell_prelude.as_deref_mut()
        {
            prelude.before_cell(
                rx,
                ry,
                layer_context.overlay_grid.as_deref_mut(),
                layer_context.overlay_registry,
                layer_context.terrain.as_deref_mut(),
                layer_context.scenario_rng.as_deref_mut(),
                layer_context.occupancy,
            );
        }
        route_wall_before_cell_objects(
            target,
            initial_wall,
            self.base_damage,
            warhead,
            layer_context,
            cell_prelude,
            &mut self.result,
        );
        AoESpreadCell {
            identity: cell,
            real_coord,
            requested: (requested.0 as u16, requested.1 as u16),
            target,
            initial_overlay_present: initial_overlay.is_some(),
            center: dx == 0 && dy == 0,
        }
    }

    fn selected_layer(&self) -> MovementLayer {
        match self.result.object_list_layer {
            ListLayer::Ground => MovementLayer::Ground,
            ListLayer::Bridge => MovementLayer::Bridge,
        }
    }

    pub fn capture_cell(
        &mut self,
        cell: &AoESpreadCell,
        entities: &EntityStore,
        context: &AoELayerContext<'_>,
        terrain_objects: Option<TerrainCollectionView<'_>>,
    ) {
        let Some(occupancy) = context.occupancy.filter(|_| self.native_occupancy) else {
            return;
        };

        if cell.identity == Some(NativeCellIdentity::Dummy) {
            return;
        }
        let (rx, ry) = cell
            .real_coord
            .expect("native real cell has its canonical coordinate");
        let mut terrain_inserted = self.selected_layer() != MovementLayer::Ground;
        if let Some(cell_occ) = occupancy.get(rx, ry) {
            for occupant in cell_occ.iter_layer(self.selected_layer()) {

                if !terrain_inserted && occupant.is_building {
                    push_terrain_aoe_damage(
                        &mut self.result,
                        terrain_objects,
                        rx,
                        ry,
                        self.impact_rx,
                        self.impact_ry,
                        self.exact_impact,
                        self.spread_leptons,
                        self.base_damage,
                        self.origin.warhead_ref,
                    );
                    terrain_inserted = true;
                }
                push_entity_aoe_damage(
                    &mut self.result,
                    entities,
                    occupant.entity_id,
                    self.impact_rx,
                    self.impact_ry,
                    rx,
                    ry,
                    cell.center,
                    self.exact_impact,
                    context.terrain.as_deref(),
                    self.spread_leptons,
                    self.base_damage,
                    self.origin.source_id,
                    self.origin.source_house,
                    self.ground_source_admitted,
                    self.origin.warhead_ref,
                    &self.truce_harvesters,
                );
            }
        }
        if !terrain_inserted {

            push_terrain_aoe_damage(
                &mut self.result,
                terrain_objects,
                rx,
                ry,
                self.impact_rx,
                self.impact_ry,
                self.exact_impact,
                self.spread_leptons,
                self.base_damage,
                self.origin.warhead_ref,
            );
        }
    }

    pub fn finish(
        mut self,
        entities: &EntityStore,
        context: &AoELayerContext<'_>,
        warhead: &WarheadType,
    ) -> AoEDamageResult {
        if self.native_occupancy {
            limit_records_per_object(&mut self.result, warhead, self.ares);
            return finalize_receiver_isolation_metadata(self.result, warhead);
        }

        for entity in entities.values() {
            if entity.lifecycle.in_limbo()
                || crate::sim::occupancy::cell_list_layer_for_entity(
                    entity,
                    context.terrain.as_deref(),
                )
                .is_none()
            {
                continue;
            }

            if entity.health.current() == 0 || entity.death.is_dying() {
                continue;
            }

            push_entity_aoe_damage(
                &mut self.result,
                entities,
                entity.stable_id(),
                self.impact_rx,
                self.impact_ry,
                entity.position.rx(),
                entity.position.ry(),
                entity.position.rx() == self.impact_rx && entity.position.ry() == self.impact_ry,
                self.exact_impact,
                context.terrain.as_deref(),
                self.spread_leptons,
                self.base_damage,
                self.origin.source_id,
                self.origin.source_house,
                self.ground_source_admitted,
                self.origin.warhead_ref,
                &self.truce_harvesters,
            );
        }

        limit_records_per_object(&mut self.result, warhead, self.ares);
        finalize_receiver_isolation_metadata(self.result, warhead)
    }
}

pub(super) fn limit_records_per_object(
    result: &mut AoEDamageResult,
    warhead: &WarheadType,
    ares: bool,
) {
    if ares {
        let Some(max_affect) = warhead
            .ares_combat()
            .map(|combat| combat.cell_spread_max_affect())
            .filter(|&max_affect| max_affect >= 0)
        else {
            return;
        };
        let max_affect = max_affect as usize;
        let key = |receiver: &AreaDamageReceiver| match receiver {
            AreaDamageReceiver::Entity(event) => (false, event.target_id),
            AreaDamageReceiver::Terrain(event) => (true, event.stable_id),
        };
        let distance = |receiver: &AreaDamageReceiver| match receiver {
            AreaDamageReceiver::Entity(event) => event.distance_leptons,
            AreaDamageReceiver::Terrain(event) => event.distance_leptons,
        };
        let records = &result.receivers;
        let mut keep = vec![true; records.len()];
        let mut order: Vec<usize> = (0..records.len()).collect();
        order.sort_by_key(|&index| key(&records[index]));
        let mut start = 0;
        while start < order.len() {
            let object = key(&records[order[start]]);
            let mut end = start + 1;
            while end < order.len() && key(&records[order[end]]) == object {
                end += 1;
            }
            let members = &mut order[start..end];
            if members.len() > max_affect {
                for slot in 0..max_affect {
                    let nearest = (slot..members.len())
                        .min_by_key(|&at| (distance(&records[members[at]]), at))
                        .expect("a nonempty tail");
                    members.swap(slot, nearest);
                }
                for &dropped in &members[max_affect..] {
                    keep[dropped] = false;
                }
            }
            start = end;
        }
        let mut kept = keep.into_iter();
        result
            .receivers
            .retain(|_| kept.next().expect("one flag per record"));
        #[cfg(any(test, feature = "test-support"))]
        {
            result.hits = result
                .receivers
                .iter()
                .filter_map(|receiver| match receiver {
                    AreaDamageReceiver::Entity(event) => Some(*event),
                    AreaDamageReceiver::Terrain(_) => None,
                })
                .collect();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]

pub(crate) fn apply_aoe_damage_with_terrain_and_scenario<O: Into<AoEDamageOrigin>>(
    entities: &mut EntityStore,
    impact_rx: u16,
    impact_ry: u16,
    base_damage: i32,
    warhead: &WarheadType,
    rules: &RuleSet,
    interner: &StringInterner,
    handles: Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
    origin: O,
    mut layer_context: AoELayerContext<'_>,
    terrain_objects: Option<TerrainCollectionView<'_>>,
    scenario_no_damage: bool,
    mut cell_prelude: Option<&mut dyn AoECellPrelude>,
) -> AoEDamageResult {
    let Some(mut collector) = AoECollector::begin(
        entities,
        impact_rx,
        impact_ry,
        base_damage,
        warhead,
        rules,
        interner,
        handles,
        origin.into(),
        &layer_context,
        scenario_no_damage,
        Vec::new(),
    ) else {
        return AoEDamageResult::default();
    };
    for (dx, dy) in cell_spread::area_damage_cells(warhead.cell_spread_f64, rules.ares()) {
        let cell = collector.prepare_cell(dx, dy, warhead, &mut layer_context, &mut cell_prelude);
        collector.capture_cell(&cell, entities, &layer_context, terrain_objects);
    }
    collector.finish(entities, &layer_context, warhead)
}

fn route_wall_before_cell_objects(
    target: WallPointerTarget,
    initial_wall: Option<(bool, bool)>,
    raw_damage: i32,
    warhead: &WarheadType,
    context: &mut AoELayerContext<'_>,
    cell_prelude: &mut Option<&mut dyn AoECellPrelude>,
    _result: &mut AoEDamageResult,
) {
    let (Some(grid), Some(registry), Some(rng)) = (
        context.overlay_grid.as_deref_mut(),
        context.overlay_registry,
        context.scenario_rng.as_deref_mut(),
    ) else {
        return;
    };
    let Some((true, armor_is_wood)) = initial_wall else {
        return;
    };

    let routed_damage = if warhead.wall_absolute_destroyer {
        -1
    } else if warhead.wall || (warhead.wood && armor_is_wood) {
        raw_damage
    } else {
        return;
    };

    let _wall_result = {
        let mut host = AoEWallDamageHost {
            prelude: cell_prelude,
        };
        damage_wall_overlay_with_runtime_host(
            grid,
            registry,
            context.terrain.as_deref_mut(),
            target,
            routed_damage,
            rng,
            Some(&mut host),
        )
    };
    #[cfg(any(test, feature = "test-support"))]
    _result.wall_mutations.extend(_wall_result.mutations);
}

fn select_object_damage_layer(
    terrain: &ResolvedTerrainGrid,
    impact_rx: u16,
    impact_ry: u16,
    impact: AoEAirImpact,
) -> ListLayer {
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup((impact_rx as i16, impact_ry as i16));
    let view = CellBridgeView::from_query(&cells, cell);

    let floor = if view.is_bridge_cell() {
        crate::sim::movement::ground_pose::query_ground_height(
            &cells,
            impact.world_point(impact_rx, impact_ry),
        )
        .expect("AreaDamage floor requires a supported native Cell slope")
    } else {
        0
    };
    if let Some(deck) = crate::sim::movement::ground_pose::corrected_deck_z(terrain, cell) {

        let midpoint = floor + (deck - floor) / 2;
        return if impact.z_leptons > midpoint {
            ListLayer::Bridge
        } else {
            ListLayer::Ground
        };
    }
    view.aoe_object_layer(impact.z_leptons, floor)
}

fn impact_is_above_ground(
    terrain: &ResolvedTerrainGrid,
    impact_rx: u16,
    impact_ry: u16,
    impact: AoEAirImpact,
    warhead: &WarheadType,
    rules: &RuleSet,
) -> bool {
    let cells = NativeCellQuery::canonical(terrain);
    let Ok(floor) = crate::sim::movement::ground_pose::query_ground_height(
        &cells,
        impact.world_point(impact_rx, impact_ry),
    ) else {
        return false;
    };

    if rules.ares()
        && let Some(combat) = warhead.ares_combat()
    {
        use crate::map::cell_index::NativeCellIdentity;
        use crate::sim::movement::ground_pose::corrected_deck_z;
        use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;

        let mut height = impact.z_leptons.wrapping_sub(floor);
        if rules.ares_warhead_globals().damage_air_consider_bridges() {
            let coord = (impact_rx as i16, impact_ry as i16);

            let deck = if height >= BRIDGE_DECK_HEIGHT_LEPTONS {
                let cell = cells.lookup(coord);
                (cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0)
                    .then(|| crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, floor))
            } else {
                terrain
                    .native_fixed_cell_index(coord.0, coord.1)
                    .and_then(|index| corrected_deck_z(terrain, NativeCellIdentity::Real(index)))
            };
            if let Some(deck) = deck {
                let above_deck = impact.z_leptons.wrapping_sub(deck);
                if above_deck >= 0 {
                    height = above_deck;
                }
            }
        }
        return height > combat.damage_air_threshold();
    }
    floor < impact.z_leptons
}

fn push_airborne_aoe_damage(
    result: &mut AoEDamageResult,
    entities: &EntityStore,
    entity_id: u64,
    impact_rx: u16,
    impact_ry: u16,
    impact: AoEAirImpact,
    terrain: &ResolvedTerrainGrid,
    spread_leptons: i64,
    base_damage: i32,
    source_id: u64,
    source_house: Option<crate::sim::intern::InternedId>,
    warhead_ref: crate::sim::intern::InternedId,
    source_self_admitted: bool,
    rules: &RuleSet,
    interner: &StringInterner,
) {

    if entity_id == source_id && !source_self_admitted {
        return;
    }
    let Some(entity) = entities.get(entity_id) else {
        return;
    };

    if !entity.lifecycle.object_alive()
        || !entity.lifecycle.cell_marked()
        || entity.health.current() == 0
        || entity.death.is_dying()
    {
        return;
    }
    let target = crate::sim::movement::ground_pose::object_location(entity, Some(terrain));
    let impact_point = impact.world_point(impact_rx, impact_ry);
    let (impact_x, impact_y) = (impact_point.x, impact_point.y);
    let raw_distance_leptons = distance_3d_leptons(
        [impact_x, impact_y, impact.z_leptons],
        [target.x, target.y, target.z],
    );
    if i64::from(raw_distance_leptons) > spread_leptons {
        return;
    }

    let distance_leptons = if entity.category() == EntityCategory::Aircraft
        && crate::sim::movement::air_movement::is_high_flying(
            entity,
            Some(terrain),
            Some((rules, interner)),
        ) {
        raw_distance_leptons / 2
    } else {
        raw_distance_leptons
    };
    if i64::from(distance_leptons) > spread_leptons {
        return;
    }

    result.push_entity(EntityDamageEvent::area(
        entity.stable_id(),
        base_damage,
        distance_leptons,
        source_id,
        source_house,
        warhead_ref,
    ));
}

fn push_entity_aoe_damage(
    result: &mut AoEDamageResult,
    entities: &EntityStore,
    entity_id: u64,
    impact_rx: u16,
    impact_ry: u16,
    scan_rx: u16,
    scan_ry: u16,
    center_cell: bool,
    impact: AoEAirImpact,
    terrain: Option<&ResolvedTerrainGrid>,
    spread_leptons: i64,
    base_damage: i32,
    source_id: u64,
    source_house: Option<crate::sim::intern::InternedId>,
    source_self_admitted: bool,
    warhead_ref: crate::sim::intern::InternedId,
    truce_harvesters: &[crate::sim::intern::InternedId],
) {

    if entity_id == source_id && !source_self_admitted {
        return;
    }
    let Some(entity) = entities.get(entity_id) else {
        return;
    };
    if entity.health.current() == 0 || entity.death.is_dying() {
        return;
    }

    if entity.category() == EntityCategory::Unit && truce_harvesters.contains(&entity.type_ref()) {
        return;
    }

    let impact_point = impact.world_point(impact_rx, impact_ry);
    let (impact_x, impact_y) = (impact_point.x, impact_point.y);

    let target_xyz = if entity.category() == EntityCategory::Structure {
        let x = i32::from(scan_rx)
            .wrapping_mul(256)
            .wrapping_add(CELL_CENTER_LEPTON.to_num::<i32>());
        let y = i32::from(scan_ry)
            .wrapping_mul(256)
            .wrapping_add(CELL_CENTER_LEPTON.to_num::<i32>());
        let z = terrain
            .and_then(|terrain| terrain.cell(scan_rx, scan_ry))
            .and_then(|cell| ground_height_leptons(cell.level, cell.slope_type, x, y).ok())
            .unwrap_or_else(|| {
                i32::from(entity.position.z()).wrapping_mul(LEPTONS_PER_LEVEL as i32)
            });
        [x, y, z]
    } else {
        let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
        [location.x, location.y, location.z]
    };
    let distance_leptons = if entity.category() == EntityCategory::Structure && center_cell {
        let height_above_cell = impact.z_leptons.wrapping_sub(target_xyz[2]);
        if height_above_cell <= BUILDING_CENTER_HEIGHT_ALLOWANCE_LEPTONS {
            0
        } else {
            distance_3d_leptons([impact_x, impact_y, impact.z_leptons], target_xyz)
                .wrapping_sub(BUILDING_CENTER_HEIGHT_ALLOWANCE_LEPTONS)
        }
    } else {
        distance_3d_leptons([impact_x, impact_y, impact.z_leptons], target_xyz)
    };
    if i64::from(distance_leptons) > spread_leptons {
        return;
    }

    let mut event = EntityDamageEvent::area(
        entity.stable_id(),
        base_damage,
        distance_leptons,
        source_id,
        source_house,
        warhead_ref,
    );

    event.adjacent_ground_cell_record = !center_cell;
    result.push_entity(event);
}

fn push_terrain_aoe_damage(
    result: &mut AoEDamageResult,
    terrain_objects: Option<TerrainCollectionView<'_>>,
    scan_rx: u16,
    scan_ry: u16,
    impact_rx: u16,
    impact_ry: u16,
    impact: AoEAirImpact,
    spread_leptons: i64,
    base_damage: i32,
    warhead_ref: crate::sim::intern::InternedId,
) {
    let Some(view) = terrain_objects else {
        return;
    };

    for stable_id in view.store.members_at((scan_rx, scan_ry)) {
        let object = &view.store.objects()[&stable_id];
        if !object.is_live() {
            continue;
        }
        let impact_point = impact.world_point(impact_rx, impact_ry);
        let target_coord = object.world_coord();
        let distance_leptons = distance_3d_leptons(
            [impact_point.x, impact_point.y, impact.z_leptons],
            [target_coord.x, target_coord.y, target_coord.z],
        );
        if i64::from(distance_leptons) > spread_leptons {
            continue;
        }
        result.push_terrain(TerrainDamageEvent {
            damage_writeback: None,
            stable_id,
            rx: scan_rx,
            ry: scan_ry,
            damage: base_damage,
            distance_leptons,
            warhead_ref,
            near_center_ic_isolation_eligible: false,
        });
    }
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests;
