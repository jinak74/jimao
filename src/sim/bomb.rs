use crate::sim::world::FrameEffects;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ares_weapon::AresIvanBomb;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::combat::world_receiver::{
    ReceiverRun, apply_area_damage, apply_area_damage_in_run,
};
use crate::sim::combat::{DeathEffects, UnderAttackEvent};
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::ares_cell_spread_technos;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{object_get_coords, object_location};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::control_projection;
use crate::sim::world::{SimSoundEvent, Simulation};

#[derive(Debug, Clone)]
pub(crate) struct BombList {

    records: BTreeMap<u64, Bomb>,

    carriers: BTreeSet<u64>,

    visibility_countdown: i32,
}

const CLEARED_VISIBILITY_COUNTDOWN: i32 = 45;

impl Default for BombList {
    fn default() -> Self {
        Self {
            records: BTreeMap::new(),
            carriers: BTreeSet::new(),
            visibility_countdown: CLEARED_VISIBILITY_COUNTDOWN,
        }
    }
}

impl BombList {
    #[cfg(debug_assertions)]
    fn debug_assert_consistent(&self, substrate: &ObjectSubstrate) {
        debug_assert!(
            self.records.keys().eq(self.carriers.iter()),
            "the authoritative bomb records disagree with the carrier index"
        );
        for &carrier in &self.carriers {
            debug_assert!(
                substrate
                    .entities
                    .get(carrier)
                    .is_some_and(|entity| entity.is_object_alive()),
                "the authoritative bomb record outlives carrier {carrier}"
            );
        }
        for (id, entity) in substrate.entities.iter_sorted() {
            debug_assert_eq!(
                entity.bomb(),
                self.records.get(&id),
                "the derived entity cache disagrees with the authoritative bomb record"
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bomb {

    planter: Option<u64>,

    planter_house: InternedId,

    start_frame: i32,

    end_frame: i32,

    #[serde(default)]
    ticking_sound: Option<String>,

    #[serde(default)]
    seen_by: u64,

    #[serde(default)]
    weapon: Option<InternedId>,

    #[serde(default)]
    death_bomb: bool,
}

impl Hash for Bomb {
    fn hash<H: Hasher>(&self, state: &mut H) {

        self.planter.hash(state);
        self.planter_house.hash(state);
        self.start_frame.hash(state);
        self.end_frame.hash(state);
    }
}

#[derive(Debug, Serialize)]
pub struct BombObservation {
    pub carriers: Vec<u64>,
    pub records: Vec<BombRecordObservation>,
}

#[derive(Debug, Serialize)]
pub struct BombRecordObservation {
    pub carrier_id: u64,
    pub planter_id: Option<u64>,
    pub planter_house: String,
    pub start_frame: i32,
    pub end_frame: i32,
}

const TICKING_SOUND_TAG: u64 = 1 << 62;

pub const fn ticking_sound_owner(carrier: u64) -> u64 {
    carrier | TICKING_SOUND_TAG
}

pub(crate) const fn ticking_sound_carrier(owner: u64) -> Option<u64> {
    if owner & TICKING_SOUND_TAG != 0 {
        Some(owner & !TICKING_SOUND_TAG)
    } else {
        None
    }
}

fn house_bit(house_order: &[InternedId], house: InternedId) -> u64 {
    house_order
        .iter()
        .position(|&candidate| candidate == house)
        .filter(|&index| index < 64)
        .map_or(0, |index| 1 << index)
}

fn within_bomb_sight(detector: DriveCoord, carrier: DriveCoord, range: i32) -> bool {
    let axis = |a: i32, b: i32| i128::from(a.wrapping_sub(b));
    let squared = axis(detector.x, carrier.x).pow(2)
        + axis(detector.y, carrier.y).pow(2)
        + axis(detector.z, carrier.z).pow(2);
    range > 0 && squared < i128::from(range).pow(2)
}

impl Bomb {

    pub(crate) fn planter(&self) -> Option<u64> {
        self.planter
    }

    pub(crate) fn house(&self) -> InternedId {
        self.planter_house
    }

    fn is_death_bomb(&self) -> bool {
        self.death_bomb
    }

    pub(crate) fn expired(&self, frame: i32) -> bool {

        if self.death_bomb {
            return false;
        }
        frame > self.end_frame
    }

    fn ares_settings<'r>(&self, interner: &StringInterner, rules: &'r RuleSet) -> &'r AresIvanBomb {
        ivan_bomb_settings(interner, self.weapon, rules)
    }

    fn ares_clock_frame(&self, frame: i32, frames: i32, delay: i32, rate: i32) -> Option<i32> {
        ares_clock_frame(
            self.start_frame,
            self.death_bomb,
            frame,
            frames,
            delay,
            rate,
        )
    }

    pub fn clock_frame(&self, frame: i32, delay: i32, flicker_rate: i32) -> Option<i32> {
        let hand = frame
            .wrapping_sub(self.start_frame)
            .checked_div(delay / 6)?
            .wrapping_mul(2);
        let blink = frame.checked_rem(flicker_rate.wrapping_mul(2))? >= flicker_rate;
        Some((hand + i32::from(blink)).min(11))
    }
}

pub(crate) struct BombBlast {

    source: u64,

    location: ProjectileCoord,
    bridge_hut: bool,

    damage: i32,
    warhead: Option<String>,
}

impl Simulation {

    pub fn bomb_observation(&self, limit: usize) -> BombObservation {
        bomb_observation(&self.substrate.entities, &self.interner, &self.bombs, limit)
    }
}

pub(crate) fn bomb_observation(
    _entities: &EntityStore,
    interner: &StringInterner,
    bombs: &crate::sim::bomb::BombList,
    limit: usize,
) -> BombObservation {
    BombObservation {
        carriers: bombs.carriers.iter().copied().take(limit).collect(),
        records: bombs
            .records
            .iter()
            .map(|(&carrier_id, bomb)| BombRecordObservation {
                carrier_id,
                planter_id: bomb.planter,
                planter_house: interner.resolve(bomb.planter_house).to_owned(),
                start_frame: bomb.start_frame,
                end_frame: bomb.end_frame,
            })
            .take(limit)
            .collect(),
    }
}

impl Simulation {

    pub fn bomb_carriers(&self) -> &BTreeSet<u64> {
        bomb_carriers(&self.bombs)
    }
}

pub(crate) fn bomb_carriers(bombs: &crate::sim::bomb::BombList) -> &BTreeSet<u64> {
    &bombs.carriers
}

impl Simulation {

    pub(crate) fn rebuild_bomb_carriers(substrate: &ObjectSubstrate, bombs: &mut BombList) {
        bombs.records = substrate
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| entity.bomb().cloned().map(|bomb| (id, bomb)))
            .collect();
        bombs.carriers = bombs.records.keys().copied().collect();
    }

    pub fn bomb_seen_by(&self, carrier: u64, house: InternedId) -> bool {
        bomb_seen_by(&self.substrate.entities, &self.houses, carrier, house)
    }
}

pub fn bomb_seen_by(
    entities: &EntityStore,
    houses: &Houses,
    carrier: u64,
    house: InternedId,
) -> bool {
    entities
        .get(carrier)
        .and_then(|entity| entity.bomb())
        .is_some_and(|bomb| bomb.seen_by & house_bit(&houses.order(), house) != 0)
}

impl Simulation {

