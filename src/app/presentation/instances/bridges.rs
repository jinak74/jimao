use std::collections::BTreeMap;

use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::map::lighting::CellLightGrid;
use crate::map::overlay::OverlayEntry;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::render::bridge_atlas::{BridgeAtlasLookup, is_high_bridge_body_identity};
use crate::render::cell_window::{AnchorBounds, ArtExtent, CellWindow};
use crate::render::overlay_atlas::OverlaySpriteEntry;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;

use super::helpers::{compute_sprite_depth_params, in_view};
use super::{CellBody, CellBodyAtlas, CellBodyDraw, cell_sweep_key};

pub(crate) const HIGH_BRIDGE_BODY_DRAW: CellBodyDraw = CellBodyDraw {
    atlas: CellBodyAtlas::Bridge,
    render_z: RenderZPolicy::ReadWrite,
};

const BRIDGE_BODY_LATIN_SQUARE: [u8; 16] = [0, 1, 2, 3, 3, 2, 1, 0, 2, 3, 0, 1, 1, 0, 3, 2];

const BRIDGE_BODY_Y_OFFSET_STATE_0_TO_8: f32 = -16.0;

pub(super) const BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17: f32 = -31.0;

pub const BRIDGE_SHADOW_EW_DX: i32 = -15;

pub const BRIDGE_SHADOW_EW_DY: i32 = 7;

fn compute_bridge_body_shp_frame(state: u8, rx: u16, ry: u16) -> u8 {
    if state == 0 || state == 9 {
        state + BRIDGE_BODY_LATIN_SQUARE[usize::from((ry & 3) * 4 + (rx & 3))]
    } else {
        state
    }
}

pub(super) fn cell_overlay_y_offset(overlay: u8, flags: u32, state: u8) -> f32 {
    if flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF != 0 {
        match state {
            9..=17 => BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
            _ => BRIDGE_BODY_Y_OFFSET_STATE_0_TO_8,
        }
    } else if overlay == crate::sim::overlay_grid::RUBBLE_OVERLAY_INDEX {
        -15.0
    } else {
        0.0
    }
}

pub(crate) fn build_bridge_body_instances_inner(
    terrain: &ResolvedTerrainGrid,
    live_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    atlas: &dyn BridgeAtlasLookup,
    overlay_names: &BTreeMap<u8, String>,
    lighting_grid: &CellLightGrid,
    origin_y: f32,
    world_height: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    out: &mut Vec<CellBody>,
) {

    let admitted = |window: CellWindow| {
        window.terrain_cells(terrain).filter_map(move |cell| {
            if cell.bridge_facts.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF == 0
            {
                return None;
            }
            let (rx, ry) = (cell.rx, cell.ry);
            let live = live_grid?.cell(rx, ry);
            let overlay = live.overlay_id?;
            let name = overlay_names.get(&overlay)?;
            if !is_high_bridge_body_identity(overlay, name) {
                return None;
            }
            let frame = compute_bridge_body_shp_frame(live.overlay_data, rx, ry);
            let y_offset =
                cell_overlay_y_offset(overlay, cell.bridge_facts.raw_flags, live.overlay_data);

            let base_level = cell.high_bridge_art_base_level();
            let (sx, sy) = terrain::iso_to_screen(rx, ry, base_level);
            let sy = sy + y_offset;
            in_view(sx, sy, 120.0, 120.0, cam_x, cam_y, sw, sh, 120.0)
                .then_some((cell, name, frame, sx, sy, base_level))
        })
    };

    let window = CellWindow::covering(
        AnchorBounds {
            left: cam_x - 240.0,
            top: cam_y - 240.0,
            right: cam_x + sw + 120.0,
            bottom: cam_y + sh + 120.0 - BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
        },
        terrain.level_span(),
    );
    debug_assert!(
        admitted(window)
            .map(|(cell, ..)| (cell.rx, cell.ry))
            .eq(admitted(CellWindow::Whole).map(|(cell, ..)| (cell.rx, cell.ry))),
        "the bridge body window dropped an admitted cell"
    );
    for (cell, name, frame, sx, sy, base_level) in admitted(window) {
        let (rx, ry) = (cell.rx, cell.ry);
        let Some(spr) = atlas.body_entry(name, u16::from(frame)) else {
            log::warn!("bridge body atlas miss: name={name} frame={frame} cell=({rx},{ry})");
            continue;
        };

        let body_x = sx + TILE_WIDTH / 2.0 + spr.offset_x;
        let body_y = sy + TILE_HEIGHT / 2.0 + spr.offset_y;

        let z_adjust = crate::render::native_z::ground_anchored_z_adjust(
            i32::from(base_level as i8) + BRIDGE_DECK_HEIGHT_LEVELS,
            crate::render::native_z::SHP_DRAW_Z_ADJUST_PX,
        );
        let depth = compute_sprite_depth_params(origin_y, world_height, body_y, base_level);
        let tint: [f32; 3] = lighting_grid.bridge_body_tint_at((rx, ry));
        out.push(CellBody {
            cell: (rx, ry),
            draw: HIGH_BRIDGE_BODY_DRAW,
            instance: SpriteInstance {
                position: [body_x, body_y],
                size: spr.pixel_size,
                uv_origin: spr.uv_origin,
                uv_size: spr.uv_size,
                depth,
                tint,

                palette_light: crate::render::palette_light::PaletteLight::cell(
                    lighting_grid,
                    (rx, ry),
                    false,
                )
                .with_brightness(
                    lighting_grid
                        .cell_light_at((rx, ry))
                        .map_or(1000, |l| l.bottom_scalar),
                ),
                alpha: 1.0,
                z_adjust: z_adjust as f32,
                z_gradient: crate::render::native_z::ZGradient::Flat as u32,
                ..Default::default()
            },
        });
    }
}

