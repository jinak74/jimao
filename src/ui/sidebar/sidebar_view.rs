use crate::sim::intern::InternedId;
use crate::sim::production::{
    BuildOption, CameoDrawState, PRODUCTION_STEPS, ProductionCategory, QueueItemView,
    ReadyBuildingView,
};
use crate::sim::superweapon::SuperWeaponView;
use crate::util::lookup_hash::LookupMap;

use super::cameo_order::{CameoId, CameoRequestState, CameoStrips};
use super::gadget_flash::SidebarGadgetState;

#[derive(Debug, Clone, Copy)]
pub(crate) struct CameoFactoryStatus {
    pub(crate) type_id: InternedId,
    pub(crate) progress: u16,
    pub(crate) is_ready: bool,
    pub(crate) is_building: bool,
    pub(crate) is_on_hold: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ObjectCameoDrawInputs {

    pub(crate) linked: bool,

    pub(crate) request: Option<CameoRequestState>,

    pub(crate) draw: CameoDrawState,

    pub(crate) strip_blocks: bool,

    pub(crate) status: Option<CameoFactoryStatus>,

    pub(crate) armed: bool,

    pub(crate) primary_holds_type: bool,
}

pub(crate) fn draw_object_cameo(item: &mut SidebarItem, inputs: &ObjectCameoDrawInputs) {

    item.enabled = inputs.linked
        || inputs.request == Some(CameoRequestState::Started)
        || (inputs.request.is_none() && inputs.draw.enabled && !inputs.strip_blocks);
    item.at_build_limit = inputs.draw.at_build_limit;

    let status = inputs.status.as_ref();
    item.progress = status
        .map_or(0.0, |status| {
            f32::from(status.progress) / f32::from(PRODUCTION_STEPS)
        })
        .clamp(0.0, 1.0);
    item.is_ready = status.is_some_and(|status| status.is_ready);
    item.is_building_this_type = status.is_some_and(|status| status.is_building);
    item.is_held_this_type = inputs.primary_holds_type;
    item.is_on_hold = status.is_some_and(|status| status.is_on_hold);
    item.is_armed = item.is_ready && inputs.armed;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArmedSidebarEntry {

    BuildingPlacement(String),

    SuperWeapon(String),
}

impl ArmedSidebarEntry {
    pub fn as_building_placement(&self) -> Option<&str> {
        match self {
            Self::BuildingPlacement(section) => Some(section.as_str()),
            _ => None,
        }
    }

    pub fn as_super_weapon(&self) -> Option<&str> {
        match self {
            Self::SuperWeapon(section) => Some(section.as_str()),
            _ => None,
        }
    }
}
use super::{
    Rect, SidebarAction, SidebarChromeLayoutSpec, SidebarFrame, SidebarItem, SidebarPart,
    SidebarScrollButton, SidebarTab, SidebarTabButton, SidebarToggleButton, SidebarView,
    compute_layout_with_spec,
};

#[cfg(test)]
pub(crate) fn build_sidebar_view(
    screen_w: f32,
    screen_h: f32,
    active_tab: SidebarTab,
    credits: i32,
    power_produced: i32,
    power_drained: i32,
    tab_button_size: Option<[f32; 2]>,
    queue_items: &[QueueItemView],
    build_options: &[BuildOption],
    ready_buildings: &[ReadyBuildingView],
    armed: Option<&ArmedSidebarEntry>,
    scroll_rows: usize,
    interner: Option<&crate::sim::intern::StringInterner>,
    gadget_state: &SidebarGadgetState,
    repair_button_size: Option<[f32; 2]>,
    sell_button_size: Option<[f32; 2]>,
) -> SidebarView {

    let mut cameos = CameoStrips::layout_fixture(build_options, ready_buildings, &[]);
    cameos.set_scroll_row(active_tab, scroll_rows);
    build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        SidebarFrame::native(screen_w as u32, screen_h as u32),
        active_tab,
        credits,
        power_produced,
        power_drained,
        tab_button_size,
        queue_items,
        build_options,
        ready_buildings,
        armed,
        interner,
        &[],
        gadget_state,
        repair_button_size,
        sell_button_size,
        None,
        None,
        [None; 2],
        &cameos,
    )
}

pub(crate) fn build_sidebar_view_with_spec(
    layout_spec: SidebarChromeLayoutSpec,
    frame: SidebarFrame,
    active_tab: SidebarTab,
    credits: i32,
    power_produced: i32,
    power_drained: i32,
    tab_button_size: Option<[f32; 2]>,
    queue_items: &[QueueItemView],
    build_options: &[BuildOption],
    ready_buildings: &[ReadyBuildingView],
    armed: Option<&ArmedSidebarEntry>,
    interner: Option<&crate::sim::intern::StringInterner>,
    sw_views: &[SuperWeaponView],
    gadget_state: &SidebarGadgetState,
    repair_button_size: Option<[f32; 2]>,
    sell_button_size: Option<[f32; 2]>,
    scroll_down_button_size: Option<[f32; 2]>,
    scroll_up_button_size: Option<[f32; 2]>,
    top_button_sizes: [Option<[f32; 2]>; 2],
    cameo_order: &CameoStrips,
) -> SidebarView {

    let all_entries = strip_entries(
        active_tab,
        queue_items,
        build_options,
        ready_buildings,
        armed,
        interner,
        sw_views,
        cameo_order,
    );
    let scroll_rows = cameo_order.scroll_row(active_tab);
    let total_items = all_entries.len();
    let columns = layout_spec.columns();
    let total_rows = total_items.div_ceil(columns);

    let layout = compute_layout_with_spec(layout_spec, frame);
    let (side_width, side_height) = frame.surface_size();
    let panel_rect = Rect {
        x: layout.sidebar_x,
        y: 0.0,
        w: side_width as f32,
        h: side_height as f32,
    };
    let low_power = power_produced < power_drained;

    let shows = |part| layout_spec.shows(part);
    let rect = |part: SidebarPart, size: Option<[f32; 2]>, shown: bool| {
        let [x, y] = layout.origin(&layout_spec, part);
        let [w, h] = size.unwrap_or([0.0, 0.0]);
        Rect { x, y, w, h }.shown(shown)
    };
    let tabs: Vec<SidebarTabButton> = SidebarTab::all()
        .into_iter()
        .zip(SidebarPart::TABS)
        .enumerate()
        .map(|(idx, (tab, part))| SidebarTabButton {
            tab,
            rect: rect(part, tab_button_size, shows(SidebarPart::Tabs)),
            active: tab == active_tab,
            disabled: gadget_state.tab_disabled[idx],
            frame_index: gadget_state.tab_frame(idx, tab == active_tab),
        })
        .collect();

    let [repair_button, sell_button] = [
        (
            SidebarPart::Repair,
            repair_button_size,
            SidebarAction::ToggleRepairMode,
            gadget_state.repair_mode_on,
            gadget_state.repair_frame(),
        ),
        (
            SidebarPart::Sell,
            sell_button_size,
            SidebarAction::ToggleSellMode,
            gadget_state.sell_mode_on,
            gadget_state.sell_frame(),
        ),
    ]
    .map(
        |(part, size, action, active, frame_index)| SidebarToggleButton {
            rect: rect(part, size, shows(part)),
            action,
            active,
            frame_index,
        },
    );

    let top_buttons = std::array::from_fn(|i| {
        let part = [SidebarPart::Diplomacy, SidebarPart::Options][i];
        SidebarScrollButton {
            rect: rect(part, top_button_sizes[i], shows(part)),
            disabled: false,
            frame_index: gadget_state.top_button_frame(i),
        }
    });

    let scroll_disabled = total_items <= layout.side2_tile_count * columns;
    let [scroll_down_button, scroll_up_button] = [
        (
            SidebarPart::ScrollDown,
            scroll_down_button_size,
            gadget_state.scroll_down_frame(scroll_disabled),
        ),
        (
            SidebarPart::ScrollUp,
            scroll_up_button_size,
            gadget_state.scroll_up_frame(scroll_disabled),
        ),
    ]
    .map(|(part, size, frame_index)| SidebarScrollButton {
        rect: rect(part, size, shows(SidebarPart::Cameos)),
        disabled: scroll_disabled,
        frame_index,
    });

    let grid_origin = layout.grid_origin(&layout_spec);
    let visible_rows = layout.side2_tile_count;
    let max_scroll_rows = total_rows.saturating_sub(visible_rows);
    let scroll_rows = scroll_rows.min(max_scroll_rows);

    let visible_items = scroll_rows * columns;

    let max_visible = if shows(SidebarPart::Cameos) {
        visible_rows * columns
    } else {
        0
    };
    let items = grid_items(
        all_entries
            .into_iter()
            .skip(visible_items)
            .take(max_visible),
        grid_origin,
        columns,
        layout_spec,
        cameo_order,
    );

    let records = cameo_order.items(active_tab).len();
    let flash_empty_slots = (visible_items..visible_items + max_visible)
        .filter(|&slot| slot >= records && cameo_order.empty_slot_flash_darkened(active_tab, slot))
        .map(|slot| grid_slot_rect(grid_origin, slot - visible_items, columns, layout_spec))
        .collect();

    SidebarView {
        panel_rect,
        layout,
        credits,
        observer: None,
        power_produced,
        power_drained,
        low_power,
        scroll_rows,
        max_scroll_rows,
        tabs,
        items,
        flash_empty_slots,
        added_grids: Vec::new(),
        repair_button,
        sell_button,
        top_buttons,
        scroll_down_button,
        scroll_up_button,
    }
}

fn strip_entries<'a>(
    tab: SidebarTab,
    queue_items: &[QueueItemView],
    build_options: &[BuildOption],
    ready_buildings: &[ReadyBuildingView],
    armed: Option<&ArmedSidebarEntry>,
    interner: Option<&crate::sim::intern::StringInterner>,
    sw_views: &[SuperWeaponView],
    cameo_order: &'a CameoStrips,
) -> Vec<(BuildEntry, &'a str)> {
    let mut entries: LookupMap<_, _> = collect_build_entries(
        tab.category(),
        queue_items,
        build_options,
        ready_buildings,
        armed,
        interner,
        sw_views,
    )
    .into_iter()
    .map(|entry| (entry.identity, entry))
    .collect();

    cameo_order
        .items(tab)
        .iter()
        .filter_map(|cameo| Some((entries.remove(&cameo.id)?, cameo.key.name())))
        .collect()
}

