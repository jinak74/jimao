use crate::app::frontend::state::FrontendState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::presentation::sidebar_build::{
    CameoStatusLabels, cameo_status_text, queue_badge_text, shows_queue_badge,
};
use crate::render::batch::SpriteInstance;
use crate::render::battle_hud_art::{BattleHudAtlas, Paint};
use crate::render::bit_font::BitFont;
use crate::ui::battle_hud_mod::HudArtSlot;
use crate::ui::sidebar::command_bar::CommandBarLayout;
use crate::ui::sidebar::{Rect, SidebarChromeLayoutSpec, SidebarPart, SidebarView};

const BASE: f32 = 0.00052;
const PLATE: f32 = 0.00049;
const BUTTON: f32 = 0.00046;
const OVERLAY: f32 = 0.00041;
const TEXT: f32 = 0.00034;
const INK: [f32; 3] = [0.94, 0.98, 0.96];
const MUTED: [f32; 3] = [0.67, 0.76, 0.73];
const WARNING: [f32; 3] = [1.0, 0.66, 0.37];
const HOSTILE: [f32; 3] = [1.0, 0.49, 0.42];

pub(super) struct Column<'a> {
    pub(super) view: &'a SidebarView,
    pub(super) spec: SidebarChromeLayoutSpec,
    pub(super) minimap: Rect,
    pub(super) radar_online: bool,
    pub(super) under_attack: bool,
    pub(super) selection: Selection,
    pub(super) input: &'a MatchInputState,
    pub(super) status: CameoStatusLabels<'a>,
    pub(super) structure_badges: bool,
}

pub(super) enum Selection {
    Empty,
    Count(usize),
    Unit { name: String, health: Option<f32> },
}

pub(super) struct Layers {
    pub(super) art: Vec<SpriteInstance>,
    pub(super) foreground: Vec<SpriteInstance>,
    pub(super) text: Vec<SpriteInstance>,
}

struct Hud<'a> {
    atlas: &'a BattleHudAtlas,
    font: &'a BitFont,
    camera: [f32; 2],
    layers: Layers,
}

impl<'a> Hud<'a> {
    fn new(atlas: &'a BattleHudAtlas, font: &'a BitFont, camera: [f32; 2]) -> Self {
        Self {
            atlas,
            font,
            camera,
            layers: Layers {
                art: Vec::new(),
                foreground: Vec::new(),
                text: Vec::new(),
            },
        }
    }

    fn plate(&mut self, slot: HudArtSlot, rect: Rect, depth: f32) {
        self.atlas.plate(
            &mut self.layers.art,
            slot,
            rect,
            Paint {
                camera: self.camera,
                depth,
                tint: [1.0; 3],
            },
        );
    }

    fn solid(&mut self, rect: Rect, depth: f32, color: [f32; 3], alpha: f32) {
        self.atlas.fill(
            &mut self.layers.foreground,
            rect,
            Paint {
                camera: self.camera,
                depth,
                tint: color,
            },
            alpha,
        );
    }

    fn text(&mut self, text: &str, rect: Rect, scale: f32, color: [f32; 3], centered: bool) {
        self.font.append_authored_line(
            &mut self.layers.text,
            text,
            [rect.x, rect.y, rect.w, rect.h],
            scale,
            TEXT,
            color,
            self.camera,
            centered,
        );
    }

    fn label(&mut self, key: &str, rect: Rect, scale: f32, color: [f32; 3], centered: bool) {
        self.text(&crate::i18n::tr(key), rect, scale, color, centered);
    }

    fn button(&mut self, label: &str, rect: Rect, active: bool, disabled: bool, scale: f32) {
        let slot = if active && !disabled {
            HudArtSlot::Active
        } else {
            HudArtSlot::Control
        };
        self.plate(slot, rect, BUTTON);
        if disabled {
            self.solid(rect, OVERLAY, [0.015, 0.03, 0.04], 0.44);
        }
        let color = if disabled { MUTED } else { INK };
        self.text(label, inset(rect, 4.0), scale, color, true);
    }
}

