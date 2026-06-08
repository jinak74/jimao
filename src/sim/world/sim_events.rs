use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::SoundName;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::combat::combat_weapon::WeaponSlot;
use crate::sim::components::DriveCoord;
use crate::sim::components::Position;
use crate::sim::intern::InternedId;
use crate::sim::radar::RadarEventRequest;
use crate::util::fixed_math::SimFixed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllianceEva {

    Formed,

    EnemyFormed,

    Requesting,

    Requested,

    Broken,
}

impl AllianceEva {
    pub fn event(self) -> &'static str {
        match self {
            Self::Formed => "EVA_AllianceFormed",
            Self::EnemyFormed => "EVA_EnemyAllianceFormed",
            Self::Requesting => "EVA_RequestingAlliance",
            Self::Requested => "EVA_AllianceRequested",
            Self::Broken => "EVA_AllianceBroken",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AresTechCaptureLines {
    pub lost_eva_event: Option<InternedId>,
    pub message_lost: Option<InternedId>,
    pub message_capture: Option<InternedId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AresUnitLostLine {

    pub eva: InternedId,

    pub radar_event: bool,
}

#[derive(Debug, Clone)]
pub enum TriggerSoundTarget {
    Centered,
    Eva,
    Coordinate {
        coordinate: DriveCoord,
        flags: u32,
    },
    Object {
        owner: u64,
        world: crate::sim::anim_class::AnimWorldCoord,
    },
}

#[derive(Debug, Clone)]
pub enum SimSoundEvent {
    TriggerAudio {
        reference: crate::rules::sound_ini::SoundReference,
        target: TriggerSoundTarget,
    },

    PlanningNodeAdded { owner: InternedId },

    TriggerEva { index: i32 },

    UnitVoiceVisit { owner: u64 },

    UnitVoiceRequested { owner: u64, sound_id: SoundName },

    UnitVoiceDestroyed { owner: u64 },

    UnitVoiceMoved { from: u64, to: u64 },

    ObjectSoundStarted {
        owner: u64,
        sound_id: InternedId,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    AnimationStarted {
        anim_id: crate::sim::anim_class::AnimId,
        sound_id: SoundName,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    AnimationStopped {
        anim_id: crate::sim::anim_class::AnimId,
        stop_sound_id: Option<InternedId>,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    GattlingLoop {
        owner: u64,
        sound_id: SoundName,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    GattlingLoopStop { owner: u64 },

    GattlingLoopRelease { owner: u64 },

    ObjectSoundReleased { owner: u64 },

    ObjectSoundDetached { owner: u64 },

    AircraftPhase {
        sound_id: InternedId,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    EntityDied {
        die_sound_id: SoundName,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    EntityCrushed {
        crush_sound_id: InternedId,

        world: crate::sim::anim_class::AnimWorldCoord,
    },

    EntityDeployed {
        deploy_sound_id: InternedId,

        world: crate::sim::anim_class::AnimWorldCoord,
    },

    EntityUndeployed {
        undeploy_sound_id: InternedId,

        world: crate::sim::anim_class::AnimWorldCoord,
    },

    BuildingComplete {
        owner: InternedId,
        type_id: InternedId,
    },

    UnitComplete {
        owner: InternedId,
        radar: RadarEventRequest,
        type_id: InternedId,
    },

    MatchOutcome {
        owner: InternedId,
        kind: crate::sim::house_state::HouseOutcomeKind,
    },

    WallSold { receiver: InternedId },

    CannotDeployHere { owner: InternedId },

    ProductionRefused { owner: InternedId },

    BuildingPlaced {
        owner: InternedId,
        building_type: InternedId,
    },

    ChronoTeleport {
        sound_id: InternedId,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    CloakSound {
        sound_id: SoundName,
        rx: u16,
        ry: u16,
        sub_x: SimFixed,
        sub_y: SimFixed,
        world_z_leptons: i32,
    },

    WallCrushed {
        sound_id: SoundName,
        rx: u16,
        ry: u16,
        sub_x: SimFixed,
        sub_y: SimFixed,
        world_z_leptons: i32,
    },

    VocCentered { sound_id: SoundName },

    VocCenteredIndex { index: i32 },

    VocAt {
        sound_id: SoundName,
        audible_to: Option<[InternedId; 2]>,
        rx: u16,
        ry: u16,
        sub_x: SimFixed,
        sub_y: SimFixed,
        world_z_leptons: i32,
    },

    VocAtCoord {
        sound_id: SoundName,
        coordinate: DriveCoord,
        flags: u32,
    },

    VocStopAtCoord { coordinate: DriveCoord, flags: u32 },

    UnitPromoted {
        owner: InternedId,
        sound_id: Option<InternedId>,
        type_id: InternedId,

        world: crate::sim::anim_class::AnimWorldCoord,

        eva: Option<InternedId>,
    },

    UnderAttack {
        rx: u16,
        ry: u16,
        owner: InternedId,
        miner: bool,
        radar: RadarEventRequest,
    },

    AllyUnderAttack {
        owner: InternedId,
        radar: RadarEventRequest,
    },

    UnitLost {
        owner: InternedId,
        radar: RadarEventRequest,
        type_id: InternedId,

        ares: Option<AresUnitLostLine>,
    },

    HouseEva {
        owner: InternedId,
        event: &'static str,
    },

    StructureSold {
        owner: InternedId,
        type_id: InternedId,
    },

    SellClick { owner: InternedId },

    Repairing {
        owner: InternedId,
        type_id: InternedId,
    },

    UnitRepaired {
        owner: InternedId,
        owner_admitted: bool,
        radar: RadarEventRequest,
    },

    BuildingCaptured {
        old_owner: InternedId,
        new_owner: InternedId,
        tech_building: bool,
        radar: Option<RadarEventRequest>,
        capture_eva_event: Option<InternedId>,

        ares_tech: AresTechCaptureLines,
    },

    BuildingInfiltrated {
        owner: InternedId,
        infiltrator: InternedId,
        effect: crate::sim::spy_infiltration::InfiltrationEffect,
        radar: RadarEventRequest,
    },

    SuperWeaponReady {
        owner: InternedId,
        sw_type: InternedId,
    },

    SuperWeaponStatusChanged {
        owner: InternedId,
        sw_type: InternedId,
    },

    SuperWeaponDetected {
        owner: InternedId,
        sw_type: InternedId,
    },

    PlayerDefeated { house: InternedId },

    GameSpeedChanged { house: InternedId },

    AllianceChanged {
        owner: InternedId,
        other: InternedId,
        formed: bool,
        line: bool,
        eva: Option<AllianceEva>,
    },

    SuperWeaponActivation {
        sw_type: InternedId,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    SuperWeaponLaunched {
        owner: InternedId,
        sw_type: InternedId,

        world: crate::sim::anim_class::AnimWorldCoord,
    },

    NuclearLaunchFinished {
        owner: InternedId,
        sw_type: InternedId,
    },

    RadarEvent { radar: RadarEventRequest },

    LightningStormBegan,

    LightningStormApproaching,

    LightningStormRefused { owner: InternedId },

    PsychicDominatorRefused { owner: InternedId },

    SuperWeaponInsufficientFunds {
        owner: InternedId,
        sw_type: InternedId,
    },

    StructureGarrisoned {
        owner: InternedId,
        type_id: InternedId,
    },

    StructureAbandoned {
        owner: InternedId,
        radar: crate::sim::radar::RadarEventRequest,

        type_id: InternedId,
    },

    BuildingGarrisonedSfx {
        owner: InternedId,
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    BunkerWallsUp {
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    BunkerWallsDown {
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    ChuteSound {
        world: crate::sim::anim_class::AnimWorldCoord,
    },

    BridgeRepaired {
        world: crate::sim::anim_class::AnimWorldCoord,
        radar: Option<RadarEventRequest>,
    },

    AresSuperWeaponRefused {
        owner: InternedId,
        sw_type: InternedId,
    },

    AresSuperWeaponFinished {
        owner: InternedId,
        sw_type: InternedId,
        message: bool,
    },

    AresSuperWeaponActivatedEva { sw_type: InternedId },

    AresSuperWeaponAborted {
        owner: InternedId,
        sw_type: InternedId,
    },

    AresAlliedRadarEvent {
        owner: InternedId,
        radar: RadarEventRequest,
    },

    AresSuperWeaponDrainRefused {
        owner: InternedId,
        sw_type: InternedId,
    },

    AresSuperWeaponActivated {
        owner: InternedId,
        sw_type: InternedId,
    },

    AresLightningStormApproaching {
        owner: InternedId,
        sw_type: InternedId,
    },
}

impl SimSoundEvent {
    pub(crate) fn cloak_sound(sound_id: SoundName, position: &Position) -> Self {
        Self::CloakSound {
            sound_id,
            rx: position.rx(),
            ry: position.ry(),
            sub_x: position.sub_x(),
            sub_y: position.sub_y(),
            world_z_leptons: Self::world_z_leptons(position),
        }
    }

    pub(crate) fn wall_crushed(sound_id: SoundName, position: &Position) -> Self {
        Self::WallCrushed {
            sound_id,
            rx: position.rx(),
            ry: position.ry(),
            sub_x: position.sub_x(),
            sub_y: position.sub_y(),
            world_z_leptons: Self::world_z_leptons(position),
        }
    }

    pub(crate) fn voc_at(sound_id: SoundName, position: &Position) -> Self {
        Self::voc_at_for(sound_id, None, position)
    }

    pub(crate) fn voc_at_location(
        sound_id: SoundName,
        entity: &crate::sim::game_entity::GameEntity,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> Self {
        Self::VocAt {
            sound_id,
            audible_to: None,
            rx: entity.position.rx(),
            ry: entity.position.ry(),
            sub_x: entity.position.sub_x(),
            sub_y: entity.position.sub_y(),
            world_z_leptons: crate::sim::movement::ground_pose::object_location(entity, terrain).z,
        }
    }

    pub(crate) fn voc_at_world_coord(
        sound_id: SoundName,
        coordinate: crate::sim::anim_class::AnimWorldCoord,
    ) -> Self {
        let (rx, ry, sub_x, sub_y, _) = coordinate.to_cell_sub_z();
        Self::VocAt {
            sound_id,
            audible_to: None,
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: coordinate.z,
        }
    }

    pub(crate) fn voc_at_for(
        sound_id: SoundName,
        audible_to: Option<[InternedId; 2]>,
        position: &Position,
    ) -> Self {
        Self::VocAt {
            sound_id,
            audible_to,
            rx: position.rx(),
            ry: position.ry(),
            sub_x: position.sub_x(),
            sub_y: position.sub_y(),
            world_z_leptons: Self::world_z_leptons(position),
        }
    }

    fn world_z_leptons(position: &Position) -> i32 {
        crate::sim::movement::ground_pose::position_world_coord(position).z
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone)]
pub struct FireOriginSnapshot {
    pub facing: u8,
}

#[derive(Debug, Clone)]
pub struct SimFireEvent {

    pub attacker_id: u64,

    #[cfg(any(test, feature = "test-support"))]
    pub weapon_slot: WeaponSlot,

    pub weapon_id: InternedId,

    #[cfg(any(test, feature = "test-support"))]
    pub facing: u8,

    #[cfg(any(test, feature = "test-support"))]
    pub origin_snapshot: FireOriginSnapshot,

    pub target: crate::sim::combat::TargetKind,

    pub report_sound_id: Option<InternedId>,

    pub fire_coord: crate::sim::projectile::ProjectileCoord,

    pub fire_offset_y: i32,

    pub muzzle_anim: Option<InternedId>,

    pub occupied_building: bool,

    pub firer_category: EntityCategory,
}

#[cfg(any(test, feature = "test-support"))]
impl SimFireEvent {

    pub fn for_test(attacker_id: u64) -> Self {
        Self {
            attacker_id,
            weapon_slot: crate::sim::combat::combat_weapon::WeaponSlot::Primary,
            weapon_id: crate::sim::intern::test_intern("TESTWEAPON"),
            facing: 0,
            origin_snapshot: FireOriginSnapshot { facing: 0 },
            target: crate::sim::combat::TargetKind::Cell(0, 0),
            report_sound_id: None,
            fire_coord: crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
            fire_offset_y: 0,
            muzzle_anim: None,
            occupied_building: false,
            firer_category: EntityCategory::Unit,
        }
    }
}
