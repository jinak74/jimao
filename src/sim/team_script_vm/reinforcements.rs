use super::{TeamScriptAction, TeamTarget, TeamTypeHouse};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::components::DriveCoord;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::miner::CargoBale;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::movement::teleport_movement::ChronoWarp;
use crate::sim::movement::teleport_movement::teleport_move_to;
use crate::sim::movement::tunnel_move_to;
use crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::team_script_vm::actions::team_air_transports;
use crate::sim::team_script_vm::orders::team_member_assign_target;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::orders::team_member_set_destination;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::tiberium::resource_type_for_tiberium_slot;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::attach_team_trigger_tag;
#[cfg(any(test, feature = "dev-overlays"))]
use crate::sim::trigger_runtime::trace_placement_refused;
use crate::sim::world::aircraft_edge_cell;
use crate::sim::world::house_by_country_index;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::mover_can_enter;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation, UninitContext};
use crate::util::native_x87::NativeF64Bits;

const REINFORCEMENT_ENTRY_LIMIT: i32 = 1024;

fn team_type_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    team_type: InternedId,
    rules: &RuleSet,
) -> Option<InternedId> {
    match teams.team_type_ini.get(&team_type)?.house? {
        TeamTypeHouse::Country(country) => house_by_country_index(interner, houses, country, rules),
        TeamTypeHouse::PlayerAt(slot) => house_by_trigger_selector(
            interner,
            session,
            houses,
            crate::rules::native_processing::HOUSE_TYPE_PLAYER_AT_SELECTORS.start + i32::from(slot),
            rules,
        ),
    }
}

fn ares_reinforcement_house_valid(
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    team_type: InternedId,
    rules: &RuleSet,
) -> bool {
    let Some(house) = team_type_house(interner, session, teams, houses, team_type, rules) else {
        return false;
    };
    let country = teams
        .team_type_ini
        .get(&team_type)
        .is_some_and(|metadata| matches!(metadata.house, Some(TeamTypeHouse::Country(_))));
    country
        || !session.rule_policy().uses_house_team_rules()
        || !houses.get(&house).is_some_and(|state| state.is_defeated())
}

fn team_initial_zone(
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    team_type: InternedId,
) -> Option<TeamTarget> {
    let waypoint = teams.team_type_ini.get(&team_type)?.waypoint;
    session
        .waypoint_cell(waypoint)
        .filter(|&cell| cell != (0, 0))
        .map(|cell| canonical_team_cell(terrain, cell))
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn create_team(
        &mut self,
        team_type: InternedId,
        explicit_owner: Option<InternedId>,
        rules: &RuleSet,
    ) -> Option<u64> {
        create_team(
            self.object_placement_scope_depth(),
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &mut self.trigger_runtime,
            team_type,
            explicit_owner,
            rules,
        )
    }
}

pub(crate) fn create_team(
    object_placement_scope_depth: u32,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    triggers: &mut TriggerRuntime,
    team_type: InternedId,
    explicit_owner: Option<InternedId>,
    rules: &RuleSet,
) -> Option<u64> {
    let owner = explicit_owner
        .or_else(|| team_type_house(interner, session, &*teams, houses, team_type, rules))?;
    let zone = team_initial_zone(session, &*teams, terrain, team_type);
    let placement_scope_active = object_placement_scope_active(object_placement_scope_depth);
    let id = teams.construct_team(
        team_type,
        owner,
        session.rule_policy().team_creation_limit_scope(),
        session.binary_frame() as i32,
        placement_scope_active,
        zone,
    )?;

    attach_team_trigger_tag(interner, session, &mut *rng, &mut *triggers, id, team_type);
    Some(id)
}

pub(crate) fn construct_team_unlimited(
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &mut TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    triggers: &mut TriggerRuntime,
    team_type: InternedId,
    owner: InternedId,
) -> Option<u64> {
    let zone = team_initial_zone(session, &*teams, terrain, team_type);
    let team =
        teams.construct_team_instance(team_type, owner, session.binary_frame() as i32, zone)?;
    attach_team_trigger_tag(interner, session, rng, triggers, team, team_type);
    Some(team)
}

