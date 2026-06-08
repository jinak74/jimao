use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::production::{
    BuildOption, FactoryView, ProductionCategory, ProductionFactoryVisit, QueueItemView,
    ReadyBuildingView,
};
use crate::sim::superweapon::SuperWeaponView;
use crate::sim::world::{LifecycleOutput, Simulation};
use crate::ui::sidebar::cameo_order::{
    Cameo, CameoId, CameoKey, CameoRequestState, CameoStrips, pending_production_affordability,
    pending_production_prediction_rate, pending_production_smoothed_stage, strip_rejects_entry,
};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{ArmedSidebarEntry, SidebarChromeLayoutSpec, SidebarTab, SidebarView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CreditTick {
    pub(crate) counting_up: bool,
}

#[derive(Debug, Default)]
pub(crate) struct SidebarModel {
    displayed_credits: HashMap<String, i32>,

    cameos: Option<(InternedId, CameoStrips)>,

    cameo_columns: crate::ui::sidebar::cameo_order::StripColumns,

    pending_tab_initialization: bool,

    pending_cameo_recheck: Option<InternedId>,

    pending_cameo_additions: Vec<InternedId>,

    factory_links: HashMap<InternedId, CameoFactoryLink>,

    prediction_categories: HashSet<ProductionCategory>,

    ready_buildings: [Option<u64>; 2],

    #[cfg(feature = "phobos")]
    sw_sidebar_collapsed: bool,
}

#[derive(Debug, Default)]
pub(crate) struct SidebarProjectionState {
    pub(crate) model: SidebarModel,
    current_view: Option<SidebarView>,

    view_revision: u64,

    placement_revision: u64,

    placement_surface: Option<(crate::ui::sidebar::Rect, crate::ui::sidebar::SidebarTheme)>,

    kept_cameos: Option<KeptCameos>,

    view_basis: Option<ViewBasis>,
}

#[derive(Debug)]
pub(crate) struct SidebarViewInputs {
    pub(crate) spec: SidebarChromeLayoutSpec,

    pub(crate) frame: crate::ui::sidebar::SidebarFrame,
    pub(crate) tab: SidebarTab,
    pub(crate) credits: i32,

    pub(crate) sim: Arc<SidebarSimInputs>,

    pub(crate) button_sizes: [Option<[f32; 2]>; 7],
    pub(crate) armed: Option<ArmedSidebarEntry>,

    pub(crate) supers: Vec<SuperWeaponView>,
    pub(crate) gadgets: SidebarGadgetState,

    pub(crate) grids: Vec<crate::ui::sidebar::AddedGrid>,
}

impl PartialEq for SidebarViewInputs {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sim, &other.sim)
            && self.spec == other.spec
            && self.frame == other.frame
            && self.tab == other.tab
            && self.credits == other.credits
            && self.button_sizes == other.button_sizes
            && self.armed == other.armed
            && self.supers == other.supers
            && self.gadgets == other.gadgets
            && self.grids == other.grids
    }
}

