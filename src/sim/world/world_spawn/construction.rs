use super::GeneratedTechnoInitError;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::animation::{Animation, SequenceKind};
use crate::sim::ares_veterancy::apply_ares_academy;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::{GameEntity, TechnoConstructorInit};
use crate::sim::houses::Houses;
use crate::sim::intern::{InternKey, InternedId, StringInterner};
use crate::sim::miner::{Miner, MinerConfig, miner_kind_for_object};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::MAX_SIGHT_RANGE;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::object_placement_scope_active;

pub(in crate::sim) struct TypeProjectionWrite(());

#[derive(Clone, Copy)]
pub(super) enum ComponentOrigin {
    Authored {
        sub_cell: u8,
        bridge_deck: Option<u8>,
    },
    Runtime,
}

pub fn entity_object_type<'r>(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &'r RuleSet,
) -> Option<&'r ObjectType> {
    interner.object_type_in_category(entity.type_ref(), entity.category().into(), rules)
}

pub(crate) fn is_evacuation_civilian(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.category() == EntityCategory::Infantry
            && !entity.is_nominal_survivor()
            && entity_object_type(interner, entity, rules).is_some_and(|object| object.civilian)
    })
}

pub(super) fn construct_runtime_techno<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    type_id: impl Into<InternKey<'k>>,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    init: TechnoConstructorInit,
) -> Result<Option<GameEntity>, GeneratedTechnoInitError> {
    let type_id = type_id.into();
    let Some(obj) = interner.key_object_type(type_id, rules) else {
        return Ok(None);
    };
    let owner = interner.intern_key(owner.into());
    let type_id = interner.intern_key(type_id);
    construct_resolved_runtime_techno(
        substrate,
        interner,
        session,
        object_placement_scope_depth,
        rng,
        native_unique_ids_slot,
        houses,
        obj,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        init,
    )
}

pub(super) fn construct_resolved_runtime_techno(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    obj: &ObjectType,
    type_iid: InternedId,
    owner_iid: InternedId,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    init: TechnoConstructorInit,
) -> Result<Option<GameEntity>, GeneratedTechnoInitError> {

    let health = Health::new(obj.strength);
    let category = EntityCategory::from(obj.category);
    let uses_voxel = GameEntity::object_uses_voxel(interner.resolve(type_iid), obj, rules);
    let sight_range = (obj.sight.max(0) as u16).min(MAX_SIGHT_RANGE);
    let stable_id = substrate.allocate_stable_id();
    let techno_ctor_random_word = super::resolve_techno_constructor_word(&mut *rng, init, None)?;
    let native_unique_id = next_native_runtime_id(native_unique_ids_slot);

    let mut ge = GameEntity::new_at_frame_from_constructor_word(
        stable_id,
        native_unique_id,
        rx,
        ry,
        z,
        facing,
        owner_iid,
        health,
        type_iid,
        category,
        0,
        sight_range,
        uses_voxel,
        session.binary_frame(),
        techno_ctor_random_word,
    );

    Simulation::install_techno_components(
        &mut *interner,
        session,
        houses,
        &mut ge,
        Some(obj),
        rules,
        ComponentOrigin::Runtime,
    );

    if rules.ares() {
        apply_ares_academy(
            &substrate.entities,
            &*interner,
            object_placement_scope_depth,
            houses,
            &mut ge,
            obj,
            rules,
        );
    }

    if rules.ares()
        && object_placement_scope_active(object_placement_scope_depth)
        && session.binary_frame() != 0
    {
        ge.seldom.ares.ares_initial_payload.mark_created();
    }
    Ok(Some(ge))
}

