use super::display_layers::DisplayLayer;
use super::{Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::{RuleSet, SpotlightRules};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::LogicVector;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::conceal_spotlight_logic;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::register_spotlight_logic;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::world_spawn::entity_object_type;
use crate::util::native_x87::{
    MaskedX87Chop53 as M, MaskedX87Ordering, MaskedX87Value, NativeF32Bits, NativeF64Bits,
    X87Chop53 as X, X87Value,
};
use crate::util::retail_trig::TrigTable;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Spotlight {
    stable_id: u64,
    native_id: i32,
    coord: [i32; 3],
    pivot: [i32; 3],
    endpoint: [i32; 3],
    angle: NativeF64Bits,
    rate: NativeF64Bits,
    increasing: bool,
    mode: i32,
    target: Option<u64>,
    parent: Option<u64>,
    alive: bool,
    #[serde(skip)]
    in_logic_vector: bool,
}
impl Spotlight {
    pub(crate) fn stable_id(&self) -> u64 {
        self.stable_id
    }
    pub(super) fn in_logic_vector(&self) -> bool {
        self.in_logic_vector
    }

    pub(super) fn mark_logic_membership(&mut self, member: bool) {
        self.in_logic_vector = member;
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct SpotlightStore {
    objects: BTreeMap<u64, Spotlight>,
    order: Vec<u64>,
}
impl SpotlightStore {
    pub(super) fn get(&self, id: u64) -> Option<&Spotlight> {
        self.objects.get(&id)
    }
    pub(super) fn get_mut(&mut self, id: u64) -> Option<&mut Spotlight> {
        self.objects.get_mut(&id)
    }
    pub(super) fn contains_key(&self, id: u64) -> bool {
        self.objects.contains_key(&id)
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&u64, &Spotlight)> {
        self.objects.iter()
    }
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut Spotlight> {
        self.objects.values_mut()
    }
    pub(super) fn hash_state(&self, h: &mut impl Hasher) {
        if !self.order.is_empty() {
            b"building-light-objects-v1".hash(h);
            self.order.hash(h);

            for id in &self.order {
                let mut light = self.objects[id];
                light.in_logic_vector = false;
                light.hash(h);
            }
        }
    }
}

fn d(value: NativeF64Bits) -> X87Value {
    X::load_f64(value).expect("spotlight geometry doubles are finite constants or table angles")
}
fn save(value: X87Value) -> NativeF64Bits {
    X::store_f64(value).expect("a spotlight geometry angle is a bounded table or facing product")
}

fn state(value: NativeF64Bits) -> MaskedX87Value {
    M::load_f64(value)
}
fn save_state(value: MaskedX87Value) -> NativeF64Bits {
    M::store_f64_masked_chop(value)
}
fn integer(value: X87Value) -> i32 {
    X::ftol_i32_low_masked(value)
}
fn raw(entity: &crate::sim::game_entity::GameEntity) -> [i32; 3] {
    let c = ground_pose::position_world_coord(&entity.position);
    [c.x, c.y, c.z]
}
fn coords(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> [i32; 3] {
    let c = ground_pose::object_get_coords(entity, terrain);
    [c.x, c.y, c.z]
}

fn initial_endpoint(parent: [i32; 3], facing: u16, radius: i32) -> [i32; 3] {

    endpoint_for_facing(
        parent,
        facing,
        radius,
        NativeF64Bits::from_bits(0xbf19222d989f5e57),
    )
}
fn endpoint_for_facing(
    parent: [i32; 3],
    facing: u16,
    radius: i32,
    scale: NativeF64Bits,
) -> [i32; 3] {
    let a = save(X::mul(
        X::load_i32(i32::from(facing as i16) - 0x3fff),
        d(scale),
    ));
    let t = TrigTable::embedded();
    [
        integer(X::add(
            X::load_i32(parent[0]),
            X::mul(t.cos_from_table(d(a)), X::load_i32(radius)),
        )),
        integer(X::sub(
            X::load_i32(parent[1]),
            X::mul(t.sin_from_table(d(a)), X::load_i32(radius)),
        )),
        parent[2],
    ]
}
fn rotate(endpoint: [i32; 3], pivot: [i32; 3], angle: NativeF64Bits) -> Option<[i32; 3]> {
    use crate::util::native_affine as a;

    let angle = M::load_f32(M::store_f32_masked_chop(state(angle)));
    let t = TrigTable::embedded();
    let sin = a::store(t.sin_from_table(angle))?;
    let cos = a::store(t.cos_from_table(angle))?;
    let m = a::rotate_z(glam::Mat4::IDENTITY, sin, cos);
    let mut point = [0.0; 3];
    for i in 0..3 {
        point[i] = a::store(X::load_i32(endpoint[i].wrapping_sub(pivot[i])))?;
    }
    let p = a::transform_point(m, glam::Vec3::from_array(point))?.to_array();
    let mut result = [0; 3];
    for i in 0..3 {
        result[i] = integer(X::add(X::load_i32(pivot[i]), a::load(p[i])?));
    }
    Some(result)
}

fn advance_angle(light: &mut Spotlight, rules: SpotlightRules) {
    use MaskedX87Ordering::{Greater, Less, Unordered};
    let less = |lhs, rhs| matches!(M::compare(lhs, rhs), Less | Unordered);
    let angle = M::add(state(light.rate), state(light.angle));
    light.angle = save_state(angle);
    let rate = state(light.rate);
    let half = M::mul(
        state(rules.angle),
        state(NativeF64Bits::from_bits(0x3fe0000000000000)),
    );
    if light.increasing {

        if M::compare(angle, half) == Greater {
            let lowered = M::sub(rate, state(rules.acceleration));
            light.rate = save_state(lowered);

            if less(lowered, M::load_i32(0)) {
                light.rate = NativeF64Bits::from_bits(0);
                light.increasing = false;
            }

        } else if less(rate, state(rules.speed)) {
            light.rate = save_state(M::add(state(rules.acceleration), rate));
        }

    } else if less(angle, M::neg(half)) {
        let raised = M::add(state(rules.acceleration), rate);
        light.rate = save_state(raised);

        if M::compare(raised, M::load_i32(0)) == Greater {
            light.rate = NativeF64Bits::from_bits(0);
            light.increasing = true;
        }

    } else if less(M::neg(state(rules.speed)), rate) {
        light.rate = save_state(M::sub(rate, state(rules.acceleration)));
    }
}

fn bucket(parent: [i32; 3], light: [i32; 3], rules: SpotlightRules) -> i32 {
    let dist = crate::util::native_x87::distance_3d_leptons(parent, light);
    if dist < rules.location_radius {
        return 0;
    }

    dist.wrapping_sub(rules.location_radius)
        .checked_div(rules.movement_radius.wrapping_sub(rules.location_radius) / 10)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy)]
pub struct BuildingSpotlight {
    pub coord: [i32; 3],
    pub glow_stage: u8,
    pub glow_flags: u32,
    pub beam_origin: [i32; 3],
    pub beam_edges: Option<[[i32; 3]; 2]>,
    pub beam_z_adjust: [i32; 2],
    pub beam_amount: i32,
}

impl Simulation {

    pub fn building_spotlight(
        &self,
        id: u64,
        viewer: Option<crate::sim::intern::InternedId>,
        rules: &RuleSet,
    ) -> Option<BuildingSpotlight> {
        building_spotlight(
            &self.substrate.entities,
            &self.substrate.spotlights,
            &self.interner,
            &self.fog,
            self.resolved_terrain.as_ref(),
            &self.power_states,
            self.session.binary_frame(),
            id,
            viewer,
            rules,
        )
    }
}

pub fn building_spotlight(
    entities: &EntityStore,
    spotlights: &crate::sim::world::SpotlightStore,
    interner: &StringInterner,
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    viewer: Option<crate::sim::intern::InternedId>,
    rules: &RuleSet,
) -> Option<BuildingSpotlight> {
    let light = spotlights.get(id)?;
    let parent = light.parent.and_then(|p| entities.get(p))?;
    if !light.alive
        || light.mode == 0
        || !parent.lifecycle.object_alive()
        || (parent.category() != EntityCategory::Structure && !rules.ares())
        || (parent.category() == EntityCategory::Structure
            && building_operational_state(
                entities,
                interner,
                power_states,
                binary_frame,
                parent.stable_id(),
                rules,
            ) != Some(true))
        || viewer.is_some_and(|viewer| fog.is_object_fogged(viewer, parent.stable_id()))
    {
        return None;
    }
    if rules.ares()
        && (parent.cloak().is_some_and(|cloak| cloak.state() >= 2)
            || parent.deactivated.is_offline()
            || parent.is_warped_out()
            || crate::sim::movement::air_movement::current_fly_height(parent, terrain) < -10)
    {

        return None;
    }
    let (start_height, middle_height, edge_height, glow_flags) = (430, 400, 250, 0);

    let (start_height, middle_height, edge_height, glow_flags) = if rules.ares() {
        entity_object_type(interner, parent, rules).map_or(
            (start_height, middle_height, edge_height, glow_flags),
            |object| {
                let options = object.spotlight_rules();
                let height = options.start_height();
                (
                    height.max(0),
                    height.wrapping_sub(30).max(400),
                    height.wrapping_sub(180).max(250),
                    options.glow_flags(),
                )
            },
        )
    } else {
        (start_height, middle_height, edge_height, glow_flags)
    };
    let p = coords(parent, terrain);
    let coord = light.coord;
    let params = rules.general.spotlight;
    let distance = crate::util::native_x87::distance_3d_leptons(p, coord);
    let b = bucket(p, coord, params);
    let stage = if light.mode == 3 && distance > params.location_radius {
        80_i32.wrapping_add(b).clamp(0, 89)
    } else {
        80
    };
    let width = params.radius.wrapping_add(integer(X::mul(
        X::load_i32(b),
        d(NativeF64Bits::from_bits(0x4017e4b17e4b17e4)),
    )));
    let beam_edges = if distance >= width && distance > 0 && width >= 0 {
        let ratio = X::div(X::load_i32(width), X::load_i32(distance)).unwrap();
        let angle = save(
            crate::util::retail_trig::AcosTable::retail()
                .asin_lookup(ratio)
                .1,
        );
        Some([
            rotate(coord, p, angle)?,
            rotate(coord, p, save(X::neg(d(angle))))?,
        ])
    } else {
        None
    };
    Some(BuildingSpotlight {
        coord,
        glow_stage: stage as u8,
        glow_flags,
        beam_origin: [p[0], p[1], p[2].wrapping_add(start_height)],
        beam_edges,
        beam_z_adjust: [
            crate::util::native_x87::adjust_for_z_standard(p[2].wrapping_add(middle_height))
                .wrapping_neg(),
            crate::util::native_x87::adjust_for_z_standard(coord[2].wrapping_add(edge_height))
                .wrapping_neg(),
        ],
        beam_amount: 75_i32.wrapping_sub(6_i32.wrapping_mul(b)),
    })
}

impl Simulation {

    pub fn spotlight_ids(&self) -> impl Iterator<Item = u64> + '_ {
        spotlight_ids(&self.substrate.spotlights)
    }
}

pub fn spotlight_ids(
    spotlights: &crate::sim::world::spotlight::SpotlightStore,
) -> impl Iterator<Item = u64> + '_ {
    spotlights.iter().map(|(&id, _)| id)
}

pub(super) fn spotlight_alive(
    spotlights: &crate::sim::world::spotlight::SpotlightStore,
    id: u64,
) -> Option<bool> {
    spotlights.get(id).map(|l| l.alive)
}

pub(super) fn finish_spotlight_retirement(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    id: u64,
) {
    conceal_spotlight_logic(
        substrate,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        id,
    );
    if let Some(light) = substrate.spotlights.get_mut(id) {
        light.alive = false;
    }
}

pub(crate) fn validate_restored_spotlights(
    logic: &LogicVector,
    entities: &EntityStore,
    spotlights: &crate::sim::world::spotlight::SpotlightStore,
) -> Result<(), (u64, &'static str)> {
    let mut order = std::collections::BTreeSet::new();
    for &id in &spotlights.order {
        if !order.insert(id) || !spotlights.contains_key(id) {
            return Err((id, "invalid construction vector"));
        }
    }
    for (&id, l) in spotlights.iter() {
        if !order.contains(&id) {
            return Err((id, "missing construction vector member"));
        }
        if l.parent.is_some_and(|p| !entities.contains(p))
            || l.target.is_some_and(|p| !entities.contains(p))
        {
            return Err((id, "unmatched parent or target pointer"));
        }
        if !l.alive && logic.as_slice().contains(&id) {
            return Err((id, "retired spotlight remains in Logic"));
        }
    }
    for entity in entities.values() {
        if entity
            .building
            .building_light
            .light()
            .is_some_and(|id| !spotlights.contains_key(id))
        {
            return Err((entity.stable_id(), "unmatched owned spotlight pointer"));
        }
    }
    Ok(())
}

impl Simulation {

    pub(crate) fn construct_spotlight(&mut self, parent_id: u64, rules: &RuleSet) {
        construct_spotlight(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            *self.object_placement_scope_depth,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            self.smudge_grid.as_ref(),
            self.session.binary_frame(),
            parent_id,
            rules,
        )
    }
}

pub(crate) fn construct_spotlight(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    object_placement_scope_depth: u32,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    binary_frame: u32,
    parent_id: u64,
    rules: &RuleSet,
) {
    let Some(parent) = substrate.entities.get(parent_id).filter(|e| {
        (e.category() == EntityCategory::Structure || (rules.ares() && e.category().is_foot()))
            && entity_object_type(interner, e, rules)
                .map_or(e.building.building_light.spotlight_capable(), |o| {
                    o.has_spotlight
                })
            && e.building.building_light.light().is_none()
    }) else {
        return;
    };
    let p = raw(parent);
    let facing = parent.body_facing_current(binary_frame);
    let params = rules.general.spotlight;
    let coord = initial_endpoint(p, facing, params.location_radius);

    if !object_placement_scope_active(object_placement_scope_depth) {
        if let Some(terrain) = resolved_terrain {
            crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                .lookup_world(coord[0], coord[1]);
        } else {
            effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy)
                .stamp_coord(coord[0] / 256, coord[1] / 256);
        }
    }
    let pivot = initial_endpoint(p, facing, params.movement_radius.wrapping_neg());
    let id = substrate.allocate_stable_id();
    let native_id = next_native_runtime_id(native_unique_ids_slot);
    let light = Spotlight {
        stable_id: id,
        native_id,
        coord,
        pivot,
        endpoint: coord,
        angle: NativeF64Bits::from_bits(0),
        rate: NativeF64Bits::from_bits(0),
        increasing: substrate.spotlights.order.len() % 2 != 0,
        mode: 1,
        target: None,
        parent: Some(parent_id),
        alive: true,
        in_logic_vector: false,
    };
    substrate.spotlights.objects.insert(id, light);
    substrate.spotlights.order.push(id);
    let parent = substrate.entities.get_mut(parent_id).unwrap();
    let note = parent.note_names();
    parent.building.building_light.attach(id, note);

    crate::sim::world::Simulation::submit_object_display(&mut *substrate, id, DisplayLayer::AIR);

    register_spotlight_logic(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        id,
    );
}

