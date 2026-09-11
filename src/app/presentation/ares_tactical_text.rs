use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::SpriteInstance;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;

const RELEASE_NOTE_LABEL: &str = "TXT_RELEASE_NOTE";
const RED: [u8; 3] = [255, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlacedLine {
    pub(crate) text: String,
    pub(crate) rgb: [u8; 3],
    pub(crate) at: [i32; 2],
    pub(crate) fill: [i32; 4],
}

pub(crate) fn execute_fps_counter(frontend: &FrontendState, match_state: &mut MatchState) {
    if crate::app::state::active_rules(frontend, match_state).is_some_and(RuleSet::ares) {
        let presentation = &mut match_state.match_presentation;
        presentation.ares_fps_counter = !presentation.ares_fps_counter;
    }
}

pub(crate) fn fps_text(frame_rate: u32, average: f64) -> String {
    format!("FPS: {frame_rate:<4} Avg: {average:.2}")
}

pub(crate) fn place_lines(
    release_note: Option<&str>,
    fps: Option<String>,
    view_height: i32,
    measure: impl Fn(&str) -> [i32; 2],
) -> Vec<PlacedLine> {
    let note = release_note
        .filter(|note| !note.is_empty())
        .map(|note| (note.to_owned(), RED));
    let fps = fps.map(|text| (text, WHITE));
    let mut bottom = view_height;
    note.into_iter()
        .chain(fps)
        .map(|(text, rgb)| {
            let [width, height] = measure(&text);
            let y = bottom - height;
            bottom = y;
            PlacedLine {
                text,
                rgb,
                at: [0, y],
                fill: [0, y, width, height],
            }
        })
        .collect()
}

pub(crate) fn build_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    if !crate::app::state::active_rules(frontend, match_state).is_some_and(RuleSet::ares)
        || frontend.screen != GameScreen::InGame
        || (platform.capture_client_size.is_some() && platform.capture_presentation.map_picture)
    {
        return (Vec::new(), Vec::new());
    }
    let presentation = &match_state.match_presentation;
    let fps = presentation.ares_fps_counter.then(|| {
        let detail = presentation.detail.borrow();
        fps_text(detail.frame_rate(), detail.average_frame_rate())
    });
    let release_note = process_assets
        .csf
        .as_ref()
        .and_then(|csf| csf.get(RELEASE_NOTE_LABEL));
    let font = &renderer.bit_font;
    let (_, view_height) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    let lines = place_lines(release_note, fps, view_height as i32, |text| {
        let [_, _, width, height] = font.compute_text_rect(text, [0, 0], 0, [0, 0]);
        [width, height]
    });

    let camera = crate::app::input::camera::battlefield_lane_camera(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    let mut fills = Vec::with_capacity(lines.len());
    // Text instances grow per line; reserve one slot per line as the baseline.
    let mut texts = Vec::with_capacity(lines.len());
    for line in &lines {
        let [x, y, w, h] = line.fill;
        fills.push(SpriteInstance {
            position: [x as f32 + camera[0], y as f32 + camera[1]],
            size: [w as f32, h as f32],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            tint: [0.0; 3],
            alpha: 1.0,
            ..Default::default()
        });
        texts.extend(font.build_text(
            &line.text,
            line.at[0] as f32,
            line.at[1] as f32,
            1.0,
            0.0,
            line.rgb.map(|channel| f32::from(channel) / 255.0),
            camera,
        ));
    }
    (fills, texts)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "ares_tactical_text_tests.rs"]
mod tests;
