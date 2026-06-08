use super::{CallFollowUp, FrameEffects, Simulation};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::attack_mission;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::combat::{combat_weapon, fire_coord};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::aircraft_fire_location::aircraft_find_fire_location;
use crate::sim::world::aircraft_fire_location::fire_location_center;
use crate::sim::world::edge_cell::Edge;
use crate::sim::world::fly_orders::aircraft_edge_cell;
use crate::sim::world::fly_orders::aircraft_house_waypoint_edge;
use crate::sim::world::sim_house_ownership::owner_is_human;
use std::ops::ControlFlow;

pub(crate) fn aircraft_begin_attack(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    id: u64,
) -> (u8, i32) {
    let present = crate::sim::combat::target_present(
        entities
            .get(id)
            .expect("aircraft dispatch")
            .attack_target
            .target(),
        entities,
        terrain_objects,
    );
    (if present { 1 } else { 10 }, 1)
}

pub(crate) fn aircraft_reengage(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let entity = entities.get(id).expect("aircraft dispatch");
    let target = entity
        .attack_target
        .target()
        .filter(|&target| {
            crate::sim::combat::target_present(Some(target), entities, terrain_objects)
        })
        .map(NavTargetRef::from);
    let ammo = entity.ammo().map_or(-1, |a| a.current());
    if target.is_none() || ammo == 0 {
        return false;
    }
    let destination = aircraft_find_fire_location(
        playfield_bounds,
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        &mut *rng,
        fog,
        terrain,
        id,
        target,
        rules,
    );
    call_follow_ups.push(CallFollowUp::AircraftDestination {
        id,
        target: destination,
    });
    true
}

pub(crate) fn aircraft_reengage_state(
    entities: &EntityStore,
    rng: &mut SimRng,
    id: u64,
    set: bool,
    rules: &RuleSet,
) -> (u8, i32) {
    let state = if set
        && entities
            .get(id)
            .expect("aircraft dispatch")
            .navigation
            .nav_com()
            .is_some()
    {
        3
    } else {
        10
    };

    (
        state,
        crate::sim::mission::authority::rate_epilogue(rules, MissionType::Attack, &mut *rng),
    )
}

