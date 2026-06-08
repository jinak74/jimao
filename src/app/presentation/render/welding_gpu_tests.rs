use super::super::draw_plan_lowering::{
    NativeDisplayOrder, ObjectBodyDraw, OwnedPlannedObject, PlannedObjects, lower_object_instances,
};
use super::*;
use crate::app::presentation::combat_lights::CombatLight;
use crate::app::presentation::detail::DetailState;
use crate::render::combat_light::CombatLightRenderer;
use crate::render::surface_line::{SurfaceDraw, SurfaceLineViewport};
use crate::render::tactical_compat::{
    SparkPointPreparation, prepare_spark_point, welding_tests as fixture,
};
use crate::render::tactical_draw_plan::SpriteEncoding;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, encoded, seed_depth_grid};
use crate::rules::ruleset::DetailRules;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::display_layers::{DisplayLayer, DisplayLayers};
