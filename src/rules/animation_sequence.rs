use std::collections::BTreeMap;

const INFANTRY_FACINGS: u8 = 8;

const DEFAULT_STAND_FRAME_DELAY: u16 = 1;

const DEFAULT_WALK_FRAME_DELAY: u16 = 3;

const DEFAULT_IDLE_FRAME_DELAY: u16 = 3;

const DEFAULT_DIE_FRAME_DELAY: u16 = 1;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SequenceKind {

    Stand,

    Walk,

    Prone,

    Crawl,

    Attack,

    FireProne,

    Down,

    Up,

    Idle1,

    Idle2,

    Die1,

    Die2,

    Die3,

    Die4,

    Die5,

    Cheer,

    Paradrop,

    Panic,

    Deploy,

    Undeploy,

    Deployed,

    DeployedFire,

    DeployedIdle,

    SecondaryFire,

    SecondaryProne,

    Swim,

    Fly,

    FireFly,

    Hover,

    Tread,

    WetAttack,

    WetIdle1,

    WetIdle2,

    Shovel,

    AirDeathStart,

    AirDeathFalling,

    AirDeathFinish,
}

impl SequenceKind {

    pub fn from_native_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "ready" | "guard" => Self::Stand,
            "prone" => Self::Prone,
            "walk" => Self::Walk,
            "fireup" => Self::Attack,
            "fireprone" => Self::FireProne,
            "secondaryfire" => Self::SecondaryFire,
            "secondaryprone" => Self::SecondaryProne,
            "down" => Self::Down,
            "crawl" => Self::Crawl,
            "up" => Self::Up,
            "idle1" => Self::Idle1,
            "idle2" => Self::Idle2,
            "die1" => Self::Die1,
            "die2" => Self::Die2,
            "die3" => Self::Die3,
            "die4" => Self::Die4,
            "die5" => Self::Die5,
            "deploy" => Self::Deploy,
            "deployed" => Self::Deployed,
            "deployedfire" => Self::DeployedFire,
            "deployedidle" => Self::DeployedIdle,
            "undeploy" => Self::Undeploy,
            "paradrop" => Self::Paradrop,
            "cheer" => Self::Cheer,
            "panic" => Self::Panic,
            "shovel" => Self::Shovel,
            "fly" => Self::Fly,
            "hover" => Self::Hover,
            "firefly" => Self::FireFly,
            "tread" => Self::Tread,
            "swim" => Self::Swim,
            "wetattack" => Self::WetAttack,
            "wetidle1" => Self::WetIdle1,
            "wetidle2" => Self::WetIdle2,
            "airdeathstart" => Self::AirDeathStart,
            "airdeathfalling" => Self::AirDeathFalling,
            "airdeathfinish" => Self::AirDeathFinish,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LoopMode {

    Loop,

    HoldLast,

    TransitionTo(SequenceKind),
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum FacingSlots {

    #[default]
    InfantryTable,

    VehicleOctant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SequenceDef {

    pub start_frame: u16,

    pub frame_count: u16,

    pub facings: u8,

    pub facing_multiplier: u16,

    pub frame_delay: u16,

    pub normalized: bool,

    #[serde(default)]
    pub completion_facing: Option<u8>,

    pub loop_mode: LoopMode,

    pub facing_slots: FacingSlots,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SequenceSet {
    sequences: BTreeMap<SequenceKind, SequenceDef>,

    #[serde(default)]
    infantry_actions: Option<Vec<crate::rules::infantry_sequence::InfantrySequenceEntry>>,

    #[serde(default)]
    shp_vehicle_cadence: Option<FootBodyCadence>,

    #[serde(default)]
    shp_vehicle_death: Option<ShpVehicleDeathFrames>,

    #[serde(default)]
    shp_vehicle_fire: Option<ShpVehicleFireFrames>,

    #[serde(default)]
    shp_vehicle_turret: Option<ShpVehicleTurret>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShpVehicleDeathFrames {
    start: i32,
    frames: i32,
    rate: i32,
}

impl ShpVehicleDeathFrames {
    pub(crate) const fn new(start: i32, frames: i32, rate: i32) -> Self {
        Self {
            start,
            frames,
            rate: if rate < 1 { 1 } else { rate },
        }
    }

    pub fn image(self, counter: i32) -> i32 {
        let step = counter / self.rate;
        self.start
            .wrapping_add(step.min(self.frames.wrapping_sub(1)))
    }

    pub fn images(self) -> std::ops::Range<i32> {
        self.start..self.start.saturating_add(self.frames.max(0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShpVehicleFireFrames {
    start: i32,
    frames: i32,
}

impl ShpVehicleFireFrames {
    pub(crate) const fn new(start: i32, frames: i32) -> Self {
        Self { start, frames }
    }

    pub fn image(self, slot: i32, counter: i32) -> i32 {
        self.start
            .wrapping_add(self.frames.wrapping_mul(slot))
            .wrapping_add(counter / 2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShpVehicleTurret {

    pub start_frame: u16,

    pub facings: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FootBodyCadence {
    pub walk_rate: i32,
    pub idle_rate: i32,
}

impl FootBodyCadence {
    pub const fn native_defaults() -> Self {
        Self {
            walk_rate: 1,
            idle_rate: 0,
        }
    }
}

impl Default for FootBodyCadence {
    fn default() -> Self {
        Self::native_defaults()
    }
}

impl SequenceSet {

    pub fn new() -> Self {
        Self {
            sequences: BTreeMap::new(),
            infantry_actions: None,
            shp_vehicle_cadence: None,
            shp_vehicle_death: None,
            shp_vehicle_fire: None,
            shp_vehicle_turret: None,
        }
    }

    pub(crate) fn set_infantry_actions(
        &mut self,
        actions: Vec<crate::rules::infantry_sequence::InfantrySequenceEntry>,
    ) {
        assert!(matches!(actions.len(), 42 | 43));
        self.infantry_actions = Some(actions);
    }

    pub fn infantry_action(
        &self,
        action: i32,
    ) -> Option<&crate::rules::infantry_sequence::InfantrySequenceEntry> {
        self.infantry_actions
            .as_ref()?
            .get(usize::try_from(action).ok()?)
    }

    pub fn infantry_actions(
        &self,
    ) -> Option<&[crate::rules::infantry_sequence::InfantrySequenceEntry]> {
        self.infantry_actions.as_deref()
    }

    pub fn set_shp_vehicle_cadence(&mut self, cadence: FootBodyCadence) {
        self.shp_vehicle_cadence = Some(cadence);
    }

    pub fn shp_vehicle_cadence(&self) -> Option<FootBodyCadence> {
        self.shp_vehicle_cadence
    }

    pub(crate) fn set_shp_vehicle_death(&mut self, death: ShpVehicleDeathFrames) {
        self.shp_vehicle_death = Some(death);
    }

    pub fn shp_vehicle_death(&self) -> Option<ShpVehicleDeathFrames> {
        self.shp_vehicle_death
    }

    pub(crate) fn set_shp_vehicle_fire(&mut self, fire: ShpVehicleFireFrames) {
        self.shp_vehicle_fire = Some(fire);
    }

    pub fn shp_vehicle_fire(&self) -> Option<ShpVehicleFireFrames> {
        self.shp_vehicle_fire
    }

    pub(crate) fn set_shp_vehicle_turret(&mut self, turret: ShpVehicleTurret) {
        self.shp_vehicle_turret = Some(turret);
    }

    pub fn shp_vehicle_turret(&self) -> Option<ShpVehicleTurret> {
        self.shp_vehicle_turret
    }

    pub fn insert(&mut self, kind: SequenceKind, def: SequenceDef) {
        self.sequences.insert(kind, def);
    }

    pub fn get(&self, kind: &SequenceKind) -> Option<&SequenceDef> {
        self.sequences.get(kind)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sequences.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.sequences.is_empty()
    }
}

pub(crate) fn build_animation_sequence_catalog(
    rules: &crate::rules::ruleset::RuleSet,
) -> BTreeMap<String, SequenceSet> {
    let mut catalog = BTreeMap::new();

    for type_id in &rules.infantry_ids {
        let Some(object) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Infantry, type_id)
        else {
            continue;
        };

        let sequence_set = object
            .infantry_sequence_bank()
            .expect("InfantryType constructor owns a sequence bank")
            .sequence_set();
        catalog.insert(object.id.clone(), sequence_set);
    }

    for type_id in &rules.building_ids {
        let Some(object) = rules.object(type_id) else {
            continue;
        };
        catalog.insert(object.id.clone(), default_building_sequences());
    }

    for type_id in rules.vehicle_ids.iter().chain(&rules.aircraft_ids) {
        let Some(object) = rules.object(type_id) else {
            continue;
        };
        let Some(art) = rules
            .art()
            .resolve_metadata_entry(&object.id, &object.image)
        else {
            continue;
        };

        if object.category != crate::rules::object_type::ObjectCategory::Vehicle
            && (art.voxel || (art.walk_frames.is_none() && art.firing_frames.is_none()))
        {
            continue;
        }
        let cadence = FootBodyCadence {
            walk_rate: object.walk_rate,
            idle_rate: object.idle_rate,
        };
        catalog.insert(
            object.id.clone(),
            crate::rules::shp_vehicle_sequence::build_shp_vehicle_sequences(
                art,
                cadence,
                if object.category == crate::rules::object_type::ObjectCategory::Vehicle {
                    Some(
                        rules
                            .unit_shp_read_state(&object.id)
                            .expect("registered UnitType retains its constructor/ART read state"),
                    )
                } else {
                    None
                },
                object.has_turret,
            ),
        );
    }

    catalog
}

pub fn default_infantry_sequences() -> SequenceSet {
    let mut set: SequenceSet = SequenceSet::new();

    set.set_infantry_actions(vec![
        crate::rules::infantry_sequence::InfantrySequenceEntry::default(); 42
    ]);

    set.insert(
        SequenceKind::Stand,
        SequenceDef {
            start_frame: 0,
            frame_count: 1,
            facings: INFANTRY_FACINGS,
            facing_multiplier: 1,
            frame_delay: DEFAULT_STAND_FRAME_DELAY,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::Loop,
            facing_slots: FacingSlots::InfantryTable,
        },
    );
    set.insert(
        SequenceKind::Walk,
        SequenceDef {
            start_frame: 8,
            frame_count: 6,
            facings: INFANTRY_FACINGS,
            facing_multiplier: 6,
            frame_delay: DEFAULT_WALK_FRAME_DELAY,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::Loop,
            facing_slots: FacingSlots::InfantryTable,
        },
    );
    set.insert(
        SequenceKind::Idle1,
        SequenceDef {
            start_frame: 56,
            frame_count: 15,
            facings: 1,
            facing_multiplier: 0,
            frame_delay: DEFAULT_IDLE_FRAME_DELAY,
            normalized: true,
            completion_facing: None,
            loop_mode: LoopMode::TransitionTo(SequenceKind::Stand),
            facing_slots: FacingSlots::InfantryTable,
        },
    );
    set.insert(
        SequenceKind::Idle2,
        SequenceDef {
            start_frame: 71,
            frame_count: 15,
            facings: 1,
            facing_multiplier: 0,
            frame_delay: DEFAULT_IDLE_FRAME_DELAY,
            normalized: true,
            completion_facing: None,
            loop_mode: LoopMode::TransitionTo(SequenceKind::Stand),
            facing_slots: FacingSlots::InfantryTable,
        },
    );
    set.insert(
        SequenceKind::Die1,
        SequenceDef {
            start_frame: 86,
            frame_count: 15,
            facings: 1,
            facing_multiplier: 0,
            frame_delay: DEFAULT_DIE_FRAME_DELAY,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::HoldLast,
            facing_slots: FacingSlots::InfantryTable,
        },
    );
    set.insert(
        SequenceKind::Die2,
        SequenceDef {
            start_frame: 101,
            frame_count: 15,
            facings: 1,
            facing_multiplier: 0,
            frame_delay: DEFAULT_DIE_FRAME_DELAY,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::HoldLast,
            facing_slots: FacingSlots::InfantryTable,
        },
    );

    set
}

pub fn default_building_sequences() -> SequenceSet {
    let mut set: SequenceSet = SequenceSet::new();

    set.insert(
        SequenceKind::Stand,
        SequenceDef {
            start_frame: 0,
            frame_count: 1,
            facings: 1,
            facing_multiplier: 0,
            frame_delay: DEFAULT_STAND_FRAME_DELAY,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::Loop,
            facing_slots: FacingSlots::InfantryTable,
        },
    );

    set
}