    pub fn bomb_ticking_coord(&self, carrier: u64) -> Option<AnimWorldCoord> {
        bomb_ticking_coord(&self.substrate.entities, carrier)
    }
}

pub fn bomb_ticking_coord(entities: &EntityStore, carrier: u64) -> Option<AnimWorldCoord> {
    let entity = entities.get(carrier)?;
    (entity.bomb().is_some() && !entity.lifecycle.in_limbo())
        .then(|| Simulation::movement_sound_world(entity))
}

impl Simulation {

    pub fn bomb_ticking_sound(&self, carrier: u64) -> Option<&str> {
        bomb_ticking_sound(&self.substrate.entities, carrier)
    }
}

pub fn bomb_ticking_sound(entities: &EntityStore, carrier: u64) -> Option<&str> {
    entities.get(carrier)?.bomb()?.ticking_sound.as_deref()
}

#[derive(Clone, Copy)]
struct DetectorCategoryGates {
    infantry: bool,
    unit: bool,
    aircraft: bool,
    structure: bool,
}

impl DetectorCategoryGates {
    fn any(self) -> bool {
        self.infantry || self.unit || self.aircraft || self.structure
    }

    fn all(self) -> bool {
        self.infantry && self.unit && self.aircraft && self.structure
    }
}

fn detector_category_gates(rules: &RuleSet) -> DetectorCategoryGates {
    let mut gates = DetectorCategoryGates {
        infantry: false,
        unit: false,
        aircraft: false,
        structure: false,
    };
    for object in rules.all_objects() {
        if object.bomb_sight == 0 {
            continue;
        }
        match object.category {
            ObjectCategory::Infantry => gates.infantry = true,
            ObjectCategory::Vehicle => gates.unit = true,
            ObjectCategory::Aircraft => gates.aircraft = true,
            ObjectCategory::Building => gates.structure = true,
        }
        if gates.all() {
            break;
        }
    }
    gates
}

fn push_bomb_detector(
    entity: &GameEntity,
    interner: &StringInterner,
    rules: &RuleSet,
    order: &[InternedId],
    terrain: Option<&ResolvedTerrainGrid>,
    detectors: &mut Vec<(u64, DriveCoord, i32)>,
) {
    if entity.lifecycle.in_limbo() || !entity.lifecycle.object_alive() {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if object.bomb_sight != 0 {
        detectors.push((
            house_bit(order, entity.owner()),
            object_get_coords(entity, terrain),
            object.bomb_sight.wrapping_shl(8),
        ));
    }
}

impl Simulation {

    pub(crate) fn bomb_list_update(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        bombs: &mut BombList,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        rules: &RuleSet,
    ) {

        for &carrier in &bombs.carriers {
            let Some(entity) = substrate.entities.get(carrier) else {
                continue;
            };
            if entity.lifecycle.in_limbo()
                && entity
                    .bomb()
                    .is_some_and(|bomb| bomb.ticking_sound.is_some())
            {
                sound_events.emit(SimSoundEvent::AnimationStopped {
                    anim_id: ticking_sound_owner(carrier),
                    stop_sound_id: None,
                    world: Self::movement_sound_world(entity),
                });
            }
        }
        if bombs.visibility_countdown > 0 {
            bombs.visibility_countdown -= 1;
            return;
        }
        bombs.visibility_countdown = CLEARED_VISIBILITY_COUNTDOWN;
        #[cfg(debug_assertions)]
        bombs.debug_assert_consistent(substrate);
        if bombs.carriers.is_empty() {
            return;
        }
        let order = &houses.order();
        let terrain = resolved_terrain.as_ref();
        let mut detectors = Vec::new();
        let mut push = |entity: &GameEntity| {
            push_bomb_detector(entity, interner, rules, order, terrain, &mut detectors);
        };
        let gates = detector_category_gates(rules);
        if gates.all() {
            for entity in substrate.entities.values() {
                push(entity);
            }
        } else if gates.any() {
            if gates.infantry {
                for index in 0..substrate.entities.infantry_registry_len() {
                    let Some(id) = substrate.entities.infantry_registry_at(index) else {
                        continue;
                    };
                    if let Some(entity) = substrate.entities.get(id) {
                        push(entity);
                    }
                }
            }
            if gates.structure {
                for index in 0..substrate.entities.building_registry_len() {
                    let Some(id) = substrate.entities.building_registry_at(index) else {
                        continue;
                    };
                    if let Some(entity) = substrate.entities.get(id) {
                        push(entity);
                    }
                }
            }
            if gates.unit || gates.aircraft {
                for index in 0..substrate.entities.foot_registry_len() {
                    let Some(id) = substrate.entities.foot_registry_at(index) else {
                        continue;
                    };
                    let Some(entity) = substrate.entities.get(id) else {
                        continue;
                    };
                    match entity.category() {
                        EntityCategory::Unit if gates.unit => push(entity),
                        EntityCategory::Aircraft if gates.aircraft => push(entity),
                        _ => {}
                    }
                }
            }
        }
        let mut refreshed = Vec::with_capacity(bombs.carriers.len());
        for &carrier in &bombs.carriers {
            let Some(entity) = substrate.entities.get(carrier) else {
                continue;
            };
            let Some(bomb) = bombs.records.get(&carrier) else {
                continue;
            };
            let center = object_get_coords(entity, resolved_terrain.as_ref());
            let mut seen_by = house_bit(order, bomb.planter_house);
            for &(house, detector, range) in &detectors {
                if seen_by & house == 0 && within_bomb_sight(detector, center, range) {
                    seen_by |= house;
                }
            }
            refreshed.push((carrier, seen_by));
        }
        for (carrier, seen_by) in refreshed {
            if let Some(bomb) = bombs.records.get_mut(&carrier)
                && bomb.seen_by != seen_by
            {
                log::info!(
                    "BOMB {carrier} seen by {:#x} (was {:#x})",
                    seen_by,
                    bomb.seen_by
                );
                bomb.seen_by = seen_by;
                if let Some(entity) = substrate.entities.get_mut(carrier)
                    && let Some(cached) = entity.bomb_mut()
                {
                    cached.seen_by = seen_by;
                }
            }
        }
    }
}

pub(crate) fn bomb_attach(
    object_substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    bombs: &mut crate::sim::bomb::BombList,
    binary_frame: u32,
    planter: u64,
    target: Option<u64>,
    weapon: Option<InternedId>,
    rules: &RuleSet,
) {
    let ares = rules.ares_form();

    let substrate = &*object_substrate;
    let live = |id| {
        substrate
            .entities
            .get(id)
            .filter(|entity| entity.lifecycle.object_alive())
    };
    let Some(planter_entity) = live(planter) else {
        return;
    };
    if !ares && planter_entity.category() != EntityCategory::Infantry {
        return;
    }
    let planter_house = planter_entity.owner();
    let Some(target) = target else {
        return;
    };
    let Some(carrier) = live(target) else {
        return;
    };
    if bombs.records.contains_key(&target) {
        return;
    }
    let position = carrier.position;
    let world_z_leptons =
        crate::sim::movement::ground_pose::object_world_z_leptons(carrier, terrain);
    let start_frame = binary_frame as i32;

    let (weapon, death_bomb, ticking_sound, delay, attach_sound) = if ares {
        let settings = ivan_bomb_settings(interner, weapon, rules);
        let death_bomb = if alliances.is_allied(interner, planter_house, carrier.owner()) {
            settings.death_bomb_on_allies
        } else {
            settings.death_bomb
        };
        (
            weapon,
            death_bomb,
            settings
                .ticking_sound
                .clone()
                .unwrap_or_else(|| rules.general.bomb_ticking_sound.clone()),
            settings
                .delay
                .unwrap_or(rules.combat_damage.ivan_timed_delay),
            settings
                .attach_sound
                .clone()
                .unwrap_or_else(|| rules.general.bomb_attach_sound.clone()),
        )
    } else {

        (
            None,
            false,
            rules.general.bomb_ticking_sound.clone(),
            rules.combat_damage.ivan_timed_delay,
            rules.general.bomb_attach_sound.clone(),
        )
    };
    let end_frame = start_frame.wrapping_add(delay);
    let bomb = Bomb {
        planter: Some(planter),
        planter_house,
        start_frame,
        end_frame,
        ticking_sound,
        seen_by: 0,
        weapon,
        death_bomb,
    };

    sounds.emit(SimSoundEvent::ObjectSoundDetached {
        owner: ticking_sound_owner(target),
    });
    bombs.records.insert(target, bomb.clone());
    if let Some(carrier) = object_substrate.entities.get_mut(target) {
        carrier.attach_bomb(bomb);
    }
    bombs.carriers.insert(target);

    bombs.visibility_countdown = 1;
    log::info!(
        "BOMB {target} planted by {planter} ({}), fuse {start_frame}..{}",
        interner.resolve(planter_house),
        end_frame,
    );

    if let Some(sound_id) = attach_sound {
        sounds.emit(SimSoundEvent::VocAt {
            sound_id: rules.sound_name(&sound_id),
            audible_to: Some([planter_house, planter_house]),
            rx: position.rx(),
            ry: position.ry(),
            sub_x: position.sub_x(),
            sub_y: position.sub_y(),
            world_z_leptons,
        });
    }
}

pub(crate) fn ares_ivan_bomb_detonation(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    bombs: &mut crate::sim::bomb::BombList,
    binary_frame: u32,
    detonation: &crate::sim::projectile::ProjectileDetonation,
    rules: &RuleSet,
) {
    use crate::sim::projectile::ProjectileTarget;
    let owner = detonation.source_id;
    if !substrate.entities.contains(owner) {
        return;
    }
    let Some(weapon) = detonation.payload.installed_weapon() else {
        log::warn!("IvanBomb bullet without attached WeaponType.");
        return;
    };
    let Some(warhead) = interner.warhead_type(detonation.payload.warhead, rules) else {
        return;
    };
    if warhead.cell_spread_f64 < 0.5 {
        if let ProjectileTarget::Entity(target) = detonation.target {
            bomb_attach(
                substrate,
                interner,
                alliances,
                sounds,
                terrain,
                bombs,
                binary_frame,
                owner,
                Some(target),
                Some(weapon),
                rules,
            );
        }
        return;
    }

    let target = match detonation.target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            Some(crate::sim::combat::TargetKind::Entity(id))
        }
        ProjectileTarget::Cell { rx, ry } => Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
        ProjectileTarget::None | ProjectileTarget::DummyCell => None,
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let center = target
        .and_then(|target| {
            crate::sim::movement::ground_pose::target_get_coords(
                target,
                &substrate.entities,
                &substrate.voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )
        })
        .unwrap_or(crate::sim::components::DriveCoord {
            x: detonation.impact.x,
            y: detonation.impact.y,
            z: detonation.impact.z,
        });
    let mut victims = Vec::new();
    ares_cell_spread_technos(
        &substrate.occupancy,
        terrain,
        crate::sim::movement::coord_cell(center),
        warhead.cell_spread_f64 as i32 as u32,
        |id| victims.push(id),
    );
    for victim in victims {

        if victim != owner {
            bomb_attach(
                substrate,
                interner,
                alliances,
                sounds,
                terrain,
                bombs,
                binary_frame,
                owner,
                Some(victim),
                Some(weapon),
                rules,
            );
        }
    }
}

impl Simulation {