#[derive(Debug)]
struct ViewBasis {
    inputs: SidebarViewInputs,
    cameos: Option<(InternedId, CameoStrips)>,
    factory_links: HashMap<InternedId, CameoFactoryLink>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct SidebarSimInputs {
    pub(crate) build_options: Vec<BuildOption>,
    pub(crate) queue_items: Vec<QueueItemView>,
    pub(crate) ready_buildings: Vec<ReadyBuildingView>,
    pub(crate) credits: i32,
    pub(crate) power_produced: i32,
    pub(crate) power_drained: i32,
    pub(crate) sw_views: Vec<SuperWeaponView>,

    pub(crate) observers: Option<Vec<crate::app::presentation::observer_strip::ObserverHouse>>,
}

impl SidebarSimInputs {
    pub(crate) fn derive(
        sim: &Simulation,
        rules: &RuleSet,
        owner: &str,
        types: &SidebarTypes,
    ) -> Self {
        use crate::sim::production;
        let (power_produced, power_drained) =
            production::power_balance_for_owner(sim, rules, owner);
        Self {
            build_options: production::build_options_for_types(sim, rules, owner, types.iter()),
            queue_items: production::queue_view_for_owner(sim, rules, owner),
            ready_buildings: production::ready_buildings_for_owner(
                sim.interner(),
                sim.production(),
                rules,
                owner,
            ),
            credits: crate::app::presentation::sidebar_render::counter_credits(sim, owner),
            power_produced,
            power_drained,
            sw_views: crate::sim::superweapon::superweapon_views_for_owner(
                sim,
                rules,
                &sim.interner().get(owner).unwrap_or_default(),
            ),
            observers: sim.interner().get(owner).and_then(|owner| {
                crate::app::presentation::observer_strip::observer_houses(sim, owner)
            }),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SidebarTypes(Arc<[InternedId]>);

impl SidebarTypes {
    pub(crate) fn of(types: impl IntoIterator<Item = InternedId>) -> Self {
        let mut types: Vec<_> = types.into_iter().collect();
        types.sort_unstable();
        types.dedup();
        Self(types.into())
    }

    #[cfg(test)]
    pub(crate) fn every_rules_type(sim: &Simulation, rules: &RuleSet) -> Self {
        Self::of(
            [
                &rules.building_ids,
                &rules.infantry_ids,
                &rules.vehicle_ids,
                &rules.aircraft_ids,
            ]
            .into_iter()
            .flatten()
            .filter_map(|id| sim.interner().get(id)),
        )
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = InternedId> + '_ {
        self.0.iter().copied()
    }

    pub(crate) fn covers(&self, other: &Self) -> bool {
        other.0.iter().all(|id| self.0.binary_search(id).is_ok())
    }

    pub(crate) fn union(&self, other: &Self) -> Self {
        Self::of(self.iter().chain(other.iter()))
    }
}

#[derive(Debug)]
struct KeptCameos {
    inputs: Arc<SidebarSimInputs>,
    owner: InternedId,
    supers: Vec<SuperWeaponView>,
    cameos: Arc<Vec<Cameo>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CameoFactoryLink {
    owner: InternedId,
    category: ProductionCategory,
    construction_order: u64,
}

pub(crate) struct PreparedSidebarOrder {
    owner: InternedId,
    strips: CameoStrips,
    factory_links: HashMap<InternedId, CameoFactoryLink>,
    prediction_categories: HashSet<ProductionCategory>,
    active_tab: SidebarTab,
    #[cfg(feature = "phobos")]
    pub(crate) sw_sidebar_expanded: bool,
}

pub(crate) fn loaded_active_tab(order: Option<&PreparedSidebarOrder>) -> SidebarTab {
    order.map_or_else(SidebarTab::default_active_tab, |order| order.active_tab)
}

impl SidebarProjectionState {

    pub(crate) fn cameo_candidates(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        csf: Option<&crate::assets::csf_file::CsfFile>,
        owner: InternedId,
        inputs: &Arc<SidebarSimInputs>,
        supers: &[SuperWeaponView],
        reuse: bool,
    ) -> Arc<Vec<Cameo>> {
        let derive = || cameo_candidates(sim, rules, csf, owner, &inputs.build_options, supers);
        if reuse
            && let Some(kept) = &self.kept_cameos
            && Arc::ptr_eq(&kept.inputs, inputs)
            && kept.owner == owner
            && kept.supers.as_slice() == supers
        {
            if crate::sim::live_read_check_enabled() {
                assert_eq!(
                    *kept.cameos,
                    derive(),
                    "sidebar cameos changed within world revision {}",
                    sim.revision()
                );
            }
            return Arc::clone(&kept.cameos);
        }
        let cameos = Arc::new(derive());
        self.kept_cameos = Some(KeptCameos {
            inputs: Arc::clone(inputs),
            owner,
            supers: supers.to_vec(),
            cameos: Arc::clone(&cameos),
        });
        cameos
    }

    pub(crate) fn view(&self) -> Option<&SidebarView> {
        self.current_view.as_ref()
    }

    pub(crate) fn view_revision(&self) -> u64 {
        self.view_revision
    }

    pub(crate) fn placement_revision(&self) -> u64 {
        self.placement_revision
    }

    pub(crate) fn view_at(&self, revision: u64) -> Option<&SidebarView> {
        self.view().filter(|_| self.view_revision == revision)
    }

    pub(crate) fn view_holds_for(&self, inputs: &SidebarViewInputs) -> bool {
        self.view_basis.as_ref().is_some_and(|basis| {
            basis.inputs == *inputs
                && basis.cameos == self.model.cameos
                && basis.factory_links == self.model.factory_links
        })
    }

    pub(crate) fn replace_built_view(&mut self, view: SidebarView, inputs: SidebarViewInputs) {
        let surface = (view.layout.minimap_rect(&inputs.spec), inputs.spec.theme);
        if self.placement_surface != Some(surface) {
            self.placement_surface = Some(surface);
            self.placement_revision = self.placement_revision.wrapping_add(1);
        }
        self.replace_view(Some(view));
        self.view_basis = Some(ViewBasis {
            inputs,
            cameos: self.model.cameos.clone(),
            factory_links: self.model.factory_links.clone(),
        });
    }

    pub(crate) fn replace_view(&mut self, view: Option<SidebarView>) {
        self.view_basis = None;
        if self.current_view != view {
            self.view_revision = self.view_revision.wrapping_add(1);
            if self
                .current_view
                .as_ref()
                .zip(view.as_ref())
                .is_none_or(|(old, new)| !same_hit_regions(old, new))
            {
                self.placement_revision = self.placement_revision.wrapping_add(1);
            }
        }
        self.current_view = view;
    }

    pub(crate) fn refresh_cameo_draw_state(
        &mut self,
        sim: &crate::sim::world::Simulation,
        frame: &crate::app::presentation::frame::PresentationFrame,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        armed_building: Option<InternedId>,
    ) {
        let Some(mut view) = self.current_view.take() else {
            return;
        };
        self.view_basis = None;
        self.model
            .apply_cameo_draw_state(&mut view, sim, frame, rules, owner, armed_building);
        self.current_view = Some(view);

        self.view_revision = self.view_revision.wrapping_add(1);
    }

    pub(crate) fn clear(&mut self) {
        self.replace_view(None);
        self.model.reset_cameo_seed();
    }
}

fn same_hit_regions(a: &SidebarView, b: &SidebarView) -> bool {
    let scroll = |button: &crate::ui::sidebar::SidebarScrollButton| (button.rect, button.disabled);
    let tab = |button: &crate::ui::sidebar::SidebarTabButton| (button.rect, button.disabled);
    let cameo = |item: &crate::ui::sidebar::SidebarItem| item.rect;
    a.repair_button.rect == b.repair_button.rect
        && a.sell_button.rect == b.sell_button.rect
        && scroll(&a.scroll_up_button) == scroll(&b.scroll_up_button)
        && scroll(&a.scroll_down_button) == scroll(&b.scroll_down_button)
        && a.top_buttons
            .iter()
            .map(scroll)
            .eq(b.top_buttons.iter().map(scroll))
        && a.tabs.iter().map(tab).eq(b.tabs.iter().map(tab))
        && a.items.iter().map(cameo).eq(b.items.iter().map(cameo))
}

impl SidebarModel {

    pub(crate) fn reset_cameo_seed(&mut self) {
        self.clear_ready_building(None);
        self.cameos = None;
        self.pending_tab_initialization = false;
        self.pending_cameo_recheck = None;
        self.pending_cameo_additions.clear();
        self.factory_links.clear();
        self.prediction_categories.clear();
    }

    pub(crate) fn reconcile_cameos(
        &mut self,
        owner: InternedId,
        current: &[Cameo],
        visible_rows: usize,
        seed_additions: &[InternedId],
        ares: bool,
    ) -> crate::ui::sidebar::cameo_order::CameoReconcile {
        let initialized = self
            .cameos
            .as_ref()
            .is_some_and(|(previous, _)| *previous == owner);
        if !initialized {
            self.clear_ready_building(None);
            if self.cameos.is_some() {
                self.factory_links.clear();
                self.prediction_categories.clear();
            }
            self.cameos = Some((owner, CameoStrips::default()));
        }
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_columns(self.cameo_columns);
        }
        let recalculate_builds = !initialized || self.pending_cameo_recheck == Some(owner);
        self.pending_cameo_recheck = None;
        let additions = if initialized {
            &self.pending_cameo_additions
        } else {
            seed_additions
        };
        let mut reconciled = self
            .cameos
            .as_mut()
            .expect("cameos initialized")
            .1
            .reconcile(current, visible_rows, recalculate_builds, additions, ares);
        self.pending_cameo_additions.clear();
        if !initialized || self.pending_tab_initialization {
            reconciled = reconciled.with_initialized_tabs(self.cameo_strips());
            self.pending_tab_initialization = false;
        }
        if initialized {
            reconciled
        } else {
            reconciled.without_build_insertion()
        }
    }

    pub(crate) fn needs_cameo_seed(&self, owner: InternedId) -> bool {
        !self
            .cameos
            .as_ref()
            .is_some_and(|(previous, _)| *previous == owner)
    }

    pub(crate) fn asked_types(&self, seed: &[InternedId]) -> SidebarTypes {
        let held = self.cameos.iter().flat_map(|(_, strips)| {
            crate::ui::sidebar::SidebarTab::all()
                .into_iter()
                .flat_map(|tab| strips.items(tab))
                .filter_map(|entry| match entry.id {
                    CameoId::Object(type_id) => Some(type_id),
                    CameoId::SuperWeapon(_) => None,
                })
        });
        SidebarTypes::of(
            held.chain(self.pending_cameo_additions.iter().copied())
                .chain(seed.iter().copied()),
        )
    }

    pub(crate) fn cameo_recheck_pending(&self) -> bool {
        self.pending_cameo_recheck.is_some()
    }

    pub(crate) fn saved_order(&self) -> Option<crate::sim::snapshot::SavedSidebarOrder> {
        self.cameos.as_ref().map(|(owner, strips)| {
            let identities = strips.saved_identities();
            let (deadlines, redraw_until) = strips.saved_flash();
            let mut prediction_categories: Vec<_> =
                self.prediction_categories.iter().copied().collect();
            prediction_categories.sort_unstable();
            let factory_links = std::array::from_fn(|index| {
                identities[index]
                    .iter()
                    .map(|id| match *id {
                        CameoId::Object(type_id) => {
                            self.factory_links
                                .get(&type_id)
                                .map(|link| ProductionFactoryVisit {
                                    type_id,
                                    category: link.category,
                                    construction_order: link.construction_order,
                                })
                        }
                        CameoId::SuperWeapon(_) => None,
                    })
                    .collect()
            });
            #[cfg_attr(not(feature = "phobos"), allow(unused_mut))]
            let mut order = crate::sim::snapshot::SavedSidebarOrder::new(*owner, identities)
                .with_flash(deadlines, redraw_until)
                .with_requests(strips.saved_requests())
                .with_factory_links(factory_links)
                .with_prediction_categories(prediction_categories);
            #[cfg(feature = "phobos")]
            order.set_sw_sidebar_expanded(self.sw_sidebar_expanded());
            order
        })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn sw_sidebar_expanded(&self) -> bool {
        !self.sw_sidebar_collapsed
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn toggle_sw_sidebar(&mut self) {
        self.sw_sidebar_collapsed = !self.sw_sidebar_collapsed;
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn reset_sw_sidebar(&mut self) {
        self.sw_sidebar_collapsed = false;
    }

    pub(crate) fn restore_order(&mut self, saved: Option<PreparedSidebarOrder>) {

        self.clear_ready_building(None);
        self.pending_tab_initialization = saved.is_some();
        match saved {
            Some(saved) => {
                self.cameos = Some((saved.owner, saved.strips));
                self.factory_links = saved.factory_links;
                self.prediction_categories = saved.prediction_categories;

                #[cfg(feature = "phobos")]
                {
                    self.sw_sidebar_collapsed = !saved.sw_sidebar_expanded;
                }
            }
            None => {
                self.cameos = None;
                self.factory_links.clear();
                self.prediction_categories.clear();
            }
        }
        self.pending_cameo_recheck = None;
        self.pending_cameo_additions.clear();
    }

    pub(crate) fn apply_lifecycle_output(
        &mut self,
        output: &LifecycleOutput,
        local_house: Option<InternedId>,
        ares: bool,
    ) -> Option<LifecycleOutput> {
        match *output {
            LifecycleOutput::ProductionBeginAttempted {
                owner,
                category,
                naval,
            } if local_house == Some(owner) => {
                self.set_prediction_category(category, naval, false, ares);
                None
            }
            LifecycleOutput::SidebarConstructionOption { owner, type_id }
                if local_house == Some(owner) =>
            {
                self.pending_cameo_additions.push(type_id);
                None
            }
            LifecycleOutput::SidebarRecalculated { owner } if local_house == Some(owner) => {
                self.pending_cameo_recheck = Some(owner);
                None
            }
            LifecycleOutput::ProductionFactoryLinked {
                owner,
                type_id,
                category,
                construction_order,
            } if local_house == Some(owner) => {

                let tab = crate::ui::sidebar::SidebarTab::for_category(category);
                if !self.cameos.as_ref().is_some_and(|(house, strips)| {
                    *house == owner
                        && strips
                            .items(tab)
                            .iter()
                            .any(|entry| entry.id == CameoId::Object(type_id))
                }) {
                    return None;
                }
                self.factory_links.insert(
                    type_id,
                    CameoFactoryLink {
                        owner,
                        category,
                        construction_order,
                    },
                );
                None
            }
            LifecycleOutput::ProductionBuildingReady {
                owner,
                category,
                stable_id,
            } if local_house == Some(owner) => {

                let slot = match category {
                    ProductionCategory::Building => 0,
                    ProductionCategory::Defense => 1,
                    _ => return None,
                };
                self.ready_buildings[slot] = Some(stable_id);
                None
            }
            LifecycleOutput::ProductionFactoryAbandoning {
                owner,
                category,
                construction_order,
                ..
            }
            | LifecycleOutput::ProductionFactoryUnlinked {
                owner,
                category,
                construction_order,
            } if local_house == Some(owner) => {
                if let LifecycleOutput::ProductionFactoryAbandoning {
                    held_building: Some(stable_id),
                    ..
                } = *output
                {

                    self.clear_ready_building(Some(stable_id));
                }
                let target = CameoFactoryLink {
                    owner,
                    category,
                    construction_order,
                };
                let linked = self.factory_links.values().any(|link| *link == target);
                let clear_current =
                    if matches!(output, LifecycleOutput::ProductionFactoryUnlinked { .. }) {
                        if let Some((_, strips)) = self.cameos.as_mut() {
                            for (type_id, link) in &self.factory_links {
                                if *link == target {
                                    strips.clear_request(CameoId::Object(*type_id));
                                }
                            }
                        }
                        self.factory_links.retain(|_, link| *link != target);
                        linked
                    } else {
                        !linked
                    };
                (clear_current
                    && matches!(
                        category,
                        ProductionCategory::Building | ProductionCategory::Defense
                    ))
                .then_some(LifecycleOutput::BuildingProductionAbandoned { owner })
            }
            _ => None,
        }
    }

    pub(crate) fn apply_cameo_draw_state(
        &self,
        view: &mut SidebarView,
        sim: &crate::sim::world::Simulation,
        frame: &crate::app::presentation::frame::PresentationFrame,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        armed_building: Option<InternedId>,
    ) {
        let linked: Vec<InternedId> = self
            .factory_links
            .keys()
            .copied()
            .filter(|&type_id| self.cameo_factory(sim, owner, type_id).is_some())
            .collect();

        let pending: Vec<_> = self
            .cameos
            .as_ref()
            .filter(|(house, _)| *house == owner)
            .into_iter()
            .flat_map(|(_, strips)| strips.requested_ids())
            .filter_map(|id| match id {
                CameoId::Object(type_id) => {
                    self.cameo_request(type_id).map(|state| (type_id, state))
                }
                CameoId::SuperWeapon(_) => None,
            })
            .collect();
        let statuses = self.factory_statuses(sim, rules, owner);

        let mut busy = [false; 4];
        if let Some((house, strips)) = &self.cameos
            && *house == owner
        {
            for (tab, entries) in strips.saved_identities().iter().enumerate() {
                busy[tab] = entries.iter().any(|id| match id {
                    CameoId::Object(type_id) => {
                        pending.iter().any(|(id, _)| id == type_id)
                            || self
                                .cameo_factory(sim, owner, *type_id)
                                .is_some_and(|factory| factory.object.is_some())
                    }
                    _ => false,
                });
            }
        }

        let supers = view
            .items
            .iter()
            .any(|item| item.is_superweapon)
            .then(|| crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner));
        for item in &mut view.items {
            if item.is_superweapon {
                if let Some(sw) = supers.as_ref().and_then(|views| {
                    views.iter().find(|sw| {
                        item.super_weapon_section.as_deref().is_some_and(|section| {
                            sim.interner()
                                .resolve(sw.type_id)
                                .eq_ignore_ascii_case(section)
                        })
                    })
                }) {
                    item.enabled = sw.sidebar_enabled();
                    item.progress = sw.progress;
                    item.is_ready = sw.is_ready;
                    item.is_on_hold = !sw.is_online;
                    item.is_building_this_type = !sw.is_ready && sw.is_online && sw.progress > 0.0;
                    item.super_weapon_display = Some(sw.display);
                }
                continue;
            }
            let (Some(type_id), Some(object)) = (
                sim.interner().get(&item.type_id),
                rules.object(&item.type_id),
            ) else {
                continue;
            };
            let tab = crate::ui::sidebar::SidebarTab::for_category(
                crate::sim::production::category_for_object(object),
            );
            crate::ui::sidebar::draw_object_cameo(
                item,
                &crate::ui::sidebar::ObjectCameoDrawInputs {
                    linked: linked.contains(&type_id),
                    request: pending
                        .iter()
                        .find_map(|(id, state)| (*id == type_id).then_some(*state)),

                    draw: frame.scene.ui.cameo_draw_state(type_id),
                    strip_blocks: object.category
                        == crate::rules::object_type::ObjectCategory::Building
                        && busy[tab.tab_index()],
                    status: statuses
                        .iter()
                        .find(|status| status.type_id == type_id)
                        .copied(),
                    armed: armed_building == Some(type_id),
                    primary_holds_type: sim
                        .production()
                        .factories()
                        .view(
                            owner,
                            crate::sim::production::primary_factory_category(object),
                        )
                        .and_then(|factory| factory.object)
                        .is_some_and(|held| held.type_id == type_id),
                },
            );
        }
    }

    pub(crate) fn reconcile_factory_links(
        &mut self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
    ) {
        let entries = self.cameo_strips().saved_identities();
        self.factory_links.retain(|type_id, link| {
            link.owner == owner
                && entries
                    .iter()
                    .flatten()
                    .any(|id| *id == CameoId::Object(*type_id))
                && sim
                    .production()
                    .factories()
                    .view(owner, link.category)
                    .is_some_and(|factory| factory.construction_order() == link.construction_order)
        });
    }

    pub(crate) fn production_factory_visits(
        &self,
        sim: &crate::sim::world::Simulation,
    ) -> Vec<ProductionFactoryVisit> {
        let Some((owner, strips)) = self.cameos.as_ref() else {
            return Vec::new();
        };
        if sim.session().current_house() != Some(*owner) {
            return Vec::new();
        }
        crate::ui::sidebar::SidebarTab::all()
            .into_iter()
            .flat_map(|tab| strips.items(tab))
            .filter_map(|entry| {
                let CameoId::Object(type_id) = entry.id else {
                    return None;
                };
                self.cameo_factory(sim, *owner, type_id)?;
                let link = self.factory_links.get(&type_id)?;
                Some(ProductionFactoryVisit {
                    type_id,
                    category: link.category,
                    construction_order: link.construction_order,
                })
            })
            .collect()
    }

    pub(crate) fn clear_production_request(&mut self, type_id: InternedId) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.clear_request(CameoId::Object(type_id));
        }
    }

    pub(crate) fn cameo_factory<'a>(
        &self,
        sim: &'a crate::sim::world::Simulation,
        owner: InternedId,
        type_id: InternedId,
    ) -> Option<FactoryView<'a>> {
        let link = self
            .factory_links
            .get(&type_id)
            .filter(|link| link.owner == owner)?;
        let factory = sim.production().factories().view(owner, link.category)?;
        (factory.construction_order() == link.construction_order).then_some(factory)
    }

    pub(crate) fn clear_ready_building(&mut self, building: Option<u64>) {
        let Some(building) = building else {
            self.ready_buildings = [None; 2];
            return;
        };
        if self.ready_buildings[0] == Some(building) {
            self.ready_buildings[0] = None;
        } else if self.ready_buildings[1] == Some(building) {
            self.ready_buildings[1] = None;
        }
    }

    pub(crate) fn ready_building_for_tab(
        &self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
        tab: SidebarTab,
    ) -> Option<(InternedId, u64)> {
        if !self
            .cameos
            .as_ref()
            .is_some_and(|(local, _)| *local == owner)
        {
            return None;
        }
        let slot = match tab {
            SidebarTab::Building => 0,
            SidebarTab::Defense => 1,
            _ => return None,
        };
        let held = self.ready_buildings[slot]?;
        Some((sim.entities().get(held)?.type_ref(), held))
    }

    pub(crate) fn ready_building_tabs(
        &self,
        sim: &crate::sim::world::Simulation,
        frame: &crate::app::presentation::frame::PresentationFrame,
        owner: InternedId,
    ) -> [bool; 2] {
        use crate::map::entities::EntityCategory;
        use crate::ui::sidebar::SidebarTab;

        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return [false; 2];
        };
        if *local_owner != owner {
            return [false; 2];
        }
        [SidebarTab::Building, SidebarTab::Defense].map(|tab| {
            strips.items(tab).iter().any(|entry| {
                let CameoId::Object(type_id) = entry.id else {
                    return false;
                };
                self.cameo_factory(sim, owner, type_id)
                    .and_then(|factory| factory.complete_object())
                    .and_then(|object| object.entity_id)
                    .and_then(|id| frame.object(id))
                    .is_some_and(|object| object.category() == EntityCategory::Structure)
            })
        })
    }

