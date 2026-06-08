use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::target_lines::{TacticalViewport, push_rect};
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::native_surface_format::{RGB565, interpolate_rgb8};
use crate::render::surface_line::{StoreGate, SurfaceStroke, clip_line};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::world::{PlanningBadgeKind, PlanningDrawSegment, Simulation};

const PATTERN: [u8; 16] = [1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0];

pub(super) fn build(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    view: TacticalViewport,
    wall_ms: u32,
) -> (Vec<SurfaceStroke>, Vec<SurfaceStroke>) {
    let mut out = Vec::new();
    let mut highlights = Vec::new();

    if !match_state.input.planning.active() {
        return (out, highlights);
    }
    let Some(rt) = match_state.sim_runtime.presentation() else {
        return (out, highlights);
    };
    let sim = &rt.simulation;
    let Some(viewer) = sim.session().current_house() else {
        return (out, highlights);
    };
    let Some(frame) = match_state.sim_runtime.frame() else {
        return (out, highlights);
    };

    let Some(graph) = frame
        .scene
        .planning
        .as_ref()
        .filter(|graph| graph.viewer == viewer)
        .map(|graph| &graph.graph)
    else {
        return (out, highlights);
    };
    let node = |id: Option<u64>| id.and_then(|id| graph.nodes.iter().find(|node| node.id == id));
    let hovered = node(crate::app::input::planning_mode::hover_node(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ));
    let highlighted = node(match_state.input.planning.highlighted_node());
    let phase = stroke_phase(wall_ms);
    let color = |owner, bright| {
        stroke_rgb(
            &match_state.match_presentation,
            sim,
            &rt.resources.rules,
            owner,
            bright,
        )
    };

    let highlighted_members: std::collections::HashSet<_> = highlighted
        .into_iter()
        .flat_map(|node| node.members.iter().copied())
        .collect();
    let badge_white = |actor_id| {
        if highlighted.is_some() {
            highlighted_members.contains(&actor_id)
        } else {
            frame
                .object(actor_id)
                .is_some_and(|actor| actor.selection.is_selected())
        }
    };
    let segment_color = |segment: &PlanningDrawSegment| color(segment.owner, segment.bright);
    let marker_colors: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| {

            let dark = color(node.marker_owner, false);
            if node
                .incoming
                .iter()
                .any(|line| RGB565.pack_rgb8(segment_color(line)) == RGB565.pack_rgb8(dark))
            {
                dark
            } else {
                color(node.marker_owner, node.marker_bright)
            }
        })
        .collect();

    let outer_color = |white| if white { [255; 3] } else { [0; 3] };
    for node in &graph.nodes {
        let outer = outer_color(node.members.first().is_some_and(|&id| badge_white(id)));
        for line in node.incoming.iter().chain(node.loop_segment.iter()) {
            let from = project(line.source, view);
            let to = project(line.target, view);
            emit_solid_segment(&mut out, from, to, outer, 4, view);
            emit_badge_outer(&mut out, node.badge, [from, to], outer, view);
        }
        emit_marker_outer(&mut out, project(node.coord, view), 8, outer, view);
    }
    for actor in &graph.actors {
        let outer = outer_color(badge_white(actor.actor_id));
        if let Some(coord) = actor.marker_only {
            emit_marker_outer(&mut out, project(coord, view), 6, outer, view);
            continue;
        }
        for (line, badge, width) in [
            (actor.current_leg.as_ref(), actor.current_badge, 3),
            (actor.mega_leg.as_ref(), actor.mega_badge, 3),
            (
                actor.connection.as_ref(),
                actor.badge,
                if actor.current_leg.is_some() { 3 } else { 4 },
            ),
        ] {
            let Some(line) = line else { continue };
            let from = project(line.source, view);
            let to = project(line.target, view);
            emit_marker_outer(&mut out, from, 6, outer, view);
            emit_solid_segment(&mut out, from, to, outer, width, view);
            emit_marker_outer(&mut out, to, 6, outer, view);
            emit_badge_outer(&mut out, badge, [from, to], outer, view);
        }
    }

    for (node, &marker) in graph.nodes.iter().zip(&marker_colors) {
        let white = node
            .members
            .first()
            .is_some_and(|&actor| badge_white(actor));

        for line in node.incoming.iter().chain(node.loop_segment.iter()) {
            let from = project(line.source, view);
            let to = project(line.target, view);
            let rgb = segment_color(line);
            emit_segment(&mut out, from, to, rgb, phase, 2, view);
            emit_badge(
                &mut out,
                &match_state.match_presentation,
                node.badge,
                [from, to],
                rgb,
                if white { [255; 3] } else { [0; 3] },
                view,
            );
        }
        emit_marker(&mut out, project(node.coord, view), 6, marker, view);
    }

    for (node, &marker) in graph.nodes.iter().zip(&marker_colors) {
        emit_marker(&mut out, project(node.coord, view), 6, marker, view);
    }

    for actor in &graph.actors {

        let interior = outer_color(badge_white(actor.actor_id));
        if let Some(coord) = actor.marker_only {
            emit_marker(
                &mut out,
                project(coord, view),
                4,
                color(actor.owner, false),
                view,
            );
            continue;
        }
        if let Some(line) = &actor.current_leg {
            let from = project(line.source, view);
            let to = project(line.target, view);
            let rgb = segment_color(line);
            emit_marker(&mut out, from, 4, rgb, view);
            emit_segment(&mut out, from, to, rgb, phase, 1, view);
            emit_badge(
                &mut out,
                &match_state.match_presentation,
                actor.current_badge,
                [from, to],
                rgb,
                interior,
                view,
            );
            emit_marker(&mut out, to, 4, rgb, view);
        }
        if let Some(line) = &actor.mega_leg {
            let from = project(line.source, view);
            let to = project(line.target, view);
            let rgb = segment_color(line);
            emit_segment(&mut out, from, to, rgb, phase, 1, view);
            emit_badge(
                &mut out,
                &match_state.match_presentation,
                actor.mega_badge,
                [from, to],
                rgb,
                interior,
                view,
            );
            emit_marker(&mut out, to, 4, rgb, view);
        }
        let Some(line) = &actor.connection else {
            continue;
        };
        let from = project(line.source, view);
        let to = project(line.target, view);
        let rgb = segment_color(line);
        emit_marker(&mut out, from, 4, rgb, view);
        emit_segment(
            &mut out,
            from,
            to,
            rgb,
            phase,
            if actor.current_leg.is_some() { 1 } else { 2 },
            view,
        );
        emit_badge(
            &mut out,
            &match_state.match_presentation,
            actor.badge,
            [from, to],
            rgb,
            interior,
            view,
        );
    }

    for (coord, size) in [
        (hovered.map(|node| node.coord), 16),
        (highlighted.map(|node| node.coord), 24),
    ] {
        if let Some(coord) = coord {
            let at = project(coord, view);
            for inset in 0..3 {
                emit_outline(
                    &mut highlights,
                    [
                        at[0] - size / 2 + inset,
                        at[1] - size / 2 + inset,
                        size - inset * 2,
                        size - inset * 2,
                    ],
                    [255; 3],
                    view,
                );
            }
        }
    }
    (out, highlights)
}