    pub fn bomb_detachable(&self, carrier: u64, rules: &RuleSet) -> bool {
        bomb_detachable(&self.substrate.entities, &self.interner, carrier, rules)
    }
}

pub fn bomb_detachable(
    entities: &EntityStore,
    interner: &StringInterner,
    carrier: u64,
    rules: &RuleSet,
) -> bool {
    if rules.ares_form()
        && let Some(bomb) = entities.get(carrier).and_then(|entity| entity.bomb())
    {
        return bomb.ares_settings(interner, rules).detachable;
    }
    true
}

impl Simulation {

    pub fn bomb_clock_frame(&self, carrier: u64, rules: &RuleSet, frames: usize) -> Option<i32> {
        bomb_clock_frame(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            carrier,
            rules,
            frames,
        )
    }
}

pub fn bomb_clock_frame(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    carrier: u64,
    rules: &RuleSet,
    frames: usize,
) -> Option<i32> {
    let frame = binary_frame as i32;
    if rules.ares_form() {
        bomb_clock(entities, interner, carrier, rules)?.frame(frame, frames)
    } else {
        let bomb = entities.get(carrier)?.bomb()?;
        bomb.clock_frame(
            frame,
            rules.combat_damage.ivan_timed_delay,
            rules.combat_damage.ivan_icon_flicker_rate,
        )
    }
}

impl Simulation {