impl Simulation {

    pub(crate) fn trigger_create_team(
        &mut self,
        team_type: InternedId,
        rules: &RuleSet,
        _registry: Option<&OverlayTypeRegistry>,
        _effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        self.with_object_placement_scope(|sim| {
            create_team(
                sim.object_placement_scope_depth(),
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.trigger_runtime,
                team_type,
                None,
                rules,
            )
        })
    }

    pub(crate) fn spawn_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        if rules.ares_form()
            && !ares_reinforcement_house_valid(
                &self.interner,
                &self.session,
                &self.team_script_vm,
                &self.houses,
                team_type,
                rules,
            )
        {
            return (false, None);
        }
        let Some(definition) = self.team_script_vm.team_types.get(&team_type).copied() else {
            return (false, None);
        };
        let Some(task_force) = self
            .team_script_vm
            .task_forces
            .get(&definition.task_force_id)
        else {
            return (false, None);
        };
        if task_force.entries.is_empty() {
            return (false, None);
        }
        let metadata = self
            .team_script_vm
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();

        let Some(script) = self.team_script_vm.scripts.get_mut(&definition.script_id) else {
            return (false, None);
        };
        if script.actions.is_empty() {
            script.actions.push(TeamScriptAction {
                action_id: 5,
                argument: 0,
            });
        }
        let Some(members) = self.create_reinforcement_members(team_type, rules, effects) else {
            return (false, None);
        };
        let Some(owner) = team_type_house(
            &self.interner,
            &self.session,
            &self.team_script_vm,
            &self.houses,
            team_type,
            rules,
        ) else {
            return (false, None);
        };
        let waypoint = if waypoint_override == -1 {
            metadata.waypoint
        } else {
            waypoint_override
        };
        let origin = self.session.waypoint_cell(waypoint).unwrap_or((0, 0));

