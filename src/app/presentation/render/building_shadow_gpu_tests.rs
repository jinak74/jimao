use super::draw_plan_lowering::{
    NativeDisplayOrder, ObjectTexture, OwnedPlannedObject, lower_object_instances,
};
use super::merge_passes::draw_native_object_pass;
use crate::app::presentation::instances::{
    TacticalEntityPurpose, embedded_shp_shadow_piece, observer_draw_context,
    tactical_entity_admission,
};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::houses::{HouseColorMap, parse_house_roster};
use crate::render::batch::{BatchRenderer, DepthAxis, InstanceBufferPool, SpriteInstance};
use crate::render::native_z::{DEFAULT_Z, ZGradient, pack_z_gradient, sprite_row_z, stored_z};
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteKey, build_sprite_atlas};
use crate::render::tactical_draw_plan::{BlitPolicy, BuildingPieceKind, SpriteEncoding};
use crate::render::terrain_draw::{TerrainDrawRenderer, TerrainPiece};
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::rules::house_colors::HouseColorIndex;
use std::collections::HashSet;