    pub fn bomb_clock(&self, carrier: u64, rules: &RuleSet) -> Option<BombClock> {
        bomb_clock(&self.substrate.entities, &self.interner, carrier, rules)
    }
}

pub fn bomb_clock(
    entities: &EntityStore,
    interner: &StringInterner,
    carrier: u64,
    rules: &RuleSet,
) -> Option<BombClock> {
    let bomb = entities.get(carrier)?.bomb()?;
    let settings = bomb.ares_settings(interner, rules);
    Some(BombClock {
        start_frame: bomb.start_frame,
        death_bomb: bomb.death_bomb,
        delay: settings
            .delay
            .unwrap_or(rules.combat_damage.ivan_timed_delay),
        rate: settings
            .flicker_rate
            .unwrap_or(rules.combat_damage.ivan_icon_flicker_rate),
    })
}

impl Simulation {

    pub fn bomb_images<'r>(&self, carrier: u64, rules: &'r RuleSet) -> &'r [String] {
        bomb_images(&self.substrate.entities, &self.interner, carrier, rules)
    }
}

pub fn bomb_images<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    carrier: u64,
    rules: &'r RuleSet,
) -> &'r [String] {
    entities
        .get(carrier)
        .and_then(|entity| entity.bomb())
        .map_or(&[], |bomb| &bomb.ares_settings(interner, rules).image)
}

