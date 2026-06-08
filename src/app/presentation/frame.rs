use crate::app::presentation::instances::TetherDraw;
use crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder;
use crate::app::presentation::render_pose::RenderPose;
use crate::map::entities::EntityCategory;
use crate::render::draw_state::ObserverDrawContext;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;

pub(crate) struct Capture<'a> {
    pub(crate) runtime: &'a SimRuntime,
    pub(crate) sim: &'a Simulation,
    pub(crate) binary_frame: u32,

    pub(crate) observer: Option<&'a str>,
    pub(crate) observer_id: Option<InternedId>,

    pub(crate) sidebar_types: &'a crate::app::sidebar_projection::SidebarTypes,

    pub(crate) status_rows: bool,

    pub(crate) cells: Option<crate::map::resolved_terrain::NativeCellQuery<'a>>,

    psychic: Option<(InternedId, Vec<(crate::sim::components::DriveCoord, i32)>)>,
}

impl Capture<'_> {
    pub(crate) fn rules(&self) -> &crate::rules::ruleset::RuleSet {
        &self.runtime.resources.rules
    }

    pub(crate) fn object_type(
        &self,
        entity: &GameEntity,
    ) -> Option<&crate::rules::object_type::ObjectType> {
        self.sim
            .interner()
            .object_type(entity.type_ref(), self.rules())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ObjectRecord {
    id: u64,
    category: EntityCategory,
    type_ref: InternedId,
    owner: InternedId,
    is_voxel: bool,
    on_bridge: bool,
    ion_blast_lift: i8,
    pub(crate) position: crate::sim::components::Position,

    pub(crate) body_facing: crate::sim::movement::FacingClass,
    pub(crate) body_frame_counter: crate::sim::animation::BodyFrameCounter,
    pub(crate) unit_firing_counter: crate::sim::animation::UnitFiringCounter,
    pub(crate) unit_death_counter: crate::sim::animation::UnitDeathCounter,

    pub(crate) foot_occupation_enabled: bool,

    pub(crate) on_carryall: bool,
    pub(crate) parasite_infested: bool,
    pub(crate) turret_anim_frame: crate::sim::combat::gattling::TurretAnimCounter,
    pub(crate) health: crate::sim::combat::Health,
    pub(crate) veterancy: crate::sim::combat::veterancy::Veterancy,
    pub(crate) flashing: Flashing,
    pub(crate) deactivated: Deactivated,
    pub(crate) repairing: Repairing,
    pub(crate) lifecycle: crate::sim::world::ObjectLifecycle,
    pub(crate) in_tube: bool,
    pub(crate) locomotor: Option<LocomotorView>,
    pub(crate) navigation: Navigation,
    pub(crate) last_fire_frame: crate::sim::combat::world_fire::LastFireFrame,

    pub(crate) building_art: crate::util::sparse::Sparse<crate::sim::building_art::BuildingArt>,
    pub(crate) animation: Option<crate::sim::animation::Animation>,
    pub(crate) miner: Option<Miner>,
    pub(crate) cloak: Option<Cloak>,

    pub(crate) capture_manager: Option<()>,
    pub(crate) spawn_manager: Option<SpawnManager>,
    pub(crate) invulnerability:
        Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    pub(crate) airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    pub(crate) temporal: Temporal,
    pub(crate) berserk: Berserk,
    pub(crate) crash: Crash,
    pub(crate) sinking: Sinking,
    pub(crate) passenger_role: PassengerRole,

    pub(crate) rocking: Option<()>,
    pub(crate) mission: Mission,
    pub(crate) tether: Tether,
    pub(crate) disguise: Option<crate::sim::cloak_disguise::DisguiseRuntime>,
    pub(crate) display_type_override: DisplayTypeOverride,
    pub(crate) selection: crate::sim::world::Selection,

    pub(crate) applied_fraction: crate::util::native_x87::NativeF64Bits,

    pub(crate) drawn_cargo: Option<u64>,

    answers: Answers,

    pub(crate) pose: RenderPose,

    pub(crate) shp_body_facing: u16,

    pub(crate) tether_draw: TetherDraw,

    pub(crate) place: Place,

    pub(crate) seen: Seen,

    pub(crate) hud: crate::app::presentation::ui_overlays::HudFacts,

    pub(crate) scene: crate::app::presentation::frame_scene::SceneFacts,
}

#[derive(Clone, Debug)]
struct Answers {
    is_fully_deployed: bool,
    unit_deploying: bool,
    current_turret_index: i32,
    current_weapon_number: i32,
    is_falling_down: bool,
    is_warped_out: bool,
    is_warping_in: bool,
    construction_stage_value: i32,

    building_construction_control: Option<[i32; 3]>,
    building_up: bool,
    building_down: bool,
    in_construction_bstate: bool,
    infantry_sprite_pose: Option<(i32, i32)>,
    building_online: bool,
    has_airstrike_marker: bool,
    building_cloak_stage: u8,
    driver_killed: bool,
    #[cfg(feature = "phobos")]
    is_power_plant_enhancer_active: bool,
    emp_remaining: i32,
    is_under_emp: bool,
    #[cfg(feature = "phobos")]
    shield: Option<crate::sim::shield::ShieldState>,
    #[cfg(feature = "phobos")]
    phobos_attach_effects: crate::sim::attach_effect::AttachEffectList,
}

impl Answers {
    fn of(entity: &GameEntity) -> Self {
        Self {
            is_fully_deployed: entity.is_fully_deployed(),
            unit_deploying: entity.unit_deploying(),
            current_turret_index: entity.current_turret_index(),
            current_weapon_number: entity.current_weapon_number(),
            is_falling_down: entity.is_falling_down(),
            is_warped_out: entity.is_warped_out(),
            is_warping_in: entity.is_warping_in(),
            construction_stage_value: entity.construction_stage_value(),
            building_construction_control: entity.built_construction_control(),
            building_up: entity.building_up(),
            building_down: entity.building_down(),
            in_construction_bstate: entity.in_construction_bstate(),
            infantry_sprite_pose: entity.infantry_sprite_pose(),
            building_online: entity.building_online(),
            has_airstrike_marker: entity.has_airstrike_marker(),
            building_cloak_stage: entity.building_cloak_stage(),
            driver_killed: entity.driver_killed(),
            #[cfg(feature = "phobos")]
            is_power_plant_enhancer_active: entity.is_power_plant_enhancer_active(),
            emp_remaining: entity.emp_remaining(),
            is_under_emp: entity.is_under_emp(),
            #[cfg(feature = "phobos")]
            shield: entity.shield().cloned(),
            #[cfg(feature = "phobos")]
            phobos_attach_effects: entity.phobos_attach_effects().clone(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LocomotorView {
    kind: crate::rules::locomotor_type::LocomotorKind,
    fly_phase_callbacks: Option<(bool, bool)>,
    current_fly_speed: Option<crate::util::native_x87::NativeF64Bits>,
    rocket: Option<RocketDraw>,

    tunnel_has_shadow: Option<bool>,

    tunnel_runtime: Option<crate::sim::movement::tunnel_movement::TunnelRuntime>,

    drive_track: Option<[Option<crate::sim::components::DriveCoord>; 2]>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RocketDraw {

    pub(crate) key_bits: Option<u32>,
}

impl LocomotorView {

    pub(crate) fn of<'r>(
        locomotor: &crate::sim::movement::locomotor::LocomotorState,
        rocket_block: impl FnOnce() -> Option<&'r crate::rules::missile_spawn::MissileSpawnParams>,
    ) -> Self {
        use crate::sim::movement::track_process::TrackFamily;
        let kind = locomotor.active_kind();
        Self {
            kind,
            fly_phase_callbacks: locomotor.fly_phase_callbacks(),
            current_fly_speed: locomotor.current_fly_speed(),
            rocket: locomotor.rocket_runtime().map(|rocket| RocketDraw {
                key_bits: rocket_block().and_then(|block| rocket.draw_key_bits(block)),
            }),
            tunnel_has_shadow: locomotor
                .tunnel_runtime()
                .map(crate::sim::movement::tunnel_movement::TunnelRuntime::has_shadow),
            tunnel_runtime: locomotor.tunnel_runtime().copied(),
            drive_track: (kind == crate::rules::locomotor_type::LocomotorKind::Drive).then(|| {
                [
                    locomotor.track_destination(TrackFamily::Drive),
                    locomotor.track_head(TrackFamily::Drive),
                ]
            }),
        }
    }

    pub(crate) fn active_kind(&self) -> crate::rules::locomotor_type::LocomotorKind {
        self.kind
    }

    pub(crate) fn fly_phase_callbacks(&self) -> Option<(bool, bool)> {
        self.fly_phase_callbacks
    }

    pub(crate) fn current_fly_speed(&self) -> Option<crate::util::native_x87::NativeF64Bits> {
        self.current_fly_speed
    }

    pub(crate) fn rocket(&self) -> Option<RocketDraw> {
        self.rocket
    }

    pub(crate) fn tunnel_has_shadow(&self) -> Option<bool> {
        self.tunnel_has_shadow
    }

    pub(crate) fn tunnel_runtime(
        &self,
    ) -> Option<&crate::sim::movement::tunnel_movement::TunnelRuntime> {
        self.tunnel_runtime.as_ref()
    }

    pub(crate) fn drive_track(&self) -> Option<[Option<crate::sim::components::DriveCoord>; 2]> {
        self.drive_track
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Place {

    pub(crate) world_z_leptons: i32,

    pub(crate) flight_height: i32,

    pub(crate) landing_base: i32,

    pub(crate) hover_draw_slope: u8,

    pub(crate) moving: Option<bool>,

    pub(crate) world_z_leptons_off_map: i32,

    pub(crate) jumpjet_target_facing: Option<u16>,

    pub(crate) structure: Option<StructureArt>,

    pub(crate) contact0: Option<Contact>,

    pub(crate) action_line: Option<crate::app::presentation::target_lines::SelectedActionLine>,

    pub(crate) psychically_detected: bool,

    pub(crate) airstrike_designation: Option<AirstrikeDesignation>,

    pub(crate) airstrike_tint_active: bool,

    pub(crate) ares_operated: bool,

    #[cfg(feature = "phobos")]
    pub(crate) airstrike_laser_target_color: i32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AirstrikeDesignation {
    pub(crate) coords: [crate::sim::components::DriveCoord; 2],

    #[cfg(feature = "phobos")]
    pub(crate) color: [u8; 3],
}

impl AirstrikeDesignation {
    fn of(entity: &GameEntity, at: &Capture<'_>) -> Option<Self> {
        let id = entity.stable_id();
        if !entity.seldom.airstrike.links_to(id) {
            return None;
        }
        Some(Self {
            coords: at.sim.airstrike_designation_coordinates(id, at.rules())?,
            #[cfg(feature = "phobos")]
            color: at.sim.airstrike_line_color(id, at.rules()),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Contact {
    pub(crate) category: EntityCategory,
    pub(crate) type_ref: InternedId,
    pub(crate) mission: Mission,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StructureArt {
    pub(crate) invisible_in_game: bool,

    pub(crate) image: [crate::sim::building_art::BuildingImage; 2],

    pub(crate) current_body_frame: i32,

    pub(crate) gate_open_body_frame: Option<i32>,

    pub(crate) factory_unload_roof: Option<bool>,
}

impl StructureArt {
    fn of(entity: &GameEntity, at: &Capture<'_>) -> Option<Self> {
        use crate::sim::building_art;
        if entity.category() != EntityCategory::Structure {
            return None;
        }
        let rules = at.rules();
        let object = at.object_type(entity)?;
        let art = rules
            .art()
            .resolve_metadata_entry(at.sim.interner().resolve(entity.type_ref()), &object.image);
        let gate_stages = object
            .gate
            .then(|| art.map_or(9, |entry| entry.building_gate_stages));
        Some(Self {
            invisible_in_game: object.invisible_in_game,
            image: [
                building_art::building_image(entity, false),
                building_art::building_image(entity, true),
            ],
            current_body_frame: building_art::current_body_frame(
                entity,
                object,
                rules,
                at.sim.object_tech_level(object),
            ),
            gate_open_body_frame: gate_stages.and_then(|gate_stages| {
                building_art::gate_open_body_frame(
                    entity,
                    gate_stages,
                    object.strength,
                    rules.general.condition_yellow,
                    at.binary_frame,
                )
            }),
            factory_unload_roof: entity.building_art.factory_unload_roof(),
        })
    }
}

impl Place {

    fn of(entity: &GameEntity, pose: &RenderPose, world_z_leptons: i32, at: &Capture<'_>) -> Self {
        use crate::rules::locomotor_type::LocomotorKind;
        let sim = at.sim;
        let locomotor = entity.locomotor.as_ref().map(|loco| loco.active_kind());
        let psychically_detected = at.psychic.as_ref().is_some_and(|(viewer, sites)| {
            sim.techno_intent_psychically_detected(
                entity.stable_id(),
                *viewer,
                sites,
                at.cells.as_ref(),
            )
        });

        let draws_action_line = psychically_detected
            || (entity.seldom.selection.is_selected()
                && entity.category() != EntityCategory::Structure)
            || (entity.category() == EntityCategory::Unit
                && entity.attack_target.target().is_some()
                && at
                    .rules()
                    .object(sim.interner().resolve(entity.type_ref()))
                    .is_some_and(|object| object.target_laser));
        Self {
            world_z_leptons,
            flight_height: crate::sim::movement::air_movement::queried_flight_height(
                entity,
                at.cells.as_ref(),
            ),
            landing_base: crate::sim::movement::air_movement::aircraft_landing_base(
                entity,
                sim.entities(),
                Some((at.rules(), sim.interner())),
            ),
            hover_draw_slope: if locomotor == Some(LocomotorKind::Hover) {
                crate::sim::movement::hover::hover_draw_slope(
                    entity,
                    at.cells.as_ref(),
                    pose.angles,
                )
            } else {
                0
            },
            moving: crate::sim::movement::motion_query::is_moving(entity),
            world_z_leptons_off_map: crate::sim::movement::ground_pose::object_world_z_leptons(
                entity, None,
            ),
            jumpjet_target_facing: entity
                .attack_target
                .target()
                .filter(|_| {
                    entity.category() == EntityCategory::Infantry
                        && locomotor == Some(LocomotorKind::Jumpjet)
                })
                .and_then(|target| {
                    crate::sim::movement::turret::facing_toward_target(
                        entity,
                        &target,
                        sim.entities(),
                        sim.terrain_objects(),
                        sim.resolved_terrain(),
                    )
                }),
            structure: StructureArt::of(entity, at),
            airstrike_designation: AirstrikeDesignation::of(entity, at),
            action_line: draws_action_line
                .then(|| {
                    crate::app::presentation::target_lines::action_line_endpoints(
                        entity,
                        sim,
                        Some(at.rules()),
                        at.cells.as_ref(),
                    )
                })
                .flatten(),
            psychically_detected,

            airstrike_tint_active: entity.category() == EntityCategory::Structure
                && sim.airstrike_tint_active(entity.stable_id()),

            ares_operated: at.rules().ares()
                && sim.ares_is_operated(entity.stable_id(), at.rules()),
            #[cfg(feature = "phobos")]
            airstrike_laser_target_color: sim
                .airstrike_laser_target_color(entity.stable_id(), at.rules()),
            contact0: entity
                .seldom
                .radio_contacts
                .slot(0)
                .and_then(|id| sim.entities().get(id))
                .map(|contact| Contact {
                    category: contact.category(),
                    type_ref: contact.type_ref(),
                    mission: Mission::of(&contact.mission),
                }),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {

    pub(crate) observer: ObserverDrawContext,

    pub(crate) visual_character: u8,

    pub(crate) disguised_to_observer: bool,

    pub(crate) disguise_hides_house: bool,
}

impl Seen {
    fn of(entity: &GameEntity, at: &Capture<'_>) -> Self {
        let sim = at.sim;
        let rules = at.rules();
        let observer = crate::app::presentation::instances::observer_draw_context(
            sim.client_world(),
            entity,
            at.observer,
            at.observer_id,
            Some(rules),
        );
        let visual_character = entity.visual_character(
            observer.cloaking_stages,
            observer.invisible,
            entity.seldom.discovery.owned_by_current_house(),
            crate::sim::cloak_disguise::VisualCharacterQuery::screen(
                true,
                observer.observer_present,
                observer.detects_cloak,
                observer.owner_is_mutually_allied,
                observer.is_campaign,
                false,
            ),
        );
        let disguised_to = |viewer| {
            entity.is_disguised_to(
                viewer,
                Some(sim.fog()),
                Some(sim.house_alliances()),
                sim.interner(),
            )
        };
        let hides_house = |viewer| {
            entity.disguise_hides_house_from(
                viewer,
                Some(sim.fog()),
                Some(sim.house_alliances()),
                sim.interner(),
            )
        };
        Self {
            observer,
            visual_character,
            disguised_to_observer: at.observer_id.is_some_and(disguised_to),
            disguise_hides_house: at.observer_id.is_some_and(hides_house),
        }
    }
}

impl ObjectRecord {
    fn capture(entity: &GameEntity, at: &Capture<'_>) -> Self {
        let pose = RenderPose::read(entity, at.binary_frame);
        let answers = Answers::of(entity);

        let location =
            crate::sim::movement::ground_pose::object_location(entity, at.sim.resolved_terrain());
        let place = Place::of(entity, &pose, location.z, at);
        let seen = Seen::of(entity, at);
        let hud = crate::app::presentation::ui_overlays::HudFacts::capture(entity, at, location);

        let scene =
            crate::app::presentation::frame_scene::SceneFacts::capture(entity, at, location);
        let tether_draw =
            crate::app::presentation::instances::tether_draw(entity, at.sim.entities());
        Self {
            id: entity.stable_id(),
            category: entity.category(),
            type_ref: entity.type_ref(),
            owner: entity.owner(),
            is_voxel: entity.is_voxel(),
            on_bridge: entity.on_bridge(),
            ion_blast_lift: entity.ion_blast_lift_pixels(),
            position: entity.position,
            body_facing: entity.body_facing,
            body_frame_counter: entity.body_frame_counter,
            unit_firing_counter: entity.unit_firing_counter,
            unit_death_counter: entity.unit_death_counter,
            foot_occupation_enabled: entity.foot_occupation_enabled(),
            on_carryall: entity.is_on_carryall(),
            parasite_infested: entity.parasite.is_infested(),
            turret_anim_frame: entity.turret_anim_frame,
            health: entity.health,
            veterancy: entity.veterancy,
            flashing: Flashing {
                frames: entity.flashing.frames(),
            },
            deactivated: Deactivated {
                offline: entity.deactivated.is_offline(),
            },
            repairing: Repairing {
                on: entity.building.repairing.is_on(),
            },
            lifecycle: entity.lifecycle,
            in_tube: entity.low_bridge_tube_state.is_some(),
            locomotor: entity.locomotor.as_ref().map(|locomotor| {
                LocomotorView::of(locomotor, || {
                    let type_name = at.sim.interner().resolve(entity.type_ref());
                    Some(at.rules().rocket_block(type_name).0)
                })
            }),
            navigation: Navigation {
                nav_com: entity.navigation.nav_com(),
            },
            last_fire_frame: entity.last_fire_frame,

            building_art: entity.building_art.clone(),
            animation: entity.animation,
            miner: entity.miner().map(|miner| Miner {
                harvesting_at_rest: miner.harvesting()
                    && !crate::sim::movement::motion_query::is_moving_now(
                        entity,
                        crate::sim::movement::SpeedRules::new(
                            at.rules(),
                            at.sim.interner(),
                            at.sim.houses(),
                        ),
                        at.binary_frame.wrapping_sub(1),
                    ),
            }),
            cloak: entity.cloak().map(|cloak| Cloak {
                state: cloak.state(),
                depth: cloak.depth(),
            }),
            capture_manager: entity.capture_manager().map(|_| ()),
            spawn_manager: entity.spawn_manager().map(|manager| SpawnManager {
                docked: manager.count_docked_spawns(),
            }),
            invulnerability: entity.invulnerability,
            airstrike_tint: entity.airstrike_tint,
            temporal: Temporal {
                warped: entity.temporal.is_warped(),
            },
            berserk: Berserk {
                active: entity.berserk.is_active(),
            },
            crash: Crash {
                crashing: entity.crash.is_crashing(),
            },
            sinking: Sinking {
                active: entity.sinking.is_active(),
            },
            passenger_role: PassengerRole::of(entity.passenger_role()),
            rocking: entity.rocking.as_ref().map(|_| ()),
            mission: Mission::of(&entity.mission),
            tether: Tether {
                partner: entity.seldom.tether.partner().is_some(),
            },
            disguise: entity.seldom.disguise,
            display_type_override: DisplayTypeOverride {
                image: entity.seldom.display_type_override.image(),
            },
            selection: entity.seldom.selection,
            applied_fraction: entity.foot_speed.native_applied_fraction(),

            drawn_cargo: (entity.category() == EntityCategory::Aircraft)
                .then(|| at.sim.carryall_drawn_cargo(entity.stable_id(), at.rules()))
                .flatten(),
            answers,
            place,
            seen,
            hud,
            scene,
            pose,
            shp_body_facing: if at.rules().ares() {
                entity.body_facing_current_ares(at.binary_frame)
            } else {
                entity.body_facing_current(at.binary_frame)
            },
            tether_draw,
        }
    }

    pub(crate) fn stable_id(&self) -> u64 {
        self.id
    }

    pub(crate) fn category(&self) -> EntityCategory {
        self.category
    }

    pub(crate) fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    pub(crate) fn owner(&self) -> InternedId {
        self.owner
    }

    pub(crate) fn is_voxel(&self) -> bool {
        self.is_voxel
    }

    pub(crate) fn on_bridge(&self) -> bool {
        self.on_bridge
    }

    pub(crate) fn ion_blast_lift_pixels(&self) -> i8 {
        self.ion_blast_lift
    }

    pub(crate) fn body_facing_current(&self, frame: u32) -> u16 {
        self.body_facing.current(frame)
    }

    pub(crate) fn is_object_alive(&self) -> bool {
        self.lifecycle.object_alive()
    }

    pub(crate) fn in_limbo(&self) -> bool {
        self.lifecycle.in_limbo()
    }

    pub(crate) fn is_fully_deployed(&self) -> bool {
        self.answers.is_fully_deployed
    }

    pub(crate) fn unit_deploying(&self) -> bool {
        self.answers.unit_deploying
    }

    pub(crate) fn current_turret_index(&self) -> i32 {
        self.answers.current_turret_index
    }

    pub(crate) fn current_weapon_number(&self) -> i32 {
        self.answers.current_weapon_number
    }

    pub(crate) fn is_falling_down(&self) -> bool {
        self.answers.is_falling_down
    }

    pub(crate) fn is_warped_out(&self) -> bool {
        self.answers.is_warped_out
    }

    pub(crate) fn is_warping_in(&self) -> bool {
        self.answers.is_warping_in
    }

    pub(crate) fn construction_stage_value(&self) -> i32 {
        self.answers.construction_stage_value
    }

    pub(crate) fn building_construction_control(&self) -> [i32; 3] {
        self.answers
            .building_construction_control
            .unwrap_or_default()
    }

    pub(crate) fn building_up(&self) -> bool {
        self.answers.building_up
    }

    pub(crate) fn building_down(&self) -> bool {
        self.answers.building_down
    }

    pub(crate) fn in_construction_bstate(&self) -> bool {
        self.answers.in_construction_bstate
    }

    pub(crate) fn infantry_sprite_pose(&self) -> Option<(i32, i32)> {
        self.answers.infantry_sprite_pose
    }

    pub(crate) fn building_online(&self) -> bool {
        self.answers.building_online
    }

    pub(crate) fn has_airstrike_marker(&self) -> bool {
        self.answers.has_airstrike_marker
    }

    pub(crate) fn building_cloak_stage(&self) -> u8 {
        self.answers.building_cloak_stage
    }

    pub(crate) fn driver_killed(&self) -> bool {
        self.answers.driver_killed
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn is_power_plant_enhancer_active(&self) -> bool {
        self.answers.is_power_plant_enhancer_active
    }

    pub(crate) fn emp_remaining(&self) -> i32 {
        self.answers.emp_remaining
    }

    pub(crate) fn is_under_emp(&self) -> bool {
        self.answers.is_under_emp
    }

    pub(crate) fn voxel_recoil(&self) -> ([f32; 2], bool) {
        self.pose.recoil
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn shield(&self) -> Option<&crate::sim::shield::ShieldState> {
        self.answers.shield.as_ref()
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn phobos_attach_effects(&self) -> &crate::sim::attach_effect::AttachEffectList {
        &self.answers.phobos_attach_effects
    }
}

impl crate::render::locomotor_visual::Placed for ObjectRecord {
    fn placed_position(&self) -> &crate::sim::components::Position {
        &self.position
    }

    fn placed_category(&self) -> EntityCategory {
        self.category
    }
}

impl crate::render::snapshot::SnapshotObject for ObjectRecord {
    fn stable_id(&self) -> u64 {
        self.id
    }
    fn category(&self) -> EntityCategory {
        self.category
    }
    fn owner(&self) -> InternedId {
        self.owner
    }
    fn type_ref(&self) -> InternedId {
        self.type_ref
    }
    fn is_voxel(&self) -> bool {
        self.is_voxel
    }
    fn on_bridge(&self) -> bool {
        self.on_bridge
    }
    fn position(&self) -> &crate::sim::components::Position {
        &self.position
    }
    fn lifecycle(&self) -> &crate::sim::world::ObjectLifecycle {
        &self.lifecycle
    }
    fn disguise(&self) -> Option<&crate::sim::cloak_disguise::DisguiseRuntime> {
        self.disguise.as_ref()
    }
    fn cloak_state(&self) -> i32 {
        self.cloak.as_ref().map_or(0, |cloak| cloak.state())
    }
    fn cloak_depth(&self) -> i32 {
        self.cloak.as_ref().map_or(0, |cloak| cloak.depth() as i32)
    }
    fn veterancy(&self) -> &crate::sim::combat::veterancy::Veterancy {
        &self.veterancy
    }
    fn sinking(&self) -> bool {
        self.sinking.is_active()
    }
    fn building_cloak_stage(&self) -> u8 {
        self.answers.building_cloak_stage
    }
    fn is_warped_out(&self) -> bool {
        self.answers.is_warped_out
    }
    fn is_warping_in(&self) -> bool {
        self.answers.is_warping_in
    }
    fn visual_character(&self) -> u8 {
        self.seen.visual_character
    }
    fn center_xy(&self) -> [i32; 2] {
        [self.hud.get_coords.x, self.hud.get_coords.y]
    }
    fn screen_position(&self) -> (f32, f32) {
        let [x, y] = self.pose.screen;
        (x, y)
    }
    fn world_z_leptons_off_map(&self) -> i32 {
        self.place.world_z_leptons_off_map
    }
    fn radar(&self) -> &crate::render::radar::RadarFacts {
        &self.scene.radar
    }
}

impl crate::render::snapshot::SnapshotObjects for PresentationFrame {
    type Object = ObjectRecord;
    fn object(&self, id: u64) -> Option<&ObjectRecord> {
        PresentationFrame::object(self, id)
    }
    fn objects(&self) -> impl Iterator<Item = &ObjectRecord> {
        PresentationFrame::objects(self)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Navigation {
    nav_com: Option<crate::sim::components::NavTargetRef>,
}

impl Navigation {
    pub(crate) fn nav_com(&self) -> Option<crate::sim::components::NavTargetRef> {
        self.nav_com
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Mission {
    current: crate::sim::mission::MissionId,
    queued: crate::sim::mission::MissionId,
    effective: crate::sim::mission::MissionId,
}

impl Mission {
    fn of(mission: &crate::sim::mission::MissionCom) -> Self {
        Self {
            current: mission.current(),
            queued: mission.queued(),
            effective: mission.effective(),
        }
    }

    pub(crate) fn current(&self) -> crate::sim::mission::MissionId {
        self.current
    }

    pub(crate) fn queued(&self) -> crate::sim::mission::MissionId {
        self.queued
    }

    pub(crate) fn effective(&self) -> crate::sim::mission::MissionId {
        self.effective
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Miner {
    harvesting_at_rest: bool,
}

impl Miner {

    pub(crate) fn is_harvesting_at_rest(self) -> bool {
        self.harvesting_at_rest
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Cloak {
    state: i32,
    depth: u32,
}

impl Cloak {
    pub(crate) fn state(&self) -> i32 {
        self.state
    }

    pub(crate) fn depth(&self) -> u32 {
        self.depth
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SpawnManager {
    docked: usize,
}

impl SpawnManager {

    pub(crate) fn count_docked_spawns(&self) -> usize {
        self.docked
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Temporal {
    warped: bool,
}

impl Temporal {

    pub(crate) fn is_warped(&self) -> bool {
        self.warped
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tether {
    partner: bool,
}

impl Tether {

    pub(crate) fn has_partner(&self) -> bool {
        self.partner
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PassengerRole {
    inside_transport: bool,
    #[cfg(feature = "phobos")]
    cargo: Option<Cargo>,
}

impl PassengerRole {
    fn of(role: &crate::sim::passenger::PassengerRole) -> Self {
        Self {
            inside_transport: role.is_inside_transport(),
            #[cfg(feature = "phobos")]
            cargo: role.cargo().map(|cargo| Cargo {
                count: cargo.count(),
                total_size: cargo.total_size(),
            }),
        }
    }

    pub(crate) fn is_inside_transport(&self) -> bool {
        self.inside_transport
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn cargo(&self) -> Option<&Cargo> {
        self.cargo.as_ref()
    }
}

#[cfg(feature = "phobos")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cargo {
    count: u32,
    total_size: i32,
}

#[cfg(feature = "phobos")]
impl Cargo {
    pub(crate) fn count(&self) -> u32 {
        self.count
    }

    pub(crate) fn total_size(&self) -> i32 {
        self.total_size
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Deactivated {
    offline: bool,
}

impl Deactivated {
    pub(crate) fn is_offline(self) -> bool {
        self.offline
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Repairing {
    on: bool,
}

impl Repairing {
    pub(crate) fn is_on(self) -> bool {
        self.on
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Berserk {
    active: bool,
}

impl Berserk {
    pub(crate) fn is_active(self) -> bool {
        self.active
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayTypeOverride {
    image: Option<InternedId>,
}

impl DisplayTypeOverride {
    pub(crate) fn image(self) -> Option<InternedId> {
        self.image
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Crash {
    crashing: bool,
}

impl Crash {
    pub(crate) fn is_crashing(&self) -> bool {
        self.crashing
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sinking {
    active: bool,
}

impl Sinking {
    pub(crate) fn is_active(self) -> bool {
        self.active
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Flashing {
    frames: i32,
}

impl Flashing {

    pub(crate) fn flashed(&self) -> bool {
        self.frames & 2 != 0
    }
}

#[derive(Debug, Default)]
struct SlotIndex {

    base: u64,
    shift: u32,

    starts: Vec<u32>,
}

impl SlotIndex {
    fn of(ids: &[u64]) -> Self {
        let (Some(&base), Some(&last)) = (ids.first(), ids.last()) else {
            return Self::default();
        };
        debug_assert!(ids.is_sorted_by(|a, b| a < b), "record ids ascend");

        let gap = (last - base) / ids.len() as u64;
        let shift = (u64::BITS - gap.leading_zeros()).min(u64::BITS - 1);
        let buckets = (last - base) >> shift;
        let mut starts = Vec::with_capacity(buckets as usize + 2);
        let mut slot = 0;
        for bucket in 0..=buckets {
            while ids
                .get(slot)
                .is_some_and(|&id| (id - base) >> shift < bucket)
            {
                slot += 1;
            }
            starts.push(slot as u32);
        }
        starts.push(ids.len() as u32);
        Self {
            base,
            shift,
            starts,
        }
    }

    fn slot(&self, ids: &[u64], id: u64) -> Option<usize> {
        let bucket = usize::try_from(id.checked_sub(self.base)? >> self.shift).ok()?;
        let start = *self.starts.get(bucket)? as usize;
        let end = *self.starts.get(bucket + 1)? as usize;
        let at = ids.get(start..end)?.binary_search(&id).ok()?;
        Some(start + at)
    }
}

struct Listed {
    ids: Vec<u64>,
    index: SlotIndex,
    spans: Vec<crate::app::presentation::display_members::ScreenSpan>,
    structures: Vec<usize>,
    line_sources: Vec<usize>,
}

impl Listed {
    fn of(objects: &[ObjectRecord]) -> Self {
        let mut listed = Self {
            ids: Vec::with_capacity(objects.len()),
            index: SlotIndex::default(),
            spans: Vec::with_capacity(objects.len()),
            structures: Vec::new(),
            line_sources: Vec::new(),
        };
        for (slot, object) in objects.iter().enumerate() {
            listed.ids.push(object.id);
            listed
                .spans
                .push(crate::app::presentation::display_members::ScreenSpan::of(
                    object,
                ));
            if object.category() == EntityCategory::Structure {
                listed.structures.push(slot);
            }
            if object.may_draw_a_line() {
                listed.line_sources.push(slot);
            }
        }
        listed.index = SlotIndex::of(&listed.ids);
        listed
    }
}

#[derive(Debug, Default)]
pub(crate) struct PresentationFrame {

    objects: Vec<ObjectRecord>,

    ids: Vec<u64>,

    index: SlotIndex,

    spans: Vec<crate::app::presentation::display_members::ScreenSpan>,

    structures: Vec<usize>,

    line_sources: Vec<usize>,

    display_members:
        crate::util::sync::OnceLock<crate::app::presentation::display_members::DisplayMembers>,

    display_order: NativeDisplayOrder,

    anim_coords: crate::util::lookup_hash::LookupMap<u64, crate::sim::anim_class::AnimWorldCoord>,

    parachute_animations: crate::util::lookup_hash::LookupMap<u64, u64>,

    control_groups: [Vec<u64>; 10],

    pub(crate) scene: crate::app::presentation::frame_scene::SceneFrame,

    pub(crate) psychic_detection: bool,
}

impl PresentationFrame {

    pub(crate) fn retire(self: Box<Self>) {
        crate::sim::parallel::drop_on_pool(self);
    }

    pub(crate) fn capture(
        runtime: &SimRuntime,
        sidebar_types: &crate::app::sidebar_projection::SidebarTypes,
        status_rows: bool,
    ) -> Self {
        let sim = &runtime.simulation;
        let observer_id = sim.session().current_house();
        let observer = observer_id.map(|id| sim.interner().resolve(id));
        let at = Capture {
            runtime,
            sim,
            binary_frame: sim.session().binary_frame(),
            observer,
            observer_id,
            sidebar_types,
            status_rows,
            cells: sim
                .resolved_terrain()
                .map(crate::map::resolved_terrain::NativeCellQuery::isolated),
            psychic: sim.session().current_house().and_then(|viewer| {
                let sites: Vec<_> = sim
                    .psychic_detection_sites(viewer, &runtime.resources.rules)
                    .collect();
                (!sites.is_empty()).then_some((viewer, sites))
            }),
        };

        let mut display_order = None;
        let mut anim_coords = Default::default();
        let mut parachute_animations = Default::default();
        let mut control_groups = Default::default();
        let mut records = None;
        let mut scene = None;
        let sort = || display_order = Some(NativeDisplayOrder::from_world(sim, Some(at.rules())));
        let gather = || {
            anim_coords = sim.anim_absolute_coords().collect();
            parachute_animations = sim
                .entities()
                .values()
                .filter_map(|entity| {
                    entity
                        .parachute_animation()
                        .map(|animation| (entity.stable_id(), animation))
                })
                .collect();
            control_groups = sim.projected_control_groups();
        };
        let record = || {
            let objects = sim
                .entities()
                .par_map(|_, entity| ObjectRecord::capture(entity, &at));
            records = Some((Listed::of(&objects), objects));
        };
        crate::sim::parallel::alongside(
            || {
                crate::sim::parallel::alongside(sort, || {
                    crate::sim::parallel::alongside(gather, record)
                })
            },
            || {
                scene = Some(crate::app::presentation::frame_scene::SceneFrame::capture(
                    &at,
                ))
            },
        );
        let scene = scene.expect("captured beside the records");
        let display_order = display_order.expect("sorted beside the records");
        let (listed, objects) = records.expect("captured on the pool");
        let Listed {
            ids,
            index,
            spans,
            structures,
            line_sources,
        } = listed;
        let psychic_detection = at.psychic.is_some();
        Self {
            objects,
            index,
            ids,
            spans,
            structures,
            line_sources,
            display_members: Default::default(),
            display_order,
            anim_coords,
            parachute_animations,
            control_groups,
            scene,
            psychic_detection,
        }
    }

    pub(crate) fn object(&self, id: u64) -> Option<&ObjectRecord> {
        self.index
            .slot(&self.ids, id)
            .and_then(|slot| self.record_at(slot))
    }

    pub(crate) fn slot_and_span(
        &self,
        id: u64,
    ) -> Option<(usize, crate::app::presentation::display_members::ScreenSpan)> {
        let slot = self.index.slot(&self.ids, id)?;
        Some((slot, *self.spans.get(slot)?))
    }

    pub(crate) fn record_at(&self, slot: usize) -> Option<&ObjectRecord> {
        self.objects.get(slot)
    }

    pub(crate) fn display_members(
        &self,
        sim: &Simulation,
    ) -> &crate::app::presentation::display_members::DisplayMembers {
        self.display_members.get_or_init(|| {
            crate::app::presentation::display_members::DisplayMembers::of(self, sim)
        })
    }

    pub(crate) fn display_order(&self) -> &NativeDisplayOrder {
        &self.display_order
    }

    pub(crate) fn anim_coord(&self, id: u64) -> Option<crate::sim::anim_class::AnimWorldCoord> {
        self.anim_coords.get(&id).copied()
    }

    pub(crate) fn parachute_animation(&self, id: u64) -> Option<u64> {
        self.parachute_animations.get(&id).copied()
    }

    pub(crate) fn control_groups(&self) -> &[Vec<u64>; 10] {
        &self.control_groups
    }

    pub(crate) fn sound_object_stands(&self, object: u64) -> bool {
        self.object(object).map_or_else(
            || self.scene.ui.terrain_object_stands(object),
            |record| !record.in_limbo(),
        )
    }

    pub(crate) fn contains(&self, id: u64) -> bool {
        self.object(id).is_some()
    }

    pub(crate) fn objects(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        self.objects.iter()
    }

    pub(crate) fn structures(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        self.structures.iter().map(|&slot| &self.objects[slot])
    }

    pub(crate) fn line_sources(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        self.line_sources.iter().map(|&slot| &self.objects[slot])
    }
}

impl ObjectRecord {

    fn may_draw_a_line(&self) -> bool {
        self.selection.is_selected()
            || self.capture_manager.is_some()
            || self.hud.controller().is_some()
            || self.place.airstrike_designation.is_some()
            || self.place.psychically_detected
    }
}

#[cfg(test)]
impl PresentationFrame {

    pub(crate) fn of_test(sim: &Simulation, rules: &crate::rules::ruleset::RuleSet) -> Self {
        Self::of_test_with_status_rows(sim, rules, false)
    }

    pub(crate) fn of_test_with_status_rows(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        status_rows: bool,
    ) -> Self {
        let mut simulation = sim.clone();

        let needed = sim
            .entities()
            .values()
            .map(|entity| entity.type_ref().index().max(entity.owner().index()) as usize + 1)
            .max()
            .unwrap_or(0);
        let interner = simulation.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        let types =
            crate::app::sidebar_projection::SidebarTypes::every_rules_type(&simulation, rules);
        let runtime = SimRuntime {
            simulation,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources::new(rules.clone())),
        };
        Self::capture(&runtime, &types, status_rows)
    }
}

#[cfg(test)]
impl ObjectRecord {

    pub(crate) fn of_test(entity: &GameEntity) -> Self {
        Self::of_test_in(
            entity,
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
    }

    pub(crate) fn of_test_sim(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        id: u64,
    ) -> Self {
        PresentationFrame::of_test(sim, rules)
            .object(id)
            .cloned()
            .expect("the object has a record")
    }

    pub(crate) fn of_test_in(
        entity: &GameEntity,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        let mut sim = Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();

        let needed = entity.type_ref().index().max(entity.owner().index()) as usize + 1;
        let interner = sim.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        *sim.resolved_terrain_mut_for_test() = terrain.cloned();
        sim.entities_mut_for_test().insert(entity.clone());
        PresentationFrame::of_test(&sim, rules)
            .object(entity.stable_id())
            .cloned()
            .expect("the inserted entity has a record")
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "frame_tests.rs"]
mod tests;
