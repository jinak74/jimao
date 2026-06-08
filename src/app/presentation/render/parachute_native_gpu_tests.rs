use super::draw_plan_lowering::{
    NativeDisplayOrder, ObjectTexture, OwnedPlannedObject, PlannedObjects, lower_object_instances,
};
use super::merge_passes::{ObjectDrawPhase, draw_native_object_pass};
use crate::app::presentation::detail::DetailState;
use crate::app::presentation::instances::{
    DisplayEffectInputs, ShpInputs, build_display_effect_instances, build_shp_instances_from_inputs,
};
use crate::assets::shp_file::ShpFile;
use crate::map::houses::HouseColorMap;
use crate::map::lighting::{CellLightGrid, LightingConfig, build_cell_light_grid_from_heights};
use crate::render::batch::{BatchRenderer, DepthAxis, InstanceBufferPool};
use crate::render::native_z::{ZGradient, pack_z_gradient, shp_frame_flag, stored_z};
use crate::render::palette_light::PaletteLight;
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::sprite_atlas::{
    ShpPaletteContext, ShpSpriteKey, SpriteAtlas, build_sprite_atlas, collect_anim_remap_base_keys,
};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded, seed_depth_grid};
use crate::render::voxel_image_cache::VoxelImageCache;
use crate::rules::effect_asset_catalog::tolerant_anim_class_roots;
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::{AnimClassSpawnDescriptor, DriveCoord};
use crate::sim::house_state::HouseState;
use crate::sim::movement::ground_pose::position_world_xy;
use crate::sim::movement::parachute_descent::begin_parachute_descent;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::{FrameEffects, Simulation};
use serde_json::{Value, json};
use std::cell::RefCell;

const SIZE: [u32; 2] = [160, 160];
const CLIP: [u32; 4] = [0, 0, 160, 160];
const NATIVE_CAMERA: [f32; 2] = [-384., 380.];
const PIXELS: usize = 160 * 160;
const OWNER: &str = "CanopyComponentOwner";

fn jim_camera() -> [f32; 2] {

    let origin = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
    [NATIVE_CAMERA[0] + origin.0, NATIVE_CAMERA[1] + origin.1]
}

fn integer(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed integer")).unwrap()
}

fn plane(planes: &Value, name: &str) -> Vec<u16> {
    let mut words = Vec::with_capacity(PIXELS);
    for pair in planes[name]
        .as_str()
        .expect("native count:word RLE")
        .split_ascii_whitespace()
    {
        let (count, word) = pair.split_once(':').expect("count:word");
        let count: usize = count.parse().expect("unsigned count");
        let word: u16 = word.parse().expect("uint16 word");
        assert!(count > 0 && count <= PIXELS - words.len());
        words.resize(words.len() + count, word);
    }
    assert_eq!(words.len(), PIXELS);
    words
}

struct Scene {
    runtime: SimRuntime,
    body: u64,
    canopy: u64,
    visits: u32,
    height: i32,
    retained_intensities: std::collections::BTreeMap<u64, i32>,
}

