use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::airstrike::AirstrikeSettings;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::veterancy::VeterancyRank;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirstrikeState {
    link: Option<u64>,
    manager: Option<Box<AirstrikeManager>>,
}

impl crate::util::sparse::SparseDefault for AirstrikeState {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AirstrikeState> =
            std::sync::LazyLock::new(AirstrikeState::default);
        &DEFAULT
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AirstrikeManager {
    settings: AirstrikeSettings,
    aircraft: Vec<u64>,
    remaining: i32,
    busy: bool,
    active: bool,
    target: Option<u64>,

    returned_at: Option<i32>,
}

impl AirstrikeState {

    pub fn links_to(&self, id: u64) -> bool {
        self.link == Some(id)
    }
    pub(crate) fn owns_manager(&self) -> bool {
        self.manager.is_some()
    }
    pub(crate) fn referenced_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.link.into_iter().chain(
            self.manager
                .iter()
                .flat_map(|m| m.target.into_iter().chain(m.aircraft.iter().copied())),
        )
    }
    pub(crate) fn hash_state(&self, h: &mut impl Hasher) {
        if self.link.is_none() && self.manager.is_none() {
            return;
        }
        b"airstrike-294".hash(h);
        self.link.hash(h);
        if let Some(m) = &self.manager {
            m.settings.normal_count.hash(h);
            m.settings.elite_count.hash(h);
            m.settings.normal_type.hash(h);
            m.settings.elite_type.hash(h);
            m.settings.normal_recharge.hash(h);
            m.settings.elite_recharge.hash(h);
            m.aircraft.hash(h);
            m.remaining.hash(h);
            m.busy.hash(h);
            m.active.hash(h);
            m.target.hash(h);
            m.returned_at.hash(h);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_link(&mut self, link: Option<u64>) {
        self.link = link;
    }
}

impl GameEntity {
    pub(crate) fn airstrike_link(&self) -> Option<u64> {
        self.seldom.airstrike.link
    }
    pub fn has_airstrike_marker(&self) -> bool {
        self.seldom.airstrike.link.is_some()
    }

    #[cfg(feature = "phobos")]
    pub fn airstrike_owner(&self) -> Option<u64> {
        self.seldom.airstrike.link
    }
}

impl Simulation {

    pub(crate) fn initialize_airstrike(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        rules: &RuleSet,
    ) {
        let Some(settings) = substrate
            .entities
            .get(owner)
            .and_then(|e| {
                interner.object_type_in_category(e.type_ref(), e.category().into(), rules)
            })
            .map(|o| o.airstrike.clone())
            .filter(|s| s.normal_count > 0)
        else {
            return;
        };
        let e = substrate.entities.get_mut(owner).unwrap();

        let _ = e.note_names();
        e.seldom.airstrike.link = Some(owner);
        e.seldom.airstrike.manager = Some(Box::new(AirstrikeManager {
            settings,
            aircraft: Vec::new(),
            remaining: 0,
            busy: false,
            active: false,
            target: None,
            returned_at: None,
        }));
    }

    pub(crate) fn airstrike_detonation(
        &mut self,
        firer: u64,
        target: Option<u64>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(target) = target.filter(|id| self.substrate.entities.contains(*id)) else {
            return;
        };
        let Some(owner) = self
            .substrate
            .entities
            .get(firer)
            .and_then(GameEntity::airstrike_link)
        else {
            return;
        };
        let Some(m) = self.substrate.airstrike_manager(owner) else {
            return;
        };
        let elite = self
            .substrate
            .entities
            .get(owner)
            .unwrap()
            .veterancy
            .rank_kind()
            == VeterancyRank::Elite;
        let recharge = if elite {
            m.settings.elite_recharge
        } else {
            m.settings.normal_recharge
        };
        let ready = !m.busy
            && m.returned_at
                .is_some_and(|at| at.wrapping_add(recharge) <= self.session.binary_frame() as i32);
        if !ready && m.target == Some(target) {
            return;
        }
        if m.busy {
            self.airstrike_reset_target(owner, target, rules, effects);
        } else {
            self.airstrike_start(owner, target, rules, effects);
        }
    }

    fn airstrike_start(
        &mut self,
        owner: u64,
        target: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let elite = self
            .substrate
            .entities
            .get(owner)
            .unwrap()
            .veterancy
            .rank_kind()
            == VeterancyRank::Elite;
        let m = self.substrate.airstrike_manager_mut(owner).unwrap();
        m.busy = true;
        m.active = true;
        let (kind, count) = if elite {
            (m.settings.elite_type.clone(), m.settings.elite_count)
        } else {
            (m.settings.normal_type.clone(), m.settings.normal_count)
        };
        let Some(kind) = kind else {
            return;
        };
        let spawned = self.create_airstrike_aircraft(owner, target, &kind, count, rules, effects);
        let first = spawned.aircraft.first().copied();
        let m = self.substrate.airstrike_manager_mut(owner).unwrap();
        m.remaining = spawned.count;
        m.aircraft = spawned.aircraft;
        if spawned.count == 0 {
            return;
        }
        m.target = Some(target);
        if let Some(first) = first {
            let voice = airstrike_voice(
                &self.substrate.entities,
                &self.interner,
                false,
                first,
                owner,
                rules,
            );
            airstrike_sound(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.super_weapons,
                first,
                voice,
                None,
                rules,
                effects,
            );
        }
        Self::airstrike_mark_target(&self.session, &mut self.substrate, owner, target);
    }

    fn airstrike_mark_target(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        target: u64,
    ) {
        let frame = session.binary_frame() as i32;
        if let Some(e) = substrate
            .entities
            .get_mut(target)
            .filter(|e| e.category() == EntityCategory::Structure)
        {
            e.seldom.airstrike.link = Some(owner);
            e.airstrike_tint.start(frame, 100000);
        }
    }

    fn airstrike_reset_target(
        &mut self,
        owner: u64,
        target: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let m = self.substrate.airstrike_manager(owner).unwrap();

        let aircraft = m.aircraft.clone();
        let old_target = m.target;
        let remaining = m.remaining.max(0) as usize;
        let ammo = |id| {
            self.substrate
                .entities
                .get(id)
                .and_then(|e| e.ammo())
                .map_or(0, |a| a.current())
        };
        if aircraft
            .first()
            .is_some_and(|&first| aircraft.iter().any(|&id| ammo(id) != ammo(first)))
        {
            self.airstrike_clear_target(owner, rules, effects);
            return;
        }
        if let Some(old) = old_target
            .and_then(|id| self.substrate.entities.get_mut(id))
            .filter(|e| e.category() == EntityCategory::Structure)
        {
            old.seldom.airstrike.link = None;
            old.airstrike_tint.stop(self.session.binary_frame() as i32);
        }
        self.substrate.airstrike_manager_mut(owner).unwrap().target = None;
        Self::airstrike_mark_target(&self.session, &mut self.substrate, owner, target);
        self.substrate.airstrike_manager_mut(owner).unwrap().target = Some(target);
        for aircraft in aircraft.into_iter().take(remaining) {
            if self
                .substrate
                .entities
                .get(aircraft)
                .and_then(|e| e.ammo())
                .is_some_and(|a| a.current() > 0)
            {
                let _ = self.assign_target_represented(
                    aircraft,
                    Some(TargetKind::Entity(target)),
                    rules,
                    effects,
                );
                let _ = self.mission_queue_exact(
                    aircraft,
                    MissionId::from_known(MissionType::Attack),
                    0,
                    self.session.binary_frame(),
                    &crate::sim::mission::authority::LiveReadyInputProvider { rules },
                );
                self.substrate.airstrike_manager_mut(owner).unwrap().active = true;
            }
        }
    }

    pub(crate) fn airstrike_clear_target(
        &mut self,
        owner: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(m) = self.substrate.airstrike_manager(owner) else {
            return;
        };

        let aircraft = m.aircraft.clone();
        let target = m.target;
        let empty = aircraft.iter().any(|&id| {
            self.substrate
                .entities
                .get(id)
                .and_then(|e| e.ammo())
                .is_some_and(|a| a.current() == 0)
        });
        if empty {
            for &id in &aircraft {
                if let Some(ammo) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|e| e.ammo_mut())
                {
                    ammo.empty();
                }
            }
        }
        for &id in aircraft.iter().take(101) {
            let _ = self.mission_queue_exact(
                id,
                MissionId::from_known(MissionType::Retreat),
                0,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
            let _ = self.assign_target_represented(id, None, rules, effects);
            let _ = self.assign_destination_represented(id, None, rules, effects);
        }
        self.substrate.airstrike_manager_mut(owner).unwrap().active = false;
        if let Some(target) = target.filter(|&id| {
            self.substrate.entities.get(id).is_some_and(|e| {
                e.category() == EntityCategory::Structure && e.seldom.airstrike.link == Some(owner)
            })
        }) {

            let replacement = self
                .substrate
                .entities
                .iter_sorted()
                .filter_map(|(id, e)| {
                    (id != owner
                        && e.seldom
                            .airstrike
                            .manager
                            .as_ref()
                            .is_some_and(|m| m.target == Some(target)))
                    .then_some(id)
                })
                .next_back();
            self.substrate
                .entities
                .get_mut(target)
                .unwrap()
                .seldom
                .airstrike
                .link = replacement;
        }
        self.substrate.airstrike_manager_mut(owner).unwrap().target = None;
    }
}

fn airstrike_voice<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    abort: bool,
    first: u64,
    designator: u64,
    rules: &'r RuleSet,
) -> Option<&'r str> {
    let general = if abort {
        rules.general.airstrike_abort_sound.as_deref()
    } else {
        rules.general.airstrike_attack_voice.as_deref()
    };
    if !rules.ares_form() {
        return general;
    }
    [first, designator].into_iter().fold(general, |voice, id| {
        entities
            .get(id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .and_then(|object| object.techno_combat().presentation().airstrike_voice(abort))
            .unwrap_or(voice)
    })
}

fn airstrike_sound(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    source: u64,
    sound: Option<&str>,
    audible_to: Option<[crate::sim::intern::InternedId; 2]>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if let (Some(sound), Some(entity)) = (sound, entities.get(source)) {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            audible_to,
            &entity.position,
        ));
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl Simulation {

    fn airstrike_remove_aircraft(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        aircraft: u64,
    ) {
        let frame = session.binary_frame() as i32;
        let Some(m) = substrate.airstrike_manager_mut(owner) else {
            return;
        };
        if let Some(index) = m.aircraft.iter().take(102).position(|&id| id == aircraft) {
            m.aircraft.remove(index);
            m.remaining = m.remaining.wrapping_sub(1);
            if m.remaining <= 0 {
                m.busy = false;
                m.active = false;
                m.returned_at = Some(frame);
            }
            if let Some(e) = substrate.entities.get_mut(aircraft) {
                e.seldom.airstrike.link = None;
            }
        }
    }

    pub(crate) fn airstrike_pointer_expired(
        &mut self,
        owner: u64,
        expired: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(m) = self.substrate.airstrike_manager(owner) else {
            return;
        };
        if self
            .substrate
            .entities
            .get(owner)
            .and_then(GameEntity::airstrike_link)
            != Some(owner)
        {
            return;
        }
        if owner == expired {

            let aircraft = m.aircraft.clone();
            if m.active
                && let Some(first) = aircraft.first().copied()
                && self
                    .substrate
                    .entities
                    .get(owner)
                    .and_then(|e| self.houses.get(&e.owner()))
                    .is_some_and(|h| h.is_controlled_by_human(self.session.rule_policy()))
            {

                let house = self.substrate.entities.get(owner).unwrap().owner();
                let voice = airstrike_voice(
                    &self.substrate.entities,
                    &self.interner,
                    true,
                    first,
                    owner,
                    rules,
                );
                airstrike_sound(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    first,
                    voice,
                    Some([house, house]),
                    rules,
                    effects,
                );
            }
            self.airstrike_clear_target(owner, rules, effects);
            for id in aircraft {
                Self::airstrike_remove_aircraft(&self.session, &mut self.substrate, owner, id);
            }
        } else if self
            .substrate
            .entities
            .get(expired)
            .and_then(GameEntity::airstrike_link)
            == Some(owner)
            && self
                .substrate
                .entities
                .get(expired)
                .is_some_and(|e| e.category() != EntityCategory::Structure)
        {
            Self::airstrike_remove_aircraft(&self.session, &mut self.substrate, owner, expired);
        } else if self.substrate.entities.get(expired).is_some_and(|e| {
            e.category() == EntityCategory::Structure
                && e.seldom.airstrike.link == Some(owner)
                && (!e.is_object_alive() || e.health.current() < 1)
        }) {
            self.airstrike_clear_target(owner, rules, effects);
        }
    }
}

pub(crate) fn airstrike_detach_preserves_target(
    substrate: &ObjectSubstrate,
    listener: u64,
    target: u64,
) -> bool {
    substrate
        .entities
        .get(listener)
        .and_then(GameEntity::airstrike_link)
        .and_then(|id| substrate.airstrike_manager(id))
        .is_some_and(|m| m.target == Some(target))
        && substrate
            .entities
            .get(target)
            .is_some_and(|e| e.is_object_alive() && e.health.current() > 0)
}

impl Simulation {