#[cfg_attr(
    not(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    )),
    expect(dead_code, reason = "only the touch HUD lists whole strips")
)]
pub(crate) fn strip_items(
    tab: SidebarTab,
    queue_items: &[QueueItemView],
    build_options: &[BuildOption],
    ready_buildings: &[ReadyBuildingView],
    armed: Option<&ArmedSidebarEntry>,
    interner: Option<&crate::sim::intern::StringInterner>,
    sw_views: &[SuperWeaponView],
    cameo_order: &CameoStrips,
) -> Vec<SidebarItem> {
    let entries = strip_entries(
        tab,
        queue_items,
        build_options,
        ready_buildings,
        armed,
        interner,
        sw_views,
        cameo_order,
    );
    grid_items(
        entries.into_iter(),
        [0.0, 0.0],
        1,
        SidebarChromeLayoutSpec::stock(),
        cameo_order,
    )
}

pub(crate) fn append_added_grids(
    view: &mut SidebarView,
    layout_spec: SidebarChromeLayoutSpec,
    grids: &[super::AddedGrid],
    queue_items: &[QueueItemView],
    build_options: &[BuildOption],
    ready_buildings: &[ReadyBuildingView],
    armed: Option<&ArmedSidebarEntry>,
    interner: Option<&crate::sim::intern::StringInterner>,
    sw_views: &[SuperWeaponView],
    cameo_order: &CameoStrips,
) {
    for grid in grids {
        let (columns, rows) = (grid.columns.max(1), grid.rows);
        let entries = strip_entries(
            grid.tab,
            queue_items,
            build_options,
            ready_buildings,
            armed,
            interner,
            sw_views,
            cameo_order,
        );
        let max_scroll_rows = entries.len().div_ceil(columns).saturating_sub(rows);
        let scroll_rows = grid.scroll_rows.min(max_scroll_rows);
        let items = grid_items(
            entries
                .into_iter()
                .skip(scroll_rows * columns)
                .take(rows * columns),
            grid.origin,
            columns,
            layout_spec,
            cameo_order,
        );
        let [w, h] = layout_spec.grid_size(columns, rows);
        view.added_grids.push(super::AddedGridView {
            part: grid.part,
            first: view.items.len(),
            len: items.len(),
            rect: Rect {
                x: grid.origin[0].round(),
                y: grid.origin[1].round(),
                w,
                h,
            },
            scroll_rows,
            max_scroll_rows,
        });
        view.items.extend(items);
    }
}