pub(super) fn draw_column(
    atlas: &BattleHudAtlas,
    font: &BitFont,
    camera: [f32; 2],
    column: Column<'_>,
) -> Layers {
    let Column {
        view,
        spec,
        minimap,
        radar_online,
        under_attack,
        selection,
        input,
        status,
        structure_badges,
    } = column;
    let Some(layout) = spec.battle_hud else {
        return Hud::new(atlas, font, camera).layers;
    };
    let mut hud = Hud::new(atlas, font, camera);
    hud.plate(HudArtSlot::Panel, view.panel_rect, BASE);
    let inner = spec.sidebar_width - layout.margin * 2.0;
    if layout.resource_height > 0.0 {
        let [x, y] = view.layout.origin(&spec, SidebarPart::Credits);
        draw_resources(
            &mut hud,
            area(x, y, inner, layout.resource_height),
            view,
            layout.resources_expanded,
        );
    }

    if minimap.w > 0.0 && minimap.h > 0.0 {
        hud.plate(HudArtSlot::Map, inset(minimap, -2.0), PLATE);
        if !radar_online {
            hud.label(
                "JIM:BattleHudRadarOffline",
                inset(minimap, 4.0),
                0.93,
                MUTED,
                true,
            );
        }
    }

    if layout.status_height > 0.0 {
        let rect = area(
            view.panel_rect.x + layout.margin,
            layout.status_y,
            inner,
            layout.status_height,
        );
        hud.plate(HudArtSlot::Utility, rect, PLATE);
        let [left, right] = halves(padded(rect, 5.0, 2.0), 5.0);
        draw_selection(&mut hud, left, selection);
        let (alert, tint) = if under_attack {
            ("JIM:BattleHudUnderAttack", HOSTILE)
        } else if view.low_power && view.power_drained > 0 {
            ("JIM:BattleHudLowPower", WARNING)
        } else {
            ("JIM:BattleHudClear", atlas.accent)
        };
        hud.label(alert, right, 0.86, tint, true);
    }

    for (button, key) in view
        .top_buttons
        .iter()
        .zip(["JIM:BattleHudDiplomacy", "JIM:BattleHudMenu"])
    {
        hud.button(
            &crate::i18n::tr(key),
            button.rect,
            button.frame_index == 1,
            button.disabled,
            0.88,
        );
    }
    for (button, key) in [
        (&view.repair_button, "JIM:BattleHudRepair"),
        (&view.sell_button, "JIM:BattleHudSell"),
    ] {
        hud.button(
            &crate::i18n::tr(key),
            button.rect,
            button.active || button.frame_index == 1,
            button.frame_index == 2,
            0.90,
        );
    }

    for (tab, key) in view.tabs.iter().zip([
        "JIM:BattleHudBuildings",
        "JIM:BattleHudDefenses",
        "JIM:BattleHudInfantry",
        "JIM:BattleHudVehicles",
    ]) {
        hud.button(
            &crate::i18n::tr(key),
            tab.rect,
            tab.active || tab.frame_index >= 3,
            tab.disabled,
            0.89,
        );
    }
    for (button, icon) in [
        (&view.scroll_up_button, "↑"),
        (&view.scroll_down_button, "↓"),
    ] {
        hud.button(
            icon,
            button.rect,
            button.frame_index == 1,
            button.disabled,
            1.0,
        );
    }

    if let Some(observer) = &view.observer {
        let grid = area(
            view.panel_rect.x + layout.margin,
            view.layout.cameo_grid_top,
            inner,
            view.layout.cameo_grid_height(),
        );
        draw_observers(&mut hud, grid, observer);
    } else {
        draw_queue(&mut hud, view, spec, input, status, structure_badges);
    }
    hud.layers
}