    pub fn airstrike_designation_coordinates(
        &self,
        owner: u64,
        rules: &RuleSet,
    ) -> Option<[crate::sim::components::DriveCoord; 2]> {
        airstrike_designation_coordinates(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            self.session.binary_frame(),
            owner,
            rules,
        )
    }
}

pub fn airstrike_designation_coordinates(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    owner: u64,
    rules: &RuleSet,
) -> Option<[crate::sim::components::DriveCoord; 2]> {
    use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
    use crate::sim::movement::ground_pose::object_get_coords;
    let source = entities.get(owner)?;
    if !source.seldom.airstrike.links_to(owner) {
        return None;
    }
    let target = entities.get(source.seldom.airstrike.manager.as_ref()?.target?)?;
    #[cfg(not(feature = "phobos"))]
    if target.category() != EntityCategory::Structure {
        return None;
    }
    let obj = interner.object_type(source.type_ref(), rules)?;
    effective_shared_cell_dummy(terrain, shared_cell_dummy).detached(|| {
        let from = fire_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &FireSource::of_entity(source),
            obj,
            0,
            source.seldom.weapon_burst.index() as u8,
            crate::rules::flh::Flh::default(),
        )
        .coord;
        Some([
            crate::sim::components::DriveCoord {
                x: from.x,
                y: from.y,
                z: from.z,
            },
            object_get_coords(target, terrain),
        ])
    })
}