pub(crate) fn apply_observer_strip(
    view: &mut SidebarView,
    layout_spec: SidebarChromeLayoutSpec,
    houses: Vec<super::ObserverEntry>,
    top: usize,
    gadget_state: &SidebarGadgetState,
) {
    let rows = view.layout.side2_tile_count;
    let max_top = houses.len().saturating_sub(rows / 2);
    let top = top.min(max_top);
    let shown = if layout_spec.shows(SidebarPart::Cameos) {
        rows / 2
    } else {
        0
    };
    let origin = view.layout.grid_origin(&layout_spec);
    let disabled = houses.len() * 2 <= rows;
    view.observer = Some(
        houses
            .into_iter()
            .skip(top)
            .take(shown)
            .enumerate()
            .map(|(index, house)| super::ObserverEntry {
                origin: [
                    origin[0].round(),
                    (origin[1] + index as f32 * 2.0 * layout_spec.cameo_row_height).round(),
                ],
                ..house
            })
            .collect(),
    );

    view.flash_empty_slots.clear();
    view.scroll_rows = top;
    view.max_scroll_rows = max_top;
    view.scroll_down_button.disabled = disabled;
    view.scroll_down_button.frame_index = gadget_state.scroll_down_frame(disabled);
    view.scroll_up_button.disabled = disabled;
    view.scroll_up_button.frame_index = gadget_state.scroll_up_frame(disabled);
}

