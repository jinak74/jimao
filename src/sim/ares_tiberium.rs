use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ares_tiberium::HealStepKind;
use crate::rules::object_type::{Ability, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::tiberium_type::{TiberiumType, TiberiumTypeId};
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::components::DriveCoord;
use crate::sim::crates::RuntimeOverlayError;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::miner::CargoBale;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::house_by_country_index;
use crate::sim::world::publish_tiberium_cells;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation};
use crate::util::native_x87::MaskedX87Chop53 as X87;

fn stored_bales(entity: &GameEntity) -> impl Iterator<Item = &CargoBale> {
    entity
        .miner()
        .map_or(&[][..], |miner| miner.cargo())
        .iter()
        .chain(entity.seldom.slave.cargo())
}

fn ares_cell_view(
    grid: &crate::sim::overlay_grid::OverlayGrid,
    registry: &OverlayTypeRegistry,
    rules: &RuleSet,
    cell: (u16, u16),
) -> Option<crate::sim::tiberium::TiberiumCellView> {
    crate::sim::tiberium::tiberium_cell_view(grid, registry, &rules.tiberium_types, cell)
        .unwrap_or_else(|error| {
            log::error!("Ares tiberium cell read refused: {error}");
            None
        })
}

fn neighbour_cell(center: (i32, i32), direction: usize) -> (u16, u16) {
    let (dx, dy) = crate::util::direction::DIRECTION_DELTAS
        .get(direction)
        .copied()
        .unwrap_or((0, 0));
    (
        u16::try_from(center.0 + dx).unwrap_or(u16::MAX),
        u16::try_from(center.1 + dy).unwrap_or(u16::MAX),
    )
}

fn repair_step(category: EntityCategory, rules: &RuleSet) -> i32 {
    if category == EntityCategory::Infantry {
        rules.general.infantry_repair_step
    } else {
        rules.general.repair_step
    }
}

fn heal_step_kind(category: EntityCategory) -> HealStepKind {
    match category {
        EntityCategory::Infantry => HealStepKind::Infantry,
        EntityCategory::Unit => HealStepKind::Unit,
        _ => HealStepKind::Other,
    }
}

fn tiberium_under<'r>(
    entities: &EntityStore,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    id: u64,
    rules: &'r RuleSet,
) -> Option<&'r TiberiumType> {
    let entity = entities.get(id)?;
    let grid = overlays?;
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    if rx >= grid.width() || ry >= grid.height() {
        return None;
    }
    let view = ares_cell_view(grid, rules.overlay_registry(), rules, (rx, ry))?;
    rules.tiberium_types.get(view.tiberium_type)
}

fn at_tiberium_height(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        crate::sim::movement::air_movement::current_fly_height(entity, terrain)
            <= rules.general.hover_height
    })
}

impl Simulation {

    pub(crate) fn ares_foot_tiberium_damage(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !rules.ares_tiberium_globals().damage_enabled()
            || !at_tiberium_height(
                &self.substrate.entities,
                self.resolved_terrain.as_ref(),
                id,
                rules,
            )
        {
            return false;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return false;
        };
        let proof_default = entity.category() != EntityCategory::Infantry;
        if object
            .techno_combat()
            .tiberium()
            .tiberium_proof(proof_default)
            || crate::sim::combat::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                Ability::TiberiumProof,
            )
            || entity.health.current() <= 0
        {
            return false;
        }
        let Some(tiberium) = tiberium_under(
            &self.substrate.entities,
            self.overlay_grid.as_ref(),
            id,
            rules,
        ) else {
            return false;
        };
        let c4 = Some(rules.bridge_warheads.c4_name.as_str());
        let damage = tiberium.ares().damage(tiberium.power);
        let Some(warhead) = tiberium
            .ares()
            .warhead(c4)
            .and_then(|name| rules.warhead(name))
        else {
            return false;
        };
        if damage == 0 {
            return false;
        }
        let transmogrify = object
            .techno_combat()
            .tiberium()
            .tiberium_transmogrify(rules.general.tiberium_transmogrify);
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            self.resolved_terrain.as_ref(),
        );
        let warhead_ref = self.interner.intern(&warhead.id);
        let receiver = EntityDamageEvent::direct_receiver(
            id,
            damage,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead_ref,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        self.commit_direct_damage_receiver(rules, registry, receiver, effects);
        let killed = self
            .substrate
            .entities
            .get(id)
            .is_none_or(|entity| !entity.lifecycle.object_alive());

        if killed && let Some(visceroid) = rules.general.small_visceroid.as_deref() {
            self.ares_spawn_visceroid(
                coord,
                visceroid,
                transmogrify,
                false,
                rules,
                registry,
                effects,
            );
        }
        killed
    }

    pub(crate) fn ares_spawn_visceroid(
        &mut self,
        coord: DriveCoord,
        visceroid: &str,
        chance: i32,
        ignore_map_flag: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !ignore_map_flag && !self.session.tiberium_death_to_visceroid() {
            return false;
        }
        let roll = self.scenario_rng.next_range_i32_inclusive(0, 99);
        let (Ok(rx), Ok(ry)) = (u16::try_from(coord.x / 256), u16::try_from(coord.y / 256)) else {
            return false;
        };
        let unit_in_cell = self.substrate.raw_cell_occupation.ground_bits(rx, ry)
            & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
            != 0;
        if unit_in_cell || roll >= chance {
            return false;
        }
        let Some(owner) = rules.country_index_of_name("Neutral").and_then(|country| {
            house_by_country_index(&self.interner, &self.houses, country, rules)
        }) else {
            return false;
        };
        let level =
            u8::try_from(coord.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS).unwrap_or(0);
        let Some(created) = self
            .construct_object_limbo_at_height(visceroid, owner, rx, ry, 0, level, rules, effects)
        else {
            return false;
        };
        let placed = self.with_object_placement_scope(|sim| {
            sim.reveal_constructed_object_at_coord_with_overlay_context(
                created,
                coord,
                0,
                PlacementEvidence::FootEntryAdmitted,
                rules,
                registry,
                effects,
            )
            .is_some()
        });
        if !placed {
            self.discard_constructed_limbo(created, rules, effects);
        }
        true
    }
}

