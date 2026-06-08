use super::*;

pub struct ExplosionEffect {
    pub shp_name: InternedId,
    pub rx: u16,
    pub ry: u16,

    pub sub_x: SimFixed,

    pub sub_y: SimFixed,
    pub z: u8,

    pub world_z: i32,

    pub z_adjust: i32,

    pub owner_house: Option<InternedId>,

    pub death: Option<destruction_effects::DeathAnimSpawn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatLightRequest {

    Impact {
        target_id: Option<u64>,
        damage: i32,
        warhead_ref: InternedId,
        coord: ProjectileCoord,
        force_create: bool,
        flags: u32,
    },

    Spark {
        coord: ProjectileCoord,
        base_size: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenShakeUpdate {
    pub x: Option<i32>,
    pub y: Option<i32>,
}

#[derive(Debug, Clone)]
pub enum SmudgeSpawnRequest {

    AnimMiddle {
        coord: crate::sim::smudge_grid::SimCoord,
        marks: smudge_dispatch::AnimMiddleMarks,
    },

    BuildingCenter {
        rx: u16,
        ry: u16,
        building_z: i32,
        foundation_w: u16,
        foundation_h: u16,
    },

    BuildingSurvivor { cell_rx: u16, cell_ry: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TiberiumReductionRequest {
    pub rx: u16,
    pub ry: u16,
    pub amount: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct UnderAttackEvent {
    pub rx: u16,
    pub ry: u16,

    pub owner: InternedId,
    pub victim_type: InternedId,

    pub own_alert: bool,
    pub line: UnderAttackLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnderAttackLine {

    House { allies: bool },

    OreMiner,
}

#[derive(Debug, Clone)]
pub struct UnitLostEvent {
    pub rx: u16,
    pub ry: u16,
    pub owner: InternedId,

    pub type_id: InternedId,

    pub ares: Option<AresUnitLost>,
}

#[derive(Debug, Clone)]
pub struct AresUnitLost {

    pub eva: String,

    pub radar_event: bool,
}

#[derive(Default)]
pub(crate) struct DeathEffects {

    pub(crate) despawned_ids: Vec<u64>,

    pub(crate) immediate_uninit_ids: Vec<u64>,
    pub(crate) structure_destroyed: bool,
    pub(crate) explosion_effects: Vec<ExplosionEffect>,

    pub(crate) voxel_debris: Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    pub(crate) combat_light_requests: Vec<CombatLightRequest>,

    pub(crate) bridge_state_changed: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) wall_mutations: Vec<WallMutation>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) cell_target_detaches: Vec<combat_aoe::CellTargetDetach>,

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) tiberium_reduction_requests: Vec<TiberiumReductionRequest>,
    pub(crate) death_sounds: Vec<(
        crate::rules::ruleset::SoundName,
        crate::sim::anim_class::AnimWorldCoord,
    )>,
    pub(crate) smudge_spawn_requests: Vec<SmudgeSpawnRequest>,
    pub(crate) rad_detonations: Vec<crate::sim::radiation::RadDetonation>,
    pub(crate) under_attack_events: Vec<UnderAttackEvent>,

    pub(crate) unit_lost_events: Vec<UnitLostEvent>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) receiver_stage_trace: Vec<ReceiverStageTrace>,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReceiverStageTrace {
    HouseThreat { target_id: u64, delta: i32 },
    PostMortem { target_id: u64 },
    ShouldRetaliate { target_id: u64 },
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn tiberium_reduction_amount(
    base_damage: i32,
    affect_resource: bool,
    warhead: &WarheadType,
) -> Option<i32> {
    if !affect_resource || !warhead.tiberium {
        return None;
    }
    let amount = base_damage / 10;
    (amount > 0).then_some(amount)
}

impl DeathEffects {
    pub(crate) fn append(&mut self, mut other: Self) {
        self.despawned_ids.append(&mut other.despawned_ids);
        self.immediate_uninit_ids
            .append(&mut other.immediate_uninit_ids);
        self.structure_destroyed |= other.structure_destroyed;
        self.explosion_effects.append(&mut other.explosion_effects);
        self.voxel_debris.append(&mut other.voxel_debris);
        self.combat_light_requests
            .append(&mut other.combat_light_requests);
        self.bridge_state_changed |= other.bridge_state_changed;
        #[cfg(any(test, feature = "test-support"))]
        self.wall_mutations.append(&mut other.wall_mutations);

        #[cfg(any(test, feature = "test-support"))]
        self.cell_target_detaches
            .append(&mut other.cell_target_detaches);
        #[cfg(any(test, feature = "test-support"))]
        self.tiberium_reduction_requests
            .append(&mut other.tiberium_reduction_requests);
        self.death_sounds.append(&mut other.death_sounds);
        self.smudge_spawn_requests
            .append(&mut other.smudge_spawn_requests);
        self.rad_detonations.append(&mut other.rad_detonations);
        self.under_attack_events
            .append(&mut other.under_attack_events);
        self.unit_lost_events.append(&mut other.unit_lost_events);
        #[cfg(any(test, feature = "test-support"))]
        self.receiver_stage_trace
            .append(&mut other.receiver_stage_trace);
    }
}