    pub(crate) fn factory_statuses(
        &self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
    ) -> Vec<crate::ui::sidebar::CameoFactoryStatus> {
        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return Vec::new();
        };
        if *local_owner != owner {
            return Vec::new();
        }
        strips
            .saved_identities()
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let CameoId::Object(type_id) = id else {
                    return None;
                };
                let factory = self.cameo_factory(sim, owner, type_id);
                let request = self.cameo_request(type_id);
                if factory.is_none() && request.is_none() {
                    return None;
                }
                let is_ready = factory
                    .as_ref()
                    .and_then(|factory| factory.complete_object())
                    .is_some_and(|object| {
                        let building = |id| {
                            sim.entities().get(id).is_some_and(|o| {
                                o.category() == crate::map::entities::EntityCategory::Structure
                            })
                        };
                        !rules.ares_form()
                            || object.entity_id.is_none_or(|id| {
                                !building(id)
                                    || sim.object_find_factory(rules, id, true, true).is_some()
                            })
                    });
                let predicted = self.cameo_strips().request_stage(id).unwrap_or(0);
                let progress = match factory.as_ref() {
                    Some(factory) if !is_ready && request == Some(CameoRequestState::Started) => {
                        pending_production_smoothed_stage(i32::from(factory.progress), predicted)
                    }
                    Some(factory) => i32::from(factory.progress),
                    None if request == Some(CameoRequestState::Started) => {
                        pending_production_smoothed_stage(0, predicted)
                    }
                    None => 0,
                };
                let running = factory.as_ref().is_some_and(|factory| factory.is_running());
                Some(crate::ui::sidebar::CameoFactoryStatus {
                    type_id,
                    progress: progress as u16,
                    is_ready,
                    is_building: !is_ready
                        && if factory.is_some() {
                            running
                        } else {
                            request == Some(CameoRequestState::Started)
                        },
                    is_on_hold: !is_ready
                        && (factory.is_some() && !running
                            || request == Some(CameoRequestState::Held)),
                })
            })
            .collect()
    }

    pub(crate) fn cameo_request(&self, type_id: InternedId) -> Option<CameoRequestState> {
        self.cameos
            .as_ref()?
            .1
            .request_state(CameoId::Object(type_id))
    }

    pub(crate) fn record_cameo_click(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        type_id: InternedId,
        click: crate::app::input::sidebar_eva::CameoClick,
    ) {
        use crate::app::input::sidebar_eva::CameoOrder;
        let Some((local, _)) = self.cameos.as_ref() else {
            return;
        };
        if *local != owner {
            return;
        }
        let Some(object) = sim.interner().object_type(type_id, rules) else {
            return;
        };
        let category = crate::sim::production::category_for_object(object);
        let id = CameoId::Object(type_id);
        if !self
            .cameo_strips()
            .saved_identities()
            .iter()
            .flatten()
            .any(|entry| *entry == id)
        {
            return;
        }
        let frame = sim.session().binary_frame() as i32;

        let max_ahead = sim.input_delay_ticks() as i32;
        let linked = self.cameo_factory(sim, owner, type_id);
        match click.order {
            Some(CameoOrder::Suspend) if linked.is_none() => {
                self.cameos.as_mut().unwrap().1.hold_request(id);
            }
            Some(CameoOrder::Produce) => {
                let clock = if let Some(factory) = linked
                    .as_ref()
                    .filter(|factory| !factory.is_running() && factory.complete_object().is_none())
                {

                    self.set_prediction_category(category, object.naval, true, rules.ares());
                    let predicted = self.cameo_strips().request_stage(id).unwrap_or(0);
                    Some((
                        pending_production_smoothed_stage(i32::from(factory.progress), predicted),
                        i32::from(factory.build_step_rate(sim, rules)) + 1,
                    ))
                } else {
                    let factory = sim.production().factories().view(owner, category);
                    let busy = factory.as_ref().is_some_and(|factory| {
                        factory.is_running()
                            || factory.object.is_some()
                            || !factory.queue.is_empty()
                    });
                    if busy || self.prediction_categories.contains(&category) {
                        return;
                    }

                    if factory.is_none() {
                        self.set_prediction_category(category, object.naval, true, rules.ares());
                    }
                    let cost = sim.cost_of(owner, object, rules);
                    let available = crate::sim::production::credits_for_owner(
                        sim,
                        sim.interner().resolve(owner),
                    );
                    if available >= pending_production_affordability(cost, max_ahead)
                        && sim
                            .find_factory(rules, owner, object, true, false, false)
                            .is_some()
                    {
                        let mut duration = crate::sim::production::type_build_time(
                            object,
                            rules,
                        );

                        if object.wall_build_speed_applies() {
                            use crate::util::native_x87::MaskedX87Chop53 as X87;
                            duration = X87::ftol_i32_low_masked(X87::mul(
                                X87::load_i32(duration),
                                X87::load_f64(rules.production.wall_build_speed_coefficient),
                            ));
                        }
                        Some((0, pending_production_prediction_rate(duration, max_ahead)))
                    } else {
                        None
                    }
                };
                self.cameos
                    .as_mut()
                    .unwrap()
                    .1
                    .start_request(id, frame, clock);
            }
            _ => {}
        }
    }

    fn set_prediction_category(
        &mut self,
        category: ProductionCategory,
        naval: bool,
        set: bool,
        ares: bool,
    ) {
        let mut update = |category| {
            if set {
                self.prediction_categories.insert(category);
            } else {
                self.prediction_categories.remove(&category);
            }
        };
        update(category);
        if category == ProductionCategory::Infantry && !ares {
            update(if naval {
                ProductionCategory::Ship
            } else {
                ProductionCategory::Vehicle
            });
        }
    }

    pub(crate) fn advance_cameo_requests(
        &mut self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
    ) {
        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return;
        };
        if *local_owner != owner {
            return;
        }
        let states: Vec<_> = strips
            .requested_ids()
            .map(|id| {
                let stopped = match id {
                    CameoId::Object(type_id) => self
                        .cameo_factory(sim, owner, type_id)
                        .is_some_and(|factory| !factory.is_running() || factory.on_hold),
                    CameoId::SuperWeapon(_) => false,
                };
                (id, stopped)
            })
            .collect();
        let strips = &mut self.cameos.as_mut().unwrap().1;
        for (id, stopped) in states {
            strips.advance_request(id, sim.session().binary_frame() as i32, stopped);
        }
    }

    pub(crate) fn cameo_strips(&self) -> &CameoStrips {
        &self
            .cameos
            .as_ref()
            .expect("reconcile cameos before building the view")
            .1
    }

    pub(crate) fn selectable_tab(&self, index: i32) -> Option<crate::ui::sidebar::SidebarTab> {
        self.cameos.as_ref()?.1.selectable_tab(index)
    }

    pub(crate) fn cameo_redraw_requested(&self, frame: i32) -> bool {
        self.cameos
            .as_ref()
            .is_some_and(|(_, strips)| strips.redraw_requested(frame))
    }

    pub(crate) fn set_cameo_columns(&mut self, columns: usize) {
        self.cameo_columns = crate::ui::sidebar::cameo_order::StripColumns::new(columns);
    }

    pub(crate) fn set_observer_entries(&mut self, houses: Option<usize>) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_observer_entries(houses);
        }
    }

    pub(crate) fn set_cameo_frame(&mut self, frame: i32) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_frame(frame);
        }
    }

    pub(crate) fn flash_cameo(
        &mut self,
        category: ProductionCategory,
        type_index: i32,
        duration: i32,
        frame: i32,
        interner: &crate::sim::intern::StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some((_, strips)) = self.cameos.as_mut() else {
            return;
        };
        let index_of = |id| {
            match id {
                CameoId::Object(id) => {
                    let name = interner.try_resolve(id)?;
                    let object = rules.object(name)?;
                    rules.type_array_index(object.category, name)
                }

                CameoId::SuperWeapon(id) => {
                    i32::try_from(rules.super_weapon_index(interner.try_resolve(id)?)?).ok()
                }
            }
        };

        let tab = crate::ui::sidebar::SidebarTab::for_category(category);
        strips.flash_type_index(tab, type_index, duration, frame, index_of, rules.ares());
    }

    pub(crate) fn set_scroll_row(&mut self, tab: crate::ui::sidebar::SidebarTab, row: usize) {
        self.cameos
            .as_mut()
            .expect("reconcile cameos before scrolling")
            .1
            .set_scroll_row(tab, row);
    }

    pub(crate) fn queue_scroll(
        &mut self,
        tab: crate::ui::sidebar::SidebarTab,
        down: bool,
        visible_rows: usize,
        rows: usize,
    ) -> bool {
        self.cameos
            .as_mut()
            .is_some_and(|(_, strips)| strips.queue_scroll(tab, down, visible_rows, rows))
    }

    pub(crate) fn step_pending_scroll(&mut self, visible_rows: usize, visits: u64) {
        let Some((_, strips)) = self.cameos.as_mut() else {
            return;
        };
        for _ in 0..visits {
            if !strips.has_pending_scroll() {
                break;
            }
            strips.step_pending_scroll(visible_rows);
        }
    }

    pub(crate) fn saved_credits_counter(&self, owner: &str) -> Option<i32> {
        self.displayed_credits.get(owner).copied()
    }

    pub(crate) fn restore_credits_counter(&mut self, owner: Option<&str>, displayed: Option<i32>) {
        self.displayed_credits.clear();
        if let Some((owner, displayed)) = owner.zip(displayed) {
            self.displayed_credits.insert(owner.to_owned(), displayed);
        }
    }

    pub(crate) fn start_scenario_credits_counter(&mut self, owner: Option<&str>) {
        self.restore_credits_counter(owner, Some(0));
    }

    pub(crate) fn displayed_credits_or_seed(&mut self, owner: &str, actual: i32) -> i32 {
        *self
            .displayed_credits
            .entry(owner.to_string())
            .or_insert(actual)
    }

    pub(crate) fn advance_credits(&mut self, owner: &str, actual: i32) -> Option<CreditTick> {
        use std::collections::hash_map::Entry;

        let mut entry = match self.displayed_credits.entry(owner.to_string()) {
            Entry::Vacant(entry) => {
                entry.insert(actual);
                return None;
            }
            Entry::Occupied(entry) => entry,
        };
        let displayed = entry.get_mut();
        if *displayed == actual {
            return None;
        }

        let difference = (i64::from(actual) - i64::from(*displayed)).unsigned_abs();
        let step = (difference / 8).clamp(1, 143) as i32;
        let before = *displayed;
        let counting_up = actual > *displayed;
        if counting_up {
            *displayed = displayed.saturating_add(step).min(actual);
        } else {
            *displayed = displayed.saturating_sub(step).max(actual);
        }
        (*displayed != before).then_some(CreditTick { counting_up })
    }

    pub(crate) fn set_observer_clock(&mut self, owner: &str, seconds: i32) {
        self.displayed_credits.insert(owner.to_owned(), seconds);
    }
}