impl Simulation {

    pub(crate) fn bomb_detonate_on_sell(
        &mut self,
        carrier: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let sells = self
            .substrate
            .entities
            .get(carrier)
            .and_then(|entity| entity.bomb())
            .is_some_and(|bomb| bomb.ares_settings(&self.interner, rules).detonate_on_sell);
        if sells {
            self.bomb_detonate(carrier, rules, overlay_registry, frame_effects);
        }
        self.substrate
            .entities
            .get(carrier)
            .is_some_and(|entity| entity.lifecycle.object_alive())
    }
}

pub(crate) fn transfer_ivan_bomb(
    entities: &mut EntityStore,
    sounds: &mut FrameChannel<SimSoundEvent>,
    bombs: &mut crate::sim::bomb::BombList,
    from: u64,
    to: u64,
) {
    if entities.get(to).is_none() || bombs.records.contains_key(&to) {
        return;
    }
    let Some(bomb) = bombs.records.remove(&from) else {
        return;
    };
    bombs.carriers.remove(&from);
    if let Some(entity) = entities.get_mut(from) {
        entity.clear_bomb();
    }
    sounds.emit(SimSoundEvent::ObjectSoundDetached {
        owner: ticking_sound_owner(from),
    });
    if let Some(entity) = entities.get_mut(to) {
        bombs.records.insert(to, bomb.clone());
        entity.attach_bomb(bomb);
    }
    bombs.carriers.insert(to);
    log::info!("BOMB moved from {from} to {to}");
}