impl Simulation {

    pub(super) fn uninit_spotlight_for_parent_limbo(
        &mut self,
        parent: u64,
        context: UninitContext<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(parent) else {
            return;
        };
        match entity.building.building_light.light() {
            Some(id)
                if entity.category() == EntityCategory::Structure && !context.rules().ares() =>
            {
                self.uninit_with_context(id, context)
            }
            Some(_) => self.destroy_spotlight_for_parent(parent, context),
            None => {}
        }
    }

    pub(crate) fn destroy_spotlight_for_parent(&mut self, parent: u64, context: UninitContext<'_>) {
        if let Some(id) = self
            .substrate
            .entities
            .get_mut_if(parent, |e| e.building.building_light.light().is_some())
            .and_then(|e| e.building.building_light.take())
        {
            self.destroy_spotlight(id, context);
        }
    }

    pub(super) fn destroy_spotlight(&mut self, id: u64, context: UninitContext<'_>) {
        let Some(parent) = self.substrate.spotlights.get(id).map(|s| s.parent) else {
            return;
        };
        self.notify_pointer_expired(id, context);
        conceal_spotlight_logic(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.projectiles,
            &mut self.waves,
            self.smudge_grid.as_ref(),
            id,
        );
        self.substrate.spotlights.objects.remove(&id);
        self.substrate.spotlights.order.retain(|&p| p != id);
        self.substrate
            .pending_delete
            .remove(super::substrate::DeferredDeleteTicket::Object(id));

        if let Some(parent) = parent.and_then(|p| self.substrate.entities.get_mut(p)) {
            if parent.building.building_light.light() == Some(id) {
                parent.building.building_light.take();
            }
        }
    }
}