        let receiver = if !metadata.droppod
            && origin != (0, 0)
            && members.iter().all(|&id| {
                self.substrate
                    .entities
                    .get(id)
                    .is_some_and(|member| member.category() == EntityCategory::Infantry)
            }) {
            self.resolved_terrain.as_ref().and_then(|terrain| {
                use crate::map::resolved_terrain::NativeCellQuery;
                use crate::sim::movement::locomotor::MovementLayer;

                let cells = NativeCellQuery::canonical(terrain);
                let origin_cell = cells.lookup(origin);
                let mut receiver = None;
                for direction in std::iter::once(None).chain((0..8).map(Some)) {
                    let cell = if let Some(direction) = direction {

                        let base = cells.coord(origin_cell);
                        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
                        cells.lookup((
                            base.0.wrapping_add(dx as i16),
                            base.1.wrapping_add(dy as i16),
                        ))
                    } else {
                        origin_cell
                    };
                    let at = cells.coord(cell);
                    let Some(building) = self.substrate.occupancy.first_building_on_layer(
                        at.0 as u16,
                        at.1 as u16,
                        MovementLayer::Ground,
                    ) else {
                        continue;
                    };
                    if self
                        .substrate
                        .entities
                        .get(building)
                        .is_some_and(|building| building.health.current() > 0)
                        && crate::sim::docking::building_dock::building_has_clear_foundation_exit(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            &self.substrate.occupancy,
                            &self.substrate.raw_cell_occupation,
                            &self.substrate.entities,
                            &self.interner,
                            &self.terrain_objects,
                            self.zone_grid.as_ref(),
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            building,
                            rules,
                        )
                    {
                        receiver = Some(building);
                    }
                }
                receiver
            })
        } else {
            None
        };
        if let Some(receiver) = receiver {
            let mut placed_any = false;
            for member in members {
                if crate::sim::production::exit_produced_object(
                    self, rules, receiver, member, origin, registry, effects,
                ) == crate::sim::ai_base_building::BuildingExit::Placed
                {
                    let _ = crate::sim::radio::transmit_object_message_to_contact(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &self.houses,
                        &self.ares_tunnels,
                        &self.terrain_objects,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
                        receiver,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                    );

                    placed_any = true;
                } else {

                    self.discard_constructed_limbo(member, rules, effects);
                }
            }

            return (placed_any, None);
        }
        let nearby = waypoint_override != -1
            && crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(origin.0), i32::from(origin.1)),
                self.playfield_bounds(),
                self.resolved_terrain.as_ref(),
            );
        let placed = if metadata.droppod {
            self.place_paradrop_reinforcement_members(
                team_type, &members, origin, rules, registry, effects,
            )
        } else {
            self.place_reinforcement_members(
                &members, owner, origin, nearby, rules, registry, effects,
            )
        };

        let review_cell = self
            .session
            .current_house()
            .filter(|&current| {
                placed
                    && self
                        .house_alliances
                        .is_allied(&self.interner, owner, current)
            })
            .map(|_| origin);

        (true, review_cell)
    }

    pub(crate) fn spawn_chrono_team_reinforcements(
        &mut self,
        team_type: InternedId,
        waypoint_override: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        if rules.ares_form()
            && !ares_reinforcement_house_valid(
                &self.interner,
                &self.session,
                &self.team_script_vm,
                &self.houses,
                team_type,
                rules,
            )
        {
            return (false, None);
        }
        let Some(definition) = self.team_script_vm.team_types.get(&team_type).copied() else {
            return (false, None);
        };
        if self
            .team_script_vm
            .task_forces
            .get(&definition.task_force_id)
            .is_none_or(|task_force| task_force.entries.is_empty())
        {
            return (false, None);
        }
        let metadata = self
            .team_script_vm
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        let Some(script) = self.team_script_vm.scripts.get_mut(&definition.script_id) else {

            log::warn!("Chrono reinforcement requires a resolved ScriptType");
            return (false, None);
        };
        if script.actions.is_empty() {
            script.actions.push(TeamScriptAction {
                action_id: 5,
                argument: 0,
            });
        }
        let Some(members) = self.create_reinforcement_members(team_type, rules, effects) else {

            log::warn!("Chrono reinforcement has no constructed members (native invalid state)");
            return (false, None);
        };

        let waypoint = if waypoint_override == -1 {
            metadata.waypoint
        } else {
            waypoint_override
        };
        let origin = self.session.waypoint_cell(waypoint).unwrap_or((0, 0));
        let frame = self.session.binary_frame();
        let mut successes = Vec::with_capacity(members.len());
        for member in members {
            let actor = self
                .substrate
                .entities
                .get(member)
                .expect("constructed member");
            let category = actor.category();

            let unit = category == EntityCategory::Unit;
            let aircraft = category == EntityCategory::Aircraft;
            let object = self
                .object_type(actor.type_ref(), rules)
                .expect("resolved member type");
            let speed = if aircraft {
                crate::rules::locomotor_type::SpeedType::Track
            } else {
                object.speed_type
            };
            let harvester = object.harvester;
            let ammo = actor
                .ammo()
                .expect("concrete Foot constructor retains Ammo")
                .current();
            let target = canonical_team_cell(self.resolved_terrain.as_ref(), origin);
            let mut initial = team_target_coord(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                target,
            )
            .expect("native requested Cell coordinates");
            if !unit && !aircraft {
                initial.x = initial
                    .x
                    .wrapping_add((ammo & 3).wrapping_sub(2).wrapping_mul(256));
                initial.y = initial
                    .y
                    .wrapping_add((ammo & 12).wrapping_sub(4).wrapping_mul(64));
            }
            if !aircraft {
                self.substrate
                    .entities
                    .get_mut(member)
                    .expect("constructed member")
                    .ammo_mut()
                    .expect("concrete Foot constructor retains Ammo")
                    .add(-1);
            }
            let mut cell = (initial.x / 256, initial.y / 256);
            let mut landing = None;

            for _ in 0..255 {
                let nearby = nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    cell,
                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type: speed,
                            required_zone_id: None,
                            movement_zone: MovementZone::Normal,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::SINGLE,
                    ),
                )
                .unwrap_or((0, 0));
                let identity = self
                    .resolved_terrain
                    .as_ref()
                    .expect("chrono reinforcement requires map cells")
                    .native_cell_identity((nearby.0 as i16, nearby.1 as i16));
                let center = team_target_coord(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    canonical_team_cell(
                        self.resolved_terrain.as_ref(),
                        (nearby.0 as i16, nearby.1 as i16),
                    ),
                )
                .expect("native FNPC Cell coordinates");
                cell = (center.x / 256, center.y / 256);
                landing = if !unit && !aircraft {
                    Self::place_infantry_spot_in_cell(
                        &self.interner,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &self.resolved_terrain,
                        rules,
                        identity,
                        center,
                    )
                    .unwrap_or_else(|error| {
                        log::warn!("Chrono reinforcement subcell: {error}");
                        None
                    })
                } else {
                    Some(center)
                };
                if landing.is_some_and(|coord| coord != (DriveCoord { x: 0, y: 0, z: 0 })) {
                    break;
                }
                landing = None;
            }
            let coord = landing.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
            let placed = self.with_object_placement_scope(|sim| {
                sim.reveal_constructed_object_at_coord_with_overlay_context(
                    member,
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

                self.discard_constructed_limbo(member, rules, effects);
                continue;
            }
            let locomotor = self
                .substrate
                .entities
                .get_mut(member)
                .expect("placed reinforcement member")
                .locomotor
                .as_mut()
                .expect("a placed Foot has its constructed locomotor");
            locomotor.begin_piggyback(crate::rules::locomotor_type::LocomotorKind::Teleport, frame);

            let moved = teleport_move_to(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                member,
                coord,
                rules,
                harvester,
                registry,
            );
            self.apply_call_follow_ups(rules, effects);
            if let Err(error) = moved {
                log::warn!("Chrono reinforcement Move_To: {error}");
            }
            let entity = self
                .substrate
                .entities
                .get_mut(member)
                .expect("placed reinforcement member");
            entity
                .locomotor
                .as_mut()
                .expect("a placed Foot has its constructed locomotor")
                .teleport_runtime_mut()
                .expect("begin_piggyback installed the Teleport locomotor")
                .arm_chrono(ChronoWarp::reinforcement(coord, frame));
            entity
                .seldom
                .chrono_warp_delay
                .store(rules.general.chrono_reinf_delay);
            successes.push(member);
        }
        if successes.is_empty() {

            log::warn!("Chrono reinforcement placed no members (native invalid state)");
            return (false, None);
        }
        for member in successes.into_iter().rev() {
            foot_mark_remove(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &mut self.lifecycle_test_events,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                member,
                rules,
                registry,
            );

            self.substrate
                .entities
                .get_mut(member)
                .expect("placed reinforcement member")
                .locomotor
                .as_mut()
                .expect("a placed Foot has its constructed locomotor")
                .teleport_runtime_mut()
                .expect("begin_piggyback installed the Teleport locomotor")
                .chrono_mut()
                .expect("arm_chrono armed the reinforcement warp")
                .set_pending_state(3);
            let _ = self.substrate.mission_commence_exact(member, frame);

        }
        let review = team_type_house(
            &self.interner,
            &self.session,
            &self.team_script_vm,
            &self.houses,
            team_type,
            rules,
        )
        .and_then(|owner| {
            self.session
                .current_house()
                .filter(|&current| {
                    self.house_alliances
                        .is_allied(&self.interner, owner, current)
                })
                .map(|_| origin)
        });
        (true, review)
    }

    fn place_paradrop_reinforcement_members(
        &mut self,
        team_type: InternedId,
        members: &[u64],
        target: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::rules::object_type::ObjectCategory;
        use crate::sim::components::DriveCoord;
        use crate::sim::world::edge_cell::Edge;

        let Some(&head) = members.first() else {
            return false;
        };

        let Some(owner) = self
            .substrate
            .entities
            .get(head)
            .map(|entity| entity.owner())
        else {
            return false;
        };

        let plane_type = crate::sim::superweapon::paradrop::house_paradrop_plane(
            &self.interner,
            &self.houses,
            rules,
            owner,
        );
        if rules
            .object_in_category(ObjectCategory::Aircraft, plane_type)
            .is_none()
        {

            log::warn!("Droppod reinforcement requires native aircraft type {plane_type}");
            return false;
        }
        let plane = self.with_object_placement_scope(|sim| {
            sim.construct_object_limbo_at_height(plane_type, owner, 0, 0, 0, 0, rules, effects)
        });
        let Some(plane) = plane else {
            return false;
        };
        self.substrate
            .entities
            .get_mut(plane)
            .expect("constructed carrier plane")
            .seldom
            .mission_only
            .mark();
        let metadata = self
            .team_script_vm
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        let spawn_cell = if metadata.use_transport_origin {

            self.session
                .waypoint_cell(metadata.transport_waypoint)
                .unwrap_or((0, 0))
        } else {

            let Some(owner) = self
                .substrate
                .entities
                .get(head)
                .map(|entity| entity.owner())
            else {
                self.discard_constructed_limbo(plane, rules, effects);
                return false;
            };
            let (authored, waypoint) = self.houses.get(&owner).map_or((-1, 0), |house| {
                (house.authored_edge(), house.waypoint_edge())
            });
            let Some(cell) = aircraft_edge_cell(
                self.playfield_bounds(),
                &mut self.scenario_rng,
                self.resolved_terrain.as_ref(),
                Edge::authored_or_waypoint(authored, waypoint),
            ) else {
                self.discard_constructed_limbo(plane, rules, effects);
                return false;
            };
            (cell.0 as i16, cell.1 as i16)
        };
        team_member_queue_mission(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            plane,
            MissionType::ParadropApproach,
            rules,
        );
        team_member_set_destination(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            plane,
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let canonical_target = canonical_team_cell(self.resolved_terrain.as_ref(), target);
        team_member_assign_target(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            plane,
            canonical_target,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);

        let coord = DriveCoord {
            x: i32::from(spawn_cell.0).wrapping_shl(8).wrapping_add(128),
            y: i32::from(spawn_cell.1).wrapping_shl(8).wrapping_add(128),
            z: 0,
        };
        let placed = self.with_object_placement_scope(|sim| {
            sim.reveal_constructed_object_at_coord_with_overlay_context(
                plane,
                coord,
                0,
                PlacementEvidence::MarkSucceeded,
                rules,
                registry,
                effects,
            )
            .is_some()
        });
        if !placed {

            self.discard_constructed_limbo(plane, rules, effects);
            return false;
        }
        let cargo_members: Vec<_> = members
            .iter()
            .map(|&member| {
                let entity = self
                    .substrate
                    .entities
                    .get(member)
                    .expect("constructed Team member");
                let size = self
                    .object_type(entity.type_ref(), rules)
                    .expect("resolved member type")
                    .size;
                (member, size)
            })
            .collect();

        let loaded = self.add_cargo_members(
            plane,
            &cargo_members,
            UninitContext::new(rules).with_effects(effects),
        );
        assert!(
            loaded,
            "constructed paradrop carrier retains its CargoClass"
        );

        let _ = self
            .substrate
            .mission_commence_exact(plane, self.session.binary_frame());
        true
    }

    pub(super) fn create_reinforcement_members(
        &mut self,
        team_type: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<Vec<u64>> {
        let definition = *self.team_script_vm.team_types.get(&team_type)?;
        let metadata = self
            .team_script_vm
            .team_type_ini
            .get(&team_type)
            .copied()
            .unwrap_or_default();
        let task_force_id = definition.task_force_id;
        let entries = &self.team_script_vm.task_forces.get(&task_force_id)?.entries;
        let full_cargo = metadata
            .full
            .then(|| {
                let slot = TiberiumTypeId(0);
                let ty = rules.tiberium_types.get(slot)?;
                CargoBale::of_type(slot, resource_type_for_tiberium_slot(ty.id), rules)
            })
            .flatten();

        if metadata.full
            && entries.iter().any(|entry| {
                entry.count > 0
                    && rules
                        .object_in_category(
                            entry.member_type.category,
                            self.interner.resolve(entry.member_type.id),
                        )
                        .is_some_and(|object| {
                            object.storage > 0
                                && (u16::try_from(object.storage).is_err() || full_cargo.is_none())
                        })
            })
        {
            log::warn!(
                "TeamType {} Full StorageClass fill exceeds the represented hold",
                self.interner.resolve(team_type)
            );
            return None;
        }
        let owner = team_type_house(
            &self.interner,
            &self.session,
            &self.team_script_vm,
            &self.houses,
            team_type,
            rules,
        )?;
        let team = construct_team_unlimited(
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.team_script_vm,
            self.resolved_terrain.as_ref(),
            &mut self.trigger_runtime,
            team_type,
            owner,
        )?;
        let state = self
            .team_script_vm
            .teams
            .get_mut(&team)
            .expect("constructed Team");
        state.forced_active = true;
        state.under_strength = false;

        let air_transports = team_air_transports(&self.interner, &self.team_script_vm, team, rules);
        let entries = self.team_script_vm.task_force_entries_of(task_force_id);
        let any_naval = entries.iter().any(|entry| {
            rules
                .object_in_category(
                    entry.member_type.category,
                    self.interner.resolve(entry.member_type.id),
                )
                .is_some_and(|object| object.naval)
        });
        let has_unload_script = self
            .team_script_vm
            .scripts
            .get(&definition.script_id)
            .is_some_and(|script| script.actions.iter().any(|action| action.action_id == 8));
        let planned = entries
            .iter()
            .map(|entry| entry.count.min(REINFORCEMENT_ENTRY_LIMIT) as usize)
            .sum::<usize>();
        let mut members = Vec::with_capacity(planned);
        let mut transports = Vec::with_capacity(planned);

        for index in 0..entries.len() {
            let Some(entry) = self.team_script_vm.task_force_entry(task_force_id, index) else {
                break;
            };
            let Some(object) = rules.object_in_category(
                entry.member_type.category,
                self.interner.resolve(entry.member_type.id),
            ) else {
                continue;
            };
            let full_storage = if metadata.full {
                object.storage.max(0)
            } else {
                0
            };
            for _ in 0..entry.count.min(REINFORCEMENT_ENTRY_LIMIT) {

                let member = self.with_object_placement_scope(|sim| {
                    sim.construct_resolved_object_limbo_at_height(
                        object, owner, 0, 0, 0, 0, rules, effects,
                    )
                });
                let Some(member) = member else {
                    continue;
                };

                if full_storage > 0 {
                    self.substrate.add_storage_bales(
                        member,
                        full_cargo.expect("Full storage preflight resolved slot0"),
                        u16::try_from(full_storage)
                            .expect("Full storage preflight bounded capacity"),
                    );
                }
                let entity = self
                    .substrate
                    .entities
                    .get_mut(member)
                    .expect("constructed member");
                match metadata.veteran_level {
                    0 => entity.veterancy.set_rookie(),
                    2 => entity.veterancy.set_veteran(),
                    3 => entity.veterancy.set_elite(),
                    _ => {}
                }
                self.with_object_placement_scope(|sim| {
                    sim.team_add_member(team, member, false, rules, effects)
                });

                if let Some(link) = self
                    .team_script_vm
                    .teams
                    .get_mut(&team)
                    .and_then(|team| team.members.iter_mut().find(|link| link.id == member))
                {
                    link.initiated = true;
                }
                let is_transport =
                    metadata.full
                        && self.substrate.entities.get(member).is_some_and(|entity| {
                            entity.category()
                                == if air_transports {
                                    EntityCategory::Aircraft
                                } else {
                                    EntityCategory::Unit
                                }
                                && self.object_type(entity.type_ref(), rules).is_some_and(
                                    |object| object.passengers > 0 && (object.naval || !any_naval),
                                )
                        });
                if is_transport {
                    transports.push(member);
                } else {
                    members.push(member);
                }
            }
        }
        if members.is_empty() && transports.is_empty() {
            self.destroy_team(team, rules, effects);
            return None;
        }

        members.reverse();
        if let Some(&transport) = transports.last() {
            if !members.is_empty() {
                let cargo_members: Vec<_> = members
                    .iter()
                    .map(|&member| {
                        let entity = self
                            .substrate
                            .entities
                            .get(member)
                            .expect("constructed Team member");
                        let size = self
                            .object_type(entity.type_ref(), rules)
                            .expect("resolved member type")
                            .size;
                        (member, size)
                    })
                    .collect();

                let loaded = self.add_cargo_members(
                    transport,
                    &cargo_members,
                    UninitContext::new(rules).with_effects(effects),
                );
                assert!(
                    loaded,
                    "Full reinforcement cargo must remain constructor-complete"
                );
                if air_transports && has_unload_script {
                    self.substrate
                        .entities
                        .get_mut(transport)
                        .expect("constructed transport")
                        .seldom
                        .mission_only
                        .mark();
                }
            }
            transports.reverse();
            members = transports;
        }
        Some(members)
    }

    pub(super) fn place_reinforcement_members(
        &mut self,
        members: &[u64],
        owner: InternedId,
        mut cell: (i16, i16),
        nearby: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let edge = self
            .houses
            .get(&owner)
            .map_or(0, |house| house.authored_edge());
        let edge = if edge == -1 { 0 } else { edge };
        let all_tunnel = !members.is_empty()
            && members.iter().all(|&member| {
                self.substrate
                    .entities
                    .get(member)
                    .and_then(|member| self.object_type(member.type_ref(), rules))
                    .is_some_and(|object| object.locomotor == LocomotorKind::Tunnel)
            });
        let nearby = nearby || all_tunnel;
        if nearby {
            let speed = self
                .substrate
                .entities
                .get(members[0])
                .and_then(|member| self.object_type(member.type_ref(), rules))
                .expect("reinforcement has its resolved TechnoType")
                .speed_type;
            cell = nearby_passable_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.terrain_objects,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                (i32::from(cell.0), i32::from(cell.1)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: speed,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        }
        let mut placed_any = false;
        for &member in members {
            if cell == (0, 0) {

                #[cfg(any(test, feature = "dev-overlays"))]
                trace_placement_refused(
                    &mut self.trigger_runtime,
                    self.session.binary_frame(),
                    cell,
                );
                self.discard_constructed_limbo(member, rules, effects);
                continue;
            }
            let aircraft = self
                .substrate
                .entities
                .get(member)
                .is_some_and(|member| member.category() == EntityCategory::Aircraft);
            let heading = if nearby {
                0
            } else {
                edge.wrapping_mul(2).wrapping_shl(13) as u16
            };
            let heading = if aircraft {
                heading.wrapping_sub(0x8000)
            } else {
                heading
            };
            let facing = crate::util::direction_tables::round_facing16_to_8(heading);
            loop {
                let target = canonical_team_cell(self.resolved_terrain.as_ref(), cell);
                let coord = team_target_coord(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    target,
                )
                .expect("native Cell center coordinate");

                let (placed, next) = self.with_object_placement_scope(|sim| {
                    let placed = if all_tunnel {
                        sim.place_tunnel_reinforcement(
                            member, cell, target, coord, facing, rules, registry, effects,
                        )
                    } else {
                        sim.reveal_constructed_object_at_coord_with_overlay_context(
                            member,
                            coord,
                            facing,
                            PlacementEvidence::FootEntryAdmitted,
                            rules,
                            registry,
                            effects,
                        )
                        .is_some()
                    };
                    if placed {
                        if !aircraft {
                            team_member_queue_mission(
                                &sim.substrate.occupancy,
                                &mut sim.substrate.entities,
                                &sim.interner,
                                &sim.houses,
                                sim.resolved_terrain.as_ref(),
                                sim.session.binary_frame(),
                                member,
                                MissionType::Guard,
                                rules,
                            );

                            let _ = sim
                                .substrate
                                .mission_commence_exact(member, sim.session.binary_frame());
                        }
                        return (true, None);
                    }
                    let next = crate::util::direction::DIRECTION_DELTAS
                        .iter()
                        .enumerate()
                        .find_map(|(direction, &(dx, dy))| {
                            let candidate = (
                                cell.0.wrapping_add(dx as i16),
                                cell.1.wrapping_add(dy as i16),
                            );
                            if map_cell_in_bounds(
                                sim.playfield_bounds(),
                                sim.playfield_size_height(),
                                candidate,
                            ) {
                                return None;
                            }
                            (mover_can_enter(
                                sim.playfield_bounds(),
                                sim.object_placement_scope_depth(),
                                &sim.substrate.occupancy,
                                &sim.substrate.raw_cell_occupation,
                                &sim.substrate.entities,
                                &sim.interner,
                                &sim.terrain_objects,
                                &sim.session,
                                &sim.debug_tools,
                                &sim.fog,
                                &sim.house_alliances,
                                &sim.team_script_vm,
                                &sim.houses,
                                sim.resolved_terrain.as_ref(),
                                sim.overlay_grid.as_ref(),
                                &sim.ares_firestorm,
                                member,
                                candidate,
                                InfantryEntryArgs {
                                    direction: direction as i32,
                                    height: -1,
                                    previous_cell: None,
                                },
                                EntryQueryMode::CheckLocomotor,
                                rules,
                            )
                            .expect("reinforcement uses its shared class admission receiver")
                                == 0)
                                .then_some(candidate)
                        });
                    if next.is_none() {
                        #[cfg(any(test, feature = "dev-overlays"))]
                        trace_placement_refused(
                            &mut sim.trigger_runtime,
                            sim.session.binary_frame(),
                            cell,
                        );
                        sim.discard_constructed_limbo(member, rules, effects);
                    }
                    (false, next)
                });
                if placed {

                    placed_any = true;
                    break;
                }
                cell = next.unwrap_or((0, 0));
                if cell == (0, 0) {
                    break;
                }
            }
        }
        placed_any
    }

    fn place_tunnel_reinforcement(
        &mut self,
        member: u64,
        cell: (i16, i16),
        target: TeamTarget,
        coord: DriveCoord,
        facing: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let below = DriveCoord {
            z: coord.z.wrapping_sub(0x190),
            ..coord
        };
        if self
            .reveal_constructed_object_at_coord_with_overlay_context(
                member,
                below,
                facing,
                PlacementEvidence::FootEntryAdmitted,
                rules,
                registry,
                effects,
            )
            .is_none()
        {
            return false;
        }
        let Some(location) = self.substrate.entities.get(member).map(|entity| {
            crate::sim::movement::ground_pose::object_location(
                entity,
                self.resolved_terrain.as_ref(),
            )
        }) else {
            return true;
        };
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            member,
            DriveCoord {
                z: TUNNEL_DEPTH_Z,
                ..location
            },
            rules,
            registry,
        );
        team_member_set_destination(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            member,
            Some(target),
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(entity) = self.substrate.entities.get_mut(member) {
            entity
                .foot_speed
                .set_speed_fraction_native_bits(NativeF64Bits::ONE.bits());
        }
        tunnel_move_to(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            self.session.binary_frame(),
            member,
            DriveCoord::cell(cell.0 as u16, cell.1 as u16, 0),
            rules,
            registry,
        );
        true
    }
}
