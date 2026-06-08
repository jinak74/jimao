use std::collections::HashMap;

use super::{
    CURSOR_TIMER_UNIT_MS, CursorHotspot, CursorId, SoftwareCursor, SoftwareCursorFrame,
    SoftwareCursorSequence, build_cursor_frame, load_mouse_shape, next_art_id, resolve_hotspot,
};
use crate::assets::asset_manager::AssetManager;
use crate::render::batch::BatchRenderer;
use crate::render::gpu::GpuContext;
use crate::rules::ares_mouse_cursor::{HOTSPOT_CENTRE, HOTSPOT_FAR, MouseCursor, MouseCursors};

pub(crate) const fn vanilla_row(id: CursorId) -> Option<(u16, bool)> {
    use CursorId as Id;
    Some(match id {
        Id::Default => (0, false),
        Id::DefaultMini => (0, true),
        Id::ScrollN => (1, false),
        Id::ScrollNE => (2, false),
        Id::ScrollE => (3, false),
        Id::ScrollSE => (4, false),
        Id::ScrollS => (5, false),
        Id::ScrollSW => (6, false),
        Id::ScrollW => (7, false),
        Id::ScrollNW => (8, false),
        Id::NoMoveN => (9, false),
        Id::NoMoveNE => (10, false),
        Id::NoMoveE => (11, false),
        Id::NoMoveSE => (12, false),
        Id::NoMoveS => (13, false),
        Id::NoMoveSW => (14, false),
        Id::NoMoveW => (15, false),
        Id::NoMoveNW => (16, false),
        Id::Select => (17, false),
        Id::Move => (18, false),
        Id::MinimapMove => (18, true),
        Id::NoMove => (19, false),
        Id::MinimapNoMove => (19, true),
        Id::Attack => (20, false),
        Id::MinimapAttack => (20, true),
        Id::AttackOutOfRange => (21, false),
        Id::GuardArea => (22, false),
        Id::MinimapGuardArea => (22, true),
        Id::DesolatorDeploy => (23, false),
        Id::Enter => (25, false),
        Id::MinimapEnter => (25, true),
        Id::NoEnter => (26, false),
        Id::MinimapNoEnter => (26, true),
        Id::Deploy => (27, false),
        Id::NoDeploy => (28, false),
        Id::Sell => (30, false),
        Id::SellUnit => (31, false),
        Id::NoSell => (32, false),
        Id::Repair => (33, false),
        Id::EngineerRepair => (34, false),
        Id::NoRepair => (35, false),
        Id::Disguise => (37, false),
        Id::IvanBomb => (38, false),
        Id::MindControl => (39, false),
        Id::RemoveSquid => (40, false),
        Id::Crush => (41, false),
        Id::SpyTech => (42, false),
        Id::SpyPower => (43, false),
        Id::GIDeploy => (45, false),
        Id::Paradrop => (47, false),
        Id::ParadropMini => (47, true),
        Id::LightningStorm => (50, false),
        Id::LightningStormMini => (50, true),
        Id::Detonate => (51, false),
        Id::Demolish => (52, false),
        Id::Nuke => (53, false),
        Id::NukeMini => (53, true),
        Id::Tote => (54, false),
        Id::TogglePower => (55, false),
        Id::IronCurtain => (57, false),
        Id::Chronosphere => (58, false),
        Id::Disarm => (59, false),
        Id::NoTogglePower => (60, false),
        Id::Pan => (61, false),
        Id::PanN => (62, false),
        Id::PanNE => (63, false),
        Id::PanE => (64, false),
        Id::PanSE => (65, false),
        Id::PanS => (66, false),
        Id::PanSW => (67, false),
        Id::PanW => (68, false),
        Id::PanNW => (69, false),
        Id::AttackMove => (71, false),
        Id::InfantryAbsorb => (73, false),
        Id::NoMindControl => (74, false),
        Id::Beacon => (78, false),
        Id::ForceShield => (79, false),
        Id::NoForceShield => (80, false),
        Id::GeneticMutator => (81, false),
        Id::AirStrike => (82, false),
        Id::PsychicDominator => (83, false),
        Id::PsychicDominatorMini => (83, true),
        Id::PsychicReveal => (84, false),
        Id::PsychicRevealMini => (84, true),
        Id::SpyPlane => (85, false),
        Id::SpyPlaneMini => (85, true),
        Id::Ares { .. } => return None,
    })
}

pub(super) fn lookup(
    sequences: &HashMap<CursorId, SoftwareCursorSequence>,
    id: CursorId,
) -> Option<&SoftwareCursorSequence> {
    let (index, mini) = match id {
        CursorId::Ares { index, mini } => (index, mini),
        stock => vanilla_row(stock)?,
    };
    sequences
        .get(&CursorId::Ares { index, mini })
        .or_else(|| sequences.get(&CursorId::Ares { index, mini: false }))
        .or_else(|| {
            sequences.get(&CursorId::Ares {
                index: 0,
                mini: false,
            })
        })
}

pub(super) fn layout(cursor: &MouseCursor, mini: bool) -> Option<(usize, usize, u64)> {
    let (frame, count) = if mini && cursor.mini_frame >= 0 {
        (cursor.mini_frame, cursor.mini_count)
    } else {
        (cursor.frame, cursor.count)
    };
    let count = usize::try_from(count).unwrap_or(0).max(1);
    let interval = match cursor.interval {
        0 => 0,
        interval => u64::try_from(interval).unwrap_or(1),
    };
    Some((
        usize::try_from(frame).ok()?,
        count,
        interval * CURSOR_TIMER_UNIT_MS,
    ))
}

