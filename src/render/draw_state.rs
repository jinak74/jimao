#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObserverDrawContext {

    pub owner_is_allied: bool,

    pub detects_cloak: bool,

    pub owner_is_mutually_allied: bool,
    pub observer_present: bool,

    pub cloaking_stages: i32,
    pub invisible: bool,
    pub is_campaign: bool,

    pub owner_is_current_player: bool,

    pub disguise_owner_visible: bool,

    pub disguise_cell_present: bool,

    pub detects_disguise: bool,

    pub drawn_voxel: Option<bool>,

    pub double_thick_building: bool,
}

impl Default for ObserverDrawContext {
    fn default() -> Self {
        Self {
            owner_is_allied: false,
            detects_cloak: false,
            owner_is_mutually_allied: false,
            observer_present: false,
            cloaking_stages: crate::rules::ruleset::GeneralRules::default().cloaking_stages,
            invisible: false,
            is_campaign: false,
            owner_is_current_player: false,
            disguise_owner_visible: false,
            disguise_cell_present: false,
            detects_disguise: false,
            drawn_voxel: None,
            double_thick_building: false,
        }
    }
}

pub const FX_CLOAK: u32 = 1 << 0;

pub const FX_EMP: u32 = 1 << 1;
pub const FX_WARP: u32 = 1 << 3;

pub const FX_MIRROR: u32 = 1 << 4;
pub const FX_DISGUISE: u32 = 1 << 5;

pub const FX_SHADOW: u32 = 1 << 6;