pub(crate) fn build_bridge_body_instances(
    match_state: &MatchState,
    sw: f32,
    sh: f32,
    out: &mut Vec<CellBody>,
) {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let Some(terrain) = sim.resolved_terrain() else {
        return;
    };
    let Some(atlas) = match_state.match_presentation.bridge_atlas.as_ref() else {
        return;
    };
    let (origin_y, world_height) = match_state
        .match_presentation
        .terrain_grid
        .as_ref()
        .map(|g| (g.origin_y, g.world_height))
        .unwrap_or((0.0, 1.0));
    build_bridge_body_instances_inner(
        terrain,
        sim.overlay_grid(),
        atlas,
        &match_state.match_presentation.overlay_names,
        match_state.match_presentation.lighting.grid(),
        origin_y,
        world_height,
        match_state.input.camera_x,
        match_state.input.camera_y,
        sw,
        sh,
        out,
    );
}

pub(crate) fn bridge_shadow_window(
    terrain: &ResolvedTerrainGrid,
    art: ArtExtent,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
) -> CellWindow {
    CellWindow::covering(
        AnchorBounds {
            left: cam_x - TILE_WIDTH / 2.0 - art.right,
            top: cam_y - TILE_HEIGHT / 2.0 - art.bottom - BRIDGE_SHADOW_EW_DY as f32,
            right: cam_x + sw - TILE_WIDTH / 2.0 - art.left - BRIDGE_SHADOW_EW_DX as f32,
            bottom: cam_y + sh - TILE_HEIGHT / 2.0 - art.top - BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
        },
        terrain.level_span(),
    )
}