impl Simulation {
    pub(super) fn install_techno_components(
        interner: &mut StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        ge: &mut GameEntity,
        obj: Option<&ObjectType>,
        rules: &RuleSet,
        origin: ComponentOrigin,
    ) {
        let category = ge.category();
        let initial = ge.body_facing.destination();
        let uses_voxel = ge.is_voxel();

        #[cfg(feature = "phobos")]
        if let Some(obj) = obj {
            let invulnerability = ge.invulnerability.clone();
            crate::sim::attach_effect::attach_initial_effects(
                ge.phobos_attach_effects_mut(),
                category.into(),
                invulnerability.as_ref(),
                obj,
                rules,
                session.binary_frame(),
                None,
            );
        }

        let owner_is_playing = session.current_house() == Some(ge.owner());
        ge.seldom.discovery.classify_owner(owner_is_playing);

        if rules.ares() {
            ge.initialize_factory_country(houses.get(&ge.owner()).and_then(|house| {
                crate::sim::factory_owners::parent_or_self_country(
                    rules,
                    interner.resolve(house.house_type_id()),
                )
            }));
        }

        if category == EntityCategory::Structure
            && let Some(country) = houses.get(&ge.owner()).and_then(|house| house.country())
            && let Some(index) = rules.country_index(interner.resolve(country))
        {
            ge.initialize_building_loss_index(i32::from(index.0));
        }

        ge.refresh_type_projection(obj, rules);

        #[cfg(feature = "phobos")]
        if let Some(object) = obj
            && let Some(name) = object.shield_type()
            && let Some(ty) = rules.shield_type(name)
            && ty.strength() > 0
        {
            ge.seldom.shield = Some(crate::sim::shield::ShieldState::new(
                name.to_owned(),
                ty.initial_strength(),
                ty.strength(),
            ));
        }

        if let Some(obj) = obj {
            ge.set_body_facing_rot(obj.turret_rot);
        }
        if let Some(obj) = obj.filter(|obj| GameEntity::type_has_secondary_facing(obj, category)) {

            let rot = if rules.ares()
                && matches!(category, EntityCategory::Unit | EntityCategory::Aircraft)
            {
                obj.secondary_turn_rate()
            } else {
                obj.turret_rot
            };
            let mut secondary = crate::sim::movement::FacingClass::new(initial, rot);
            if category == EntityCategory::Aircraft {

                let frame = session.binary_frame();
                ge.body_facing.snap(initial, frame);
                secondary.snap(initial, frame);
            }
            ge.barrel_facing = Some(secondary);
        }
        if category == EntityCategory::Infantry {
            match origin {
                ComponentOrigin::Authored { sub_cell, .. } => {
                    ge.seldom.sub_cell.hold(sub_cell);
                    let (lx, ly) = crate::util::lepton::subcell_lepton_offset(ge.sub_cell());
                    ge.position.put_cell_offset(lx, ly);
                }
                ComponentOrigin::Runtime => {

                    ge.seldom.sub_cell.release();
                }
            }
        }

        if !uses_voxel && (category == EntityCategory::Unit || category == EntityCategory::Aircraft)
        {
            ge.animation = Some(Animation::new(SequenceKind::Stand));
        }
        let Some(obj) = obj else {
            install_authored_bridge(ge, origin);
            return;
        };
        if category == EntityCategory::Structure {

            *ge.seldom.radio_contacts =
                crate::sim::radio::Contacts::with_capacity(obj.dock_contact_capacity() as usize);
        }

        if category == EntityCategory::Unit && obj.gunner {
            ge.set_gunner_weapon(0, obj, rules.ares());
        }
        ge.initialize_voxel_recoil(obj.recoil);
        if category == EntityCategory::Structure && obj.gate {
            ge.building.building_gate = Some(
                crate::sim::game_entity::BuildingGateRuntime::at_frame(session.binary_frame()),
            );
        }
        if category == EntityCategory::Structure && obj.bunker {
            ge.building.bunker_runtime =
                Some(crate::sim::docking::bunker_install::BunkerRuntime::idle());
        }

        if category == EntityCategory::Structure {
            ge.bind_building_construction_control(rules.buildup_control(&obj.id));

            if rules.ares_form() {
                ge.bind_building_sell_rate(rules.buildup_sell_rate(&obj.id));
            }
            if matches!(origin, ComponentOrigin::Authored { .. }) {
                ge.initialize_building_idle_body(session.binary_frame() as i32);
            }
        }
        ge.seldom
            .ai_sell_repair
            .construct(category == EntityCategory::Structure && rules.has_buildup(&obj.id));

        if category.is_foot() {
            ge.locomotor = Some(LocomotorState::from_object_type(
                obj,
                session.binary_frame(),
            ));
            if matches!(origin, ComponentOrigin::Runtime)
                && ge
                    .locomotor
                    .as_ref()
                    .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Ship)
            {
                ge.locomotor
                    .as_mut()
                    .unwrap()
                    .ensure_installed_track_state();
            }
        }