fn draw_selection(hud: &mut Hud<'_>, rect: Rect, selection: Selection) {
    match selection {
        Selection::Empty => hud.label("JIM:BattleHudNoSelection", rect, 0.86, INK, false),
        Selection::Count(count) => {
            let label =
                crate::i18n::tr("JIM:BattleHudSelected").replace("{count}", &count.to_string());
            hud.text(&label, rect, 0.86, INK, false);
        }
        Selection::Unit { name, health: None } => hud.text(&name, rect, 0.86, INK, false),
        Selection::Unit {
            name,
            health: Some(health),
        } => {
            hud.text(
                &name,
                Rect {
                    h: rect.h - 3.0,
                    ..rect
                },
                0.86,
                INK,
                false,
            );
            let track = area(rect.x, rect.y + rect.h - 2.0, rect.w, 2.0);
            let tint = if health > 0.4 {
                hud.atlas.accent
            } else {
                HOSTILE
            };
            hud.solid(track, OVERLAY, [0.14, 0.22, 0.22], 0.85);
            hud.solid(
                Rect {
                    w: track.w * health,
                    ..track
                },
                OVERLAY - 0.000002,
                tint,
                1.0,
            );
        }
    }
}

fn draw_resources(hud: &mut Hud<'_>, rect: Rect, view: &SidebarView, expanded: bool) {
    hud.plate(HudArtSlot::Utility, rect, PLATE);
    let [credits, power] = halves(padded(rect, 5.0, 1.0), 6.0);
    let power_color = if view.low_power {
        WARNING
    } else {
        hud.atlas.accent
    };
    if !expanded {
        let (key, amount) = if view.observer.is_some() {
            let seconds = view.credits.max(0);
            (
                "JIM:BattleHudTime",
                format!("{:02}:{:02}", seconds / 60, seconds % 60),
            )
        } else {
            ("JIM:BattleHudCredits", view.credits.to_string())
        };
        let credits_label = format!("{} {amount}", crate::i18n::tr(key));
        hud.text(&credits_label, credits, 0.91, INK, false);
        if view.observer.is_none() {
            let power_label = format!(
                "{} {}/{}",
                crate::i18n::tr("JIM:BattleHudPower"),
                view.power_drained,
                view.power_produced,
            );
            hud.text(&power_label, power, 0.91, power_color, false);
        }
        return;
    }
    let name_h = rect.h * 0.39;
    let value_h = rect.h * 0.47;
    let name = |part: Rect| area(part.x, rect.y + 2.0, part.w, name_h);
    let value = |part: Rect| area(part.x, rect.y + 2.0 + name_h, part.w, value_h);
    if view.observer.is_some() {
        hud.label("JIM:BattleHudTime", name(credits), 0.78, MUTED, false);
        let seconds = view.credits.max(0);
        hud.text(
            &format!("{:02}:{:02}", seconds / 60, seconds % 60),
            value(credits),
            1.0,
            INK,
            false,
        );
    } else {
        hud.label("JIM:BattleHudCredits", name(credits), 0.78, MUTED, false);
        hud.text(&view.credits.to_string(), value(credits), 1.02, INK, false);
        hud.label("JIM:BattleHudPower", name(power), 0.78, MUTED, false);
        let color = power_color;
        let ratio = power_fraction(view.power_produced, view.power_drained);
        hud.text(
            &format!("{}/{}", view.power_produced, view.power_drained),
            value(power),
            0.91,
            color,
            false,
        );
        let track = area(power.x, rect.y + rect.h - 4.0, power.w, 2.0);
        hud.solid(track, OVERLAY, [0.16, 0.23, 0.25], 0.9);
        hud.solid(
            Rect {
                w: track.w * ratio,
                ..track
            },
            OVERLAY - 0.000002,
            color,
            1.0,
        );
    }
}

fn power_fraction(produced: i32, drained: i32) -> f32 {
    if drained <= 0 {
        return if produced > 0 { 1.0 } else { 0.0 };
    }
    (produced as f32 / drained as f32).clamp(0.0, 1.0)
}

