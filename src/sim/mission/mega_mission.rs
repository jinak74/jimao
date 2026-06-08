use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::in_range::techno_can_fire_at_target;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::resolve_event_token;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct MegaMission {

    attack_move: bool,

    destination: Option<TargetKind>,

    target: Option<TargetKind>,

    have_attack_move_target: bool,
}

impl MegaMission {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn attack_move(destination: Option<TargetKind>) -> Self {
        Self::for_test(true, destination, None, false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(
        attack_move: bool,
        destination: Option<TargetKind>,
        target: Option<TargetKind>,
        have_attack_move_target: bool,
    ) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        Self {
            attack_move,
            destination,
            target,
            have_attack_move_target,
        }
    }

    pub(crate) fn is_attack_move(&self) -> bool {
        self.attack_move
    }

    pub(crate) fn planning_draw_target(&self) -> (bool, Option<TargetKind>) {
        (
            self.have_attack_move_target,
            self.destination.or(self.target),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn destination(&self) -> Option<TargetKind> {
        self.destination
    }

    pub(crate) fn targets(&self, id: u64) -> bool {
        self.target == Some(TargetKind::Entity(id))
    }

    pub(crate) fn references(&self, id: u64) -> bool {
        self.referenced_ids().any(|referenced| referenced == id)
    }

    pub(crate) fn referenced_ids(&self) -> impl Iterator<Item = u64> {
        [self.target, self.destination]
            .into_iter()
            .filter_map(|target| match target {
                Some(TargetKind::Entity(id)) => Some(id),
                _ => None,
            })
    }

    pub(crate) fn pointer_expired(&mut self, expired: u64, expired_cell: Option<(u16, u16)>) {
        if self.targets(expired) {
            self.destination = expired_cell.map(|(rx, ry)| TargetKind::Cell(rx, ry));
            self.target = None;
        }
        if self.destination == Some(TargetKind::Entity(expired)) {
            self.destination = None;
        }
    }
}

pub(crate) fn mega_mission(entities: &EntityStore, id: u64) -> MegaMission {
    entities
        .get(id)
        .map(|entity| entity.seldom.mega_mission)
        .unwrap_or_default()
}

impl Simulation {

    pub fn techno_can_attack_move(&self, id: u64, rules: &RuleSet) -> bool {
        techno_can_attack_move(&self.substrate.entities, &self.interner, id, rules)
    }
}

pub fn techno_can_attack_move(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.can_attack_move())
}

pub(crate) fn foot_assign_target_command(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    mission: MissionType,
    target: Option<TargetKind>,
    destination: Option<TargetKind>,
    rules: &RuleSet,
) -> MissionType {
    let foot = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.category() != crate::map::entities::EntityCategory::Structure);
    if !foot {
        return mission;
    }
    if mission != MissionType::AttackMove {
        substrate.foot_clear_all_tarcom(id);
        return mission;
    }
    if !techno_can_attack_move(&substrate.entities, interner, id, rules) {
        return if target.is_some() {
            MissionType::Attack
        } else {
            MissionType::Move
        };
    }

    let resolved = resolve_event_token(
        &substrate.entities,
        terrain_objects,
        terrain,
        destination.or(target),
    );
    let Some(entity) = substrate.entities.get_mut(id) else {
        return mission;
    };

    let _ = entity.note_names();
    let mega = &mut entity.seldom.mega_mission;
    mega.have_attack_move_target = false;
    mega.attack_move = true;
    if destination.is_some() {
        mega.destination = resolved;
        return MissionType::Move;
    }
    if target.is_some() {
        mega.target = resolved;
        return MissionType::Attack;
    }
    substrate.foot_clear_all_tarcom(id);
    MissionType::AttackMove
}

impl Simulation {

