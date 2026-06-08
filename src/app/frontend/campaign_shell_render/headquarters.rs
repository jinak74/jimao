use jimao_gui::{Gui, NodeId, Prop, Value};

use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::frontend::state::FrontendState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::assets::client_install::ClientCampaign;
use crate::render::batch::SpriteInstance;
use crate::ui::campaign_shell::screen::{self, Layout, Selection};
use crate::ui::campaign_shell::{
    BACK_BUTTON, CAMPAIGN_DIALOG, CAMPAIGN_LIST, CampaignMenu, EMBLEMS, LOAD_BUTTON,
    SAVED_GAME_BUTTON,
};
use crate::ui::shell::geom::RectPx;

use super::{campaign_label, campaign_summary, has_campaign_text};

const INK: [f32; 3] = [0.042, 0.11, 0.09];
const WHITE: [f32; 3] = [0.92, 0.96, 0.94];
const MUTED: [f32; 3] = [0.69, 0.78, 0.74];
const ACCENT: [f32; 3] = [0.53, 0.88, 0.76];
const PANEL: [f32; 3] = [0.045, 0.068, 0.061];
const FONT_DEPTH: f32 = 0.12;

struct CampaignPaint<'a> {
    art: &'a HeadquartersArt,
    pixels: f32,
    surfaces: Vec<SpriteInstance>,
    images: Vec<TexturedDraw<'a>>,
    buttons: Vec<(RectPx, ButtonTone, [f32; 3], f32)>,
    text: Vec<SpriteInstance>,
}

impl<'a> CampaignPaint<'a> {
    fn new(art: &'a HeadquartersArt, layout: Layout) -> Self {
        Self {
            art,
            pixels: layout.px(100.0) as f32 / 100.0,
            surfaces: Vec::new(),
            images: vec![art.backdrop(Scene::Campaign, layout.window, 1.0, 0.99)],
            buttons: Vec::new(),
            text: Vec::new(),
        }
    }

    fn size(&self, px: f32) -> i32 {
        (px * self.pixels).round() as i32
    }

    fn fill(&mut self, bounds: RectPx, depth: f32, color: [f32; 3], alpha: f32) {
        if bounds.w > 0 && bounds.h > 0 {
            self.surfaces.push(quad(bounds, depth, color, alpha));
        }
    }

    fn line(
        &mut self,
        text: &str,
        bounds: RectPx,
        pixels: f32,
        bold: bool,
        align: TextAlign,
        color: [f32; 3],
    ) {
        self.text.extend(self.art.font.line(
            text,
            bounds,
            TextStyle {
                pixels: (pixels * self.pixels).min(bounds.h.max(1) as f32 * 0.85),
                bold,
                align,
                color,
                depth: FONT_DEPTH,
            },
        ));
    }

    fn action(&mut self, gui: &Gui, root: NodeId, id: u16, title: &str, primary: bool) {
        let Some((node, bounds)) = control(gui, root, id) else {
            return;
        };
        let (tint, enabled) = control_tint(gui, root, node);
        let tone = button_tone(primary && enabled);
        self.buttons
            .push((bounds, tone, tint, if enabled { 1.0 } else { 0.55 }));
        let color = if !enabled {
            MUTED
        } else if primary {
            INK
        } else {
            WHITE
        };
        self.line(
            title,
            inset_x(bounds, self.size(9.0)),
            17.0,
            true,
            TextAlign::Center,
            color,
        );
    }

    fn track(
        &mut self,
        gui: &Gui,
        root: NodeId,
        id: u16,
        slot: usize,
        title: &str,
        selected: bool,
    ) {
        let Some((node, bounds)) = control(gui, root, id) else {
            return;
        };
        let (tint, _) = control_tint(gui, root, node);
        self.fill(
            bounds.outset(1),
            0.61,
            ACCENT,
            if selected { 0.9 } else { 0.21 },
        );
        self.fill(bounds, 0.55, PANEL, if selected { 0.96 } else { 0.89 });
        let image = RectPx::new(bounds.x, bounds.y, bounds.w / 4, bounds.h);
        self.images
            .push(self.art.backdrop(scene_for_track(slot), image, 1.0, 0.53));
        let margin = self.size(8.0);
        let inset = image.w + margin;
        let button = RectPx::new(
            bounds.x + inset,
            bounds.y + margin,
            bounds.w - inset - margin,
            bounds.h - 2 * margin,
        );
        let tone = button_tone(selected);
        self.buttons.push((button, tone, tint, 1.0));
        self.line(
            title,
            inset_x(button, self.size(12.0)),
            18.0,
            true,
            TextAlign::Center,
            if selected { INK } else { WHITE },
        );
    }