pub(crate) fn aircraft_approach(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> ControlFlow<u8, TargetKind> {
    let entity = entities.get(id).expect("aircraft approach owner");
    let Some(target) = entity.attack_target.target().filter(|&target| {
        crate::sim::combat::target_present(Some(target), entities, terrain_objects)
    }) else {
        return ControlFlow::Break(10);
    };
    if entity.ammo().is_some_and(|a| a.current() == 0) {
        return ControlFlow::Break(10);
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .expect("aircraft type");
    if combat_weapon::aircraft_strafes(rules, object, entity.veterancy.rank()) {
        let weapon = combat_weapon::primary_for_tier(object, entity.veterancy.rank())
            .and_then(|name| rules.weapon(name))
            .expect("strafe classifier's weapon");
        let distance = crate::sim::combat::object_distance_to(
            entity.stable_id(),
            &target,
            entities,
            terrain_objects,
            projectiles,
            terrain,
        )
        .expect("live aircraft Target");
        if distance < weapon.range_leptons {
            return ControlFlow::Break(4);
        }
        call_follow_ups.push(CallFollowUp::AircraftDestination {
            id,
            target: Some(target.into()),
        });
    } else if object.fighter
        || !crate::sim::movement::motion_query::is_moving_now(
            entity,
            crate::sim::movement::SpeedRules::new(rules, interner, houses),
            binary_frame,
        )
    {

        return ControlFlow::Break(4);
    }
    ControlFlow::Continue(target)
}

pub(crate) fn aircraft_approach_face(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
) -> u8 {
    let entity = entities.get(id).expect("aircraft approach owner");
    let Some(nav) = entity.navigation.nav_com() else {
        return 1;
    };
    let distance = crate::sim::combat::object_distance_to(
        entity.stable_id(),
        &TargetKind::from(nav),
        &*entities,
        terrain_objects,
        projectiles,
        terrain,
    )
    .expect("live aircraft NavCom");
    let facing = if distance < 512 {
        crate::sim::movement::turret::facing_toward_target(
            entity,
            &target,
            &*entities,
            terrain_objects,
            terrain,
        )
        .expect("live approach Target")
    } else {
        let object = interner.object_type(entity.type_ref(), rules).unwrap();
        let snap = crate::sim::combat::build_attacker_snapshot(entity, target, None);
        let origin = fire_coord::fire_coordinate(
            &*entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &fire_coord::FireSource::from(&snap),
            object,
            0,
            entity.seldom.weapon_burst.index() as u8,
            crate::rules::flh::Flh::default(),
        )
        .coord;

        let destination =
            fire_location_center(&*entities, voxel_anims, terrain_objects, terrain, nav)
                .expect("live approach NavCom");
        crate::util::direction_tables::facing16_between(
            [origin.x, origin.y],
            [destination.x, destination.y],
        )
    };
    let entity = entities.get_mut(id).unwrap();
    entity.ensure_fly_secondary_facing();
    entity
        .barrel_facing
        .as_mut()
        .unwrap()
        .set(facing, binary_frame);
    if distance < 16 {
        call_follow_ups.push(CallFollowUp::AircraftDestination { id, target: None });
        4
    } else {
        3
    }
}

impl Simulation {

    pub(crate) fn aircraft_exit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> (u8, i32) {
        let entity = self.substrate.entities.get(id).expect("aircraft dispatch");
        let facts = attack_mission::ExitFacts {
            ammo: entity.ammo().map_or(-1, |a| a.current()),
            target: crate::sim::combat::target_present(
                entity.attack_target.target(),
                &self.substrate.entities,
                &self.terrain_objects,
            ),
            leaves_map: entity.is_mission_only(),
            human: owner_is_human(&self.session, &self.houses, entity.owner()),
            airstrike: entity.airstrike_link().is_some(),
        };
        let visit = attack_mission::exit_visit(
            &facts,
            &mut WorldExit {
                sim: self,
                id,
                rules,
                effects: effects.reborrow(),
            },
        );
        if let Some(latch) = visit.latch
            && let Some(entity) = self.substrate.entities.get_mut(id)
            && entity.mission_leaf.as_aircraft().is_some()
        {
            entity.mission_leaf.set_aircraft_action_latch(latch);
        }
        (visit.state, visit.delay)
    }
}

struct WorldExit<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    effects: FrameEffects<'a>,
}

impl attack_mission::ExitHost for WorldExit<'_> {
    fn clear_target(&mut self) {
        self.sim
            .assign_target_represented(self.id, None, self.rules, &mut FrameEffects::default())
            .expect("aircraft dispatch");
    }

    fn assign_edge_destination(&mut self) {
        let edge = Edge::own_edge(aircraft_house_waypoint_edge(
            &self.sim.substrate.entities,
            &self.sim.houses,
            self.id,
        ));
        if let Some((rx, ry)) = aircraft_edge_cell(
            self.sim.playfield_bounds(),
            &mut self.sim.scenario_rng,
            self.sim.resolved_terrain.as_ref(),
            edge,
        ) {
            self.sim.assign_aircraft_destination(
                self.id,
                Some(NavTargetRef::cell(rx, ry)),
                self.rules,
                &mut self.effects,
            );
        }
    }

    fn retreat(&mut self) {
        let entity = self.sim.substrate.entities.get_mut(self.id).unwrap();
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            MissionId::from_known(MissionType::Retreat),
        );
    }

    fn enter_idle_mode(&mut self) {
        crate::sim::aircraft::enter_idle_mode_after_attack(
            self.sim,
            self.id,
            self.rules,
            &mut self.effects,
        );
    }
}