fn grid_items<'a>(
    entries: impl Iterator<Item = (BuildEntry, &'a str)>,
    origin: [f32; 2],
    columns: usize,
    layout_spec: SidebarChromeLayoutSpec,
    cameo_order: &CameoStrips,
) -> Vec<SidebarItem> {
    entries
        .enumerate()
        .map(|(idx, (entry, display_name))| {
            SidebarItem {
                rect: grid_slot_rect(origin, idx, columns, layout_spec),
                type_id: entry.type_id,
                display_name: display_name.to_owned(),
                cost: entry.cost,
                has_cameo_art: false,
                alt_cameo: false,
                flash_darkened: cameo_order.flash_darkened(entry.identity),
                queue_category: entry.queue_category,
                enabled: entry.enabled,
                at_build_limit: entry.at_build_limit,
                progress: entry.progress,
                queued_count: entry.queued_count,
                is_building_this_type: entry.is_building_this_type,

                is_held_this_type: false,
                is_ready: entry.is_ready,
                is_on_hold: entry.is_on_hold,
                is_armed: entry.is_armed,
                is_superweapon: entry.is_superweapon,
                super_weapon_section: entry.super_weapon_section,
                super_weapon_display: entry.super_weapon_display,
            }
        })
        .collect()
}

fn grid_slot_rect(
    origin: [f32; 2],
    idx: usize,
    columns: usize,
    layout_spec: SidebarChromeLayoutSpec,
) -> Rect {
    let row = idx / columns;
    let col = idx % columns;
    Rect {
        x: (origin[0] + col as f32 * layout_spec.cameo_column_pitch).round(),
        y: (origin[1] + row as f32 * layout_spec.cameo_row_height).round(),
        w: layout_spec.cameo_width.round(),
        h: layout_spec.cameo_height.round(),
    }
}

fn category_is_on_tab(
    selected_category: ProductionCategory,
    actual_category: ProductionCategory,
) -> bool {
    SidebarTab::for_category(actual_category) == SidebarTab::for_category(selected_category)
}

struct BuildEntry {
    identity: CameoId,
    type_id: String,
    cost: Option<i32>,

    queue_category: ProductionCategory,
    enabled: bool,
    at_build_limit: bool,
    progress: f32,
    queued_count: usize,

    is_building_this_type: bool,
    is_ready: bool,

    is_on_hold: bool,
    is_armed: bool,
    is_superweapon: bool,
    super_weapon_section: Option<String>,
    super_weapon_display: Option<crate::sim::superweapon::SuperWeaponDisplay>,
}