    fn list<'b>(
        &mut self,
        gui: &Gui,
        root: NodeId,
        name: impl Fn(usize) -> Option<(std::borrow::Cow<'b, str>, bool)>,
    ) {
        let Some((node, _)) = control(gui, root, CAMPAIGN_LIST) else {
            return;
        };
        let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node)) else {
            return;
        };
        let focus = gui.focused_control() == Some(node);
        self.fill(
            geometry.outer.outset(1),
            0.63,
            ACCENT,
            if focus { 0.7 } else { 0.3 },
        );
        self.fill(geometry.outer, 0.60, PANEL, 0.94);
        for (slot, row) in (view.top..view.rows)
            .take(geometry.visible_rows)
            .enumerate()
        {
            let Some((label, enabled)) = name(row) else {
                continue;
            };
            let window = geometry.row(slot);
            let selected = view.selected == Some(row);
            if selected {
                self.fill(window, 0.55, ACCENT, if focus { 0.3 } else { 0.22 });
                self.fill(
                    RectPx::new(window.x, window.y, 2, window.h),
                    0.50,
                    ACCENT,
                    0.92,
                );
            }
            let color = if enabled { WHITE } else { MUTED };
            self.line(
                &label,
                inset_x(window, self.size(8.0)),
                15.0,
                selected,
                TextAlign::Left,
                color,
            );
        }
        if let Some(bar) = geometry.scrollbar {
            self.fill(bar, 0.52, MUTED, 0.14);
            let arrows = geometry.metrics.arrow_h.min(bar.h / 2);
            for (title, y) in [("↑", bar.y), ("↓", bar.y + bar.h - arrows)] {
                let bounds = RectPx::new(bar.x, y, bar.w, arrows);
                self.buttons
                    .push((bounds, ButtonTone::Secondary, [1.0; 3], 0.95));
                self.line(title, bounds, 13.0, true, TextAlign::Center, WHITE);
            }
            if let Some(thumb) = geometry.thumb {
                self.fill(inset_x(thumb, 2), 0.38, ACCENT, 0.74);
            }
        }
    }

    fn pane(&mut self, layout: Layout, details: &Briefing, catalog: bool, fixed: bool) {
        self.fill(layout.window, 0.97, PANEL, 0.42);
        self.line(
            "JIMAO",
            RectPx::new(
                layout.masthead.x,
                layout.masthead.y,
                layout.masthead.w,
                self.size(25.0),
            ),
            19.0,
            true,
            TextAlign::Left,
            ACCENT,
        );
        let title = RectPx::new(
            layout.masthead.x,
            layout.masthead.y + self.size(26.0),
            layout.masthead.w,
            self.size(48.0),
        );
        self.line(
            &crate::i18n::tr("JIM:HqCampaign"),
            title,
            38.0,
            true,
            TextAlign::Left,
            WHITE,
        );
        for bounds in [layout.rail, layout.briefing] {
            self.fill(bounds, 0.89, PANEL, 0.94);
            self.fill(
                RectPx::new(bounds.x, bounds.y, bounds.w, 1),
                0.81,
                ACCENT,
                0.55,
            );
        }
        let rail_key = if catalog {
            "JIM:CampaignSelectOperation"
        } else {
            "JIM:CampaignTracks"
        };
        self.line(
            &crate::i18n::tr(rail_key),
            layout.rail_title,
            19.0,
            true,
            TextAlign::Left,
            WHITE,
        );
        self.images
            .push(self.art.backdrop(details.scene, layout.hero, 1.0, 0.73));
        self.fill(layout.hero, 0.68, PANEL, 0.64);
        let default_label = crate::i18n::tr("JIM:CampaignBriefing");
        self.line(
            details.chapter.as_deref().unwrap_or(&default_label),
            layout.briefing_label,
            16.0,
            true,
            TextAlign::Left,
            ACCENT,
        );
        self.line(
            &details.title,
            layout.title,
            29.0,
            true,
            TextAlign::Left,
            WHITE,
        );
        self.text.extend(self.art.font.paragraph(
            &details.synopsis,
            layout.synopsis,
            TextStyle {
                pixels: 17.0 * self.pixels,
                bold: false,
                align: TextAlign::Left,
                color: MUTED,
                depth: FONT_DEPTH,
            },
        ));
        let difficulty = if fixed {
            "JIM:CampaignDifficultyFixed"
        } else {
            "JIM:CampaignDifficulty"
        };
        self.line(
            &crate::i18n::tr(difficulty),
            layout.difficulty_label,
            16.0,
            true,
            TextAlign::Left,
            MUTED,
        );
    }

    fn finish(
        mut self,
        renderer: &RendererState,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
    ) {
        let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
        self.images.push(TexturedDraw {
            texture: &self.art.fill,
            instances: self.surfaces,
        });
        self.images.push(self.art.buttons(self.buttons, 0.31));
        self.images.push(TexturedDraw {
            texture: self.art.font.atlas(),
            instances: self.text,
        });
        encode_sprite_pass(
            &renderer.gpu,
            &renderer.batch_renderer,
            encoder,
            (&view, &renderer.depth_view),
            "Headquarters campaign",
            &self.images,
        );
    }
}