impl Simulation {
    pub fn airstrike_tint_active(&self, target: u64) -> bool {
        airstrike_tint_active(&self.substrate, target)
    }
}

pub fn airstrike_tint_active(substrate: &ObjectSubstrate, target: u64) -> bool {
    substrate.airstrike_tint_active(target)
}

impl Simulation {

    #[cfg(feature = "phobos")]
    pub fn airstrike_laser_target_color(&self, target: u64, rules: &RuleSet) -> i32 {
        airstrike_laser_target_color(&self.substrate.entities, &self.interner, target, rules)
    }
}

#[cfg(feature = "phobos")]
pub fn airstrike_laser_target_color(
    entities: &EntityStore,
    interner: &StringInterner,
    target: u64,
    rules: &RuleSet,
) -> i32 {
    entities
        .get(target)
        .and_then(GameEntity::airstrike_owner)
        .and_then(|owner| entities.get(owner))
        .and_then(|owner| interner.object_type(owner.type_ref(), rules))
        .and_then(crate::rules::object_type::ObjectType::laser_target_color)
        .unwrap_or(rules.general.laser_target_color)
}

impl Simulation {

    #[cfg(feature = "phobos")]
    pub fn airstrike_line_color(&self, owner: u64, rules: &RuleSet) -> [u8; 3] {
        airstrike_line_color(&self.substrate.entities, &self.interner, owner, rules)
    }
}