pub(crate) fn build_bridge_shadow_instances_inner(
    window: CellWindow,
    terrain: &ResolvedTerrainGrid,
    atlas: &dyn BridgeAtlasLookup,
    overlay_names: &BTreeMap<u8, String>,
    overlay_entries: &[OverlayEntry],
    live_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    rubble_types: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    origin_y: f32,
    world_height: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    out: &mut Vec<SpriteInstance>,
) {

    let anchor = |cell: &ResolvedTerrainCell, overlay: u8, raw_state: u8, level: u8| {
        let (mut sx, mut sy) = terrain::iso_to_screen(cell.rx, cell.ry, level);
        sy += cell_overlay_y_offset(overlay, cell.bridge_facts.raw_flags, raw_state);
        if cell.bridge_facts.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF != 0 {
            if (9..=17).contains(&raw_state) {
                sx += BRIDGE_SHADOW_EW_DX as f32;
                sy += BRIDGE_SHADOW_EW_DY as f32;
            }
        }
        [sx, sy]
    };
    let mut cells: Vec<_> = window
        .terrain_cells(terrain)
        .filter_map(|cell| {
            let live = live_grid?.cell(cell.rx, cell.ry);
            let overlay = live.overlay_id?;
            let name = overlay_names.get(&overlay)?;
            if !is_high_bridge_body_identity(overlay, name) {
                return None;
            }
            let sprite = atlas.shadow_entry(name, u16::from(live.overlay_data))?;
            let level = cell.high_bridge_art_base_level();
            Some((
                cell,
                anchor(cell, overlay, live.overlay_data, level),
                sprite,
                None,
                level,
            ))
        })
        .collect();

    for entry in overlay_entries
        .iter()
        .filter(|entry| window.contains(entry.rx, entry.ry))
    {
        let live_cell = live_grid.map(|grid| grid.cell(entry.rx, entry.ry));
        let Some((overlay, frame)) =
            super::overlays::overlay_render_identity(entry.overlay_id, entry.frame, live_cell)
        else {
            continue;
        };
        let Some(flags) = registry.and_then(|registry| registry.flags(overlay)) else {
            continue;
        };
        let Some(name) = overlay_names.get(&overlay) else {
            continue;
        };

        if is_high_bridge_body_identity(overlay, name) {
            continue;
        }
        let Some(cell) = terrain.cell(entry.rx, entry.ry) else {
            continue;
        };

        let (sprite, proxy) = if flags.is_rubble && !flags.crate_type {
            let Some(type_id) = live_cell.and_then(|cell| cell.rubble_building_type) else {
                continue;
            };
            let Some((rules, interner)) = rubble_types else {
                continue;
            };
            let Some(art) = rules.building_rubble_art(interner.resolve(type_id)) else {
                continue;
            };

            let Some(proxy) = atlas.shadow_entry(name, u16::from(frame)) else {
                continue;
            };
            let Some(sprite) = atlas.shadow_entry(
                &crate::render::overlay_atlas::rubble_image_name(&art.shp),
                art.shadow_frame,
            ) else {
                continue;
            };
            (sprite, Some(proxy))
        } else {

            let Some(sprite) = atlas.shadow_entry(
                name,

                u16::from(if flags.crate_type { 0 } else { frame }),
            ) else {
                continue;
            };
            (sprite, None)
        };

        cells.push((
            cell,
            anchor(cell, overlay, frame, cell.level),
            sprite,
            proxy,
            cell.level,
        ));
    }

    cells.retain(|&(_, [sx, sy], spr, proxy, _)| {
        let intersects_view = |entry: &OverlaySpriteEntry| {
            let x = sx + TILE_WIDTH / 2.0 + entry.offset_x;
            let y = sy + TILE_HEIGHT / 2.0 + entry.offset_y;
            x + entry.pixel_size[0] > cam_x
                && x < cam_x + sw
                && y + entry.pixel_size[1] > cam_y
                && y < cam_y + sh
        };
        proxy.is_none_or(|proxy| intersects_view(proxy)) && intersects_view(spr)
    });

    cells.sort_unstable_by_key(|(cell, ..)| cell_sweep_key(cell.rx, cell.ry));
    debug_assert!(
        cells.windows(2).all(|pair| {
            cell_sweep_key(pair[0].0.rx, pair[0].0.ry) < cell_sweep_key(pair[1].0.rx, pair[1].0.ry)
        }),
        "two shadow candidates share a cell"
    );
    for (_, [sx, sy], spr, _, level) in cells {
        let position = [
            sx + TILE_WIDTH / 2.0 + spr.offset_x,
            sy + TILE_HEIGHT / 2.0 + spr.offset_y,
        ];
        let z_adjust = crate::render::native_z::ground_anchored_z_adjust(
            i32::from(level as i8),
            crate::render::native_z::SHP_DRAW_Z_ADJUST_PX,
        );
        out.push(SpriteInstance {
            position,
            size: spr.pixel_size,
            uv_origin: spr.uv_origin,
            uv_size: spr.uv_size,
            depth: compute_sprite_depth_params(origin_y, world_height, position[1], level),
            z_adjust: z_adjust as f32,
            z_gradient: crate::render::native_z::ZGradient::Flat as u32,
            ..Default::default()
        });
    }
}