pub(crate) fn ares_foot_tiberium_heal(
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    if !rules.ares_tiberium_globals().heal_enabled()
        || !at_tiberium_height(&*entities, resolved_terrain, id, rules)
    {
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    if !entity.lifecycle.object_alive() {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !Simulation::tiberium_heals(entity, object) {
        return;
    }
    let (health, strength) = (entity.health.current(), object.strength);
    if health <= 0 || health >= strength {
        return;
    }
    let land_is_tiberium = resolved_terrain.is_some_and(|terrain| {
        terrain
            .cell(entity.position.rx(), entity.position.ry())
            .is_some_and(|cell| cell.land_type == LandType::Tiberium.as_index())
    });
    if !land_is_tiberium {
        return;
    }
    let category = entity.category();
    let mut delay = rules.general.tiberium_heal_minutes;
    let mut step = repair_step(category, rules);
    if let Some(tiberium) = tiberium_under(&*entities, overlays, id, rules) {
        delay = tiberium.ares().heal_delay(delay);
        step = tiberium.ares().heal_step(heal_step_kind(category), step);
    }
    let interval = crate::rules::ruleset::native_minutes_to_frames(delay);
    let frame = binary_frame as i32;
    if interval == 0 || frame.wrapping_rem(interval) != 0 {
        return;
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.health.heal(step);
        if entity.health.current() > strength {
            entity.health.set(strength);
        }
    }
}

impl Simulation {

    fn tiberium_heals(entity: &crate::sim::game_entity::GameEntity, object: &ObjectType) -> bool {
        object.tiberium_heal
            || crate::sim::combat::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                Ability::TiberiumHeal,
            )
    }
}

fn coords_cell(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<(i32, i32)> {
    let entity = entities.get(id)?;
    let coord = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    Some((coord.x / 256, coord.y / 256))
}

impl Simulation {

    pub(crate) fn ares_spill_tiberium(&mut self, id: u64, rules: &RuleSet) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        if !object.techno_combat().tiberium().tiberium_spill() {
            return;
        }
        let stored = stored_bales(entity).count() as i32;
        if entity.category() == EntityCategory::Structure
            || stored <= 0
            || self.session.harvester_immune()
        {
            return;
        }
        let storage = object.storage;
        let max = storage.min(9);
        let value = if storage > 0 {
            X87::ftol_i32_low_masked(X87::mul(
                X87::div(X87::load_i32(stored), X87::load_i32(storage)),
                X87::load_i32(max),
            ))
        } else {
            max / 2
        };
        let Some(center) =
            coords_cell(&self.substrate.entities, self.resolved_terrain.as_ref(), id)
        else {
            return;
        };
        if !ares_tiberium_batch_ready(self.resolved_terrain.as_ref(), self.overlay_grid.as_ref()) {
            return;
        }
        let mut placed = Vec::new();
        let result = self.ares_spill_tiberium_cells(center, value, rules, &mut placed);
        finish_ares_tiberium_batch(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            rules,
            &placed,
            result,
        );
    }

    fn ares_spill_tiberium_cells(
        &mut self,
        center: (i32, i32),
        mut value: i32,
        rules: &RuleSet,
        placed: &mut Vec<(u16, u16)>,
    ) -> Result<(), RuntimeOverlayError> {
        for direction in [9, 2, 7, 1, 4, 3, 0, 5, 6] {
            let amount = self.scenario_rng.next_range_i32_inclusive(0, 2);
            placed.extend(
                crate::sim::tiberium::place_tiberium(
                    self,
                    rules,
                    rules.overlay_registry(),
                    neighbour_cell(center, direction),
                    TiberiumTypeId(0),
                    amount as u8,
                )?
                .map(|placement| placement.cell()),
            );
            value -= amount;
            if value <= 0 {
                break;
            }
        }
        Ok(())
    }
}

pub(crate) fn ares_leaves_tiberium_remains(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| {
            let default = object.tiberium_heal && rules.ares_tiberium_globals().heal_enabled();
            object.techno_combat().tiberium().tiberium_remains(default)
        })
}