pub(super) fn stroke_phase(wall_ms: u32) -> i32 {
    ((wall_ms as i32).wrapping_neg() >> 5) & 15
}

pub(super) fn stroke_rgb(
    presentation: &MatchPresentationState,
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    bright: bool,
) -> [u8; 3] {
    let name = sim.interner().resolve(owner);
    let index = presentation
        .house_color_map
        .get(name)
        .copied()
        .unwrap_or(crate::rules::house_colors::NO_REMAP);
    let rgb = crate::render::palette_light::house_color_rgb(&rules.house_color_ramps, index);
    if bright {
        interpolate_rgb8(rgb, [255; 3], 100)
    } else {
        interpolate_rgb8(rgb, [0; 3], 80)
    }
}

pub(super) fn project(coord: DriveCoord, view: TacticalViewport) -> [i32; 2] {
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    [
        x as i32 - view.camera[0] + view.clip[0],
        y as i32 - view.camera[1] + view.clip[1],
    ]
}

fn emit_rect(out: &mut Vec<SurfaceStroke>, rect: [i32; 4], rgb: [u8; 3], view: TacticalViewport) {
    let rect = crate::util::rect::clip_rect(rect, view.clip);
    push_rect(out, rect, RGB565.pack_rgb8(rgb), view);
}

pub(super) fn emit_marker(
    out: &mut Vec<SurfaceStroke>,
    at: [i32; 2],
    size: i32,
    rgb: [u8; 3],
    view: TacticalViewport,
) {

    emit_rect(
        out,
        [at[0] - size / 2, at[1] - size / 2, size, size],
        rgb,
        view,
    );
}