fn spotlight_candidates(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    coord: [i32; 3],
    owner: crate::sim::intern::InternedId,
) -> Vec<u64> {
    let cell = [
        crate::util::lepton::lepton_to_cell_packed(coord[0]),
        crate::util::lepton::lepton_to_cell_packed(coord[1]),
    ];
    let mut result = Vec::new();
    for dx in -1_i16..=1 {
        for dy in -1_i16..=1 {
            let requested = (cell[0].wrapping_add(dx), cell[1].wrapping_add(dy));
            let actual = if let Some(terrain) = resolved_terrain {
                let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                let identity = query.lookup(requested);
                if identity == crate::map::cell_index::NativeCellIdentity::Dummy {
                    continue;
                }
                query.coord(identity)
            } else {
                effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy)
                    .stamp_coord(i32::from(requested.0), i32::from(requested.1));
                requested
            };
            let xy = (actual.0 as u16, actual.1 as u16);
            let mut current = occupancy
                .get(xy.0, xy.1)
                .and_then(|l| l.first_on_layer(MovementLayer::Ground));
            while let Some(id) = current {
                if let Some(e) = entities.get(id)
                    && matches!(
                        e.category(),
                        EntityCategory::Unit | EntityCategory::Infantry
                    )
                    && !crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(alliances),
                        interner,
                        owner,
                        e.owner(),
                    )
                {
                    result.push(id);
                }
                current = occupancy
                    .get(xy.0, xy.1)
                    .and_then(|l| l.next_on_layer(MovementLayer::Ground, id));
            }
        }
    }
    result
}