        if matches!(
            category,
            EntityCategory::Unit
                | EntityCategory::Infantry
                | EntityCategory::Aircraft
                | EntityCategory::Structure
        ) {
            ge.initialize_ammo_from_type(obj);
        }

        if crate::sim::combat::parasite::type_allocates_parasite(
            rules,
            obj,
            category,
            ge.veterancy.rank(),
        ) {
            ge.parasite.allocate_class(session.binary_frame());
        }
        install_authored_bridge(ge, origin);

        if let Some(kind) = miner_kind_for_object(obj) {
            let mcfg = MinerConfig::default();
            let storage = obj.storage.max(0) as u16;
            ge.install_miner(Box::new(Miner::new(kind, &mcfg, storage)));
        }

        if obj.passengers > 0 {
            ge.passenger_role_mut()
                .install_hold(obj.passengers as u32, obj.size_limit);
        }

        if let Some(manager) = crate::sim::capture_manager::init_capture_manager(obj, rules) {
            ge.install_capture_manager(Box::new(manager));
        }
        ge.temporal = crate::sim::temporal::init_temporal(obj, rules);
        if let Some(manager) = crate::sim::spawn_manager::init_spawn_manager(
            obj,
            rules,
            interner,
            session.binary_frame(),
        ) {
            ge.install_spawn_manager(manager);
        }

        if obj.can_disguise
            && obj.perma_disguise
            && let Some(side) = houses.get(&ge.owner()).map(|h| h.side_index())
        {
            let worn = match rules.side_disguise(side) {
                Some(value) => value.map(|name| interner.intern(name)),
                None => rules.general.infantry_disguises[match side {
                    0 => 0,
                    1 => 1,
                    _ => 2,
                }]
                .as_deref()
                .map(|name| interner.intern(name)),
            };
            let owner = ge.owner();
            let frame = session.binary_frame();
            ge.disguise_mut(frame).wear_from_construction(worn, owner);
        }

        let house = houses.get(&ge.owner());
        if let Some(house) = house
            && rules.country_starts_veteran(interner.resolve(house.house_type_id()), obj)
        {
            ge.veterancy.set_veteran();
        }
        let veteran = obj.trainable
            && house.is_some_and(|house| match category {
                EntityCategory::Infantry => house.veteran_infantry(),
                EntityCategory::Unit => house.veteran_units() && !obj.naval,
                EntityCategory::Structure => {
                    house.veteran_units() && !obj.naval && obj.undeploys_into.is_some()
                }
                _ => false,
            });

        let veteran = if rules.ares() {
            veteran
                || obj.trainable
                    && house.is_some_and(|house| match category {
                        EntityCategory::Unit => obj.naval && house.naval_veterancy(),
                        EntityCategory::Aircraft => house.aircraft_veterancy(),
                        EntityCategory::Structure => house.building_veterancy(),
                        EntityCategory::Infantry => false,
                    })
        } else {
            veteran
        };
        if veteran {
            ge.veterancy.set_veteran();
        }
    }
}

impl GameEntity {
    pub(in crate::sim) fn refresh_after_type_store(
        &mut self,
        _: crate::sim::game_entity::LiveTypeStore,
        destination: &ObjectType,
        rules: &RuleSet,
    ) {
        self.refresh_type_projection(Some(destination), rules);
    }

    fn refresh_type_projection(&mut self, object: Option<&ObjectType>, rules: &RuleSet) {
        self.stamp_scoring_flags(TypeProjectionWrite(()), object, rules);
        if let Some(object) = object {
            self.seldom.sight.stamp_type_sight(object.sight);
            self.seldom.crushable_facts = CrushableFacts::stamp(object);
            self.mover_facts = MoverFacts::stamp(object);
            self.seldom.removal_facts.stamp_occupier(object.occupier);
            stamp_building_cell_profile(self, Some(object));
        }
    }