pub(super) fn hotspot(cursor: &MouseCursor) -> CursorHotspot {
    use CursorHotspot as H;
    let axis = |value: i32| match value {
        HOTSPOT_CENTRE => 1,
        HOTSPOT_FAR => 2,
        _ => 0,
    };
    match (axis(cursor.hot_x), axis(cursor.hot_y)) {
        (0, 0) => H::TopLeft,
        (1, 0) => H::CenterTop,
        (2, 0) => H::RightTop,
        (2, 1) => H::RightMiddle,
        (2, 2) => H::RightBottom,
        (1, 2) => H::CenterBottom,
        (0, 2) => H::LeftBottom,
        (0, 1) => H::LeftMiddle,
        _ => H::CenterMiddle,
    }
}

pub(crate) fn build_ares_software_cursor(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    asset_manager: &AssetManager,
    cursors: &MouseCursors,
    sizes: crate::render::interface_picture::PictureSizes<'_>,
) -> Option<SoftwareCursor> {
    let art = load_mouse_shape(asset_manager, sizes)?;
    let mut frames: HashMap<usize, Option<SoftwareCursorFrame>> = HashMap::new();
    let mut sequences = HashMap::new();
    for (index, cursor) in cursors.iter() {
        let Ok(index) = u16::try_from(index) else {
            continue;
        };
        for mini in [false, true] {
            if mini && cursor.mini_frame < 0 {
                continue;
            }
            let Some((start, count, interval_ms)) = layout(cursor, mini) else {
                continue;
            };
            let sequence_frames: Vec<SoftwareCursorFrame> = (start..start + count)
                .filter_map(|frame| {
                    frames
                        .entry(frame)
                        .or_insert_with(|| build_cursor_frame(gpu, batch, &art, frame))
                        .clone()
                })
                .collect();
            if sequence_frames.is_empty() {
                continue;
            }
            sequences.insert(
                CursorId::Ares { index, mini },
                SoftwareCursorSequence {
                    frames: sequence_frames,
                    interval_ms,
                    hotspot: resolve_hotspot(hotspot(cursor), &art),
                },
            );
        }
    }

    sequences.get(&CursorId::Ares {
        index: 0,
        mini: false,
    })?;
    let planning_badges = [76, 77].map(|row| {
        let frame = usize::try_from(cursors.get(row)?.frame).ok()?;
        art.badge(frame)
    });
    Some(SoftwareCursor {
        sequences,
        planning_badges,
        ares: true,
        art,
        art_id: next_art_id(),
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::super::{CURSOR_DEFS, hotspot_offset};
    use super::*;
    use crate::rules::ares_mouse_cursor::index;

    #[test]
    fn stock_ids_draw_their_rows_through_the_list() {
        let cursors = MouseCursors::default();
        let animated_by_ares = [
            index::PARA_DROP,
            index::CHRONOSPHERE,
            index::IRON_CURTAIN,
            index::DETONATE,
            index::CURSOR_36,
            index::IVAN_BOMB,
        ];
        for &(id, start, count, interval_ms, stock_hotspot) in CURSOR_DEFS {
            let (row, mini) = vanilla_row(id).expect("stock id");
            let cursor = cursors.get(i32::from(row)).expect("vanilla row");
            let (ares_start, ares_count, ares_interval) = layout(cursor, mini).unwrap();
            let count = if id == CursorId::Default { 1 } else { count };
            assert_eq!((ares_start, ares_count), (start, count), "{id:?}");
            let still = |count: usize, interval: u64| count == 1 || interval == 0;
            if still(count, interval_ms) != still(ares_count, ares_interval) {
                assert!(
                    animated_by_ares.contains(&i32::from(row)) && interval_ms == 0,
                    "{id:?} animates differently"
                );
                assert_eq!(ares_interval, 4 * CURSOR_TIMER_UNIT_MS, "{id:?}");
            } else if !still(count, interval_ms) {
                assert_eq!(ares_interval, interval_ms, "{id:?}");
            }
            assert_eq!(
                hotspot_offset(hotspot(cursor), 88, 68),
                hotspot_offset(stock_hotspot, 88, 68),
                "{id:?}"
            );
        }
    }

    #[test]
    fn radar_sets_fall_back_to_the_main_frames() {
        let cursors = MouseCursors::default();
        let deploy = cursors.get(index::DEPLOY).unwrap();
        assert_eq!(layout(deploy, true), layout(deploy, false));
        let paradrop = cursors.get(index::PARA_DROP).unwrap();
        assert_eq!(layout(paradrop, true), Some((516, 1, 64)));
        let mut sequences = HashMap::new();
        let sequence = || SoftwareCursorSequence {
            frames: Vec::new(),
            interval_ms: 0,
            hotspot: [0.0, 0.0],
        };
        sequences.insert(
            CursorId::Ares {
                index: index::DEPLOY as u16,
                mini: false,
            },
            sequence(),
        );
        sequences.insert(
            CursorId::Ares {
                index: 0,
                mini: false,
            },
            sequence(),
        );
        let deploy_mini = lookup(
            &sequences,
            CursorId::Ares {
                index: index::DEPLOY as u16,
                mini: true,
            },
        );
        assert!(std::ptr::eq(
            deploy_mini.unwrap(),
            lookup(&sequences, CursorId::Deploy).unwrap()
        ));
    }
}