pub(crate) const FX_SINKING_CLIP: u32 = 1 << 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloakDrawInput {
    pub character: u8,
    pub progress: i32,
    pub voxel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisguiseDrawInput {
    pub active: bool,

    pub owner_is_current_player: bool,
    pub cell_present: bool,
    pub detected: bool,

    pub blink_active: bool,

    pub start_frame: u32,
}

impl DisguiseDrawInput {

    pub(crate) fn shows_real_type(self, current_frame: u32) -> bool {
        if self.blink_active && !self.owner_is_current_player {
            return true;
        }
        if self.owner_is_current_player && self.active {
            return !(72..120).contains(&self.phase(current_frame));
        }
        !self.active || !self.cell_present || self.detected
    }

    fn phase(self, current_frame: u32) -> i32 {
        current_frame
            .wrapping_sub(self.start_frame)
            .wrapping_add(64) as i32
            % 256
    }

    fn selector_bits(self, current_frame: u32) -> u8 {
        if self.blink_active && !self.owner_is_current_player {
            0
        } else {
            selector_bits_for_percent(disguise_phase_percent(self.phase(current_frame)))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DrawStateInput {
    pub cloak: Option<CloakDrawInput>,
    pub disguise: Option<DisguiseDrawInput>,
    pub warp_out: bool,
    pub warp_in: bool,

    pub double_thick_building: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawDecision {

    pub visible: bool,
    pub state: DrawState,

    pub(crate) native_visual_state: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DrawState {
    pub remap_row: u32,
    pub fx_flags: u32,
    pub fx_params: [f32; 4],
    pub sinking_row: f32,
}

impl Default for DrawState {
    fn default() -> Self {
        Self {
            remap_row: 0,
            fx_flags: 0,
            fx_params: [1.0, 0.0, 1.0, 0.0],
            sinking_row: 0.0,
        }
    }
}

impl DrawState {

    pub(crate) fn native_selector_bits(&self) -> u32 {
        self.fx_params[1] as u32
    }

    pub(crate) fn from_native_selector(remap_row: u32, selector: u8) -> Self {
        Self {
            remap_row,
            fx_params: [
                opacity_for_selector_bits(selector),
                f32::from(selector),
                1.0,
                0.0,
            ],
            ..Self::default()
        }
    }

    pub fn resolve(input: DrawStateInput, current_frame: u32, remap_row: u32) -> DrawDecision {
        let mut state = Self {
            remap_row,
            ..Self::default()
        };
        let native_visual_state = input.cloak.map_or(0, |cloak| cloak.character);

        let Some((cloak_selector, cloak_flag)) = cloak_selector(input.cloak) else {
            return DrawDecision {
                visible: false,
                state,
                native_visual_state,
            };
        };

        let warp_selector = if input.warp_out || input.warp_in {
            state.fx_flags |= FX_WARP;
            if input.double_thick_building {
                TRANSLUCENCY_75
            } else {
                TRANSLUCENCY_50
            }
        } else {
            0
        };
        let disguise_selector = input
            .disguise
            .filter(|disguise| disguise.active && disguise.owner_is_current_player)
            .map(|disguise| disguise.selector_bits(current_frame))
            .unwrap_or(0);

        if disguise_selector != 0 {
            state.fx_flags |= FX_DISGUISE;
        }

        if cloak_flag {
            state.fx_flags |= FX_CLOAK;
        }
        let selector_bits = cloak_selector | warp_selector | disguise_selector;
        state.fx_params[0] = opacity_for_selector_bits(selector_bits);
        state.fx_params[1] = selector_bits as f32;

        DrawDecision {
            visible: true,
            state,
            native_visual_state,
        }
    }

    pub(crate) fn translucent(remap_row: u32) -> Self {
        Self::from_native_selector(remap_row, TRANSLUCENCY_50)
    }

    pub(crate) fn for_entity(
        entity: &impl crate::render::snapshot::SnapshotObject,
        current_frame: u32,
        remap_row: u32,
        observer: ObserverDrawContext,
    ) -> DrawDecision {
        Self::entity_decision(entity, current_frame, remap_row, observer, true)
    }

    pub(crate) fn for_building_slot_anims(
        building: &impl crate::render::snapshot::SnapshotObject,
        current_frame: u32,
        remap_row: u32,
        observer: ObserverDrawContext,
    ) -> DrawDecision {
        let decision = Self::entity_decision(building, current_frame, remap_row, observer, false);
        if building.building_cloak_stage() == 0 {
            return decision;
        }
        DrawDecision {
            native_visual_state: decision.native_visual_state,
            ..Self::resolve(
                DrawStateInput {
                    cloak: None,
                    disguise: None,
                    warp_out: false,
                    warp_in: false,
                    double_thick_building: observer.double_thick_building,
                },
                current_frame,
                remap_row,
            )
        }
    }

    fn entity_decision(
        entity: &impl crate::render::snapshot::SnapshotObject,
        current_frame: u32,
        remap_row: u32,
        observer: ObserverDrawContext,
        warp: bool,
    ) -> DrawDecision {
        let (warp_out, warp_in) = if warp {
            (entity.is_warped_out(), entity.is_warping_in())
        } else {
            (false, false)
        };

        let character = entity.visual_character();
        let voxel = observer.drawn_voxel.unwrap_or(entity.is_voxel());
        Self::resolve(
            DrawStateInput {
                cloak: Some(CloakDrawInput {
                    character,
                    progress: entity.cloak_depth(),
                    voxel,
                }),
                disguise: Self::disguise_input(entity, current_frame, observer),
                warp_out,
                warp_in,
                double_thick_building: observer.double_thick_building,
            },
            current_frame,
            remap_row,
        )
    }

    pub(crate) fn disguise_input(
        entity: &impl crate::render::snapshot::SnapshotObject,
        current_frame: u32,
        observer: ObserverDrawContext,
    ) -> Option<DisguiseDrawInput> {
        entity.disguise().map(|disguise| DisguiseDrawInput {
            active: disguise.is_disguised(),
            owner_is_current_player: observer.disguise_owner_visible,
            cell_present: observer.disguise_cell_present,
            detected: observer.detects_disguise,

            blink_active: disguise.blink_remaining(current_frame) != 0,
            start_frame: disguise.creation_frame(),
        })
    }

    pub(crate) fn draws_disguise(
        entity: &impl crate::render::snapshot::SnapshotObject,
        current_frame: u32,
        observer: ObserverDrawContext,
    ) -> bool {
        Self::disguise_input(entity, current_frame, observer)
            .is_some_and(|input| !input.shows_real_type(current_frame))
    }
}

pub(crate) fn building_slot_anim_ramp(
    building: &impl crate::render::snapshot::SnapshotObject,
    building_visual_state: u8,
) -> u8 {
    match building.building_cloak_stage() {
        15 if building_visual_state == 5 => 16,
        stage => stage,
    }
}

const TRANSLUCENCY_25: u8 = 0b010;
const TRANSLUCENCY_50: u8 = 0b100;
const TRANSLUCENCY_75: u8 = TRANSLUCENCY_25 | TRANSLUCENCY_50;

pub fn disguise_phase_percent(phase: i32) -> u8 {
    match phase % 256 {
        64..=67 | 76..=79 | 112..=115 | 124..=127 => 25,
        68..=75 | 116..=123 => 50,
        _ => 0,
    }
}

fn cloak_selector(cloak: Option<CloakDrawInput>) -> Option<(u8, bool)> {
    let Some(cloak) = cloak else {
        return Some((0, false));
    };

    match cloak.character {
        0 => Some((0, false)),
        1 => Some((TRANSLUCENCY_25, true)),
        2 | 3 => Some((TRANSLUCENCY_50, true)),
        4 => Some((
            if cloak.progress == 0 {
                TRANSLUCENCY_25
            } else {
                TRANSLUCENCY_50
            } | if cloak.voxel { 8 } else { 0 },
            true,
        )),
        _ => None,
    }
}

fn selector_bits_for_percent(percent: u8) -> u8 {
    match percent {
        25 => TRANSLUCENCY_25,
        50 => TRANSLUCENCY_50,
        _ => 0,
    }
}

fn opacity_for_selector_bits(bits: u8) -> f32 {
    match bits & (TRANSLUCENCY_25 | TRANSLUCENCY_50) {
        TRANSLUCENCY_25 => 0.75,
        TRANSLUCENCY_50 => 0.5,
        TRANSLUCENCY_75 => 0.25,
        _ => 1.0,
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::app::presentation::frame::ObjectRecord;
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::InternedId;
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};

    fn entity() -> GameEntity {
        GameEntity::new_at_frame_zero_for_test(
            1,
            0,
            0,
            0,
            0,
            InternedId::from_index(0),
            Health::new(100),
            InternedId::from_index(0),
            EntityCategory::Unit,
            0,
            1,
            true,
        )
    }

    #[test]
    fn disguise_formula_matches_locked_yr_vectors() {
        for (phase, expected) in [
            (0, 0),
            (64, 25),
            (70, 50),
            (78, 25),
            (100, 0),
            (120, 50),
            (126, 25),
            (200, 0),
        ] {
            assert_eq!(disguise_phase_percent(phase), expected);
        }
    }

    #[test]
    fn shp_character_four_does_not_use_voxel_neighbor_material() {
        for (progress, expected) in [(0, 2), (1, 4)] {
            let decision = DrawState::resolve(
                DrawStateInput {
                    cloak: Some(CloakDrawInput {
                        character: 4,
                        progress,
                        voxel: false,
                    }),
                    ..DrawStateInput::default()
                },
                0,
                0,
            );
            assert_eq!(decision.state.native_selector_bits(), expected);
        }
    }

    #[test]
    fn visible_cloak_warp_disguise_tint_and_remap_stay_independent() {
        let decision = DrawState::resolve(
            DrawStateInput {
                cloak: Some(CloakDrawInput {
                    character: 1,
                    progress: 1,
                    voxel: true,
                }),
                disguise: Some(DisguiseDrawInput {
                    active: true,
                    owner_is_current_player: true,
                    cell_present: true,
                    detected: false,
                    blink_active: false,
                    start_frame: 0,
                }),
                warp_out: true,
                ..DrawStateInput::default()
            },
            0,
            7,
        );

        assert!(decision.visible);
        assert_eq!(decision.state.remap_row, 7);
        assert_eq!(decision.state.fx_flags, FX_CLOAK | FX_WARP | FX_DISGUISE);
        assert_eq!(decision.state.fx_params[0], 0.25);
        assert_eq!(decision.state.fx_params[1], 6.0);
    }

    #[test]
    fn building_slot_anims_take_no_warp_from_their_building() {
        let mut building = entity();
        building.set_category_for_test(EntityCategory::Structure);
        building.set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(9));
        assert!(building.is_warped_out());
        let building = ObjectRecord::of_test(&building);
        let body = DrawState::for_entity(&building, 0, 3, ObserverDrawContext::default()).state;
        assert_eq!((body.fx_flags, body.fx_params[0]), (FX_WARP, 0.5));
        let anims =
            DrawState::for_building_slot_anims(&building, 0, 3, ObserverDrawContext::default())
                .state;
        assert_eq!((anims.fx_flags, anims.fx_params[0]), (0, 1.0));
    }

    fn sensed_by_the_player(entity: &GameEntity) -> ObjectRecord {
        let mut sim = crate::sim::world::Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
        let viewer = sim.interner_mut_for_test().intern("SENSING-PLAYER");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(8, 8);
        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
        let cell = |v| crate::util::lepton::lepton_to_cell(v) as u16;
        sim.fog_mut_for_test()
            .increment_sensor_at(viewer, cell(x), cell(y));
        sim.entities_mut_for_test().insert(entity.clone());
        crate::app::presentation::frame::PresentationFrame::of_test(
            &sim,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .object(entity.stable_id())
        .cloned()
        .expect("the building has a record")
    }

    #[test]
    fn a_fading_building_hands_its_slot_anims_a_ramp_not_its_visual_state() {
        let mut building = entity();
        building.set_category_for_test(EntityCategory::Structure);
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        let observer = ObserverDrawContext::default();
        for (stage, sensed, body_visible, ramp) in [
            (11, false, false, 11),
            (15, false, false, 16),
            (15, true, true, 15),
        ] {
            cloak.set_building_stage_for_test(stage);
            building.set_cloak_for_test(Some(Box::new(cloak)));
            let building = if sensed {
                sensed_by_the_player(&building)
            } else {
                ObjectRecord::of_test(&building)
            };
            let body = DrawState::for_entity(&building, 0, 3, observer);
            let anims = DrawState::for_building_slot_anims(&building, 0, 3, observer);
            assert_eq!(body.visible, body_visible, "stage {stage} body");
            assert!(anims.visible, "stage {stage} anims");
            assert_eq!(anims.state.fx_params[0], 1.0, "stage {stage} anim material");
            assert_eq!(
                building_slot_anim_ramp(&building, anims.native_visual_state),
                ramp,
                "stage {stage} ramp"
            );
        }
    }

    #[test]
    fn teleport_adapter_uses_distinct_producer_flags() {
        let mut entity = entity();
        entity.install_teleport_state_for_test(Some(TeleportState::for_test(
            TeleportPhase::ChronoDelay,
            1,
            2,
            4,
        )));
        let state = DrawState::for_entity(
            &ObjectRecord::of_test(&entity),
            45,
            3,
            ObserverDrawContext::default(),
        )
        .state;
        assert_eq!(state.fx_flags, FX_WARP);
        assert_eq!(state.fx_params[0], 0.5);
    }

}