    pub(crate) fn type_has_secondary_facing(object: &ObjectType, category: EntityCategory) -> bool {
        (object.has_turret && category != EntityCategory::Structure)
            || category == EntityCategory::Aircraft
    }
}

fn install_authored_bridge(ge: &mut GameEntity, origin: ComponentOrigin) {
    if let ComponentOrigin::Authored {
        bridge_deck: Some(_),
        ..
    } = origin
    {

        if let Some(loco) = &mut ge.locomotor {
            loco.store_ground_layer(true);
        }
        ge.on_bridge.store(true);
    }
}

fn stamp_building_cell_profile(
    ge: &mut GameEntity,
    obj: Option<&crate::rules::object_type::ObjectType>,
) {
    let Some(obj) = obj else {
        return;
    };

    if ge.building.building_light.spotlight_capable() != obj.has_spotlight {
        ge.building.building_light.stamp(obj.has_spotlight);
    }
    let category = ge.category();
    ge.seldom.type_facts.stamp(category, obj);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CrushableFacts {

    crushable: bool,

    #[serde(default = "default_true")]
    deployed_crushable: bool,
}

impl Default for CrushableFacts {

    fn default() -> Self {
        Self {
            crushable: false,
            deployed_crushable: true,
        }
    }
}

impl CrushableFacts {

    fn stamp(obj: &ObjectType) -> Self {
        Self {
            crushable: obj.crushable,
            deployed_crushable: obj.deployed_crushable,
        }
    }

    pub(crate) const fn crushable(self) -> bool {
        self.crushable
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_crushable_for_test(&mut self, value: bool) {
        self.crushable = value;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct MoverFacts {

    omni_crusher: bool,

    #[serde(default)]
    regular_crusher: bool,

    #[serde(default = "default_true")]
    drive_accelerates: bool,

    omni_crush_resistant: bool,

    #[serde(default)]
    immune_to_radiation: bool,
}

impl Default for MoverFacts {

    fn default() -> Self {
        Self {
            omni_crusher: false,
            regular_crusher: false,
            drive_accelerates: true,
            omni_crush_resistant: false,
            immune_to_radiation: false,
        }
    }
}

impl MoverFacts {

    fn stamp(obj: &ObjectType) -> Self {
        Self {
            omni_crusher: obj.omni_crusher,
            regular_crusher: obj.crusher,
            drive_accelerates: obj.accelerates,
            omni_crush_resistant: obj.omni_crush_resistant,
            immune_to_radiation: obj.immune_to_radiation,
        }
    }

    pub(crate) const fn omni_crusher(self) -> bool {
        self.omni_crusher
    }

    pub(crate) const fn regular_crusher(self) -> bool {
        self.regular_crusher
    }

    pub(crate) const fn drive_accelerates(self) -> bool {
        self.drive_accelerates
    }

    pub(crate) const fn omni_crush_resistant(self) -> bool {
        self.omni_crush_resistant
    }

    pub(crate) const fn immune_to_radiation(self) -> bool {
        self.immune_to_radiation
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_omni_crusher_for_test(&mut self, value: bool) {
        self.omni_crusher = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_regular_crusher_for_test(&mut self, value: bool) {
        self.regular_crusher = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_drive_accelerates_for_test(&mut self, value: bool) {
        self.drive_accelerates = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_omni_crush_resistant_for_test(&mut self, value: bool) {
        self.omni_crush_resistant = value;
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct BuildingTypeFacts {

    #[serde(default)]
    building_hidden_occupancy:
        Option<Box<crate::rules::object_type::BuildingHiddenOccupancyProfile>>,

    #[serde(default)]
    base_reservation_spacing: Option<i32>,

    #[serde(default)]
    build_const_eligible: bool,

    #[serde(default = "default_base_plan_type_index")]
    base_plan_type_index: i32,

    #[serde(default)]
    base_plan_is_defense: bool,

    #[serde(default)]
    base_plan_has_undeploy_target: bool,
}

impl Default for BuildingTypeFacts {
    fn default() -> Self {
        Self {
            building_hidden_occupancy: None,
            base_reservation_spacing: None,
            build_const_eligible: false,
            base_plan_type_index: default_base_plan_type_index(),
            base_plan_is_defense: false,
            base_plan_has_undeploy_target: false,
        }
    }
}

impl crate::util::sparse::SparseDefault for BuildingTypeFacts {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingTypeFacts> =
            std::sync::LazyLock::new(BuildingTypeFacts::default);
        &DEFAULT
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TypeFacts {

    #[serde(default)]
    spawned_non_missile_aircraft: bool,

    #[serde(default = "default_foundation")]
    foundation: crate::rules::foundation::Foundation,

    #[serde(default)]
    building: crate::util::sparse::Sparse<BuildingTypeFacts>,
}

fn default_foundation() -> crate::rules::foundation::Foundation {
    crate::rules::foundation::Foundation::default()
}

fn default_base_plan_type_index() -> i32 {
    -1
}

impl TypeFacts {

    pub(crate) fn new(category: EntityCategory) -> Self {
        let mut building = crate::util::sparse::Sparse::default();
        if category == EntityCategory::Structure {
            *building = BuildingTypeFacts {
                building_hidden_occupancy: Some(Box::default()),
                ..BuildingTypeFacts::default()
            };
        }
        Self {
            spawned_non_missile_aircraft: false,
            foundation: default_foundation(),
            building,
        }
    }

    fn stamp(&mut self, category: EntityCategory, obj: &ObjectType) {
        self.spawned_non_missile_aircraft =
            category == EntityCategory::Aircraft && obj.spawned && !obj.missile_spawn;
        self.foundation = obj.foundation.clone();
        if category == EntityCategory::Structure {
            let building = &mut *self.building;
            building.building_hidden_occupancy = Some(Box::new(obj.hidden_occupancy));
            building.base_reservation_spacing = obj.base_reservation_spacing;
            building.build_const_eligible = obj.build_const_eligible();
            building.base_plan_type_index = obj.base_plan_type_index;
            building.base_plan_is_defense = obj.is_base_defense;
            building.base_plan_has_undeploy_target = obj.undeploys_into.is_some();
        }
    }

    pub fn foundation(&self) -> &crate::rules::foundation::Foundation {
        &self.foundation
    }

    pub(crate) fn spawned_non_missile_aircraft(&self) -> bool {
        self.spawned_non_missile_aircraft
    }

    pub(crate) fn building_hidden_occupancy(
        &self,
    ) -> Option<crate::rules::object_type::BuildingHiddenOccupancyProfile> {
        self.building.building_hidden_occupancy.as_deref().copied()
    }

    pub(crate) fn base_reservation_spacing(&self) -> Option<i32> {
        self.building.base_reservation_spacing
    }

    pub(crate) fn build_const_eligible(&self) -> bool {
        self.building.build_const_eligible
    }

    pub(crate) fn base_plan_type_index(&self) -> i32 {
        self.building.base_plan_type_index
    }

    pub(crate) fn base_plan_is_defense(&self) -> bool {
        self.building.base_plan_is_defense
    }

    pub(crate) fn base_plan_has_undeploy_target(&self) -> bool {
        self.building.base_plan_has_undeploy_target
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_foundation_for_test(&mut self, value: crate::rules::foundation::Foundation) {
        self.foundation = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_building_hidden_occupancy_for_test(
        &mut self,
        value: Option<crate::rules::object_type::BuildingHiddenOccupancyProfile>,
    ) {
        self.building.building_hidden_occupancy = value.map(Box::new);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_reservation_spacing_for_test(&mut self, value: Option<i32>) {
        self.building.base_reservation_spacing = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_build_const_eligible_for_test(&mut self, value: bool) {
        self.building.build_const_eligible = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_type_index_for_test(&mut self, value: i32) {
        self.building.base_plan_type_index = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_is_defense_for_test(&mut self, value: bool) {
        self.building.base_plan_is_defense = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_has_undeploy_target_for_test(&mut self, value: bool) {
        self.building.base_plan_has_undeploy_target = value;
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "perma_disguise_tests.rs"]
mod perma_disguise_tests;

#[test]
fn sparse_building_facts_keep_the_original_type_facts_wire_layout() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct LegacyTypeFacts {
        spawned_non_missile_aircraft: bool,
        foundation: crate::rules::foundation::Foundation,
        building_hidden_occupancy:
            Option<Box<crate::rules::object_type::BuildingHiddenOccupancyProfile>>,
        base_reservation_spacing: Option<i32>,
        build_const_eligible: bool,
        base_plan_type_index: i32,
        base_plan_is_defense: bool,
        base_plan_has_undeploy_target: bool,
    }

    let facts = TypeFacts::new(EntityCategory::Unit);
    assert!(!facts.building.is_stored());
    let structure = TypeFacts::new(EntityCategory::Structure);
    assert!(structure.building.is_stored());
    assert!(structure.building_hidden_occupancy().is_some());
    let legacy = LegacyTypeFacts {
        spawned_non_missile_aircraft: false,
        foundation: default_foundation(),
        building_hidden_occupancy: None,
        base_reservation_spacing: None,
        build_const_eligible: false,
        base_plan_type_index: -1,
        base_plan_is_defense: false,
        base_plan_has_undeploy_target: false,
    };
    assert_eq!(
        crate::util::save_codec::serialize(&facts).unwrap(),
        crate::util::save_codec::serialize(&legacy).unwrap()
    );

    let mut facts = facts;
    facts.set_building_hidden_occupancy_for_test(Some(Default::default()));
    facts.set_base_reservation_spacing_for_test(Some(7));
    facts.set_build_const_eligible_for_test(true);
    facts.set_base_plan_type_index_for_test(3);
    facts.set_base_plan_is_defense_for_test(true);
    facts.set_base_plan_has_undeploy_target_for_test(true);
    assert!(facts.building.is_stored());
    let legacy = LegacyTypeFacts {
        building_hidden_occupancy: Some(Box::default()),
        base_reservation_spacing: Some(7),
        build_const_eligible: true,
        base_plan_type_index: 3,
        base_plan_is_defense: true,
        base_plan_has_undeploy_target: true,
        ..legacy
    };
    assert_eq!(
        crate::util::save_codec::serialize(&facts).unwrap(),
        crate::util::save_codec::serialize(&legacy).unwrap()
    );
    assert_eq!(std::mem::size_of::<TypeFacts>(), 32);
}

#[cfg(test)]
#[test]
fn zero_speed_infantry_keeps_walk_instance_through_spawn_and_save() {
    use crate::rules::ruleset::RuleSet;
    use crate::sim::movement::locomotor::LocomotorState;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=STATIC\n\
         [STATIC]\nStrength=100\nSpeed=0\nSpeedType=Foot\nMovementZone=Normal\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    let actor = sim
        .spawn_object_at_height("STATIC", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let locomotor = sim
        .substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .locomotor
        .as_mut()
        .expect("Infantry517B44 constructs its locomotor even at Speed0");
    assert_eq!(locomotor.active_kind(), LocomotorKind::Walk);
    locomotor.power_off();
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "stationary-infantry", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    let locomotor: &LocomotorState = restored
        .entities()
        .get(actor)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Walk);
    assert!(
        !locomotor.is_powered(),
        "the actual saved instance survives"
    );
    assert_eq!(rules.object("STATIC").unwrap().speed, 0);
}

#[cfg(test)]
#[test]
fn zero_speed_jumpjet_unit_keeps_its_constructed_locomotor() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::rules::ruleset::RuleSet;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=YANH\n\
         [YANH]\nStrength=100\nImage=MTNK\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    let actor = sim
        .spawn_object_at_height("YANH", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    assert_eq!(rules.object("YANH").unwrap().speed, 0);
    assert_eq!(
        sim.substrate
            .entities
            .get(actor)
            .unwrap()
            .locomotor
            .as_ref()
            .expect("the Unit constructor (0x7354CE) builds its instance without a Speed test")
            .active_kind(),
        LocomotorKind::Jumpjet
    );
}