fn inset_x(bounds: RectPx, amount: i32) -> RectPx {
    let inset = amount.max(0).min(bounds.w / 2);
    RectPx::new(bounds.x + inset, bounds.y, bounds.w - 2 * inset, bounds.h)
}

fn button_tone(primary: bool) -> ButtonTone {
    if primary {
        ButtonTone::Primary
    } else {
        ButtonTone::Secondary
    }
}

fn control(gui: &Gui, root: NodeId, id: u16) -> Option<(NodeId, RectPx)> {
    let node = gui.find_id(root, id.into())?;
    let rect = gui.tree().screen_rect(node).ok()?;
    (rect.w > 0
        && rect.h > 0
        && !matches!(gui.get(node, Prop::Visible), Ok(Some(Value::Bool(false)))))
    .then_some((node, rect))
}

fn control_tint(gui: &Gui, root: NodeId, node: NodeId) -> ([f32; 3], bool) {
    let enabled = !matches!(gui.get(node, Prop::Enabled), Ok(Some(Value::Bool(false))));
    let tint = if !enabled {
        [0.69, 0.72, 0.70]
    } else if crate::ui::shell::page::captured_in(gui, root) == Some(node) {
        [0.76, 0.89, 0.82]
    } else if gui.focused_control() == Some(node) || gui.hovered() == Some(node) {
        [1.13, 1.29, 1.23]
    } else {
        [1.0; 3]
    };
    (tint, enabled)
}

struct Briefing {
    title: String,
    synopsis: String,
    chapter: Option<String>,
    scene: Scene,
}

fn scene_for_track(slot: usize) -> Scene {
    [
        Scene::Frontline,
        Scene::Briefing,
        Scene::Training,
        Scene::Campaign,
    ][slot]
}

fn operation_title(index: usize) -> String {
    format!(
        "{} {}",
        crate::i18n::tr("JIM:CampaignDebriefOperation"),
        index + 1
    )
}

fn authored_caption(process_assets: &ProcessAssets, caption: &str) -> Option<String> {
    campaign_label(process_assets, caption).or_else(|| {
        let caption = caption.trim();
        let looks_like_key = caption.split_once(':').is_some_and(|(head, tail)| {
            !head.chars().any(char::is_whitespace) && !tail.starts_with(char::is_whitespace)
        });
        (has_campaign_text(caption) && !looks_like_key).then(|| caption.to_owned())
    })
}

fn mission_title(process_assets: &ProcessAssets, row: &ClientCampaign, index: usize) -> String {
    let description = &row.description;
    (!description.eq_ignore_ascii_case(&row.id))
        .then(|| authored_caption(process_assets, description))
        .flatten()
        .unwrap_or_else(|| operation_title(index))
}

fn track_title(process_assets: &ProcessAssets, caption: &str, index: usize) -> String {
    authored_caption(process_assets, caption).unwrap_or_else(|| operation_title(index))
}

fn ares_title(
    process_assets: &ProcessAssets,
    item: &crate::rules::campaigns::CampaignDefinition,
    index: usize,
) -> String {
    let title = item.description(|key| campaign_label(process_assets, key).unwrap_or_default());
    if has_campaign_text(&title) {
        title
    } else {
        operation_title(index)
    }
}

fn track_fallback(menu: &CampaignMenu, slot: usize) -> &'static str {
    if !matches!(menu, CampaignMenu::Stock) {
        return "JIM:CampaignBriefingUnavailable";
    }
    match (slot, crate::util::ra2_launch::enabled()) {
        (0, false) => "JIM:CampaignAlliedIntro",
        (1, false) => "JIM:CampaignSovietIntro",
        (0, true) => "JIM:CampaignRa2AlliedIntro",
        (1, true) => "JIM:CampaignRa2SovietIntro",
        (2, _) => "JIM:CampaignTutorialIntro",
        _ => "JIM:CampaignBriefingUnavailable",
    }
}