impl Simulation {

    pub(crate) fn bomb_defuse(
        substrate: &mut ObjectSubstrate,
        bombs: &mut BombList,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        carrier: u64,
    ) {
        if bombs.records.remove(&carrier).is_some() {
            bombs.carriers.remove(&carrier);
            if let Some(entity) = substrate.entities.get_mut(carrier) {
                entity.clear_bomb();
                sound_events.emit(SimSoundEvent::ObjectSoundDetached {
                    owner: ticking_sound_owner(carrier),
                });
            }
        }
    }

    pub(crate) fn bomb_planter_expired(
        substrate: &mut ObjectSubstrate,
        bombs: &mut BombList,
        expired: u64,
    ) {
        for (&carrier, bomb) in bombs.records.iter_mut() {

            if bomb.planter == Some(expired) {
                bomb.planter = None;
                if let Some(entity) = substrate.entities.get_mut(carrier)
                    && let Some(cached) = entity.bomb_mut()
                {
                    cached.planter = None;
                }
            }
        }
    }

    fn take_bomb_blast(
        interner: &StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        bombs: &mut BombList,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        carrier: u64,
        rules: &RuleSet,
    ) -> Option<BombBlast> {
        let bomb = bombs.records.remove(&carrier)?;
        bombs.carriers.remove(&carrier);
        if let Some(entity) = substrate.entities.get_mut(carrier) {
            entity.clear_bomb();
        }
        let entity = substrate.entities.get(carrier)?;
        if entity.lifecycle.in_limbo() {
            log::info!("BOMB {carrier} went off in limbo, silently");

            sound_events.emit(SimSoundEvent::ObjectSoundDetached {
                owner: ticking_sound_owner(carrier),
            });
            return None;
        }
        log::info!(
            "BOMB {carrier} goes off at frame {} (source {:?})",
            session.binary_frame(),
            bomb.planter,
        );
        let bridge_hut = entity.category() == EntityCategory::Structure
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.bridge_repair_hut);