fn draw_queue(
    hud: &mut Hud<'_>,
    view: &SidebarView,
    spec: SidebarChromeLayoutSpec,
    input: &MatchInputState,
    status: CameoStatusLabels<'_>,
    structure_badges: bool,
) {
    for &slot in &view.flash_empty_slots {
        let pulse = area(slot.x + 4.0, slot.y + slot.h - 4.0, slot.w - 8.0, 1.0);
        hud.solid(pulse, OVERLAY, hud.atlas.accent, 0.31);
    }
    for item in &view.items {
        let rect = item.cameo_rect();
        let queued = item.queued_count > 0
            || item.is_building_this_type
            || item.is_on_hold
            || item.is_ready
            || item.progress > 0.0;
        let art = if queued {
            HudArtSlot::Queued
        } else {
            HudArtSlot::Utility
        };
        hud.plate(art, rect, PLATE);
        let tone = if item.is_on_hold {
            WARNING
        } else {
            hud.atlas.accent
        };
        if !item.enabled || item.flash_darkened {
            hud.solid(
                rect,
                OVERLAY,
                [0.017, 0.026, 0.030],
                if item.enabled { 0.28 } else { 0.65 },
            );
        }
        let progress = if item.is_ready {
            1.0
        } else {
            item.progress.clamp(0.0, 1.0)
        };
        if item.is_ready || item.is_on_hold || progress > 0.0 {
            let bar = area(rect.x + 2.0, rect.y + rect.h - 4.0, rect.w - 4.0, 2.0);
            hud.solid(bar, OVERLAY - 0.000002, [0.09, 0.17, 0.18], 0.95);
            hud.solid(
                Rect {
                    w: bar.w * progress,
                    ..bar
                },
                OVERLAY - 0.000004,
                tone,
                1.0,
            );
        }
        if !item.has_cameo_art {
            hud.text(&item.display_name, inset(rect, 5.0), 0.91, INK, true);
        }
        let badge_width = 24.0f32.min(rect.w * 0.42);
        let badge = queue_badge_text(input, item, shows_queue_badge(item, structure_badges));
        if let Some(count) = &badge {
            let bounds = area(
                rect.x + rect.w - badge_width - 2.0,
                rect.y + 2.0,
                badge_width,
                15.0,
            );
            hud.solid(bounds, OVERLAY - 0.000006, [0.014, 0.035, 0.04], 0.94);
            hud.text(count, bounds, 0.91, INK, true);
        }
        if let Some(label) = cameo_status_text(item, status) {
            let width = rect.w
                - 4.0
                - if badge.is_some() {
                    badge_width + 2.0
                } else {
                    0.0
                };
            let bounds = area(rect.x + 2.0, rect.y + 2.0, width, 15.0);
            hud.solid(bounds, OVERLAY - 0.000006, [0.014, 0.035, 0.04], 0.94);
            hud.text(label, inset(bounds, 2.0), 0.88, tone, true);
        }
    }
    if view.items.is_empty() && view.layout.side2_tile_count >= 1 {
        let [x, y] = view.layout.grid_origin(&spec);
        let width = spec.cameo_column_pitch * (spec.columns() - 1) as f32 + spec.cameo_width;
        let notice = area(x, y, width, spec.cameo_height.min(34.0));
        hud.plate(HudArtSlot::Utility, notice, PLATE);
        hud.label(
            "JIM:BattleHudNoProduction",
            inset(notice, 3.0),
            0.94,
            MUTED,
            true,
        );
    }
}

fn draw_observers(hud: &mut Hud<'_>, grid: Rect, observer: &[crate::ui::sidebar::ObserverEntry]) {
    let mut y = grid.y;
    for row in observer {
        let height = 19.0 + row.lines.len().min(4) as f32 * 12.0;
        if y + height > grid.y + grid.h {
            break;
        }
        hud.plate(HudArtSlot::Utility, area(grid.x, y, grid.w, height), PLATE);
        hud.text(
            &row.name,
            area(grid.x + 6.0, y, grid.w - 12.0, 19.0),
            0.9,
            row.rgb.map(|channel| f32::from(channel) / 255.0),
            false,
        );
        for (index, line) in row.lines.iter().take(4).enumerate() {
            let offset = 19.0 + index as f32 * 12.0;
            hud.text(
                line,
                area(grid.x + 6.0, y + offset, grid.w - 12.0, 12.0),
                0.81,
                MUTED,
                false,
            );
        }
        y += height + 3.0;
    }
}