impl Simulation {

    pub(crate) fn ares_tiberium_remains(&mut self, id: u64, rules: &RuleSet) {
        let Some(center) =
            coords_cell(&self.substrate.entities, self.resolved_terrain.as_ref(), id)
        else {
            return;
        };
        if !ares_tiberium_batch_ready(self.resolved_terrain.as_ref(), self.overlay_grid.as_ref()) {
            return;
        }
        let mut placed = Vec::new();
        let result = self.ares_tiberium_remains_cells(center, rules, &mut placed);
        finish_ares_tiberium_batch(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            rules,
            &placed,
            result,
        );
    }

    fn ares_tiberium_remains_cells(
        &mut self,
        center: (i32, i32),
        rules: &RuleSet,
        placed: &mut Vec<(u16, u16)>,
    ) -> Result<(), RuntimeOverlayError> {
        for direction in (0..10).step_by(2) {
            let amount = self.scenario_rng.next_range_i32_inclusive(0, 2);
            placed.extend(
                crate::sim::tiberium::place_tiberium(
                    self,
                    rules,
                    rules.overlay_registry(),
                    neighbour_cell(center, direction),
                    TiberiumTypeId(0),
                    amount as u8,
                )?
                .map(|placement| placement.cell()),
            );
        }
        Ok(())
    }
}

pub(crate) fn ares_tiberium_batch_ready(
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
) -> bool {
    terrain.is_some() && overlays.is_some()
}

pub(crate) fn finish_ares_tiberium_batch(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    placed: &[(u16, u16)],
    result: Result<(), RuntimeOverlayError>,
) {
    publish_tiberium_cells(
        playfield_bounds,
        entities,
        interner,
        object_placement_scope_depth,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *structure_navigation_cells,
        &mut *resolved_terrain,
        bridge_state,
        &mut *overlay_grid,
        &mut *dirty_cells,
        rules,
        rules.overlay_registry(),
        placed,
    );
    if let Err(error) = result {
        log::error!("Ares tiberium placement stopped: {error}");
    }
}

impl Simulation {

    pub(crate) fn ares_unit_tiberium_explosive(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !rules.combat_damage.tiberium_explosive || self.session.harvester_immune() {
            return;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let mut amounts = vec![0i32; rules.tiberium_types.len()];
        for bale in stored_bales(entity) {
            if let Some(amount) = amounts.get_mut(usize::from(bale.tiberium_type.0)) {
                *amount += 1;
            }
        }
        if amounts.iter().all(|&amount| amount <= 0) {
            return;
        }
        let damage = rules
            .tiberium_types
            .types()
            .iter()
            .zip(&amounts)
            .fold(0i32, |sum, (tiberium, &amount)| {
                sum.wrapping_add(amount.wrapping_mul(tiberium.power))
            });
        if damage <= 0 {
            return;
        }
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            self.resolved_terrain.as_ref(),
        );
        let globals = rules.ares_tiberium_globals();
        if let Some(warhead) = globals
            .explosive_warhead()
            .and_then(|name| rules.warhead(name))
        {
            let warhead_ref = self.interner.intern(&warhead.id);

            crate::sim::combat::world_receiver::apply_area_damage(
                self,
                rules,
                registry,
                crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
                damage,
                warhead,
                false,
                (id, None, warhead_ref),
                effects,
            );
        }
        if let Some(anim) = globals.explosive_anim() {
            spawn_named_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anim,
                crate::sim::anim_class::AnimWorldCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                },
                0,
                0x2600,
                -15,
            );
        }
    }
}

impl Simulation {

    pub(crate) fn ares_area_damage_chain_reaction(
        &mut self,
        impact: (u16, u16),
        offset: (i16, i16),
        warhead: &crate::rules::warhead_type::WarheadType,
        affects_tiberium: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !affects_tiberium || !warhead.tiberium {
            return;
        }
        let requested = (
            (impact.0 as i16).wrapping_add(offset.0),
            (impact.1 as i16).wrapping_add(offset.1),
        );
        let cell = match self.resolved_terrain.as_ref() {
            Some(terrain) => {
                let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                match cells.lookup(requested) {
                    real @ crate::map::cell_index::NativeCellIdentity::Real(_) => {
                        let coord = cells.coord(real);
                        (coord.0 as u16, coord.1 as u16)
                    }
                    crate::map::cell_index::NativeCellIdentity::Dummy => return,
                }
            }
            None => (requested.0 as u16, requested.1 as u16),
        };
        self.ares_cell_chain_react(cell, rules, registry, effects);
    }
}