impl Scene {
    fn new(rules: RuleSet, height: i32, light: &CellLightGrid) -> Self {
        let mut sim = Simulation::with_seed(0x5F59_4004);
        sim.session_mut_for_test().set_binary_frame_for_test(1000);
        let owner = sim.intern(OWNER);
        let country = sim.intern("Americans");
        sim.register_house(HouseState::new(owner, 0, Some(country), true, 0, 10));
        let body = sim
            .spawn_object("E1", OWNER, 10, 20, 0, &rules)
            .expect("ordinary E1 constructor/Unlimbo admits this component scene");

        sim.entity_mut_for_test(body)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: 2688,
                y: 5248,
                z: height,
            });
        assert!(begin_parachute_descent(
            sim.entities_mut_for_test(),
            body,
            height
        ));
        let entity = sim.entities().get(body).unwrap();
        assert_eq!(position_world_xy(&entity.position), [2688, 5248]);
        assert_eq!(entity.position.exact_z_leptons(), Some(height));
        let coord = AnimWorldCoord {
            x: 2688,
            y: 5248,
            z: height + 75,
        };
        let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
        let type_id = sim.intern("PARACH");

        let canopy = sim
            .spawn_anim_at_world(
                &rules,
                AnimClassSpawnDescriptor {
                    draw_flags: 0x600,
                    owner: Some(body),
                    ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, level)
                },
                coord,
            )
            .expect("physical PARACH constructor and attachment");
        assert!(sim.anims_mut_for_test().set_anim_house_remap(canopy, owner));
        assert_eq!(sim.anim_absolute_coord(canopy), Some(coord));
        assert_eq!(sim.anim(canopy).unwrap().runtime().current_frame, 0);
        assert!(sim.display_layers().layer_of(body).is_some());
        assert!(sim.display_layers().layer_of(canopy).is_some());
        let mut resources = SimResources::empty();
        resources.rules = rules;

        let retained_intensities = std::collections::BTreeMap::from([(
            canopy,
            i32::from(light.cell_light_at((10, 20)).unwrap().top_scalar as i16),
        )]);
        Self {
            runtime: SimRuntime {
                simulation: sim,
                resources: resources.into(),
            },
            body,
            canopy,
            visits: 0,
            height,
            retained_intensities,
        }
    }

    fn advance_to(&mut self, row: &Value) {
        let requested = u32::try_from(integer(&row["ai_visits"])).unwrap();
        while self.visits < requested {
            self.visits += 1;
            self.runtime
                .simulation
                .session_mut_for_test()
                .set_binary_frame_for_test(1000 + self.visits);
            self.runtime
                .simulation
                .visit_anim(
                    self.canopy,
                    &self.runtime.resources.rules,
                    None,
                    &mut FrameEffects::default(),
                )
                .unwrap();
        }
        assert_eq!(self.visits, requested);
        assert_eq!(
            self.runtime
                .simulation
                .anim(self.canopy)
                .unwrap()
                .runtime()
                .current_frame,
            integer(&row["requested_frame"]),
            "frame reached by real Anim AI"
        );
        assert_eq!(
            self.runtime
                .simulation
                .entities()
                .get(self.body)
                .unwrap()
                .position
                .exact_z_leptons(),
            Some(self.height),
            "declared fixed owner; no full fall is executed"
        );
    }

    fn emit(
        &self,
        atlas: &SpriteAtlas,
        light: &CellLightGrid,
        colors: &HouseColorMap,
        frame: u16,
    ) -> OwnedPlannedObject {
        let sim = &self.runtime.simulation;
        let presented = crate::app::presentation::frame::PresentationFrame::capture(
            &self.runtime,
            &Default::default(),
            false,
        );
        let order = NativeDisplayOrder::from_world(&sim, None);
        let voxel_images = RefCell::new(VoxelImageCache::default());
        let zshape_skips = std::cell::RefCell::default();
        let mut parents = PlannedObjects::default();
        build_shp_instances_from_inputs(
            &ShpInputs {
                motion: None,
                diagnostics: None,
                runtime: &self.runtime,
                frame: &presented,
                atlas: Some(atlas),
                overlay_atlas: None,
                unit_atlas: None,
                voxel_images: &voxel_images,
                zshape_skips: &zshape_skips,
                depth_tested_images: None,
                camera: jim_camera(),
                render_size: SIZE,
                zoom: 1.,
                building_viewport: crate::app::presentation::render::tactical_world_viewport(
                    jim_camera(),
                    CLIP,
                ),
                axis: DepthAxis::NONE,
                local_owner: Some(OWNER),
                ignore_visibility: true,
                lighting: light,
                house_colors: colors,
                building_zshape: None,
                model_frame: None,
            },
            &mut parents,
            &order,
        );
        let parents = parents.into_owned();
        assert!(
            parents
                .iter()
                .any(|p| p.parent.id == self.body && !p.pieces.is_empty()),
            "actual E1 body, not a prepared empty parent"
        );
        let mut detail = DetailState::new();
        for _ in 0..60 {
            detail.record_logic_visit();
        }
        detail.throttle_tail(0);
        let detail = RefCell::new(detail);
        let hidden = Default::default();
        let input = DisplayEffectInputs {
            unit_motion: None,
            sim,
            frame: &presented,
            rules: &self.runtime.resources.rules,
            camera: jim_camera(),
            render_size: SIZE,
            tactical: CLIP,
            zoom: 1.,
            axis: DepthAxis::NONE,
            z_seed: crate::render::native_z::DEFAULT_Z,
            atlas: Some(atlas),
            detail: &detail,
            detail_level: 2,
            lighting: light,
            retained_anim_intensities: Some(&self.retained_intensities),
            house_colors: colors,
            hidden_super_anims: &hidden,
            show_hidden: false,
            local_owner: Some(sim.interner().get(OWNER).unwrap()),
            observe_particles: false,
        };
        let mut parents = PlannedObjects::from(parents);
        build_display_effect_instances(&input, &mut parents, &order, Default::default());
        let parents = parents.into_owned();
        let key = ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimScheme,
            type_id: "PARACH".into(),
            facing: 0,
            frame,
            house_color: HouseColorIndex(0),
        };
        let entry = atlas
            .get(&key)
            .expect("actual selected-scheme PARACH frame");
        let mut selected = Vec::new();
        for parent in parents {
            let draw = parent.parent;
            for piece in parent.pieces {
                if piece.target == ObjectTexture::ShpPage(entry.page as usize)
                    && piece.instance.uv_origin == entry.uv_origin
                    && piece.instance.uv_size == entry.uv_size
                {

                    selected.push(OwnedPlannedObject::object(draw, vec![piece]));
                }
            }
        }
        assert_eq!(selected.len(), 1, "one real canopy piece");
        assert_eq!(
            selected[0].parent.id, self.canopy,
            "the canopy retains its own Anim Display encounter"
        );
        selected.pop().unwrap()
    }
}