pub(crate) fn cameo_candidates(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    owner: InternedId,
    options: &[crate::sim::production::BuildOption],
    supers: &[crate::sim::superweapon::SuperWeaponView],
) -> Vec<Cameo> {
    let mut candidates: Vec<_> = options
        .iter()
        .filter_map(|item| {
            object_cameo(
                sim,
                rules,
                csf,
                owner,
                item.type_id,
                item.visible_in_sidebar(),
                item.cost,
            )
        })
        .collect();
    let mut supers: Vec<_> = supers.iter().collect();
    supers.retain(|item| item.ares_show_cameo);
    supers.sort_by_key(|item| rules.super_weapon_index(sim.interner().resolve(item.type_id)));
    candidates.extend(
        supers
            .into_iter()
            .filter_map(|item| super_cameo(sim, rules, csf, item.type_id)),
    );
    candidates
}

fn object_cameo(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    owner: InternedId,
    id: InternedId,
    available: bool,
    cost: i32,
) -> Option<Cameo> {
    use crate::rules::object_type::ObjectCategory;
    use crate::ui::sidebar::SidebarTab;
    let object = rules.object(sim.interner().try_resolve(id)?)?;
    let side = sim
        .houses()
        .get(&owner)
        .and_then(|house| rules.country_side_index(sim.interner().resolve(house.house_type_id())))
        .map(|side| i32::from(side.0));
    let vehicle = matches!(
        object.category,
        ObjectCategory::Vehicle | ObjectCategory::Aircraft
    );
    Some(Cameo {
        id: CameoId::Object(id),
        tab: SidebarTab::for_category(crate::sim::production::category_for_object(object)),
        available,
        key: CameoKey::Techno {
            own_side: side == Some(object.ai_base_planning_side),
            considered_aircraft: vehicle && object.considered_aircraft,
            naval: vehicle && object.naval,
            tech_level: sim.object_tech_level(object),
            cost,
            name: crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf),
        },
    })
}