fn cell_get_coords(terrain: Option<&ResolvedTerrainGrid>, cell: (u16, u16)) -> DriveCoord {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    crate::sim::movement::navcom::target_cell_coord(cell.0, cell.1, cells.as_ref())
}

pub(crate) fn overlay_chain_reacts(
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    cell: (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    overlays
        .zip(registry)
        .and_then(|(grid, registry)| {
            grid.cell(cell.0, cell.1)
                .overlay_id
                .and_then(|id| registry.flags(id))
        })
        .is_some_and(|flags| flags.chain_reaction)
}

impl Simulation {

    pub(crate) fn ares_cell_chain_react(
        &mut self,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(registry) = registry else {
            return;
        };
        if !overlay_chain_reacts(self.overlay_grid.as_ref(), cell, Some(registry)) {
            return;
        }
        let Some(view) = self
            .overlay_grid
            .as_ref()
            .and_then(|grid| ares_cell_view(grid, registry, rules, cell))
        else {
            return;
        };
        let density = view.overlay_data;
        let Some(tiberium) = rules.tiberium_types.get(view.tiberium_type) else {
            return;
        };
        if density < 2
            || self.scenario_rng.next_range_i32_inclusive(0, 99) >= 5 * i32::from(density)
        {
            return;
        }
        let was_full_grown = density >= 11;
        let delta = density / 2;
        let damage = tiberium.power.wrapping_mul(i32::from(delta));
        if let Some(grid) = self.overlay_grid.as_mut() {
            grid.set_overlay_data(cell.0, cell.1, density - delta);
        }
        self.dirty_cells.mark_tactical_once(cell);

        let coord = cell_get_coords(self.resolved_terrain.as_ref(), cell);
        let impact = crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z);
        let anim_coord = crate::sim::anim_class::AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        };
        let c4 = Some(rules.bridge_warheads.c4_name.as_str());
        if let Some(warhead) = tiberium
            .ares()
            .explosion_warhead(c4)
            .and_then(|name| rules.warhead(name))
        {
            let land = crate::sim::combat::detonation_anim::land_at(
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                impact,
            );
            if let Some(anim) = crate::sim::combat::detonation_anim::select(
                &mut self.interner,
                &mut self.scenario_rng,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                &self.lightning_storm,
                rules,
                warhead,
                damage.wrapping_mul(4),
                land,
                impact,
                false,
            ) {
                spawn_named_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    anim,
                    anim_coord,
                    0,
                    0x600,
                    0,
                );
            }
            let warhead_ref = self.interner.intern(&warhead.id);
            crate::sim::combat::world_receiver::apply_area_damage(
                self,
                rules,
                Some(registry),
                impact,
                damage,
                warhead,
                false,
                (RAD_NO_ATTACKER, None, warhead_ref),
                effects,
            );
        }

        if rules.art().anim_runtime_config("INVISO").is_some() {
            let center = (i32::from(cell.0), i32::from(cell.1));
            for direction in 0..8 {
                let neighbour = neighbour_cell(center, direction);
                let dense = self.overlay_grid.as_ref().is_some_and(|grid| {
                    ares_cell_view(grid, registry, rules, neighbour)
                        .is_some_and(|view| view.overlay_data > 2)
                });
                if !dense || self.scenario_rng.next_range_i32_inclusive(0, 99) >= 80 {
                    continue;
                }
                let delay = self.scenario_rng.next_range_i32_inclusive(15, 120) as u16;
                let at = cell_get_coords(self.resolved_terrain.as_ref(), neighbour);
                spawn_named_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    "INVISO",
                    crate::sim::anim_class::AnimWorldCoord {
                        x: at.x,
                        y: at.y,
                        z: at.z,
                    },
                    delay,
                    0x600,
                    0,
                );
            }
        }

        if was_full_grown
            && let Some(grid) = self.overlay_grid.as_ref()
            && let Err(error) = self.ore_growth_state.add_native_growth_queue_cell(
                grid,
                registry,
                &rules.tiberium_types,
                self.resolved_terrain.as_ref(),
                self.ore_growth_config.grows(),
                view.tiberium_type,
                cell.0,
                cell.1,
                self.session.binary_frame(),
                &mut self.scenario_rng,
            )
        {
            log::error!("Ares chain reaction growth queue refused: {error}");
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_tiberium_tests.rs"]
mod tests;