fn collect_build_entries(
    category: ProductionCategory,
    queue_items: &[QueueItemView],
    build_options: &[BuildOption],
    ready_buildings: &[ReadyBuildingView],
    armed: Option<&ArmedSidebarEntry>,
    interner: Option<&crate::sim::intern::StringInterner>,
    sw_views: &[SuperWeaponView],
) -> Vec<BuildEntry> {

    let armed_sw_section: Option<&str> = armed.and_then(ArmedSidebarEntry::as_super_weapon);
    let resolve = |id: InternedId| -> String {
        interner.map_or_else(|| format!("#{}", id.index()), |i| i.resolve(id).to_string())
    };

    let mut sw_entries: Vec<BuildEntry> = Vec::new();
    if category == ProductionCategory::Defense {
        for sw in sw_views {
            if !sw.ares_show_cameo {
                continue;
            }

            let type_id = interner.map_or_else(
                || sw.display_name.clone(),
                |interner| interner.resolve(sw.type_id).to_owned(),
            );
            sw_entries.push(BuildEntry {
                identity: CameoId::SuperWeapon(sw.type_id),
                type_id,
                cost: None,
                queue_category: ProductionCategory::Defense,
                enabled: sw.sidebar_enabled(),
                at_build_limit: false,
                progress: sw.progress,

                queued_count: sw.ready_shots,
                is_building_this_type: !sw.is_ready && sw.is_online && sw.progress > 0.0,
                is_ready: sw.is_ready,
                is_on_hold: !sw.is_online,
                is_armed: armed_sw_section
                    .is_some_and(|s| s.eq_ignore_ascii_case(&sw.display_name)),
                is_superweapon: true,
                super_weapon_section: Some(sw.display_name.clone()),
                super_weapon_display: Some(sw.display),
            });
        }
    }

    let mut entries: Vec<BuildEntry> = build_options
        .iter()

        .filter(|opt| category_is_on_tab(category, opt.queue_category))
        .map(|opt| {

            let queued_count = queue_items
                .iter()
                .filter(|item| {
                    item.type_id == opt.type_id && item.queue_category == opt.queue_category
                })
                .count();
            BuildEntry {
                identity: CameoId::Object(opt.type_id),
                type_id: resolve(opt.type_id),
                cost: Some(opt.cost),
                queue_category: opt.queue_category,
                enabled: true,
                at_build_limit: false,
                progress: 0.0,
                queued_count,
                is_building_this_type: false,
                is_ready: false,
                is_on_hold: false,
                is_armed: false,
                is_superweapon: false,
                super_weapon_section: None,
                super_weapon_display: None,
            }
        })
        .collect();

    for r in ready_buildings
        .iter()
        .filter(|r| r.queue_category == category)
    {
        let r_type_str = resolve(r.type_id);
        let already_listed = entries
            .iter()
            .any(|e| e.type_id.eq_ignore_ascii_case(&r_type_str));
        if !already_listed {
            entries.push(BuildEntry {
                identity: CameoId::Object(r.type_id),
                type_id: r_type_str,
                cost: None,
                queue_category: r.queue_category,
                enabled: true,
                at_build_limit: false,
                progress: 0.0,
                queued_count: queue_items
                    .iter()
                    .filter(|item| {
                        item.type_id == r.type_id && item.queue_category == r.queue_category
                    })
                    .count(),
                is_building_this_type: false,
                is_ready: false,
                is_on_hold: false,
                is_armed: false,
                is_superweapon: false,
                super_weapon_section: None,
                super_weapon_display: None,
            });
        }
    }

    entries.extend(sw_entries);
    entries
}

#[cfg(all(test, tests_ui))]
mod tests {

    use crate::rules::object_type::ObjectCategory;
    use crate::sim::intern::StringInterner;
    use crate::sim::production::{BuildOption, BuildQueueState, ProductionCategory, QueueItemView};

    #[test]
    fn superweapon_money_affordability_darkens_cameo_without_erasing_readiness() {
        let mut interner = StringInterner::new();
        let id = interner.intern("Paid");
        for (online, affordable) in [(true, true), (true, false), (false, true), (false, false)] {
            let views = [crate::sim::superweapon::SuperWeaponView {
                type_id: id,
                use_ai_targeting: false,
                display_name: "Paid".to_owned(),
                progress: 1.0,
                is_ready: true,
                is_online: online,
                should_flash_tab: false,
                display: Default::default(),
                can_fire: online,
                can_afford: affordable,
                constraints_blocked: false,
                ares_refusal: None,
                ready_shots: 0,
                ares_show_cameo: true,
            }];
            let entries = super::collect_build_entries(
                ProductionCategory::Defense,
                &[],
                &[],
                &[],
                None,
                Some(&interner),
                &views,
            );
            assert_eq!(entries.len(), 1);

            assert_eq!(entries[0].enabled, !online || affordable);
            assert!(entries[0].is_ready, "cash does not erase the charged Super");
        }
    }

    fn unit_option(
        interner: &mut StringInterner,
        id: &str,
        category: ProductionCategory,
    ) -> BuildOption {
        BuildOption {
            type_id: interner.intern(id),
            cost: 900,
            object_category: ObjectCategory::Vehicle,
            queue_category: category,
            enabled: true,
            at_build_limit: false,
            reason: None,
        }
    }

    fn categorized_queue_item(
        interner: &mut StringInterner,
        id: &str,
        category: ProductionCategory,
        state: BuildQueueState,
        progress: u16,
    ) -> QueueItemView {
        QueueItemView {
            type_id: interner.intern(id),
            display_name: id.to_string(),
            queue_category: category,
            state,
            progress,
        }
    }

}