fn super_cameo(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    id: InternedId,
) -> Option<Cameo> {
    let kind = rules.super_weapon(sim.interner().try_resolve(id)?)?;
    Some(Cameo {
        id: CameoId::SuperWeapon(id),
        tab: crate::ui::sidebar::SidebarTab::Defense,
        available: true,
        key: super_weapon_cameo_key(kind, csf),
    })
}

pub(crate) fn super_weapon_cameo_key(
    kind: &crate::rules::superweapon_type::SuperWeaponType,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> CameoKey {
    CameoKey::SuperWeapon {
        recharge_frames: kind.recharge_time_frames,
        name: crate::assets::csf_file::type_ui_name(kind.ui_name.as_deref(), csf),
    }
}

pub(crate) fn prepare_saved_order(
    saved: Option<crate::sim::snapshot::SavedSidebarOrder>,
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<PreparedSidebarOrder>, String> {
    let Some(saved) = saved else {
        return Ok(None);
    };
    let crate::sim::snapshot::SavedSidebarOrderParts {
        owner,
        strips: saved_strips,
        flash_deadlines,
        redraw_until,
        request_states,
        factory_links: saved_factory_links,
        prediction_categories: saved_categories,
        active_tab,
        #[cfg(feature = "phobos")]
        sw_sidebar_expanded,
    } = saved.into_parts();
    let active_tab = *SidebarTab::all()
        .get(usize::from(active_tab))
        .ok_or("saved sidebar has an invalid active tab")?;
    let prediction_categories: HashSet<_> = saved_categories.iter().copied().collect();
    if prediction_categories.len() != saved_categories.len() {
        return Err("saved sidebar has duplicate prediction categories".into());
    }
    if sim.session().current_house() != Some(owner) || !sim.houses().contains_key(&owner) {
        return Err("saved sidebar owner differs from the loaded current house".into());
    }
    let ares = rules.ares();
    let mut seen = std::collections::HashSet::new();
    let mut strips: [Vec<Cameo>; 4] = std::array::from_fn(|_| Vec::new());
    let mut factory_links = HashMap::new();
    for (index, identities) in saved_strips.into_iter().enumerate() {

        let deadlines = flash_deadlines[index].len();
        if deadlines < identities.len()
            || deadlines
                > identities
                    .len()
                    .max(crate::ui::sidebar::cameo_order::STRIP_RECORDS)
        {
            return Err(format!(
                "saved sidebar strip {index} has mismatched flash deadlines"
            ));
        }
        if request_states[index].len() != identities.len() {
            return Err(format!(
                "saved sidebar strip {index} has mismatched request states"
            ));
        }
        if saved_factory_links[index].len() != identities.len() {
            return Err(format!(
                "saved sidebar strip {index} has mismatched Factory links"
            ));
        }
        if request_states[index].iter().any(|state| *state > 2) {
            return Err(format!(
                "saved sidebar strip {index} has an invalid request state"
            ));
        }

        if strip_rejects_entry(identities.len().saturating_sub(1), ares) {
            return Err(format!(
                "saved sidebar strip {index} exceeds native admission capacity"
            ));
        }
        for (slot, id) in identities.into_iter().enumerate() {
            if matches!(id, CameoId::SuperWeapon(_)) && request_states[index][slot] != 0 {
                return Err("saved SuperWeapon cameo has a production request".into());
            }
            if !seen.insert(id) {
                return Err(format!("duplicate saved sidebar identity {id:?}"));
            }
            let item = match id {
                CameoId::Object(type_id) => sim
                    .interner()
                    .try_resolve(type_id)
                    .and_then(|name| rules.object(name))
                    .and_then(|kind| {
                        object_cameo(
                            sim,
                            rules,
                            None,
                            owner,
                            type_id,
                            false,
                            sim.cost_of(owner, kind, rules),
                        )
                    }),
                CameoId::SuperWeapon(type_id) => super_cameo(sim, rules, None, type_id),
            }
            .ok_or_else(|| format!("unknown saved sidebar identity {id:?}"))?;
            if item.tab.tab_index() != index {
                return Err(format!(
                    "saved sidebar identity {id:?} belongs on another strip"
                ));
            }
            if let Some(visit) = saved_factory_links[index][slot] {
                let CameoId::Object(type_id) = id else {
                    return Err("saved SuperWeapon cameo has a Factory link".into());
                };
                let kind = rules
                    .object(sim.interner().resolve(type_id))
                    .expect("saved object identity validated above");
                if visit.type_id != type_id
                    || visit.category != crate::sim::production::category_for_object(kind)
                    || crate::ui::sidebar::SidebarTab::for_category(visit.category).tab_index()
                        != index
                    || !sim
                        .production()
                        .factories()
                        .view(owner, visit.category)
                        .is_some_and(|factory| {
                            factory.construction_order() == visit.construction_order
                        })
                {
                    return Err(format!(
                        "saved sidebar identity {id:?} has an invalid Factory link"
                    ));
                }
                factory_links.insert(
                    type_id,
                    CameoFactoryLink {
                        owner,
                        category: visit.category,
                        construction_order: visit.construction_order,
                    },
                );
            }
            strips[index].push(item);
        }
    }

    let mut strips = CameoStrips::from_retained(strips, [0; 4]);
    strips.restore_flash(flash_deadlines, redraw_until);
    strips.restore_requests(request_states, sim.session().binary_frame() as i32);
    Ok(Some(PreparedSidebarOrder {
        owner,
        strips,
        factory_links,
        prediction_categories,
        active_tab,
        #[cfg(feature = "phobos")]
        sw_sidebar_expanded,
    }))
}

pub(crate) fn credit_tick_sound(credit_ticks: &[String], tick: CreditTick) -> Option<&str> {
    if credit_ticks.len() < 2 {
        return None;
    }
    Some(credit_ticks[usize::from(!tick.counting_up)].as_str())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::ui::sidebar::SidebarTab;

    fn linked_strip_fixture() -> (
        crate::sim::world::Simulation,
        crate::rules::ruleset::RuleSet,
        InternedId,
        SidebarProjectionState,
    ) {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E1\n1=E2\n[VehicleTypes]\n0=MTNK\n\
                 [AircraftTypes]\n0=ORCA\n[E1]\nCost=100\nStrength=100\n\
                 [E2]\nCost=200\nStrength=100\n[MTNK]\nCost=200\nStrength=100\n\
                 [ORCA]\nCost=100\nStrength=100\nConsideredAircraft=no\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 50_000, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        for (order, name) in ["E2", "MTNK", "ORCA"].into_iter().enumerate() {
            let id = sim.interner().get(name).unwrap();
            let kind = rules.object(name).unwrap();
            assert!(
                sim.production_mut_for_test()
                    .factories_mut_for_test()
                    .test_enqueue_kernel(
                        owner,
                        crate::sim::production::category_for_object(kind),
                        id,
                        order as u64,
                        kind.cost,
                    )
            );
        }
        let candidates: Vec<_> = ["E1", "E2", "ORCA", "MTNK"]
            .into_iter()
            .map(|name| {
                object_cameo(
                    &sim,
                    &rules,
                    None,
                    owner,
                    sim.interner().get(name).unwrap(),
                    true,
                    rules.object(name).unwrap().cost,
                )
                .unwrap()
            })
            .collect();
        let mut projection = SidebarProjectionState::default();
        projection
            .model
            .reconcile_fixture(owner, &candidates, 1, false);
        (sim, rules, owner, projection)
    }

    #[test]
    fn a_missing_cameo_link_is_not_admitted_or_inferred_from_the_held_head() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let (sim, _, owner, mut projection) = linked_strip_fixture();
            let type_id = sim.interner().get("E2").unwrap();
            let category = ProductionCategory::Infantry;
            let construction_order = sim
                .production()
                .factories()
                .view(owner, category)
                .unwrap()
                .construction_order();
            let link = LifecycleOutput::ProductionFactoryLinked {
                owner,
                type_id,
                category,
                construction_order,
            };
            let mut absent = SidebarProjectionState::default();
            absent
                .model
                .apply_lifecycle_output(&link, Some(owner), ares_way);
            assert!(
                absent.model.factory_links.is_empty(),
                "LinkFactory requires a retained entry"
            );
            projection.model.reconcile_factory_links(&sim, owner);
            assert!(
                projection
                    .model
                    .cameo_factory(&sim, owner, type_id)
                    .is_none(),
                "a later draw/reconciliation cannot retry a failed link from the queue head"
            );
            projection
                .model
                .apply_lifecycle_output(&link, Some(owner), ares_way);
            assert!(
                projection
                    .model
                    .cameo_factory(&sim, owner, type_id)
                    .is_some()
            );
        }
    }

    #[test]
    fn saved_links_preserve_retained_visit_order_and_old_cameo_associations() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let (mut sim, rules, owner, mut projection) = linked_strip_fixture();
            for name in ["E1", "E2", "MTNK", "ORCA"] {
                let type_id = sim.interner().get(name).unwrap();
                let category =
                    crate::sim::production::category_for_object(rules.object(name).unwrap());
                let construction_order = sim
                    .production()
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .construction_order();
                projection.model.apply_lifecycle_output(
                    &LifecycleOutput::ProductionFactoryLinked {
                        owner,
                        type_id,
                        category,
                        construction_order,
                    },
                    Some(owner),
                    ares_way,
                );
            }
            let visits = projection.model.production_factory_visits(&sim);
            assert_eq!(
                visits
                    .iter()
                    .map(|visit| sim.interner().resolve(visit.type_id))
                    .collect::<Vec<_>>(),
                ["E1", "E2", "ORCA", "MTNK"]
            );
            assert_eq!(
                visits[0].construction_order, visits[1].construction_order,
                "an old E1 cameo still reaches the Infantry Factory now holding E2"
            );
            let e1 = visits[0].type_id;
            projection
                .model
                .cameos
                .as_mut()
                .unwrap()
                .1
                .start_request(CameoId::Object(e1), 0, None);
            projection.model.clear_production_request(e1);
            assert!(projection.model.cameo_request(e1).is_none());
            let saved = projection.model.saved_order().unwrap();
            let bytes = crate::util::save_codec::serialize(&saved).unwrap();
            let roundtrip = crate::util::save_codec::deserialize(&bytes).unwrap();
            let prepared = prepare_saved_order(Some(roundtrip), &sim, &rules).unwrap();
            let mut restored = SidebarProjectionState::default();
            restored.model.restore_order(prepared);
            assert_eq!(restored.model.production_factory_visits(&sim), visits);
            assert_eq!(restored.model.saved_order(), Some(saved.clone()));
            let mut invalid = saved.factory_links().clone();
            invalid[2][0].as_mut().unwrap().construction_order += 1;
            assert!(
                prepare_saved_order(Some(saved.with_factory_links(invalid)), &sim, &rules).is_err(),
                "load cannot install a stale or replacement Factory association"
            );
            let foreign = sim.intern("Russians");
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(foreign));
            assert!(restored.model.production_factory_visits(&sim).is_empty());
        }
    }

    #[test]
    fn begin_attempt_clears_the_first_request_gate_without_discarding_failed_request() {
        use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E2\n[E2]\nCost=100\nStrength=100\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Russians");
        let other_owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 1, None, true, 50_000, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let e2 = sim.interner().get("E2").unwrap();
        let mut projection = SidebarProjectionState::default();
        let cameo = Cameo {
            id: CameoId::Object(e2),
            tab: SidebarTab::Infantry,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "E2".into(),
            },
        };
        projection
            .model
            .reconcile_cameos(owner, &[cameo.clone()], 3, &[e2], false);
        let produce = CameoClick {
            order: Some(CameoOrder::Produce),
            ..CameoClick::default()
        };
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Started)
        );
        assert!(
            projection
                .model
                .prediction_categories
                .contains(&ProductionCategory::Infantry)
        );
        assert!(
            projection
                .model
                .prediction_categories
                .contains(&ProductionCategory::Vehicle),
            "original Infantry mark falls through to its nonnaval Vehicle slot"
        );
        let saved = projection.model.saved_order().unwrap();
        let prepared = prepare_saved_order(Some(saved), &sim, &rules).unwrap();
        let mut loaded = SidebarProjectionState::default();
        loaded.model.restore_order(prepared);
        assert_eq!(
            loaded.model.prediction_categories, projection.model.prediction_categories,
            "HouseSave504080/Load503040 preserve the independent prediction gates"
        );
        projection.model.record_cameo_click(
            &sim,
            &rules,
            owner,
            e2,
            CameoClick {
                order: Some(CameoOrder::Suspend),
                ..CameoClick::default()
            },
        );
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Held),
            "another pending Left queues PRODUCE without reinitializing this first request"
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::ProductionBeginAttempted {
                owner: other_owner,
                category: ProductionCategory::Infantry,
                naval: false,
            },
            Some(owner),
            false,
        );
        assert!(
            projection
                .model
                .prediction_categories
                .contains(&ProductionCategory::Infantry)
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::ProductionBeginAttempted {
                owner,
                category: ProductionCategory::Infantry,
                naval: false,
            },
            Some(owner),
            false,
        );
        assert!(projection.model.prediction_categories.is_empty());
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Held),
            "Begin clears its category gate before even a refused builder lookup"
        );
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Started),
            "a retained failed request must not stand in for the cleared first-request gate"
        );
        let clock = projection
            .model
            .cameo_strips()
            .request_clock(cameo.id)
            .unwrap();
        let mut repriced = cameo.clone();
        repriced.key = CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost: 300,
            name: "changed comparison key".into(),
        };
        projection
            .model
            .reconcile_cameos(owner, &[repriced], 3, &[], false);
        assert_eq!(
            projection.model.cameo_strips().request_clock(cameo.id),
            Some(clock),
            "ordinary key refresh preserves the retained request and clock"
        );
        let mut unavailable = cameo.clone();
        unavailable.available = false;
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            false,
        );
        projection
            .model
            .reconcile_cameos(owner, &[unavailable], 3, &[], false);
        assert!(
            projection.model.cameo_request(e2).is_none(),
            "actual membership removal discards the request"
        );
        for reset in 0..3 {
            projection.model.reset_cameo_seed();
            projection
                .model
                .reconcile_cameos(owner, &[cameo.clone()], 3, &[e2], false);
            projection
                .model
                .record_cameo_click(&sim, &rules, owner, e2, produce);
            match reset {
                0 => projection.model.reset_cameo_seed(),
                1 => projection.clear(),
                _ => {
                    projection.model.reconcile_cameos(
                        other_owner,
                        &[cameo.clone()],
                        3,
                        &[e2],
                        false,
                    );
                }
            }
            assert!(projection.model.cameo_request(e2).is_none());
            assert!(projection.model.prediction_categories.is_empty());
        }
    }

    #[test]
    fn an_idle_factory_starts_the_clock_without_the_first_request_mark() {
        use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E2\n[E2]\nCost=100\nStrength=100\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Russians");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 1, None, true, 50_000, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let e2 = sim.interner().get("E2").unwrap();
        let factories = sim.production_mut_for_test().factories_mut_for_test();
        assert!(factories.test_enqueue_kernel(owner, ProductionCategory::Infantry, e2, 0, 100));
        let factory = factories
            .test_factory_mut(owner, ProductionCategory::Infantry)
            .unwrap();
        factory.set_object_for_test(None);
        factory.set_suspended_for_test(true);
        let mut projection = SidebarProjectionState::default();
        let cameo = Cameo {
            id: CameoId::Object(e2),
            tab: SidebarTab::Infantry,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "E2".into(),
            },
        };
        projection
            .model
            .reconcile_cameos(owner, &[cameo], 3, &[e2], false);
        let produce = CameoClick {
            order: Some(CameoOrder::Produce),
            ..CameoClick::default()
        };
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Started)
        );
        assert!(projection.model.prediction_categories.is_empty());
    }

    #[test]
    fn selling_producer_does_not_recalculate_retained_cameos() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let owner = InternedId::from_index(3);
            let ids = [InternedId::from_index(1), InternedId::from_index(2)];
            let candidates = |available| {
                ids.map(|id| Cameo {
                    id: CameoId::Object(id),
                    tab: SidebarTab::Infantry,
                    available,
                    key: CameoKey::Techno {
                        own_side: true,
                        considered_aircraft: false,
                        naval: false,
                        tech_level: 0,
                        cost: 100,
                        name: String::new(),
                    },
                })
            };
            let mut projection = SidebarProjectionState::default();
            projection
                .model
                .reconcile_fixture(owner, &candidates(true), 3, false);
            let before = projection.model.cameo_strips().saved_identities();

            let refreshed = projection
                .model
                .reconcile_fixture(owner, &candidates(false), 3, false);
            assert_eq!(projection.model.cameo_strips().saved_identities(), before);
            assert_eq!(refreshed.transitions(), Default::default());

            let foreign = InternedId::from_index(4);
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarRecalculated { owner: foreign },
                Some(owner),
                ares_way,
            );
            projection
                .model
                .reconcile_fixture(owner, &candidates(false), 3, false);
            assert_eq!(projection.model.cameo_strips().saved_identities(), before);

            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarRecalculated { owner },
                Some(owner),
                ares_way,
            );
            let recalculated =
                projection
                    .model
                    .reconcile_fixture(owner, &candidates(false), 3, false);
            assert!(
                projection
                    .model
                    .cameo_strips()
                    .items(SidebarTab::Infantry)
                    .is_empty()
            );
            assert_eq!(
                recalculated
                    .transitions()
                    .tab_button_disabled(SidebarTab::Infantry),
                Some(true)
            );
        }
    }

    #[test]
    fn installing_another_sim_reseeds_the_cameo_strip_silently() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let a = InternedId::from_index(1);
            let b = InternedId::from_index(2);
            let owner = InternedId::from_index(3);
            let candidate = |id| Cameo {
                id: CameoId::Object(id),
                tab: SidebarTab::Building,
                available: true,
                key: CameoKey::Techno {
                    own_side: true,
                    considered_aircraft: false,
                    naval: false,
                    tech_level: 0,
                    cost: 100,
                    name: String::new(),
                },
            };
            let mut projection = SidebarProjectionState::default();

            assert!(
                !projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a)], 3, false)
                    .build_inserted()
            );
            assert!(
                !projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a)], 3, false)
                    .build_inserted()
            );
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarRecalculated { owner },
                Some(owner),
                ares_way,
            );
            assert!(
                projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a), candidate(b)], 3, false)
                    .build_inserted()
            );
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarRecalculated { owner },
                Some(owner),
                ares_way,
            );
            assert!(
                !projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a)], 3, false)
                    .build_inserted()
            );
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarRecalculated { owner },
                Some(owner),
                ares_way,
            );
            assert!(
                projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a), candidate(b)], 3, false)
                    .build_inserted()
            );

            projection.model.reset_cameo_seed();
            assert!(
                !projection
                    .model
                    .reconcile_fixture(owner, &[candidate(b)], 3, false)
                    .build_inserted(),
                "the first refresh after a sim install is the init window"
            );
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarRecalculated { owner },
                Some(owner),
                ares_way,
            );
            assert!(
                projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a), candidate(b)], 3, false)
                    .build_inserted()
            );
            assert!(
                !projection
                    .model
                    .reconcile_fixture(InternedId::from_index(4), &[candidate(a)], 3, false)
                    .build_inserted()
            );

            projection.replace_view(None);
            assert!(
                !projection
                    .model
                    .reconcile_fixture(owner, &[candidate(a)], 3, false)
                    .build_inserted()
            );
        }
    }

    #[test]
    fn fresh_scenario_counter_rolls_up_from_zero() {
        let mut projection = SidebarProjectionState::default();
        projection
            .model
            .displayed_credits_or_seed("Americans", 10_000);
        projection
            .model
            .start_scenario_credits_counter(Some("Americans"));
        assert_eq!(
            projection
                .model
                .displayed_credits_or_seed("Americans", 10_000),
            0
        );
        assert_eq!(
            projection.model.advance_credits("Americans", 10_000),
            Some(CreditTick { counting_up: true })
        );
        assert_eq!(
            projection.model.displayed_credits.get("Americans").copied(),
            Some(0x8F)
        );
    }

    #[test]
    fn credit_tick_up_down_and_no_change() {
        let ticks = vec!["CreditUp".to_string(), "CreditDown".to_string()];
        let mut projection = SidebarProjectionState::default();

        assert_eq!(projection.model.advance_credits("Americans", 100), None);

        let up = projection.model.advance_credits("Americans", 900);
        assert_eq!(up, Some(CreditTick { counting_up: true }));
        assert_eq!(credit_tick_sound(&ticks, up.unwrap()), Some("CreditUp"));

        let down = projection.model.advance_credits("Americans", 0);
        assert_eq!(down, Some(CreditTick { counting_up: false }));
        assert_eq!(credit_tick_sound(&ticks, down.unwrap()), Some("CreditDown"));

        while projection.model.advance_credits("Americans", 0).is_some() {}
        assert_eq!(
            projection.model.displayed_credits.get("Americans").copied(),
            Some(0)
        );
        assert_eq!(projection.model.advance_credits("Americans", 0), None);

        let short = vec!["CreditUp".to_string()];
        assert_eq!(
            credit_tick_sound(&short, CreditTick { counting_up: true }),
            None
        );
        assert_eq!(
            credit_tick_sound(&[], CreditTick { counting_up: false }),
            None
        );
    }

    #[test]
    fn saved_credits_replace_warm_and_cold_counters_without_an_ai_step() {
        let mut saved = SidebarModel::default();
        saved.displayed_credits_or_seed("Americans", 1000);
        saved.advance_credits("Americans", 0);
        let display = saved.saved_credits_counter("Americans");
        assert_ne!(display, Some(1000), "save during the counter's animation");

        let mut warm = SidebarModel::default();
        warm.displayed_credits_or_seed("Americans", 50_000);
        warm.displayed_credits_or_seed("Russians", 2000);
        warm.restore_credits_counter(Some("Americans"), display);
        assert_eq!(warm.saved_credits_counter("Americans"), display);
        assert_eq!(warm.saved_credits_counter("Russians"), None);

        let mut cold = SidebarModel::default();
        cold.restore_credits_counter(Some("Americans"), display);
        assert_eq!(
            cold.displayed_credits_or_seed("Americans", 1000),
            display.unwrap()
        );
        let next_tick = saved.advance_credits("Americans", 1000);
        assert_eq!(warm.advance_credits("Americans", 1000), next_tick);
        assert_eq!(cold.advance_credits("Americans", 1000), next_tick);
        assert_eq!(
            warm.saved_credits_counter("Americans"),
            saved.saved_credits_counter("Americans")
        );
        assert_eq!(
            cold.saved_credits_counter("Americans"),
            saved.saved_credits_counter("Americans")
        );

        warm.restore_credits_counter(Some("Americans"), None);
        assert_eq!(warm.saved_credits_counter("Americans"), None);
        assert_eq!(warm.displayed_credits_or_seed("Americans", 1000), 1000);
    }
}
