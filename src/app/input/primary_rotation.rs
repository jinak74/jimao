use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{
    command_executed_by, preferred_local_owner_name, try_schedule_command,
};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::match_audio::QuietSound;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectCategory};
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::world::{ControlProjection, Simulation};

const CHECK_INTERVAL: u64 = 8;

const PRIMARY_SELECTED_EVA: &str = "EVA_PrimaryBuildingSelected";

type Kind = (FactoryType, bool);

#[derive(Debug)]
struct RotationGroup {
    kind: Kind,

    members: Vec<u64>,

    built: i64,

    initial: bool,

    pending: Option<(u64, u64)>,
}

struct Turn {
    kind: Kind,
    target: u64,
    built: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Admitted {

    Yes,

    NoRoom,

    Refused,
}

impl RotationGroup {
    fn turn(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Option<Turn> {
        if let Some((target, by)) = self.pending {

            if now < by && !sim.production().is_primary_factory(target) {
                return None;
            }
            self.pending = None;
        }

        if self.members.len() < 2 || sim.session().input_locked() {
            return None;
        }
        let primary = self
            .members
            .iter()
            .copied()
            .find(|&id| sim.production().is_primary_factory(id));
        self.initial &= primary.is_none();
        let built = built(sim, rules, owner, self.kind);
        if !self.initial && built == self.built {
            return None;
        }
        let target = next_primary(&self.members, primary)?;
        if !self.initial
            && !crate::sim::production::can_select_factory_primary(
                sim.entities(),
                sim.interner(),
                sim.production(),
                rules,
                target,
            )
        {
            return None;
        }
        Some(Turn {
            kind: self.kind,
            target,
            built,
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct PrimaryRotationState {
    groups: Vec<RotationGroup>,
}

pub(crate) fn next_primary(members: &[u64], primary: Option<u64>) -> Option<u64> {
    let next = match primary.and_then(|id| members.iter().position(|&member| member == id)) {
        Some(at) => members[(at + 1) % members.len()],
        None => *members.first()?,
    };
    (Some(next) != primary).then_some(next)
}

fn counted_as(kind: Kind) -> Option<ObjectCategory> {
    match kind.0 {
        FactoryType::InfantryType => Some(ObjectCategory::Infantry),
        FactoryType::UnitType => Some(ObjectCategory::Vehicle),
        FactoryType::AircraftType => Some(ObjectCategory::Aircraft),

        FactoryType::BuildingType => None,
    }
}

fn factory_kind(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<Kind> {
    let entity = sim.entities().get(id)?;
    if !entity.is_alive()
        || !control.can_manage_primary_house(entity.owner(), owner)
        || entity.category() != EntityCategory::Structure
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let kind = (object.factory_type()?, object.naval);
    counted_as(kind).map(|_| kind)
}

fn built(sim: &Simulation, rules: &RuleSet, owner: InternedId, kind: Kind) -> i64 {
    counted_as(kind)
        .and_then(|category| {
            sim.houses()
                .get(&owner)
                .map(|house| house.produced_total(rules, category, kind.1))
        })
        .unwrap_or(0)
}

impl PrimaryRotationState {

    fn toggle(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        selected: &[u64],
        now: u64,
    ) -> Option<(usize, Vec<Turn>)> {
        let control = sim.control_projection();
        let mut kinds: Vec<(Kind, Vec<u64>)> = Vec::new();
        for &id in selected {
            let Some(kind) = factory_kind(sim, &control, rules, id, owner) else {
                continue;
            };
            match kinds.iter_mut().find(|(seen, _)| *seen == kind) {
                Some((_, members)) => members.push(id),
                None => kinds.push((kind, vec![id])),
            }
        }
        if kinds.is_empty() {
            return None;
        }
        let mut rotating = 0;
        let mut turns = Vec::with_capacity(kinds.len());
        for (kind, members) in kinds {
            let at = self.groups.iter().position(|group| group.kind == kind);
            let old = at.map(|at| self.groups.remove(at));

            let same = old.as_ref().is_some_and(|group| {
                group.members.len() == members.len()
                    && members.iter().all(|id| group.members.contains(id))
            });
            if same || members.len() < 2 {
                if let Some(mut group) = old.filter(|group| group.pending.is_some()) {
                    group.members.clear();
                    self.groups.push(group);
                }
                continue;
            }
            rotating += members.len();
            let mut group = RotationGroup {
                kind,
                built: built(sim, rules, owner, kind),
                members,
                initial: true,
                pending: old.and_then(|group| group.pending),
            };
            turns.extend(group.turn(sim, rules, owner, now));
            self.groups.push(group);
        }
        Some((rotating, turns))
    }

    fn check(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Vec<Turn> {
        let control = sim.control_projection();
        let mut turns = Vec::new();
        self.groups.retain_mut(|group| {
            group
                .members
                .retain(|&id| factory_kind(sim, &control, rules, id, owner) == Some(group.kind));
            if group.members.len() < 2 {
                group.members.clear();
            }
            turns.extend(group.turn(sim, rules, owner, now));
            !group.members.is_empty() || group.pending.is_some()
        });
        turns
    }

    fn admit_turns(
        &mut self,
        turns: Vec<Turn>,
        until: u64,
        mut admit: impl FnMut(Command) -> Admitted,
    ) {
        for turn in turns {
            let Some(group) = self.groups.iter_mut().find(|group| group.kind == turn.kind) else {
                continue;
            };
            match admit(Command::TogglePrimaryFactory {
                entity_id: turn.target,
            }) {
                Admitted::Yes => {
                    group.built = turn.built;
                    group.initial = false;
                    group.pending = Some((turn.target, until));
                }
                Admitted::NoRoom => {

                }
                Admitted::Refused => {

                    group.built = turn.built;
                    group.initial = false;
                }
            }
        }
    }
}

fn send(
    match_state: &mut MatchState,
    rotation: &mut PrimaryRotationState,
    owner_name: &str,
    owner: InternedId,
    turns: Vec<Turn>,
    now: u64,
) {
    let until = command_executed_by(match_state, now);
    rotation.admit_turns(turns, until, |order| {

        let no_room = match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.available_local_command_slots() == 0);
        if try_schedule_command(match_state, owner_name, order).is_none() {
            return if no_room {
                Admitted::NoRoom
            } else {
                Admitted::Refused
            };
        }
        match_state.match_audio.quiet.expect(
            QuietSound::HouseEva {
                owner,
                event: PRIMARY_SELECTED_EVA,
            },
            now,
            until,
        );
        Admitted::Yes
    });
}

pub(crate) fn hotkey_pressed(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    let mut rotation = std::mem::take(&mut match_state.input.primary_rotation);
    let result = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let owner = sim.interner().get(&owner_name)?;
        let now = sim.session().tick();
        let selected = selected_stable_ids_in_order(
            Some(sim),
            Some(rules),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        let (rotating, turns) = rotation.toggle(sim, rules, owner, &selected, now)?;
        Some((owner, now, rotating, turns))
    });
    let rotating = result.map(|(owner, now, rotating, turns)| {
        send(match_state, &mut rotation, &owner_name, owner, turns, now);
        rotating
    });
    match_state.input.primary_rotation = rotation;
    if let Some(rotating) = rotating {
        crate::app::input::messages::post_primary_rotation(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            rotating,
        );
    }
}

pub(crate) fn frame_pass(match_state: &mut MatchState) {
    if match_state.input.primary_rotation.groups.is_empty() {
        return;
    }
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    let mut rotation = std::mem::take(&mut match_state.input.primary_rotation);
    let result = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let now = sim.session().tick();
        if now % CHECK_INTERVAL != 0 {
            return None;
        }
        let owner = sim.interner().get(&owner_name)?;
        let turns = rotation.check(sim, &runtime.resources.rules, owner, now);
        Some((owner, now, turns))
    });
    if let Some((owner, now, turns)) = result {
        send(match_state, &mut rotation, &owner_name, owner, turns, now);
    }
    match_state.input.primary_rotation = rotation;
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::app::input::commands::schedule_rules_command_in_sim;
    use crate::sim::command::CommandEnvelope;

    const OWNER: &str = "Americans";

    const E1_INDEX: i32 = 0;

    fn factories() -> (Simulation, RuleSet, InternedId, [u64; 4]) {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n\
             [BuildingTypes]\n0=GAPILE\n[InfantryTypes]\n0=E1\n\
             [GAPILE]\nFactory=InfantryType\nStrength=100\nOwner=Americans\n\
             [E1]\nCost=200\nStrength=100\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x0044_8160);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern(OWNER);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let ids = [(4, 4), (8, 4), (12, 4), (16, 4)]
            .map(|(x, y)| sim.spawn_object("GAPILE", OWNER, x, y, 0, &rules).unwrap());
        assert!(sim.production().is_primary_factory(ids[0]));
        assert!(!sim.production().is_primary_factory(ids[1]));
        (sim, rules, owner, ids)
    }

    fn fill_queue(sim: &mut Simulation, owner: InternedId) {
        let slots = sim.available_local_command_slots();
        let stop = sim.encode_stop_record(owner, 0).unwrap();
        let envelope = CommandEnvelope::synchronized(stop, sim.session().tick());
        assert!(sim.issue_local_commands(std::iter::repeat_n(envelope, slots)));
        assert_eq!(sim.available_local_command_slots(), 0);
    }

    fn finish_infantry(sim: &mut Simulation, owner: InternedId) {
        set_infantry_count(sim, owner, 1);
    }

    fn set_infantry_count(sim: &mut Simulation, owner: InternedId, count: i32) {
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_produced_count_for_test(ObjectCategory::Infantry, E1_INDEX, count);
    }

    fn admit(
        rotation: &mut PrimaryRotationState,
        sim: &mut Simulation,
        rules: &RuleSet,
        turns: Vec<Turn>,
    ) {
        rotation.admit_turns(turns, 100, |command| {
            if schedule_rules_command_in_sim(sim, rules, OWNER, command).is_some() {
                Admitted::Yes
            } else if sim.available_local_command_slots() == 0 {
                Admitted::NoRoom
            } else {
                Admitted::Refused
            }
        });
    }

    fn execute_only_toggle(sim: &mut Simulation, rules: &RuleSet, target: u64) {
        let due = sim.take_frame_commands_for_test();
        assert_eq!(due.len(), 1);
        assert_eq!(
            due[0].payload,
            Command::TogglePrimaryFactory { entity_id: target }
        );
        assert!(sim.apply_command(OWNER, &due[0].payload, Some(rules)));
        assert!(sim.production().is_primary_factory(target));
    }

    #[test]
    fn the_primary_passes_round_the_group_in_order() {
        let group = [7, 3, 9];
        assert_eq!(next_primary(&group, Some(7)), Some(3));
        assert_eq!(next_primary(&group, Some(9)), Some(7));
        assert_eq!(next_primary(&group, Some(42)), Some(7));
        assert_eq!(next_primary(&group, None), Some(7));
        assert_eq!(next_primary(&[5], Some(5)), None);
    }

    #[test]
    fn a_refused_completion_turn_retries_without_another_completion() {
        let (mut sim, rules, owner, [a, b, ..]) = factories();
        let mut rotation = PrimaryRotationState::default();

        let (_, turns) = rotation.toggle(&sim, &rules, owner, &[a, b], 0).unwrap();
        assert!(turns.is_empty());
        finish_infantry(&mut sim, owner);

        fill_queue(&mut sim, owner);
        let turns = rotation.check(&sim, &rules, owner, 8);
        assert_eq!(turns.len(), 1);
        admit(&mut rotation, &mut sim, &rules, turns);
        assert!(
            sim.take_frame_commands_for_test()
                .iter()
                .all(|envelope| !matches!(envelope.payload, Command::TogglePrimaryFactory { .. })),
            "the full queue refused the turn"
        );

        let turns = rotation.check(&sim, &rules, owner, 16);
        assert_eq!(turns.len(), 1);
        admit(&mut rotation, &mut sim, &rules, turns);
        execute_only_toggle(&mut sim, &rules, b);
    }

    #[test]
    fn a_completion_during_an_input_lock_rotates_after_unlock() {
        let (mut sim, rules, owner, [a, b, ..]) = factories();
        let mut rotation = PrimaryRotationState::default();
        rotation.toggle(&sim, &rules, owner, &[a, b], 0).unwrap();
        sim.session_mut_for_test().set_input_locked_for_test(true);
        finish_infantry(&mut sim, owner);
        let turns = rotation.check(&sim, &rules, owner, 8);
        admit(&mut rotation, &mut sim, &rules, turns);
        assert_eq!(sim.pending_local_command_count(), 0);

        sim.session_mut_for_test().set_input_locked_for_test(false);
        let turns = rotation.check(&sim, &rules, owner, 16);
        admit(&mut rotation, &mut sim, &rules, turns);
        execute_only_toggle(&mut sim, &rules, b);
    }

    #[test]
    fn a_refused_initial_turn_retries_without_a_completion() {
        let (mut sim, rules, owner, [_, a, b, _]) = factories();
        let mut rotation = PrimaryRotationState::default();

        fill_queue(&mut sim, owner);
        let (_, turns) = rotation.toggle(&sim, &rules, owner, &[a, b], 0).unwrap();
        assert_eq!(turns.len(), 1);
        admit(&mut rotation, &mut sim, &rules, turns);
        assert!(
            sim.take_frame_commands_for_test()
                .iter()
                .all(|envelope| !matches!(envelope.payload, Command::TogglePrimaryFactory { .. })),
            "the full queue refused the first order"
        );

        let turns = rotation.check(&sim, &rules, owner, 8);
        assert_eq!(turns.len(), 1);
        admit(&mut rotation, &mut sim, &rules, turns);
        execute_only_toggle(&mut sim, &rules, a);
    }

    #[test]
    fn replacing_or_disabling_a_group_cannot_repeat_an_admitted_toggle() {
        let (mut sim, rules, owner, [primary, a, b, c]) = factories();
        let mut rotation = PrimaryRotationState::default();

        let (_, turns) = rotation.toggle(&sim, &rules, owner, &[a, b], 0).unwrap();
        assert_eq!(turns.len(), 1);
        admit(&mut rotation, &mut sim, &rules, turns);
        assert_eq!(sim.pending_local_command_count(), 1);

        for selection in [&[a, c][..], &[c][..], &[a, c][..]] {
            let (_, turns) = rotation.toggle(&sim, &rules, owner, selection, 0).unwrap();
            assert!(
                turns.is_empty(),
                "no second order while the first is on its way"
            );
            admit(&mut rotation, &mut sim, &rules, turns);
            assert_eq!(sim.pending_local_command_count(), 1);
        }
        execute_only_toggle(&mut sim, &rules, a);
        assert!(!sim.production().is_primary_factory(primary));
        assert!(rotation.check(&sim, &rules, owner, 8).is_empty());
    }

    #[test]
    fn a_group_carries_on_when_its_order_never_landed() {
        let (mut sim, rules, owner, [a, b, ..]) = factories();
        let mut rotation = PrimaryRotationState::default();
        rotation.toggle(&sim, &rules, owner, &[a, b], 0).unwrap();
        finish_infantry(&mut sim, owner);

        let turns = rotation.check(&sim, &rules, owner, 8);
        assert_eq!(turns.len(), 1);
        admit(&mut rotation, &mut sim, &rules, turns);

        set_infantry_count(&mut sim, owner, 2);
        assert!(
            rotation.check(&sim, &rules, owner, 16).is_empty(),
            "the order on its way holds the group"
        );

        let turns = rotation.check(&sim, &rules, owner, 120);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].target, b);
    }

    #[test]
    fn a_permanently_refused_turn_is_not_offered_again() {
        let (mut sim, rules, owner, [_a, b, ..]) = factories();
        let mut rotation = PrimaryRotationState::default();
        rotation.toggle(&sim, &rules, owner, &[_a, b], 0).unwrap();
        finish_infantry(&mut sim, owner);

        let turns = rotation.check(&sim, &rules, owner, 8);
        assert_eq!(turns.len(), 1);
        rotation.admit_turns(turns, 100, |_command| Admitted::Refused);

        assert!(
            rotation.check(&sim, &rules, owner, 16).is_empty(),
            "a refused order is not offered again"
        );
        set_infantry_count(&mut sim, owner, 2);
        let turns = rotation.check(&sim, &rules, owner, 24);
        assert_eq!(turns.len(), 1, "the next finished object turns again");
        assert_eq!(turns[0].target, b);
    }
}