pub(crate) fn spotlight_object_coord(
    spotlights: &crate::sim::world::spotlight::SpotlightStore,
    id: u64,
) -> Option<[i32; 3]> {
    spotlights.get(id).map(|l| l.coord)
}

pub(crate) fn set_spotlight_behavior(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spotlights: &mut crate::sim::world::SpotlightStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    id: u64,
    mode: i32,
) {
    let Some(light) = spotlights.get_mut(id) else {
        return;
    };
    light.angle = NativeF64Bits::from_bits(0);
    light.mode = mode;
    if mode != 3 {
        return;
    }
    let coord = light.coord;
    let parent = light.parent;
    let Some(owner) = parent.and_then(|p| entities.get(p)).map(|e| e.owner()) else {
        return;
    };
    let mut best = 9_999_999;
    let mut target = None;
    for id in spotlight_candidates(
        occupancy,
        entities,
        interner,
        alliances,
        terrain,
        shared_cell_dummy,
        coord,
        owner,
    ) {
        let dist = crate::util::native_x87::distance_3d_leptons(
            coord,
            coords(entities.get(id).unwrap(), terrain),
        );
        if dist < best {
            best = dist;
            target = Some(id);
        }
    }
    if target.is_some() {
        spotlights.get_mut(id).unwrap().target = target;
    }
}