#[cfg(feature = "phobos")]
pub fn airstrike_line_color(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &RuleSet,
) -> [u8; 3] {
    entities
        .get(owner)
        .and_then(|owner| interner.object_type(owner.type_ref(), rules))
        .and_then(crate::rules::object_type::ObjectType::airstrike_line_color)
        .unwrap_or(rules.general.airstrike_line_color)
}

impl crate::sim::world::ObjectSubstrate {
    fn airstrike_manager(&self, owner: u64) -> Option<&AirstrikeManager> {
        self.entities
            .get(owner)?
            .seldom
            .airstrike
            .manager
            .as_deref()
    }

    pub(crate) fn airstrike_tint_active(&self, target: u64) -> bool {
        self.entities
            .get(target)
            .filter(|e| e.category() == EntityCategory::Structure)
            .and_then(GameEntity::airstrike_link)
            .and_then(|id| self.airstrike_manager(id))
            .is_some_and(|m| m.target == Some(target))
    }

    pub(crate) fn link_airstrike_aircraft(&mut self, owner: u64, aircraft: u64) {
        self.airstrike_manager_mut(owner)
            .expect("strike owner")
            .aircraft
            .insert(0, aircraft);
        self.entities
            .get_mut(aircraft)
            .expect("constructed aircraft")
            .seldom
            .airstrike
            .link = Some(owner);
    }
    fn airstrike_manager_mut(&mut self, owner: u64) -> Option<&mut AirstrikeManager> {
        self.entities
            .get_mut(owner)?
            .seldom
            .airstrike
            .manager
            .as_deref_mut()
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "airstrike_tests.rs"]
mod tests;