    pub(crate) fn foot_continue_mega_mission(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        entity.seldom.mega_mission.have_attack_move_target = false;
        let MegaMission {
            destination,
            target,
            ..
        } = entity.seldom.mega_mission;
        if let Some(destination) = destination {
            foot_queue_mission_now(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                id,
                MissionType::Move,
                rules,
            );
            if let Err(cause) =
                self.assign_destination_represented(id, Some(destination.into()), rules, effects)
            {
                log::debug!("attack-move {id} resumes to {destination:?}: {cause}");
            }
            return true;
        }
        if let Some(target) = target {
            foot_queue_mission_now(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                id,
                MissionType::Attack,
                rules,
            );
            if let Err(cause) = self.assign_target_represented(id, Some(target), rules, effects) {
                log::debug!("attack-move {id} resumes on {target:?}: {cause}");
            }
            return true;
        }
        self.substrate.foot_clear_all_tarcom(id);
        false
    }

    pub(crate) fn foot_refresh_mega_mission(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        if !entity.seldom.mega_mission.attack_move {
            return false;
        }
        if entity.seldom.mega_mission.have_attack_move_target {
            entity.seldom.mega_mission.have_attack_move_target = false;
        } else if entity.mission.effective().known() != Some(MissionType::Guard) {
            self.substrate.foot_clear_all_tarcom(id);
            return false;
        }
        self.foot_continue_mega_mission(id, rules, effects)
    }

    pub(crate) fn foot_arrival_target_handler(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) {
        let Some(ArrivalStep::Scan {
            drop_tarcom,
            fallback,
        }) = foot_arrival_step(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.power_states,
            id,
            rules,
            ctx.overlay_registry,
        )
        else {
            return;
        };

        if drop_tarcom {
            let entity = self.substrate.entities.get_mut(id).unwrap();
            let note = entity.note_names();
            entity.attack_target.set(None, note);
        }
        let found = crate::sim::world::retaliate_and_scan(
            self,
            id,
            rules,
            crate::sim::combat::ScanMission::Guard,
            ctx,
            None,
        );
        if !found {
            if let Some(target) = fallback
                && let Some(entity) = self.substrate.entities.get_mut(id)
            {

                let note = entity.note_names();
                entity.attack_target.set(target, note);
            }
            return;
        }
        foot_queue_mission_now(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionType::Attack,
            rules,
        );
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.seldom.mega_mission.have_attack_move_target = true;
        }
    }
}

pub(crate) fn foot_arrival_step(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<ArrivalStep> {
    let entity = entities.get(id)?;
    let mega = entity.seldom.mega_mission;
    let tarcom = entity.attack_target.target();
    let in_reach = |target| {
        foot_in_auxiliary_search_range(
            occupancy,
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            houses,
            terrain,
            overlays,
            power_states,
            id,
            target,
            rules,
            registry,
        )
    };
    Some(if mega.destination.is_some() {
        if mega.have_attack_move_target && in_reach(tarcom) {
            ArrivalStep::Hold
        } else {

            ArrivalStep::Scan {
                drop_tarcom: mega.have_attack_move_target,
                fallback: None,
            }
        }
    } else if mega.target.is_some() && in_reach(mega.target)
        || mega.have_attack_move_target && in_reach(tarcom)
    {
        ArrivalStep::Hold
    } else {

        ArrivalStep::Scan {
            drop_tarcom: true,
            fallback: Some(mega.target),
        }
    })
}

fn foot_queue_mission_now(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    let mission = MissionId::from_known(mission);
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        mission,
        1,
        now,
        &LiveReadyInputProvider { rules },
    );
}

fn foot_in_auxiliary_search_range(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    target: Option<TargetKind>,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    let Some(target) = target else {
        return true;
    };
    if crate::sim::world::weapon_at_index(entities, interner, rules, id, 1)
        .is_some_and(|weapon| weapon.never_use)
    {
        return crate::sim::world::can_fire_at(
            occupancy,
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            houses,
            terrain,
            overlays,
            power_states,
            rules,
            id,
            target,
            1,
        );
    }
    techno_can_fire_at_target(
        occupancy,
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        id,
        target,
        rules,
        registry,
    )
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn foot_clear_all_tarcom(&mut self, id: u64) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.seldom.mega_mission = MegaMission::default();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrivalStep {

    Hold,

    Scan {
        drop_tarcom: bool,
        fallback: Option<Option<TargetKind>>,
    },
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "mega_mission_tests.rs"]
mod tests;
