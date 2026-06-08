use super::SelectionMutation;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::types::CategoryNavigationKind;
use crate::assets::csf_file::{CsfArg, format_csf};
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::combat::health_category;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "selection_navigation_tests.rs"]
mod object_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ObjectDirection {
    Next,
    Previous,
}

fn next_object(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    anchor: Option<u64>,
    direction: ObjectDirection,
) -> Option<u64> {
    use crate::sim::world::display_layers::DisplayLayer;
    let layers = sim.display_layers();
    let ids = layers
        .members(DisplayLayer::GROUND)
        .iter()
        .chain(layers.members(DisplayLayer::AIR))
        .chain(layers.members(DisplayLayer::TOP))
        .copied();
    let control = sim.control_projection();
    let eligible = |id| {
        let Some(entity) = sim.entities().get(id) else {
            return false;
        };
        crate::app::input::entity_pick::is_local_player_selectable_object(
            sim.interner(),
            &control,
            rules,
            entity,
        ) && crate::app::input::entity_pick::selection_dynamic_prefix(
            entity,
            sim.entities(),
            rules,
            Some(sim.interner()),
        ) && rules.is_some_and(|rules| sim.object_is_selectable(id, rules))
    };
    match direction {
        ObjectDirection::Next => after_anchor(ids, anchor, eligible),
        ObjectDirection::Previous => after_anchor(ids.rev(), anchor, eligible),
    }
}

fn after_anchor(
    ids: impl Iterator<Item = u64>,
    anchor: Option<u64>,
    mut eligible: impl FnMut(u64) -> bool,
) -> Option<u64> {
    let mut first = None;
    let mut passed_anchor = anchor.is_none();
    for id in ids {
        if !eligible(id) {
            continue;
        }
        first.get_or_insert(id);
        if passed_anchor {
            return Some(id);
        }
        passed_anchor = anchor == Some(id);
    }

    first
}

pub(super) fn execute_object_navigation(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    direction: ObjectDirection,
) {

    crate::app::input::power_mode::disable(match_state);
    let placement = match_state.input.armed_building_type().is_some();
    match_state
        .match_presentation
        .sidebar_gadget_state
        .disable_selection_modes(placement);
    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return;
    };
    let current = super::selected_stable_ids_in_order(
        Some(sim),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let Some(id) = next_object(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        current.first().copied(),
        direction,
    ) else {
        return;
    };

    super::apply_selection_mutation(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        SelectionMutation {
            clear: true,
            select: vec![id],
            ..Default::default()
        },
        super::SelectionVoicePolicy::EveryAdded,
    );
    crate::app::input::camera::center_view_on_selection(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    );
    platform.window.request_redraw();

}

struct CombatantSelection {
    mutation: SelectionMutation,
    across_map: bool,
}

pub(super) fn selection_navigation_allowed(sim: &crate::sim::world::Simulation) -> bool {
    !sim.local_player_defeated()
}

fn combatant_selection(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    screen_order: &[u64],
    map_order: &[u64],
    selected: &[u64],
    replace: bool,
    mut across_map: bool,
) -> CombatantSelection {
    let mut mutation = SelectionMutation {
        clear: replace,
        ..Default::default()
    };
    let control = sim.control_projection();
    let player_owned = |owner| control.can_select(owner);

    let dropped = selected.first().copied().filter(|id| {
        selected.len() == 1
            && sim
                .entities()
                .get(*id)
                .is_some_and(|entity| !player_owned(entity.owner()))
    });
    if let Some(id) = dropped {
        mutation.deselect.push(id);
    }

    let local_alive = |id: &u64| {
        sim.entities()
            .get(*id)
            .is_some_and(|entity| entity.lifecycle.object_alive() && player_owned(entity.owner()))
    };

    let combatant = |id: &u64| {
        sim.entities().get(*id).is_some_and(|entity| {
            entity.category() != EntityCategory::Structure
                && sim
                    .interner()
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.is_selectable_combatant)
                && crate::app::input::entity_pick::selection_dynamic_prefix(
                    entity,
                    sim.entities(),
                    Some(rules),
                    Some(sim.interner()),
                )
                && sim.object_is_selectable(*id, rules)
        })
    };
    let screen: Vec<_> = if across_map {
        Vec::new()
    } else {
        screen_order.iter().copied().filter(local_alive).collect()
    };
    if !across_map {
        let selected: std::collections::HashSet<_> = selected.iter().copied().collect();
        across_map = !screen
            .iter()
            .any(|id| combatant(id) && (dropped == Some(*id) || !selected.contains(id)));
    }
    let candidates = if across_map {
        map_order.iter().copied().filter(local_alive).collect()
    } else {
        screen
    };
    mutation.select = candidates.into_iter().filter(combatant).collect();
    CombatantSelection {
        mutation,
        across_map,
    }
}