impl Simulation {

    pub(super) fn visit_spotlight(
        &mut self,
        id: u64,
        rules: &RuleSet,
        mut context: UninitContext<'_>,
    ) {

        let Some(mut light) = self.substrate.spotlights.get(id).copied() else {
            return;
        };
        let Some(parent) = light
            .parent
            .and_then(|p| self.substrate.entities.get(p))
            .filter(|p| p.lifecycle.object_alive())
        else {
            self.uninit_with_context(id, context);
            return;
        };
        let parent_id = parent.stable_id();
        let parent_raw = raw(parent);
        let parent_coord = coords(parent, self.resolved_terrain.as_ref());
        let owner = parent.owner();
        let params = rules.general.spotlight;
        let mut lost_target = false;
        match light.mode {
            1 => {
                let params = if rules.ares() && parent.category().is_foot() {

                    if let Some(object) = entity_object_type(&self.interner, parent, rules) {
                        let options = object.spotlight_rules();
                        let frame = self.session.binary_frame();
                        let facing = if options.follows_secondary() {
                            parent
                                .barrel_facing
                                .as_ref()
                                .map_or(0, |facing| facing.current(frame))
                        } else {
                            parent.body_facing_current(frame)
                        };
                        let endpoint = endpoint_for_facing(
                            parent_raw,
                            facing,
                            options.distance(),
                            NativeF64Bits::from_bits(0xbf1922147658a371),
                        );
                        light.endpoint = endpoint;
                        light.pivot = endpoint;
                    }
                    SpotlightRules {
                        angle: NativeF64Bits::POSITIVE_ZERO,
                        ..params
                    }
                } else {
                    params
                };
                advance_angle(&mut light, params);
                let Some(coord) = rotate(light.endpoint, light.pivot, light.angle) else {
                    return;
                };
                light.coord = coord;
            }
            2 => {

                let angle = M::add(
                    M::mul(state(params.speed), M::load_i32(4)),
                    state(light.angle),
                );
                let tau = state(NativeF64Bits::from_bits(0x401921fb54442d18));
                light.angle = save_state(if M::compare(angle, tau) == MaskedX87Ordering::Greater {
                    M::sub(angle, tau)
                } else {
                    angle
                });
                let Some(coord) = rotate(light.endpoint, parent_raw, light.angle) else {
                    return;
                };
                light.coord = coord;
            }
            3 => {
                if let Some(target) = light
                    .target
                    .and_then(|t| self.substrate.entities.get(t))
                    .filter(|t| t.lifecycle.object_alive())
                    .filter(|t| {
                        crate::util::native_x87::distance_3d_leptons(
                            parent_coord,
                            coords(t, self.resolved_terrain.as_ref()),
                        ) < params.movement_radius
                    })
                {
                    light.coord = crate::util::native_coord::interpolate(
                        light.coord,
                        raw(target),
                        X::load_f32(NativeF32Bits::from_bits(0x3e800000)).unwrap(),
                    );
                } else {

                    lost_target = true;
                }
            }
            _ => {}
        }
        let scan = (light.mode == 1 || lost_target)
            && object_has_trigger_tag(&self.trigger_runtime, parent_id)
            && (building_operational_state(
                &self.substrate.entities,
                &self.interner,
                &self.power_states,
                self.session.binary_frame(),
                parent_id,
                rules,
            ) == Some(true)
                || (rules.ares() && parent.category().is_foot()));
        let coord = light.coord;
        self.substrate.spotlights.objects.insert(id, light);
        if lost_target {

            set_spotlight_behavior(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.spotlights,
                &self.interner,
                &self.house_alliances,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                id,
                1,
            );
        }
        if scan {
            let b = bucket(parent_coord, coord, params);
            let threshold = params.radius.wrapping_add(30).wrapping_add(integer(X::mul(
                X::load_i32(b),
                d(NativeF64Bits::from_bits(0x4017e4b17e4b17e4)),
            )));
            let seen = spotlight_candidates(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                coord,
                owner,
            )
            .into_iter()
            .any(|candidate| {
                crate::util::native_x87::distance_3d_leptons(
                    coord,
                    coords(
                        self.substrate.entities.get(candidate).unwrap(),
                        self.resolved_terrain.as_ref(),
                    ),
                ) < threshold
            });
            if seen {
                self.dispatch_object_tag_event(
                    parent_id,
                    35,
                    Some(parent_id),
                    None,
                    context.reborrow(),
                );

                if rules.ares()
                    && self
                        .substrate
                        .entities
                        .get(parent_id)
                        .is_some_and(|parent| parent.lifecycle.object_alive())
                {
                    self.dispatch_object_tag_event(parent_id, 66, Some(parent_id), None, context);
                }
            }
        }
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(super) fn spotlights_pointer_expired(&mut self, id: u64, removed: bool, ares: bool) {

        let clear_parent = removed || !ares;
        for light in self.spotlights.values_mut() {
            if clear_parent && light.parent == Some(id) {
                light.parent = None;
            }
            if light.target == Some(id) {
                light.target = None;
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "spotlight_tests.rs"]
mod tests;