fn emit_outline(
    out: &mut Vec<SurfaceStroke>,
    [x, y, w, h]: [i32; 4],
    rgb: [u8; 3],
    view: TacticalViewport,
) {
    emit_rect(out, [x, y, w, 1], rgb, view);
    emit_rect(out, [x, y + h - 1, w, 1], rgb, view);
    emit_rect(out, [x, y, 1, h], rgb, view);
    emit_rect(out, [x + w - 1, y, 1, h], rgb, view);
}

pub(super) fn emit_marker_outer(
    out: &mut Vec<SurfaceStroke>,
    at: [i32; 2],
    size: i32,
    rgb: [u8; 3],
    view: TacticalViewport,
) {

    emit_outline(
        out,
        [at[0] - size / 2, at[1] - size / 2, size, size],
        rgb,
        view,
    );
}

fn emit_badge_outer(
    out: &mut Vec<SurfaceStroke>,
    kind: Option<PlanningBadgeKind>,
    [from, to]: [[i32; 2]; 2],
    rgb: [u8; 3],
    view: TacticalViewport,
) {

    if kind.is_some()
        && crate::util::native_x87::sqrt_approx_length([to[0] - from[0], to[1] - from[1]]) >= 37
    {
        let mid = [(from[0] + to[0]) / 2, (from[1] + to[1]) / 2];
        emit_outline(out, [mid[0] - 10, mid[1] - 10, 21, 21], rgb, view);
    }
}

fn emit_badge(
    out: &mut Vec<SurfaceStroke>,
    presentation: &MatchPresentationState,
    kind: Option<PlanningBadgeKind>,
    [from, to]: [[i32; 2]; 2],
    rgb: [u8; 3],
    interior: [u8; 3],
    view: TacticalViewport,
) {
    let Some(kind) = kind else {
        return;
    };

    if crate::util::native_x87::sqrt_approx_length([
        to[0].wrapping_sub(from[0]),
        to[1].wrapping_sub(from[1]),
    ]) < 37
    {
        return;
    }
    let mid = [
        from[0].wrapping_add(to[0]) / 2,
        from[1].wrapping_add(to[1]) / 2,
    ];
    emit_outline(out, [mid[0] - 9, mid[1] - 9, 19, 19], rgb, view);
    emit_rect(out, [mid[0] - 8, mid[1] - 8, 17, 17], interior, view);

    let frame = match kind {
        PlanningBadgeKind::AreaGuard => 433,
        PlanningBadgeKind::AttackMove => 434,
    };
    let Some(badge) = presentation
        .software_cursor
        .as_ref()
        .and_then(|cursor| cursor.planning_badge(frame))
    else {
        return;
    };
    let origin = [mid[0] - badge.width / 2 - 1, mid[1] - badge.height / 2];
    for y in 0..badge.height {
        for x in 0..badge.width {
            let offset = ((y * badge.width + x) * 4) as usize;
            let pixel = &badge.rgba[offset..offset + 4];
            if pixel[3] != 0 {
                emit_rect(
                    out,
                    [origin[0] + x, origin[1] + y, 1, 1],
                    [pixel[0], pixel[1], pixel[2]],
                    view,
                );
            }
        }
    }
}

pub(super) fn emit_segment(
    out: &mut Vec<SurfaceStroke>,
    from: [i32; 2],
    to: [i32; 2],
    rgb: [u8; 3],
    phase: i32,
    strokes: i32,
    view: TacticalViewport,
) {

    let minor = usize::from((to[1] - from[1]).abs() < (to[0] - from[0]).abs());
    let word = RGB565.pack_rgb8(rgb);
    for offset in 0..strokes {
        let mut start = from;
        let mut end = to;
        start[minor] += offset;
        end[minor] += offset;
        if clip_line(&mut start, &mut end, view.clip) {
            out.push(SurfaceStroke::patterned(
                start,
                end,
                &PATTERN,
                phase,
                word,
                StoreGate::All,
                view.camera,
            ));
        }
    }
}

pub(super) fn emit_solid_segment(
    out: &mut Vec<SurfaceStroke>,
    from: [i32; 2],
    to: [i32; 2],
    rgb: [u8; 3],
    width: i32,
    view: TacticalViewport,
) {

    let minor = usize::from((to[1] - from[1]).abs() < (to[0] - from[0]).abs());
    let word = RGB565.pack_rgb8(rgb);
    for offset in width / 2 - width + 1..=width / 2 {
        let mut start = from;
        let mut end = to;
        start[minor] += offset;
        end[minor] += offset;
        if clip_line(&mut start, &mut end, view.clip) {
            out.push(SurfaceStroke::solid(start, end, word, view.camera));
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

}
