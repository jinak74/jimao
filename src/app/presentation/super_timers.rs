use std::collections::HashMap;

use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::super_timer_groups::{TeamKey, TeamSuperRow, grouped_super_rows};
use crate::app::presentation::text_hud::{self, TextHud};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::assets::csf_file::type_ui_name;
use crate::map::houses::is_allied_with;
use crate::render::batch::SpriteInstance;
use crate::rules::house_colors::{
    HouseColorIndex, NO_REMAP, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF, house_text_rgb,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperTimerView;
use crate::ui::game_screen::GameScreen;

pub(crate) const FRAMES_PER_SECOND: i32 = 15;

const BLACKOUT_LABEL: &str = "MSG:BlackoutTimer";

const RIGHT_MARGIN: i32 = 3;

const BLINK_SCHEME: HouseColorIndex = HouseColorIndex(5 / 2);

const BLINK_MS: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimerSource {

    Scenario,

    Super(SuperTimerView),

    Blackout(InternedId),

    Team(TeamSuperRow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TimerLine {
    pub(crate) source: TimerSource,

    pub(crate) seconds: i32,
}

pub(crate) fn timer_lines(
    scenario_left: Option<i32>,
    supers: &[SuperTimerView],
    blackouts: impl IntoIterator<Item = (InternedId, i32)>,
    campaign: bool,
) -> Vec<TimerLine> {
    let line = |source, frames: i32| TimerLine {
        source,
        seconds: frames / FRAMES_PER_SECOND,
    };
    let scenario = scenario_left.map(|left| line(TimerSource::Scenario, left));
    let supers = supers
        .iter()
        .filter(|view| {
            !(campaign && view.on_hold() && view.frames_left() == view.recharge_frames())
        })
        .map(|view| line(TimerSource::Super(*view), view.frames_left()));
    let blackouts = blackouts
        .into_iter()
        .filter(|&(_, left)| left > 0)
        .map(|(house, left)| line(TimerSource::Blackout(house), left));
    scenario
        .into_iter()
        .chain(supers)
        .chain(blackouts)
        .collect()
}

pub(crate) fn time_text(seconds: i32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours != 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

pub(crate) fn label_text(label: &str) -> String {
    format!("{label}  ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextPlace {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) fill: [i32; 4],
}

pub(crate) fn place_line(
    index: usize,
    view: [i32; 2],
    font_height: i32,
    label_width: i32,
    time_width: i32,
) -> (TextPlace, TextPlace) {
    let y = view[1] - (font_height + 2) * (index as i32 + 1);
    let place = |right: i32, width: i32| {
        let x = right - width;
        TextPlace {
            x,
            y,
            fill: [x - 1, y - 1, width + 2, font_height + 2],
        }
    };
    let time_right = view[0] - RIGHT_MARGIN;
    (
        place(time_right - time_width, label_width),
        place(time_right, time_width),
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TimerBlink {

    on: bool,

    deadline_ms: u64,

    place: u32,
}

impl TimerBlink {

    fn of<'a>(blinks: &'a mut TimerBlinks, view: &SuperTimerView) -> &'a mut TimerBlink {
        Self::of_key(blinks, view.owner(), view.sw_type(), view.place())
    }

    fn of_team<'a>(blinks: &'a mut TimerBlinks, row: &TeamSuperRow) -> &'a mut TimerBlink {
        Self::of_key(blinks, row.representative, row.sw_type, 0)
    }

    fn of_key<'a>(
        blinks: &'a mut TimerBlinks,
        owner: InternedId,
        sw_type: InternedId,
        place: u32,
    ) -> &'a mut TimerBlink {
        let blink = blinks.entry((owner, sw_type)).or_insert(TimerBlink {
            place,
            ..TimerBlink::default()
        });
        if blink.place != place {
            blink.on = false;
            blink.place = place;
        }
        blink
    }

    fn step(&mut self, seconds: i32, now_ms: u64) -> bool {
        if seconds != 0 {
            return false;
        }
        if self.deadline_ms <= now_ms {
            self.deadline_ms = now_ms.wrapping_add(BLINK_MS);
            self.on = !self.on;
        }
        self.on
    }
}

pub(crate) type TimerBlinks = HashMap<(InternedId, InternedId), TimerBlink>;

#[derive(Debug, Default)]
pub(crate) struct TimerDock {
    expanded: bool,
    offset: usize,
    max_offset: usize,
    toggle_rect: Option<crate::ui::shell::geom::RectPx>,
    scroll_rows: Vec<crate::ui::shell::geom::RectPx>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DockRow {
    Line(usize),
    Toggle,
}

impl TimerDock {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    fn clear_hits(&mut self) {
        self.toggle_rect = None;
        self.scroll_rows.clear();
    }

    pub(crate) fn toggle_rect(&self) -> Option<crate::ui::shell::geom::RectPx> {
        self.toggle_rect
    }

    pub(crate) fn toggle(&mut self) {
        self.expanded = !self.expanded;
        self.offset = 0;
    }

    pub(crate) fn over_toggle(&self, x: i32, y: i32) -> bool {
        self.toggle_rect.is_some_and(|rect| rect.contains(x, y))
    }

    pub(crate) fn wheel(&mut self, x: i32, y: i32, delta: f32) -> bool {
        if !self.expanded
            || !delta.is_finite()
            || delta == 0.0
            || !self.scroll_rows.iter().any(|rect| rect.contains(x, y))
        {
            return false;
        }
        self.offset = if delta > 0.0 {
            self.offset.saturating_sub(1)
        } else {
            self.offset.saturating_add(1).min(self.max_offset)
        };
        true
    }

    fn rows(
        &mut self,
        lines: &[TimerLine],
        local: Option<InternedId>,
        view: [i32; 2],
        font_height: i32,
        compact: bool,
    ) -> Vec<DockRow> {
        self.clear_hits();
        let supers: Vec<_> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| matches!(line.source, TimerSource::Super(_)).then_some(i))
            .collect();
        if !compact || supers.len() <= 6 {
            self.expanded = false;
            self.offset = 0;
            self.max_offset = 0;
            return (0..lines.len()).map(DockRow::Line).collect();
        }
        let available = (view[1].max(0) / (font_height + 2).max(1)) as usize;
        let room = available.saturating_sub(lines.len() - supers.len() + 1);
        let limit = room.min(if self.expanded { 10 } else { 6 });
        let mut local_rows: Vec<_> = supers
            .iter()
            .copied()
            .filter(
                |&i| matches!(lines[i].source, TimerSource::Super(sw) if Some(sw.owner()) == local),
            )
            .collect();
        local_rows.sort_by_key(|&i| (lines[i].seconds, i));
        local_rows.truncate(limit.min(6));
        local_rows.sort_unstable();
        let mut others: Vec<_> = supers
            .into_iter()
            .filter(|i| !local_rows.contains(i))
            .collect();
        others.sort_by_key(|&i| (lines[i].seconds, i));
        let page_size = limit.saturating_sub(local_rows.len());
        self.max_offset = others.len().saturating_sub(page_size);
        self.offset = if self.expanded {
            self.offset.min(self.max_offset)
        } else {
            0
        };
        let mut block: Vec<_> = others
            .iter()
            .skip(self.offset)
            .take(page_size)
            .rev()
            .map(|&i| DockRow::Line(i))
            .chain(local_rows.iter().rev().map(|&i| DockRow::Line(i)))
            .collect();
        if self.expanded {
            block.insert(0, DockRow::Toggle);
        } else {
            block.push(DockRow::Toggle);
        }
        // Rows hold every non-super line plus the dock block once.
        let mut rows = Vec::with_capacity(lines.len().saturating_add(block.len()));
        let mut inserted = false;
        for (i, line) in lines.iter().enumerate() {
            if matches!(line.source, TimerSource::Super(_)) {
                if !inserted {
                    rows.append(&mut block);
                    inserted = true;
                }
            } else {
                rows.push(DockRow::Line(i));
            }
        }
        if let Some(index) = rows.iter().position(|row| *row == DockRow::Toggle) {
            let y = place_line(index, view, font_height, 0, 0).1.y;
            self.toggle_rect = Some(crate::ui::shell::geom::RectPx::new(
                view[0] - RIGHT_MARGIN - 16,
                y - 1,
                16,
                font_height + 2,
            ));
        }
        rows
    }
}

pub(crate) fn cursor_in_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (i32, i32) {
    let (x, y) = match_state.input.cursor_px();
    let [left, top, _, _] = crate::app::presentation::field_parts::rect(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
        crate::ui::field_layout::FieldPart::Timers,
    );
    (x - left, y - top)
}

pub(crate) fn wheel(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    delta: f32,
) -> bool {
    let (x, y) = cursor_in_view(platform, renderer, screen, match_state, persistence);
    match_state
        .match_presentation
        .super_timer_dock
        .wheel(x, y, delta)
}

fn blink_rgb(rules: &RuleSet) -> [u8; 3] {
    #[cfg(feature = "phobos")]
    let scheme = usize::try_from(rules.general.timer_blink_color_scheme)
        .ok()
        .and_then(|scheme| u8::try_from(scheme / 2).ok())
        .map_or(BLINK_SCHEME, HouseColorIndex);
    #[cfg(not(feature = "phobos"))]
    let scheme = BLINK_SCHEME;
    house_text_rgb(&rules.color_schemes, scheme)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TimerFrame {

    pub(crate) texts: Vec<(String, TextPlace, [u8; 3])>,

    pub(crate) toggle: Option<(crate::ui::shell::geom::RectPx, bool)>,
}

pub(crate) fn update_super_timers(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) {
    match_state
        .match_presentation
        .super_timer_frame
        .texts
        .clear();
    match_state.match_presentation.super_timer_frame.toggle = None;
    match_state.match_presentation.super_timer_dock.clear_hits();
    match_state.match_presentation.super_timer_next_flip_ms = None;
    use crate::app::presentation::field_parts;
    use crate::ui::field_layout::FieldPart;

    if frontend.screen != GameScreen::InGame
        || !field_parts::shows(&match_state.match_presentation, FieldPart::Timers)
    {
        return;
    }
    let (Some(runtime), Some(rules)) = (
        match_state.sim_runtime.presentation(),
        crate::app::state::active_rules(frontend, match_state),
    ) else {
        return;
    };
    let sim = &runtime.simulation;
    let frame = sim.session().binary_frame();
    let supers = crate::sim::superweapon::super_timer_views(sim, rules);

    let supers: Vec<_> = if rules.ares_form() {
        supers
            .into_iter()
            .filter(|view| {
                crate::sim::superweapon::ares_timer_visible(
                    sim.interner(),
                    sim.session(),
                    sim.house_alliances(),
                    rules,
                    *view,
                )
            })
            .collect()
    } else {
        supers
    };
    let blackouts = sim.houses().order().iter().map(|&house| {
        let left = sim
            .power_states()
            .get(&house)
            .map_or(0, |power| power.blackout_remaining(frame));
        (house, left)
    });
    let scenario = sim.session().scenario_timer_view();
    let grouped = persistence.options_profile.grouped_super_timers;
    let local = sim.session().current_house();

    let launch = match_state.startup.offline_launch();
    let mut team_by_name: HashMap<String, Option<u8>> = HashMap::new();
    let mut players_by_team: HashMap<Option<u8>, usize> = HashMap::new();
    if let Some(launch) = launch {
        for slot in crate::sim::scenario_bootstrap::normalized_launch_slots(launch) {
            let team = match slot.team() {
                crate::skirmish_launch::LaunchTeam::Team(team) => Some(team),
                crate::skirmish_launch::LaunchTeam::None => None,
            };
            if !slot.observer {
                *players_by_team.entry(team).or_insert(0) += 1;
            }
            team_by_name.insert(slot.owner_name, team);
        }
    }
    let local_team = local
        .and_then(|house| team_by_name.get(sim.interner().resolve(house)))
        .copied()
        .flatten();
    let mut lines = timer_lines(
        scenario.map(|(left, _)| left),
        if grouped { &[] } else { &supers },
        blackouts,
        !sim.session().game_mode_nonzero(),
    );
    if grouped {

        let teams = grouped_super_rows(
            sim.houses().order(),
            |house| {
                team_by_name
                    .get(sim.interner().resolve(house))
                    .copied()
                    .flatten()
            },
            &supers,
            local,
            |team| players_by_team.get(&team).copied().unwrap_or(0),
        );
        let at = usize::from(scenario.is_some());
        lines.splice(
            at..at,
            teams.into_iter().map(|row| TimerLine {
                source: TimerSource::Team(row),
                seconds: row.nearest_seconds,
            }),
        );
    }
    if lines.is_empty() {
        return;
    }

    let csf = process_assets.csf.as_ref();
    let schemes = rules.color_schemes.as_slice();
    let house_rgb = |house: Option<InternedId>| {
        let color = house
            .and_then(|house| {
                match_state
                    .match_presentation
                    .effective_house_color_map()
                    .get(sim.interner().resolve(house))
            })
            .copied()
            .unwrap_or(NO_REMAP);
        house_text_rgb(schemes, color)
    };
    let super_name = |sw_type: InternedId| {
        type_ui_name(
            rules
                .super_weapon(sim.interner().resolve(sw_type))
                .and_then(|sw| sw.ui_name.as_deref()),
            csf,
        )
    };

    let team_colours = match_state.match_presentation.team_colors;
    let alliances = sim.house_alliances();
    let local_name = local.map(|house| sim.interner().resolve(house));
    let team_rgb = |row: &TeamSuperRow| {
        let same_team = match (row.team, local_team) {
            (TeamKey::Named(team), Some(own)) => team == own,
            (TeamKey::Unteamed, None) => true,
            _ => false,
        };
        if team_colours && row.team == TeamKey::Unteamed {
            return house_text_rgb(schemes, RELATION_ENEMY);
        }
        if same_team {
            return house_text_rgb(schemes, RELATION_SELF);
        }
        if local_name.is_some_and(|name| {
            is_allied_with(
                alliances.as_map(),
                name,
                sim.interner().resolve(row.representative),
            )
        }) {
            return house_text_rgb(schemes, RELATION_ALLY);
        }
        if team_colours && matches!(row.team, TeamKey::Named(_)) {
            return house_rgb(Some(row.representative));
        }
        house_text_rgb(schemes, RELATION_ENEMY)
    };
    let lines: Vec<(TimerLine, String, [u8; 3])> = lines
        .into_iter()
        .map(|line| {
            let (house, label, team_color) = match line.source {
                TimerSource::Scenario => (
                    sim.session().current_house(),
                    scenario
                        .filter(|(_, caption)| !caption.is_empty())
                        .map_or_else(String::new, |(_, caption)| {
                            crate::i18n::label(csf, caption, caption)
                        }),
                    None,
                ),
                TimerSource::Super(view) => (Some(view.owner()), super_name(view.sw_type()), None),
                TimerSource::Blackout(house) => (
                    Some(house),
                    crate::i18n::label(csf, BLACKOUT_LABEL, BLACKOUT_LABEL),
                    None,
                ),
                TimerSource::Team(row) => (
                    Some(row.representative),
                    format!(
                        "{} {} {}/{}",
                        row.team.label(row.players),
                        super_name(row.sw_type),
                        row.ready,
                        row.total
                    ),
                    Some(team_rgb(&row)),
                ),
            };
            let rgb = team_color.unwrap_or_else(|| house_rgb(house));
            (line, label, rgb)
        })
        .collect();
    let blink_rgb = blink_rgb(rules);
    let now_ms = crate::app::input::tooltips::now_ms(diag, match_state);

    let [_, _, view_w, view_h] = field_parts::rect(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
        FieldPart::Timers,
    );
    let font = &renderer.bit_font;
    let timer_lines: Vec<_> = lines.iter().map(|(line, _, _)| *line).collect();

    let compact = persistence.options_profile.compact_super_timers && !grouped;
    let dock = &mut match_state.match_presentation.super_timer_dock;
    let rows = dock.rows(
        &timer_lines,
        local,
        [view_w as i32, view_h as i32],
        font.cell_height() as i32,
        compact,
    );
    let mut positions = vec![None; lines.len()];
    for (position, row) in rows.iter().enumerate() {
        if let DockRow::Line(i) = row {
            positions[*i] = Some(position);
        }
    }
    let blinks = &mut match_state.match_presentation.super_timer_blinks;
    let mut shown = Vec::with_capacity(2 * lines.len());
    let mut next_flip_ms: Option<u64> = None;
    for (index, (line, label, rgb)) in lines.iter().enumerate() {
        let blink = match line.source {
            TimerSource::Super(view) => Some(TimerBlink::of(blinks, &view)),
            TimerSource::Team(row) => Some(TimerBlink::of_team(blinks, &row)),
            TimerSource::Scenario | TimerSource::Blackout(_) => None,
        };
        let blinking = match blink {
            Some(blink) => {
                let on = blink.step(line.seconds, now_ms);
                if line.seconds == 0 {
                    next_flip_ms = Some(
                        next_flip_ms.map_or(blink.deadline_ms, |next| next.min(blink.deadline_ms)),
                    );
                }
                on
            }
            None => false,
        };

        let Some(position) = positions[index] else {
            continue;
        };
        let label = label_text(label);
        let time = time_text(line.seconds);
        let (label_at, time_at) = place_line(
            position,
            [view_w as i32, view_h as i32],
            font.cell_height() as i32,
            font.text_width(&label) as i32,
            font.text_width(&time) as i32,
        );
        let time_rgb = if blinking { blink_rgb } else { *rgb };
        if dock.expanded && matches!(line.source, TimerSource::Super(_)) {
            dock.scroll_rows.push(crate::ui::shell::geom::RectPx::new(
                label_at.fill[0],
                label_at.fill[1],
                time_at.fill[0] + time_at.fill[2] - label_at.fill[0],
                label_at.fill[3],
            ));
        }
        shown.push((label, label_at, *rgb));
        shown.push((time, time_at, time_rgb));
    }
    let toggle = dock.toggle_rect.map(|rect| (rect, dock.expanded));
    let presentation = &mut match_state.match_presentation;
    presentation.super_timer_next_flip_ms = next_flip_ms;
    presentation.super_timer_frame.texts = shown;
    presentation.super_timer_frame.toggle = toggle;
}

pub(crate) fn build_super_timer_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    hud: &mut TextHud,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    use crate::app::presentation::field_parts;
    use crate::ui::field_layout::FieldPart;
    let frame = &match_state.match_presentation.super_timer_frame;

    let camera = if frame.texts.is_empty() {
        [0.0; 2]
    } else {
        field_parts::lane_camera(
            platform,
            renderer,
            screen,
            match_state,
            persistence,
            FieldPart::Timers,
        )
    };
    draw_timer_frame(frame, camera, &renderer.bit_font, hud)
}

fn draw_timer_frame(
    frame: &TimerFrame,
    camera: [f32; 2],
    font: &crate::render::bit_font::BitFont,
    hud: &mut TextHud,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    hud.begin();
    if !frame.texts.is_empty() {
        let black = text_hud::rgb([0; 3]);
        let fill = |hud: &mut TextHud, [x, y, w, h]: [i32; 4]| {
            hud.fill(
                jimao_gui::Rect::new(x, y, w, h),
                [x as f32 + camera[0], y as f32 + camera[1]],
                [w as f32, h as f32],
                black,
                0.0,
            );
        };
        for (text, at, rgb) in &frame.texts {
            fill(hud, at.fill);
            hud.text(
                jimao_gui::Rect::new(at.x, at.y, at.fill[2], at.fill[3]),
                text,
                [at.x as f32 + camera[0], at.y as f32 + camera[1]],
                text_hud::rgb(*rgb),
                None,
            );
        }
        if let Some((rect, expanded)) = frame.toggle {

            for row in 0..4 {
                let width = if expanded { 7 - row * 2 } else { 1 + row * 2 };
                fill(
                    hud,
                    [
                        rect.x + (rect.w - width) / 2,
                        rect.y + (rect.h - 4) / 2 + row,
                        width,
                        1,
                    ],
                );
            }
        }
    }
    hud.finish(font);
    (
        hud.boxes().copied().collect(),
        hud.glyphs().copied().collect(),
    )
}

pub(crate) fn blink_due(diag: &DiagnosticsState, match_state: &MatchState) -> bool {
    match_state
        .match_presentation
        .super_timer_next_flip_ms
        .is_some_and(|next| crate::app::input::tooltips::now_ms(diag, match_state) >= next)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "super_timers_tests.rs"]
mod tests;