fn briefing(
    campaign: &crate::ui::campaign_shell::CampaignShellState,
    process_assets: &ProcessAssets,
    selection: Option<Selection>,
    rows: Option<&[ClientCampaign]>,
) -> Briefing {
    use crate::i18n::tr;
    let menu = campaign.menu();
    let details = match selection {
        Some(Selection::Emblem(slot)) => menu.campaign(slot).map(|track| Briefing {
            title: track_title(process_assets, track.caption, slot),
            synopsis: campaign_summary(process_assets, track.battle)
                .unwrap_or_else(|| tr(track_fallback(menu, slot))),
            chapter: None,
            scene: scene_for_track(slot),
        }),
        Some(Selection::Listed(index)) => {
            rows.and_then(|rows| rows.get(index)).map(|row| Briefing {
                title: mission_title(process_assets, row, index),
                synopsis: campaign_summary(process_assets, &row.id)
                    .unwrap_or_else(|| tr("JIM:CampaignBriefingUnavailable")),
                chapter: mission_group(process_assets, row),
                scene: Scene::Campaign,
            })
        }
        Some(Selection::AresListed(index)) => process_assets
            .campaigns()
            .and_then(|all| all.get(index))
            .map(|item| {
                let show = menu.list().is_some_and(|list| list.shows_summary());
                Briefing {
                    title: ares_title(process_assets, item, index),
                    synopsis: if show {
                        campaign_label(process_assets, item.summary())
                            .unwrap_or_else(|| tr("JIM:CampaignBriefingUnavailable"))
                    } else {
                        String::new()
                    },
                    chapter: None,
                    scene: Scene::Campaign,
                }
            }),
        None => None,
    };
    details.unwrap_or_else(|| Briefing {
        title: tr("JIM:CampaignNoOperations"),
        synopsis: String::new(),
        chapter: None,
        scene: Scene::Campaign,
    })
}

pub(super) fn render(
    art: &HeadquartersArt,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> bool {
    let Some(campaign) = frontend.campaign.as_ref() else {
        return false;
    };
    art.font.begin_frame();
    let gpu = &renderer.gpu;
    let layout = Layout::new(gpu.config.width, gpu.config.height);
    let controller = &mut frontend.shell_controller;
    let rows = process_assets.client_campaigns();
    screen::sync(controller, layout, campaign, rows);
    let Some(root) = controller.root_in(CAMPAIGN_DIALOG) else {
        return false;
    };
    let gui = controller.gui();
    let menu = campaign.menu();
    let catalog = rows.is_some() || menu.list().is_some();
    let selection = screen::selected(controller, campaign, rows);
    let details = briefing(campaign, process_assets, selection, rows);
    let fixed =
        selection.is_some_and(|choice| choice.can_start(rows) && !choice.can_set_difficulty(rows));
    let mut paint = CampaignPaint::new(art, layout);
    paint.pane(layout, &details, catalog, fixed);
    if let Some(rows) = rows {
        paint.list(gui, root, |index| {
            let row = rows.get(index)?;
            Some((
                mission_title(process_assets, row, index).into(),
                row.enabled,
            ))
        });
    } else if let Some(list) = menu.list() {
        paint.list(gui, root, |index| {
            let index = list.campaign(index)?;
            let item = process_assets.campaigns()?.get(index)?;
            Some((ares_title(process_assets, item, index).into(), true))
        });
    } else {
        for (slot, id) in EMBLEMS.into_iter().enumerate() {
            let Some(track) = menu.campaign(slot) else {
                continue;
            };
            paint.track(
                gui,
                root,
                id,
                slot,
                &track_title(process_assets, track.caption, slot),
                campaign.selected_side() == Some(slot),
            );
        }
    }

    for (index, (id, key)) in screen::DIFFICULTIES
        .into_iter()
        .zip(screen::DIFFICULTY_LABELS)
        .enumerate()
    {
        paint.action(
            gui,
            root,
            id,
            &crate::i18n::tr(key),
            index as i32 == campaign.difficulty(),
        );
    }
    for (id, key, primary) in [
        (LOAD_BUTTON, "JIM:CampaignStartOperation", true),
        (SAVED_GAME_BUTTON, "JIM:CampaignLoadSavedGame", false),
        (BACK_BUTTON, "JIM:HqBack", false),
    ] {
        paint.action(gui, root, id, &crate::i18n::tr(key), primary);
    }
    paint.finish(renderer, encoder, destination);
    frontend.status_screen_drawn = true;
    true
}

fn mission_group(process_assets: &ProcessAssets, row: &ClientCampaign) -> Option<String> {
    let names: Vec<_> = [row.chapter.as_str(), row.group.as_str()]
        .into_iter()
        .filter_map(|text| authored_caption(process_assets, text))
        .collect();
    (!names.is_empty()).then(|| names.join(" / "))
}