pub(crate) fn build_bridge_shadow_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    out: &mut Vec<SpriteInstance>,
) {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let Some(terrain) = sim.resolved_terrain() else {
        return;
    };
    let Some(atlas) = match_state.match_presentation.bridge_atlas.as_ref() else {
        return;
    };
    let (origin_y, world_height) = match_state
        .match_presentation
        .terrain_grid
        .as_ref()
        .map(|g| (g.origin_y, g.world_height))
        .unwrap_or((0.0, 1.0));
    let (cam_x, cam_y) = (match_state.input.camera_x, match_state.input.camera_y);

    let (width, height) = crate::app::input::camera::tactical_centring_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    let zoom = match_state.input.zoom_level.max(f32::EPSILON);
    let (sw, sh) = (width as f32 / zoom, height as f32 / zoom);
    let window = bridge_shadow_window(terrain, atlas.shadow_extent(), cam_x, cam_y, sw, sh);

    let concealment = (platform.translucent_fog_enabled() && !match_state.sandbox_full_visibility)
        .then(|| {
            (
                crate::app::input::commands::preferred_local_owner_name(match_state)
                    .as_deref()
                    .and_then(|name| sim.interner().get(name)),
                crate::app::state::active_overlay_registry(frontend, match_state),
                sim.session().game_options().fog_of_war,
            )
        });
    let shown = |entry: &&OverlayEntry| {
        let Some((viewer, registry, fog_of_war)) = concealment else {
            return true;
        };
        let live_cell = sim.overlay_grid().map(|grid| grid.cell(entry.rx, entry.ry));
        let Some((overlay, _)) =
            super::overlays::overlay_render_identity(entry.overlay_id, entry.frame, live_cell)
        else {
            return true;
        };
        let wall = registry
            .and_then(|registry| registry.flags(overlay))
            .is_some_and(|flags| flags.wall);
        !(wall
            && super::helpers::translucent_fog_conceals_cell(
                viewer,
                Some(sim.fog()),
                entry.rx,
                entry.ry,
                fog_of_war,
                Some(terrain),
            ))
    };
    let overlays = &match_state.match_presentation.overlays;
    let build = |window: CellWindow, entries: &[OverlayEntry], out: &mut Vec<SpriteInstance>| {
        build_bridge_shadow_instances_inner(
            window,
            terrain,
            atlas,
            &match_state.match_presentation.overlay_names,
            entries,
            sim.overlay_grid(),
            crate::app::state::active_overlay_registry(frontend, match_state),
            crate::app::state::active_rules(frontend, match_state)
                .map(|rules| (rules, sim.interner())),
            origin_y,
            world_height,
            cam_x,
            cam_y,
            sw,
            sh,
            out,
        )
    };
    let start = out.len();
    let entries: Vec<_> = overlays.entries_in(window).filter(shown).copied().collect();
    build(window, &entries, out);
    if cfg!(debug_assertions) && window != CellWindow::Whole {
        let entries: Vec<_> = overlays.iter().filter(shown).copied().collect();
        let mut whole = Vec::new();
        build(CellWindow::Whole, &entries, &mut whole);
        assert!(
            bytemuck::cast_slice::<_, u8>(&out[start..]) == bytemuck::cast_slice::<_, u8>(&whole),
            "the shadow window changed the shadow sweep"
        );
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;

    #[test]
    fn rubble_origin_emits_its_building_shadow_in_the_cell_sweep() {
        use crate::map::overlay::OverlayEntry;
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        use crate::rules::{ini_parser::IniFile, overlay_types::OverlayTypeRegistry};

        struct Atlas {
            proxy: OverlaySpriteEntry,
            building: OverlaySpriteEntry,
        }
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                None
            }
            fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                match (name, frame) {
                    ("RUBBLE", 0) => Some(&self.proxy),
                    ("__rubble::CTHSE05.SHP", 7) => Some(&self.building),
                    _ => None,
                }
            }
        }
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[OverlayTypes]\n0=RUBBLE\n[RUBBLE]\nIsRubble=yes\n"),
            None,
        );
        let terrain = crate::map::resolved_terrain::test_grid(
            8,
            8,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut interner = crate::sim::intern::StringInterner::new();
        let building = interner.intern("CAHSE05");
        let mut rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=CAHSE05\n",
        ))
        .unwrap();
        rules.set_building_rubble_art_for_test(
            "CAHSE05",
            crate::rules::building_rubble::RubbleArt {
                shp: "CTHSE05.SHP".into(),
                body_frame: 3,
                shadow_frame: 7,
                picture: None,
            },
        );
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(8, 8);
        let entries: Vec<_> = [(4, 4), (4, 5)]
            .into_iter()
            .map(|(rx, ry)| {
                grid.cell_mut_for_test(rx, ry).overlay_id = Some(0);
                OverlayEntry {
                    rx,
                    ry,
                    overlay_id: 0,
                    frame: 0,
                }
            })
            .collect();
        grid.cell_mut_for_test(4, 4).rubble_building_type = Some(building);
        let atlas = Atlas {
            proxy: OverlaySpriteEntry {
                uv_origin: [0.0; 2],
                uv_size: [1.0; 2],
                pixel_size: [29.0, 15.0],
                offset_x: -4.0,
                offset_y: -7.0,
                draw_point_offset: [0; 2],
                extended: false,
            },
            building: OverlaySpriteEntry {
                uv_origin: [0.0; 2],
                uv_size: [1.0; 2],
                pixel_size: [74.0, 37.0],
                offset_x: -50.0,
                offset_y: 1.0,
                draw_point_offset: [0; 2],
                extended: false,
            },
        };
        let emit = |grid: &crate::sim::overlay_grid::OverlayGrid, viewport: [f32; 4]| {
            let mut out = Vec::new();
            build_bridge_shadow_instances_inner(
                CellWindow::Whole,
                &terrain,
                &atlas,
                &BTreeMap::from([(0, "RUBBLE".into())]),
                &entries,
                Some(&grid),
                Some(&registry),
                Some((&rules, &interner)),
                0.0,
                5000.0,
                viewport[0],
                viewport[1],
                viewport[2],
                viewport[3],
                &mut out,
            );
            out
        };
        let viewport = [-1000.0, -1000.0, 4000.0, 4000.0];
        let out = emit(&grid, viewport);

        assert_eq!(
            out.len(),
            1,
            "the destroyed building's origin owns its shadow"
        );
        grid.cell_mut_for_test(4, 4).rubble_building_type = None;
        assert!(emit(&grid, viewport).is_empty(), "cleared origin type");
        grid.cell_mut_for_test(4, 4).rubble_building_type = Some(building);
        grid.cell_mut_for_test(4, 4).overlay_id = None;
        assert!(emit(&grid, viewport).is_empty(), "erased live overlay");
        grid.cell_mut_for_test(4, 4).overlay_id = Some(0);
        grid.cell_mut_for_test(4, 4).overlay_data = 255;
        assert!(
            emit(&grid, viewport).is_empty(),
            "retained data misses the proxy frame"
        );
        grid.cell_mut_for_test(4, 4).overlay_data = 0;
        let cell = terrain.cell(4, 4).unwrap();
        let point = crate::map::terrain::iso_to_screen(4, 4, cell.level);
        let outside_proxy = [point.0 + 30.0 - 45.0, point.1 + 15.0 - 10.0, 10.0, 100.0];
        assert!(
            emit(&grid, outside_proxy).is_empty(),
            "building stencil overlap cannot bypass native rock-proxy admission"
        );
    }

    #[test]
    fn live_overlays_and_high_bridges_share_native_shadow_sweep_order() {
        use crate::map::overlay::OverlayEntry;
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        use crate::rules::{ini_parser::IniFile, overlay_types::OverlayTypeRegistry};
        struct Atlas(BTreeMap<u16, OverlaySpriteEntry>);
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                None
            }
            fn shadow_entry(&self, _: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.0.get(&frame)
            }
        }
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=WALL\n1=OTHER\n[WALL]\nWall=yes\n[OTHER]\nWall=no\n",
            ),
            None,
        );
        let terrain = crate::map::resolved_terrain::test_grid(
            8,
            8,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(8, 8);
        let high = grid.cell_mut_for_test(5, 5);
        high.overlay_id = Some(0x18);
        high.overlay_data = 9;
        let mut entries = Vec::new();
        for (rx, ry, published_id, live_id, frame) in [
            (4, 4, 0, Some(0), 36),
            (5, 6, 0, Some(0), 20),
            (6, 6, 0, None, 0),
            (7, 6, 0, Some(1), 5),
            (7, 7, 1, Some(1), 5),
        ] {
            entries.push(OverlayEntry {
                rx,
                ry,
                overlay_id: published_id,
                frame: 5,
            });
            let cell = grid.cell_mut_for_test(rx, ry);
            cell.overlay_id = live_id;
            cell.overlay_data = frame;
        }
        let atlas = Atlas(
            [5, 9, 20, 36]
                .into_iter()
                .map(|frame| {
                    (
                        frame,
                        OverlaySpriteEntry {
                            uv_origin: [f32::from(frame), 0.0],
                            uv_size: [1.0; 2],
                            pixel_size: [1.0; 2],
                            offset_x: 0.0,
                            offset_y: 0.0,
                            draw_point_offset: [0; 2],
                            extended: false,
                        },
                    )
                })
                .collect(),
        );
        let mut instances = Vec::new();
        build_bridge_shadow_instances_inner(
            CellWindow::Whole,
            &terrain,
            &atlas,
            &BTreeMap::from([
                (0, "WALL".into()),
                (1, "OTHER".into()),
                (0x18, "BRIDGE1".into()),
            ]),
            &entries,
            Some(&grid),
            Some(&registry),
            None,
            0.0,
            5000.0,
            -1000.0,
            -1000.0,
            4000.0,
            4000.0,
            &mut instances,
        );

        assert_eq!(
            instances
                .iter()
                .map(|sprite| sprite.uv_origin[0])
                .collect::<Vec<_>>(),
            [5.0, 20.0, 9.0, 36.0],
        );
    }

    #[test]
    fn view_windows_keep_level_lifted_and_wide_boundary_bridges() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::render::overlay_atlas::OverlaySpriteEntry;
        struct Atlas(OverlaySpriteEntry);
        impl BridgeAtlasLookup for Atlas {
            fn body_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                Some(&self.0)
            }
            fn shadow_entry(&self, _: &str, _: u16) -> Option<&OverlaySpriteEntry> {
                Some(&self.0)
            }
        }

        let bridges = [((26, 16), 8, 9), ((3, 10), 0, 0)];
        let mut terrain = crate::map::resolved_terrain::test_grid(40, 40, |rx, ry| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            if let Some(&(_, level, _)) = bridges.iter().find(|(at, ..)| *at == (rx, ry)) {
                cell.level = level;
                cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                    | crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
            }
            cell
        });
        let lifted = bridges[0].0;
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new(lifted, 6, true),
            BridgeStampFamily::Nesw,
        );

        let mut cells: Vec<_> = terrain.iter().cloned().collect();
        cells
            .iter_mut()
            .find(|cell| (cell.rx, cell.ry) == lifted)
            .unwrap()
            .level = 0;
        let terrain = ResolvedTerrainGrid::from_cells(40, 40, cells);
        assert_eq!(terrain.level_span().max, 8);
        assert_eq!(terrain.corrected_high_bridge_deck_level(lifted), Some(12));

        let mut live = crate::sim::overlay_grid::OverlayGrid::new(40, 40);
        for ((rx, ry), _, state) in bridges {
            let cell = live.cell_mut_for_test(rx, ry);
            cell.overlay_id = Some(if state == 9 { 0x19 } else { 0x18 });
            cell.overlay_data = state;
        }
        let atlas = Atlas(OverlaySpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [300.0, 160.0],
            offset_x: -60.0,
            offset_y: -150.0,
            draw_point_offset: [0; 2],
            extended: false,
        });
        let names = BTreeMap::from([(0x18, "BRIDGE1".into()), (0x19, "BRIDGE2".into())]);
        let [cam_x, cam_y, sw, sh] = [0.0, 0.0, 600.0, 400.0];
        let mut bodies = Vec::new();
        build_bridge_body_instances_inner(
            &terrain,
            Some(&live),
            &atlas,
            &names,
            &CellLightGrid::new(),
            0.0,
            5000.0,
            cam_x,
            cam_y,
            sw,
            sh,
            &mut bodies,
        );
        assert_eq!(
            bodies.iter().map(|body| body.cell).collect::<Vec<_>>(),
            [(3, 10), (26, 16)]
        );
        let body = &bodies[1].instance;
        assert_eq!(body.position, [240.0, 359.0]);
        assert_eq!(body.z_adjust, -182.0);
        assert_eq!(
            body.depth,
            crate::render::native_z::depth_for_row(479.0, 0.0, 5000.0)
        );

        let shadows = |window| {
            let mut out = Vec::new();
            build_bridge_shadow_instances_inner(
                window,
                &terrain,
                &atlas,
                &names,
                &[],
                Some(&live),
                None,
                None,
                0.0,
                5000.0,
                cam_x,
                cam_y,
                sw,
                sh,
                &mut out,
            );
            out
        };
        let window =
            bridge_shadow_window(&terrain, ArtExtent::of([&atlas.0]), cam_x, cam_y, sw, sh);
        assert!(!window.contains(0, 39), "the window is a strict subset");
        let windowed = shadows(window);
        assert_eq!(windowed.len(), 2);
        assert_eq!(windowed[0].position, [225.0, 366.0]);
        assert_eq!(windowed[0].z_adjust, -122.0);
        assert_eq!(windowed[1].position, [-270.0, 59.0]);
        assert_eq!(windowed[1].z_adjust, -2.0);
        assert!(
            bytemuck::cast_slice::<_, u8>(&windowed)
                == bytemuck::cast_slice::<_, u8>(&shadows(CellWindow::Whole))
        );
    }

    fn test_bridge_grid(
        cells: &[((u16, u16), u8, u8)],
    ) -> (ResolvedTerrainGrid, crate::sim::overlay_grid::OverlayGrid) {
        let width = cells.iter().map(|c| c.0.0).max().unwrap() + 1;
        let height = cells.iter().map(|c| c.0.1).max().unwrap() + 1;
        let mut terrain = crate::map::resolved_terrain::test_grid(
            width,
            height,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(width, height);
        for &((x, y), overlay, state) in cells {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                | crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
            let live = overlays.cell_mut_for_test(x, y);
            live.overlay_id = Some(overlay);
            live.overlay_data = state;
        }
        (terrain, overlays)
    }

    #[test]
    fn startup_numeric_high_identity_emits_custom_named_body_and_shadow() {
        use crate::map::lighting::CellLightGrid;
        use crate::render::overlay_atlas::OverlaySpriteEntry;

        struct MockAtlas {
            entry: OverlaySpriteEntry,
            body_queries: std::cell::RefCell<Vec<(String, u16)>>,
            shadow_queries: std::cell::RefCell<Vec<(String, u16)>>,
        }
        impl BridgeAtlasLookup for MockAtlas {
            fn body_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.body_queries
                    .borrow_mut()
                    .push((name.to_string(), frame));
                (name == "HIGHANCHOR" && frame == 1).then_some(&self.entry)
            }

            fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
                self.shadow_queries
                    .borrow_mut()
                    .push((name.to_string(), frame));
                (name == "HIGHANCHOR" && frame == 1).then_some(&self.entry)
            }
        }

        let (terrain, overlays) = test_bridge_grid(&[((5, 5), 0x18, 1)]);
        let atlas = MockAtlas {
            entry: OverlaySpriteEntry {
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                pixel_size: [60.0, 30.0],
                offset_x: 0.0,
                offset_y: 0.0,
                draw_point_offset: [0; 2],
                extended: false,
            },
            body_queries: std::cell::RefCell::new(Vec::new()),
            shadow_queries: std::cell::RefCell::new(Vec::new()),
        };
        let overlay_names = BTreeMap::from([(0x18, "HIGHANCHOR".to_string())]);
        let lighting_grid = CellLightGrid::new();
        let (cell_x, cell_y) = terrain::iso_to_screen(5, 5, 4);
        let (cam_x, cam_y) = (cell_x - 400.0, cell_y - 300.0);
        let mut bodies = Vec::new();
        let mut shadows = Vec::new();

        build_bridge_body_instances_inner(
            &terrain,
            Some(&overlays),
            &atlas,
            &overlay_names,
            &lighting_grid,
            0.0,
            5000.0,
            cam_x,
            cam_y,
            800.0,
            600.0,
            &mut bodies,
        );
        build_bridge_shadow_instances_inner(
            CellWindow::Whole,
            &terrain,
            &atlas,
            &overlay_names,
            &[],
            Some(&overlays),
            None,
            None,
            0.0,
            5000.0,
            cam_x,
            cam_y,
            800.0,
            600.0,
            &mut shadows,
        );

        assert_eq!(bodies.len(), 1, "numeric high identity must emit one body");
        assert_eq!(
            shadows.len(),
            1,
            "numeric high identity must emit one shadow"
        );
        assert_eq!(
            atlas.body_queries.into_inner(),
            vec![("HIGHANCHOR".to_string(), 1)]
        );
        assert_eq!(
            atlas.shadow_queries.into_inner(),
            vec![("HIGHANCHOR".to_string(), 1)]
        );
    }
}