pub(super) fn draw_command_bar(
    atlas: &BattleHudAtlas,
    font: &BitFont,
    camera: [f32; 2],
    layout: CommandBarLayout,
    slots: &[Option<usize>],
    gadgets: &crate::ui::sidebar::gadget_flash::SidebarGadgetState,
) -> Layers {
    let mut hud = Hud::new(atlas, font, camera);
    hud.plate(HudArtSlot::Panel, layout.bounds, BASE);
    let thumb = if layout.page_count > 1 {
        format!("{}/{}", layout.page + 1, layout.page_count)
    } else {
        if gadgets.command_bar_closed {
            "›"
        } else {
            "‹"
        }
        .to_owned()
    };
    hud.button(
        &thumb,
        inset(layout.left_cap, 2.0),
        gadgets.command_thumb_pressed,
        false,
        1.25,
    );
    let names = [
        "1",
        "2",
        "3",
        "JIM:BattleHudType",
        "JIM:BattleHudDeploy",
        "JIM:BattleHudAttack",
        "JIM:BattleHudGuard",
        "JIM:BattleHudBeacon",
        "JIM:BattleHudStop",
        "JIM:BattleHudPlan",
        "JIM:BattleHudCheer",
    ];
    for (slot, command) in slots.iter().enumerate() {
        let Some((rect, command)) = layout.slot(slot).zip(*command) else {
            continue;
        };
        let Some(key) = names.get(command) else {
            continue;
        };
        let label = if command < 3 {
            (*key).to_owned()
        } else {
            crate::i18n::tr(key)
        };
        hud.button(
            &label,
            inset(rect, 2.0),
            gadgets.command_pressed[command],
            false,
            0.96,
        );
    }
    hud.layers
}

pub(super) fn selection(
    frontend: &FrontendState,
    match_state: &MatchState,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> Selection {
    let selected = crate::app::input::dispatch::selected_in_order(frontend, match_state);
    let [id] = selected.as_slice() else {
        return if selected.is_empty() {
            Selection::Empty
        } else {
            Selection::Count(selected.len())
        };
    };
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return Selection::Count(1);
    };
    let sim = &runtime.simulation;
    let Some(entity) = sim.entities().get(*id) else {
        return Selection::Count(1);
    };
    let type_name = sim.interner().resolve(entity.type_ref());
    let object = runtime.resources.rules.object(type_name);
    let name = crate::assets::csf_file::type_ui_name(
        object.and_then(|object| object.ui_name.as_deref()),
        csf,
    );
    let health = object
        .filter(|object| object.strength > 0)
        .map(|object| (entity.health.current() as f32 / object.strength as f32).clamp(0.0, 1.0));
    Selection::Unit {
        name: if name.is_empty() {
            type_name.to_owned()
        } else {
            name
        },
        health,
    }
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn inset(rect: Rect, amount: f32) -> Rect {
    padded(rect, amount, amount)
}

fn padded(rect: Rect, horizontal: f32, vertical: f32) -> Rect {
    area(
        rect.x + horizontal,
        rect.y + vertical,
        (rect.w - horizontal * 2.0).max(0.0),
        (rect.h - vertical * 2.0).max(0.0),
    )
}

fn halves(rect: Rect, gap: f32) -> [Rect; 2] {
    let width = ((rect.w - gap) * 0.5).max(0.0);
    [
        Rect { w: width, ..rect },
        Rect {
            x: rect.x + width + gap,
            w: width,
            ..rect
        },
    ]
}