        let (damage, warhead, bridge_hut) = if rules.ares_form() {
            let settings = bomb.ares_settings(interner, rules);
            (
                settings.damage.unwrap_or(rules.combat_damage.ivan_damage),
                settings
                    .warhead
                    .clone()
                    .unwrap_or_else(|| rules.combat_damage.ivan_warhead.clone()),
                bridge_hut && settings.destroys_bridges,
            )
        } else {
            (
                rules.combat_damage.ivan_damage,
                rules.combat_damage.ivan_warhead.clone(),
                bridge_hut,
            )
        };
        let location = object_location(entity, resolved_terrain.as_ref());
        Some(BombBlast {
            source: bomb.planter.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
            location: ProjectileCoord::new(location.x, location.y, location.z),
            bridge_hut,
            damage,
            warhead,
        })
    }

    pub(crate) fn bomb_fuse_step(
        &mut self,
        carrier: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(carrier) else {
            return false;
        };
        let expired = entity
            .bomb()
            .is_some_and(|bomb| bomb.expired(self.session.binary_frame() as i32));
        if !expired || entity.lifecycle.in_limbo() {
            return false;
        }
        self.bomb_detonate(carrier, rules, overlay_registry, frame_effects)
    }

    pub fn bomb_detonate_action(&self, carrier: u64, rules: &RuleSet) -> bool {
        bomb_detonate_action(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            carrier,
            rules,
        )
    }
}

pub fn bomb_detonate_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    carrier: u64,
    rules: &RuleSet,
) -> bool {
    let Some(bomb) = entities.get(carrier).and_then(|entity| entity.bomb()) else {
        return false;
    };
    let combat = &rules.combat_damage;
    if !control_projection(session, houses).can_order(bomb.house()) {
        return false;
    }
    if rules.ares_form() {
        return bomb.ares_settings(interner, rules).can_detonate(
            bomb.is_death_bomb(),
            combat.can_detonate_time_bomb,
            combat.can_detonate_death_bomb,
        );
    }
    if bomb.is_death_bomb() {
        combat.can_detonate_death_bomb
    } else {
        combat.can_detonate_time_bomb
    }
}

impl Simulation {