pub(super) fn execute_combatant_selection(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    if match_state
        .sim_runtime
        .runtime()
        .is_none_or(|rt| !selection_navigation_allowed(&rt.simulation))
    {
        return;
    }
    match_state.input.type_select.prepare_combatant_scope();
    let result = {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        let Some(rules) = crate::app::state::active_rules(frontend, match_state) else {
            return;
        };
        let selected = super::selected_stable_ids_in_order(
            Some(sim),
            Some(rules),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        combatant_selection(
            sim,
            rules,
            &crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            ),
            &super::map_entity_creation_order(sim.entities()),
            &selected,
            !match_state.input.hotkey_modifiers.shift_key(),
            match_state.input.type_select.across_map,
        )
    };
    super::apply_selection_mutation(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        result.mutation,
        super::SelectionVoicePolicy::EveryAdded,
    );
    let selected = super::selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let outcome = if selected.is_empty() {
        crate::app::types::TypeSelectOutcome::Empty
    } else if result.across_map {
        crate::app::types::TypeSelectOutcome::Map
    } else {
        crate::app::types::TypeSelectOutcome::Screen
    };
    match_state
        .input
        .type_select
        .finish_combatant_selection(outcome, result.across_map);
    crate::app::input::messages::post_type_select_feedback(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        outcome.csf_key(),
    );
    super::apply_selection_action_line_policy(
        match_state,
        super::SelectionActionLinePolicy::Preserve,
    );
}

#[derive(Debug, Default)]
pub(crate) struct CategoryNavigation {
    candidates: Vec<u64>,

    health_category: Option<u8>,
    veterancy_category: Option<u8>,
}

impl CategoryNavigation {

    pub(crate) fn pointer_expired(&mut self, id: u64) {
        if let Some(index) = self
            .candidates
            .iter()
            .rposition(|candidate| *candidate == id)
        {
            self.candidates.remove(index);
        }
    }

    pub(crate) fn navigation_view(&self) -> (&[u64], Option<u8>, Option<u8>) {
        (
            &self.candidates,
            self.health_category,
            self.veterancy_category,
        )
    }

    fn category(&self, kind: CategoryNavigationKind) -> Option<u8> {
        match kind {
            CategoryNavigationKind::Health => self.health_category,
            CategoryNavigationKind::Veterancy => self.veterancy_category,
        }
    }

    fn record_category(&mut self, kind: CategoryNavigationKind, category: u8) {
        debug_assert!(category < 3);
        match kind {
            CategoryNavigationKind::Health => self.health_category = Some(category),
            CategoryNavigationKind::Veterancy => self.veterancy_category = Some(category),
        }
    }

    fn prepare(
        &mut self,
        kind: CategoryNavigationKind,
        continuing: bool,
        selected: Vec<u64>,
        visible: Vec<u64>,
    ) -> u8 {
        if continuing {
            self.category(kind).map_or(0, |category| (category + 1) % 3)
        } else {
            self.candidates = if selected.is_empty() {
                visible
            } else {
                selected
            };
            0
        }
    }
}

pub(crate) fn reset_for_world_replacement(input: &mut crate::app::input::state::MatchInputState) {
    input.category_navigation.candidates.clear();
    input.selection_order.clear();
    input.selection_order_pending = false;

    input.selection_committed = None;
}

fn category_key(kind: CategoryNavigationKind, category: u8) -> &'static str {
    match (kind, category) {
        (CategoryNavigationKind::Health, 0) => "MSG:Critical",
        (CategoryNavigationKind::Health, 1) => "MSG:HeavilyDamaged",
        (CategoryNavigationKind::Health, _) => "MSG:Healthy",
        (CategoryNavigationKind::Veterancy, 0) => "MSG:Elite",
        (CategoryNavigationKind::Veterancy, 1) => "MSG:Veteran",
        (CategoryNavigationKind::Veterancy, _) => "MSG:LittleExperience",
    }
}

fn entity_navigation_category(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    kind: CategoryNavigationKind,
) -> Option<u8> {
    let entity = sim.entities().get(id)?;
    match kind {
        CategoryNavigationKind::Health => {
            let object = sim.interner().object_type(entity.type_ref(), rules)?;
            Some(health_category(
                entity.health.current(),
                object.strength,
                rules.general.condition_red,
                rules.general.condition_yellow,
            ))
        }

        CategoryNavigationKind::Veterancy => {
            Some(crate::sim::combat::veterancy::veterancy_level(entity.veterancy.raw()) as u8)
        }
    }
}