    pub(crate) fn execute_detonate_event(
        &mut self,
        carrier: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {

        let Some(entity) = self.substrate.entities.get(carrier) else {
            return false;
        };
        let armed = entity.bomb().is_some();
        self.planning_detach_actor(carrier);
        if !armed {
            return false;
        }
        self.bomb_detonate(carrier, rules, overlay_registry, frame_effects);
        true
    }

    pub(crate) fn bomb_detonate(
        &mut self,
        carrier: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(blast) = Self::take_bomb_blast(
            &self.interner,
            &self.session,
            &mut self.substrate,
            &self.resolved_terrain,
            &mut self.bombs,
            &mut self.sound_events,
            carrier,
            rules,
        ) else {
            return false;
        };
        let Some(warhead) = blast.warhead(rules) else {
            self.sound_events.emit(SimSoundEvent::ObjectSoundDetached {
                owner: ticking_sound_owner(carrier),
            });
            return false;
        };
        let origin = blast.origin(&mut self.interner, warhead);
        let receipt = apply_area_damage(
            self,
            rules,
            overlay_registry,
            blast.location,
            blast.damage,
            warhead,
            true,
            origin,
            frame_effects,
        );
        receipt.bridge_state_changed
            | self.bomb_blast_tail(
                &blast,
                carrier,
                warhead,
                rules,
                receipt.crit_active,
                frame_effects,
            )
    }

    pub(crate) fn bomb_detonate_in_run(
        &mut self,
        run: &mut ReceiverRun,
        carrier: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        pings: &mut Vec<UnderAttackEvent>,
    ) -> Option<DeathEffects> {
        let blast = Self::take_bomb_blast(
            &self.interner,
            &self.session,
            &mut self.substrate,
            &self.resolved_terrain,
            &mut self.bombs,
            &mut self.sound_events,
            carrier,
            rules,
        )?;
        let Some(warhead) = blast.warhead(rules) else {
            self.sound_events.emit(SimSoundEvent::ObjectSoundDetached {
                owner: ticking_sound_owner(carrier),
            });
            return None;
        };
        let origin = blast.origin(&mut self.interner, warhead);
        let (mut effects, crit_active, _area_result) = apply_area_damage_in_run(
            self,
            run,
            rules,
            overlay_registry,
            blast.location,
            blast.damage,
            warhead,
            true,
            origin,
            pings,
        );
        effects.bridge_state_changed |=
            self.bomb_blast_tail(&blast, carrier, warhead, rules, crit_active, run.effects());
        Some(effects)
    }

    fn bomb_blast_tail(
        &mut self,
        blast: &BombBlast,
        carrier: u64,
        warhead: &WarheadType,
        rules: &RuleSet,
        crit_active: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let land = crate::sim::combat::detonation_anim::land_at(
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            blast.location,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut self.interner,
            &mut self.scenario_rng,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            &self.lightning_storm,
            rules,
            warhead,
            blast.damage,
            land,
            blast.location,
            blast.location,
            crit_active,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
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
                &mut self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                effect,
            );
        }
        let bridge_changed = if blast.bridge_hut {
            let (rx, ry, ..) = crate::sim::combat::projectile_impact_cell(blast.location);
            crate::sim::world::bridge_orchestrator::dispatch_bridge_collapse_from_hut_with_overlay_registry(
                self,
                rules,
                (rx, ry),
                frame_effects,
            )
        } else {
            false
        };
        self.sound_events.emit(SimSoundEvent::ObjectSoundDetached {
            owner: ticking_sound_owner(carrier),
        });
        bridge_changed
    }
}

fn ivan_bomb_settings<'r>(
    interner: &StringInterner,
    weapon: Option<InternedId>,
    rules: &'r RuleSet,
) -> &'r AresIvanBomb {
    static CONSTRUCTED: AresIvanBomb = AresIvanBomb::CONSTRUCTED;
    weapon
        .and_then(|weapon| interner.weapon_type(weapon, rules))
        .map_or(&CONSTRUCTED, |weapon| &weapon.ares_ivan_bomb)
}

impl BombBlast {

    fn warhead<'r>(&self, rules: &'r RuleSet) -> Option<&'r WarheadType> {
        self.warhead.as_deref().and_then(|name| rules.warhead(name))
    }

    fn origin(
        &self,
        interner: &mut crate::sim::intern::StringInterner,
        warhead: &WarheadType,
    ) -> (u64, Option<InternedId>, InternedId) {
        (self.source, None, interner.intern(&warhead.id))
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "bomb_tests.rs"]
mod tests;

fn ares_clock_frame(
    start_frame: i32,
    death_bomb: bool,
    frame: i32,
    frames: i32,
    delay: i32,
    rate: i32,
) -> Option<i32> {
    if frames < 2 {
        return Some(0);
    }
    if death_bomb {
        return Some(frames - 1);
    }
    let elapsed = frame.wrapping_sub(start_frame);
    let stages = frames / 2;
    let last = stages - 1;
    if rate < 1 {
        return Some(elapsed.checked_div(delay / (stages * 2))?.min(last));
    }
    let stage = elapsed.checked_div(delay / stages)?.min(last);
    let blink = frame.checked_rem(rate.wrapping_mul(2))? >= rate;
    Some(stage.wrapping_mul(2) + i32::from(blink))
}

#[derive(Clone, Copy, Debug)]
pub struct BombClock {
    start_frame: i32,
    death_bomb: bool,
    delay: i32,
    rate: i32,
}

impl BombClock {

    pub fn frame(self, binary_frame: i32, frames: usize) -> Option<i32> {

        let frames = i32::from(i16::try_from(frames).unwrap_or(i16::MAX));
        ares_clock_frame(
            self.start_frame,
            self.death_bomb,
            binary_frame,
            frames,
            self.delay,
            self.rate,
        )
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "bomb_detonate_tests.rs"]
pub(crate) mod detonate_tests;