struct CategorySelection {
    mutation: SelectionMutation,
    category: u8,
    has_candidates: bool,
}

fn category_selection(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    navigation: &mut CategoryNavigation,
    mode: &crate::app::types::TypeSelectInputState,
    kind: CategoryNavigationKind,
    screen_order: &[u64],
    selected: Vec<u64>,
    replace: bool,
) -> Option<CategorySelection> {
    if !selection_navigation_allowed(sim) {
        return None;
    }
    let continuing = mode.category_navigation_continues(kind);

    let selected: Vec<_> = selected
        .into_iter()
        .filter(|id| sim.entities().contains(*id))
        .collect();
    let control = sim.control_projection();
    let visible = if !continuing && selected.is_empty() {
        screen_order
            .iter()
            .copied()
            .filter(|id| {
                sim.entities().get(*id).is_some_and(|entity| {
                    entity.lifecycle.object_alive()
                        && entity.category() != EntityCategory::Structure
                        && control.can_select(entity.owner())
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let category = navigation.prepare(kind, continuing, selected, visible);
    let has_candidates = !navigation.candidates.is_empty();
    let mutation = SelectionMutation {
        clear: !continuing || replace,
        select: navigation
            .candidates
            .iter()
            .copied()
            .filter(|id| entity_navigation_category(sim, rules, *id, kind) == Some(category))
            .collect(),
        ..Default::default()
    };
    Some(CategorySelection {
        mutation,
        category,
        has_candidates,
    })
}

pub(super) fn execute_category_navigation(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    kind: CategoryNavigationKind,
) {

    if match_state
        .sim_runtime
        .runtime()
        .is_none_or(|rt| !selection_navigation_allowed(&rt.simulation))
    {
        return;
    }
    let current = super::selected_stable_ids_in_order(
        match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let screen = if !match_state
        .input
        .type_select
        .category_navigation_continues(kind)
        && current.is_empty()
    {
        crate::app::presentation::instances::tactical_screen_entity_encounter_order(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
        )
    } else {
        Vec::new()
    };
    let result = {
        let runtime = match_state.sim_runtime.runtime().unwrap();
        let rules = &runtime.resources.rules;
        let input = &mut match_state.input;
        category_selection(
            &runtime.simulation,
            rules,
            &mut input.category_navigation,
            &input.type_select,
            kind,
            &screen,
            current,
            !input.hotkey_modifiers.shift_key(),
        )
    };
    let Some(result) = result else {
        return;
    };
    super::apply_selection_mutation(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        result.mutation,
        super::SelectionVoicePolicy::EveryAdded,
    );

    super::apply_selection_action_line_policy(
        match_state,
        super::SelectionActionLinePolicy::Preserve,
    );
    let selected = super::selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let sim = &match_state.sim_runtime.runtime().unwrap().simulation;
    let rules = crate::app::state::active_rules(frontend, match_state).unwrap();
    let mixed = selected.iter().any(|id| {
        entity_navigation_category(sim, rules, *id, kind)
            .is_some_and(|category| category != result.category)
    });
    let label = process_assets.csf_text(if mixed {
        "MSG:Mixed"
    } else {
        category_key(kind, result.category)
    });

    let worth = selected
        .iter()
        .filter_map(|id| sim.entities().get(*id))
        .filter_map(|entity| {
            let rules = crate::app::state::active_rules(frontend, match_state)?;
            let object = sim.interner().object_type(entity.type_ref(), rules)?;
            Some(sim.cost_of(entity.owner(), object, rules))
        })
        .fold(0_i32, |total, cost| total.wrapping_add(cost));
    let text = navigation_feedback(
        result.has_candidates,
        selected.len(),
        worth,
        &label,
        &process_assets.csf_text("MSG:NavEmpty"),
        &process_assets.csf_text("MSG:NoUnitsSel"),
        &process_assets.csf_text("MSG:UnitsWorth"),
    );
    crate::app::input::messages::post_selection_navigation_text(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        persistence,
        &text,
    );
    let input = &mut match_state.input;
    input
        .category_navigation
        .record_category(kind, result.category);
    input
        .type_select
        .finish_category_navigation(kind, result.has_candidates);
}

fn navigation_feedback(
    has_candidates: bool,
    count: usize,
    worth: i32,
    category: &str,
    empty: &str,
    none: &str,
    units: &str,
) -> String {

    let category = category.to_ascii_uppercase();
    if !has_candidates {
        empty.to_owned()
    } else if count == 0 {
        format_csf(none, &[CsfArg::Str(&category)])
    } else {
        format_csf(
            units,
            &[
                CsfArg::Int(count as i64),
                CsfArg::Str(&category),
                CsfArg::Int(i64::from(worth)),
            ],
        )
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn veterancy_lifecycle_frame_handoff_expires_surviving_objects() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::combat::Health;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::world::{
            ConcealOutcome, FrameEffects, LifecycleOutput, Simulation, TickLane,
        };

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n0=MTNK\n[AircraftTypes]\n\
             [BuildingTypes]\n[MTNK]\nStrength=300\n",
        ))
        .unwrap();
        for conceal in [false, true] {
            let mut sim = Simulation::new();
            let owner = sim.intern("Americans");
            let type_id = sim.intern("MTNK");
            for id in [10, 20, 30] {
                sim.entities_mut_for_test()
                    .insert(GameEntity::new_at_frame_zero_for_test(
                        id,
                        2,
                        3,
                        0,
                        0,
                        owner,
                        Health::new(100),
                        type_id,
                        EntityCategory::Unit,
                        0,
                        5,
                        true,
                    ));
            }
            sim.reveal(20);
            sim.advance_app_frame(
                &[],
                crate::rules::ruleset::RuleSet::empty_for_test(),
                67,
                TickLane::Ordinary,
                &mut FrameEffects::empty(),
            )
            .unwrap();
            let mut input = crate::app::input::state::MatchInputState::new(Default::default());
            input.category_navigation.prepare(
                CategoryNavigationKind::Veterancy,
                false,
                vec![10, 20, 30],
                vec![],
            );
            input
                .category_navigation
                .record_category(CategoryNavigationKind::Health, 2);
            input
                .category_navigation
                .record_category(CategoryNavigationKind::Veterancy, 1);
            input
                .type_select
                .finish_category_navigation(CategoryNavigationKind::Veterancy, true);
            input.type_select.across_map = true;
            input.selection_order = vec![20];

            sim.entity_mut_for_test(20)
                .unwrap()
                .seldom
                .selection
                .set_selected_for_test(false);
            super::super::reconcile_selection_order_for_sim(&mut input, &sim, Some(&rules), &[]);
            assert_eq!(input.category_navigation.candidates, [10, 20, 30]);

            if conceal {
                assert_eq!(sim.object_conceal(20), ConcealOutcome::Concealed);
            } else {
                sim.detach_all_pointer_expired(20, &rules, &mut FrameEffects::empty());
            }
            assert!(sim.entities().get(20).unwrap().is_object_alive());
            let frame = sim
                .advance_app_frame(
                    &[],
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty(),
                )
                .unwrap();
            assert_eq!(
                frame
                    .lifecycle_outputs
                    .iter()
                    .filter(|output| {
                        matches!(
                            output,
                            LifecycleOutput::ObjectPointerExpired { stable_id: 20 }
                        )
                    })
                    .count(),
                1,
                "one control-insensitive navigation notification"
            );
            if conceal {
                let expiry = frame
                    .lifecycle_outputs
                    .iter()
                    .position(|output| {
                        matches!(
                            output,
                            LifecycleOutput::ObjectPointerExpired { stable_id: 20 }
                        )
                    })
                    .unwrap();

                let detach = frame
                    .lifecycle_outputs
                    .iter()
                    .position(|output| {
                        matches!(
                            output,
                            LifecycleOutput::DetachAttachedAnims { stable_id: 20 }
                        )
                    })
                    .unwrap();
                assert!(expiry < detach);
            }

            for output in frame.lifecycle_outputs {
                if let LifecycleOutput::ObjectPointerExpired { stable_id } = output {
                    input.category_navigation.pointer_expired(stable_id);
                }
            }
            assert_eq!(
                input.category_navigation.navigation_view(),
                (&[10, 30][..], Some(2), Some(1))
            );
            assert_eq!(
                input.type_select.selection_scope_view(),
                ("veterancy", true, None)
            );
            assert!(sim.entities().get(20).unwrap().is_object_alive());
            let next = sim
                .advance_app_frame(
                    &[],
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty(),
                )
                .unwrap();
            assert!(
                !next.lifecycle_outputs.iter().any(|output| {
                    matches!(output, LifecycleOutput::ObjectPointerExpired { .. })
                }),
                "frame facts drain once"
            );
        }
    }

    #[test]
    fn feedback_distinguishes_empty_snapshot_empty_band_and_selection() {
        let render = |has, count| {
            navigation_feedback(
                has,
                count,
                1500,
                "Critical",
                "Empty",
                "No %s",
                "%d %s worth %d",
            )
        };
        assert_eq!(render(false, 0), "Empty");
        assert_eq!(render(true, 0), "No CRITICAL");
        assert_eq!(render(true, 2), "2 CRITICAL worth 1500");
    }
}
