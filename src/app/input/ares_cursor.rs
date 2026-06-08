use crate::app::input::cursor::ActionQuery;
use crate::app::input::entity_pick::HoverObject;
use crate::app::types::{CursorFeedbackKind, CursorId};
use crate::rules::ares_mouse_cursor::{MouseCursors, index};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;

pub(crate) mod action {
    pub(crate) const NONE: u8 = 0x00;
    pub(crate) const MOVE: u8 = 0x01;
    pub(crate) const NO_MOVE: u8 = 0x02;
    pub(crate) const ENTER: u8 = 0x03;
    pub(crate) const SELF_DEPLOY: u8 = 0x04;
    pub(crate) const ATTACK: u8 = 0x05;
    pub(crate) const HARVEST: u8 = 0x06;
    pub(crate) const SELECT: u8 = 0x07;
    pub(crate) const CAPTURE: u8 = 0x09;

    pub(crate) const REPAIR: u8 = 0x0B;
    pub(crate) const SABOTAGE: u8 = 0x10;
    pub(crate) const TOTE: u8 = 0x11;
    pub(crate) const GUARD_AREA: u8 = 0x1A;
    pub(crate) const HEAL: u8 = 0x1B;
    pub(crate) const DAMAGE: u8 = 0x1C;
    pub(crate) const GREPAIR: u8 = 0x1D;
    pub(crate) const NO_DEPLOY: u8 = 0x1E;
    pub(crate) const NO_ENTER: u8 = 0x1F;
    pub(crate) const NO_GREPAIR: u8 = 0x20;
    pub(crate) const TOGGLE_POWER: u8 = 0x21;
    pub(crate) const NO_TOGGLE_POWER: u8 = 0x22;
    pub(crate) const AREA_ATTACK: u8 = 0x34;
    pub(crate) const IVAN_BOMB: u8 = 0x35;
    pub(crate) const NO_IVAN_BOMB: u8 = 0x36;
    pub(crate) const DETONATE: u8 = 0x37;
    pub(crate) const DISARM_BOMB: u8 = 0x39;
    pub(crate) const ATTACK_MOVE_NAV: u8 = 0x3E;
    pub(crate) const DEMOLISH: u8 = 0x40;
    pub(crate) const AIRSTRIKE: u8 = 0x47;
}

const TABLE_LEN: usize = 0x4A;

pub(crate) fn draws_through_list(rules: &RuleSet) -> bool {
    rules.ares() || rules.ares_form()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CursorOverrides {

    table: [i32; TABLE_LEN],

    answered_capture: bool,
}

impl Default for CursorOverrides {

    fn default() -> Self {
        Self {
            table: [0; TABLE_LEN],
            answered_capture: false,
        }
    }
}

impl CursorOverrides {

    pub(crate) fn set_cursor(&mut self, cursor: i32, action: u8) {
        if let Some(entry) = self.table.get_mut(usize::from(action) + 1) {
            *entry = cursor;
        }
    }

    pub(crate) fn note_capture(&mut self) {
        self.answered_capture = true;
    }

    fn override_for(&self, action: u8) -> Option<i32> {
        self.table
            .get(usize::from(action) + 1)
            .copied()
            .filter(|&cursor| cursor != 0)
    }

    pub(crate) fn cursor_from_action(
        &self,
        action: u8,
        shrouded: bool,
        lead_moves_to_shroud: bool,
    ) -> i32 {
        let action = if shrouded {
            shrouded_action(action, lead_moves_to_shroud)
        } else {
            action
        };
        self.override_for(action)
            .unwrap_or_else(|| action_cursor(action))
    }

    fn native_action(&self, kind: CursorFeedbackKind, selected_count: usize) -> Option<u8> {
        use CursorFeedbackKind as Kind;
        use action::*;
        Some(match kind {
            Kind::Default => NONE,
            Kind::Select | Kind::FriendlyUnit | Kind::FriendlyStructure => SELECT,
            Kind::Move => MOVE,
            Kind::AttackMove => ATTACK_MOVE_NAV,
            Kind::GuardArea => GUARD_AREA,
            Kind::EnemyUnit | Kind::EnemyStructure => ATTACK,
            Kind::EnemyOutOfRange if selected_count == 1 => ATTACK,
            Kind::EnemyOutOfRange | Kind::Harvest => HARVEST,
            Kind::Invalid => NO_MOVE,
            Kind::NoIvanBomb => NO_IVAN_BOMB,
            Kind::Enter if self.answered_capture => CAPTURE,
            Kind::Enter => ENTER,
            Kind::EnterTunnel => 0x23,
            Kind::Grind => REPAIR,
            Kind::NoEnter => NO_ENTER,
            Kind::Tote => TOTE,
            Kind::Heal => HEAL,
            Kind::EngineerDamage => DAMAGE,
            Kind::RepairAction(true) => GREPAIR,
            Kind::RepairAction(false) => NO_GREPAIR,
            Kind::Demolish => SABOTAGE,
            Kind::WeaponDemolish => DEMOLISH,
            Kind::AirStrike => AIRSTRIKE,
            Kind::IvanBomb => IVAN_BOMB,
            Kind::DisarmBomb => DISARM_BOMB,
            Kind::Detonate => DETONATE,
            Kind::Deploy => SELF_DEPLOY,
            Kind::NoDeploy => NO_DEPLOY,
            Kind::TogglePower(true) => TOGGLE_POWER,
            Kind::TogglePower(false) => NO_TOGGLE_POWER,

            _ => return None,
        })
    }
}

fn shrouded_action(action: u8, lead_moves_to_shroud: bool) -> u8 {
    match action {
        0x02 if lead_moves_to_shroud => 0x01,
        0x03
        | 0x04
        | 0x06..=0x09
        | 0x0B
        | 0x10
        | 0x12
        | 0x13
        | 0x15..=0x19
        | 0x1C
        | 0x1D
        | 0x23
        | 0x30
        | 0x34..=0x38
        | 0x3A
        | 0x3B
        | 0x40
        | 0x47 => 0x00,
        0x05 => 0x01,
        0x0A | 0x20 => 0x0F,
        0x0C | 0x0D => 0x0E,
        0x21 => 0x22,
        0x24 => 0x1F,
        0x28 => 0x27,
        0x3D => 0x07,
        0x41 => 0x29,
        other => other,
    }
}

fn action_cursor(action: u8) -> i32 {
    match action {
        0x01 => index::MOVE,
        0x02 | 0x36 => index::NO_MOVE,
        0x03 | 0x09 | 0x0B | 0x23 => index::ENTER,
        0x04 | 0x34 => index::DEPLOY,
        0x05 => index::ATTACK,
        0x06 => index::ATTACK_OUT_OF_RANGE,
        0x07 | 0x08 | 0x3D => 0x11,
        0x0A => 0x22,
        0x0C => 0x1E,
        0x0D => 0x1F,
        0x0E => 0x20,
        0x0F | 0x20 => 0x23,
        0x10 | 0x40 => 0x34,
        0x11 => index::TOTE,
        0x14 => index::NUKE,
        0x1A => 0x16,
        0x1B | 0x2A..=0x2F | 0x31..=0x33 => index::DISALLOWED,
        0x1D => index::REPAIR,
        0x1E => index::NO_DEPLOY,
        0x1F => index::NO_ENTER,
        0x21 => index::TOGGLE_POWER,
        0x22 => index::NO_TOGGLE_POWER,
        0x25 => index::IRON_CURTAIN,
        0x26 => index::LIGHTNING_STORM,
        0x27 | 0x28 => index::CHRONOSPHERE,
        0x29 | 0x41 => index::PARA_DROP,
        0x35 => index::IVAN_BOMB,
        0x37 | 0x38 => index::DETONATE,
        0x39 => 0x3B,
        0x3C => 0x4E,
        0x3E | 0x3F => 0x47,
        0x42 => index::PSYCHIC_DOMINATOR,
        0x43 => index::SPY_PLANE,
        0x44 => index::GENETIC_MUTATOR,
        0x45 => index::FORCE_SHIELD,
        0x46 => index::NO_FORCE_SHIELD,
        0x47 => 0x52,
        0x48 => index::PSYCHIC_REVEAL,
        _ => index::DEFAULT,
    }
}

pub(crate) fn tactical(
    kind: CursorFeedbackKind,
    overrides: &CursorOverrides,
    selected_count: usize,
    rules: Option<&RuleSet>,
) -> CursorFeedbackKind {
    let (Some(action), Some(rules)) = (
        overrides.native_action(kind, selected_count),
        rules.filter(|rules| rules.ares()),
    ) else {
        return kind;
    };
    let cursors = rules.ares_mouse_cursors();
    let cursor = overrides.cursor_from_action(action, false, false);
    let (Ok(index), Some(drawn_set)) = (u16::try_from(cursor), drawn(cursors, cursor, false))
    else {
        return kind;
    };
    let stock = crate::app::input::cursor::cursor_id_for_feedback(kind)
        .and_then(crate::render::cursor_atlas::vanilla_row)
        .and_then(|(row, mini)| drawn(cursors, i32::from(row), mini));
    if stock == Some(drawn_set) {
        kind
    } else {
        CursorFeedbackKind::AresAction(index)
    }
}

fn drawn(cursors: &MouseCursors, cursor: i32, mini: bool) -> Option<[i32; 5]> {
    let entry = cursors.get(cursor)?;
    let (frame, count) = if mini && entry.mini_frame >= 0 {
        (entry.mini_frame, entry.mini_count)
    } else {
        (entry.frame, entry.count)
    };
    Some([frame, count, entry.interval, entry.hot_x, entry.hot_y])
}

pub(crate) fn radar_action(
    query: &ActionQuery<'_>,
    kind: CursorFeedbackKind,
    overrides: &CursorOverrides,
    vanilla: Option<crate::app::input::radar::RadarAction>,
) -> Option<crate::app::input::radar::RadarAction> {
    if !query.rules.is_some_and(|rules| rules.ares()) {
        return vanilla;
    }
    let Some(action) = overrides.native_action(kind, query.selected.len()) else {
        return vanilla;
    };
    let Some(cursor) = overrides.override_for(action) else {
        return vanilla;
    };
    let cursors = query.rules?.ares_mouse_cursors();
    if cursors.get(cursor)?.mini_frame < 0 {
        return None;
    }
    let lead = query.lead_moves_to_shroud();
    let (main, shrouded) = (
        overrides.cursor_from_action(action, false, lead),
        overrides.cursor_from_action(action, true, lead),
    );
    let stock = |shrouded: bool| {
        let (row, mini) =
            crate::render::cursor_atlas::vanilla_row(vanilla?.cursor(shrouded, lead))?;
        drawn(cursors, i32::from(row), mini)
    };
    if vanilla.is_some()
        && stock(false) == drawn(cursors, main, true)
        && stock(true) == drawn(cursors, shrouded, true)
    {
        return vanilla;
    }
    Some(crate::app::input::radar::RadarAction::Ares { main, shrouded })
}

pub(crate) fn super_weapon_cursor(rules: &RuleSet, section: &str, allowed: bool) -> Option<i32> {
    if !rules.ares_form() {
        return None;
    }
    let cursors = rules.ares_super_weapon_cursors(section)?;
    Some(if allowed {
        cursors.cursor
    } else {
        cursors.no_cursor
    })
}

pub(crate) fn radar_super_weapon(
    query: &ActionQuery<'_>,
    armed: usize,
    cell: (u16, u16),
    vanilla: Option<crate::app::input::radar::RadarAction>,
) -> Option<Option<crate::app::input::radar::RadarAction>> {
    let rules = query.rules.filter(|rules| rules.ares_form())?;
    let section = rules.super_weapon_order.get(armed)?;
    rules.ares_super_weapon_cursors(section)?;
    let allowed = query
        .viewer
        .zip(query.sim.interner().get(section))
        .is_some_and(|(viewer, sw_type)| {
            query
                .sim
                .super_weapon_target_check(rules, viewer, sw_type, cell, false)
                .is_ok()
        });
    let cursor = super_weapon_cursor(rules, section, allowed)?;
    let cursors = rules.ares_mouse_cursors();
    if cursors.get(cursor).is_none_or(|entry| entry.mini_frame < 0) {
        return Some(None);
    }
    let stock = vanilla.and_then(|vanilla| {
        let (row, mini) = crate::render::cursor_atlas::vanilla_row(vanilla.cursor(false, false))?;
        drawn(cursors, i32::from(row), mini)
    });
    let launches_armed = matches!(
        vanilla,
        Some(crate::app::input::radar::RadarAction::SuperWeapon(stock))
            if rules
                .super_weapon(section)
                .is_some_and(|sw| sw.has_action(stock.action_name()))
    );
    if allowed && launches_armed && stock.is_some() && stock == drawn(cursors, cursor, true) {
        return Some(vanilla);
    }
    Some(Some(
        crate::app::input::radar::RadarAction::AresSuperWeapon {
            cursor,
            launch: allowed,
        },
    ))
}

pub(crate) fn what_action_entry(
    query: &ActionQuery<'_>,
    best_id: Option<u64>,
    hover_object: Option<HoverObject>,
) -> CursorOverrides {
    let mut overrides = CursorOverrides::default();
    let (Some(actor_id), Some(rules)) = (best_id, query.rules) else {
        return overrides;
    };
    let sim = query.sim;
    let cursors_of = |id: u64| {
        sim.entities()
            .get(id)
            .and_then(|entity| sim.interner().object_type(entity.type_ref(), rules))
            .map(|object| *object.ares_cursors())
    };
    let Some(actor) = cursors_of(actor_id) else {
        return overrides;
    };

    if hover_object
        .and_then(HoverObject::techno)
        .is_some_and(|hover| {
            crate::app::input::context_order::ares_emp_deployer_refuses_itself(
                sim,
                rules,
                actor_id,
                hover.stable_id,
            )
        })
    {
        return overrides;
    }
    overrides.set_cursor(actor.move_, action::MOVE);
    overrides.set_cursor(actor.no_move, action::NO_MOVE);
    let Some(target_id) = hover_object
        .and_then(HoverObject::techno)
        .map(|hover| hover.stable_id)
    else {
        return overrides;
    };
    if let Some(target) = cursors_of(target_id) {
        overrides.set_cursor(target.enter, action::REPAIR);
        overrides.set_cursor(target.enter, action::ENTER);
        overrides.set_cursor(target.no_enter, action::NO_ENTER);
    }
    if target_id == actor_id && query.selected.len() == 1 {
        overrides.set_cursor(actor.deploy, action::AREA_ATTACK);
        overrides.set_cursor(actor.deploy, action::SELF_DEPLOY);
        overrides.set_cursor(actor.no_deploy, action::NO_DEPLOY);
        let bunker = sim
            .entities()
            .get(actor_id)
            .filter(|entity| entity.category() == crate::map::entities::EntityCategory::Unit)
            .and_then(|entity| entity.bunker.link().installed_in());
        if let Some(bunker) = bunker.and_then(cursors_of) {
            overrides.set_cursor(bunker.deploy, action::SELF_DEPLOY);
        }
    }
    overrides
}

pub(crate) fn what_action_attack(
    query: &ActionQuery<'_>,
    best_id: Option<u64>,
    target: TargetKind,
    kind: CursorFeedbackKind,
    overrides: &mut CursorOverrides,
) {
    let out_of_range = match kind {
        CursorFeedbackKind::EnemyUnit | CursorFeedbackKind::EnemyStructure => false,
        CursorFeedbackKind::EnemyOutOfRange => true,
        _ => return,
    };
    let (Some(actor_id), Some(rules)) = (best_id, query.rules) else {
        return;
    };
    overrides.set_cursor(
        attack_cursor(query, rules, actor_id, target, false),
        action::ATTACK,
    );
    if out_of_range && query.selected.len() == 1 {
        overrides.set_cursor(
            attack_cursor(query, rules, actor_id, target, true),
            action::ATTACK,
        );
    }
}

fn attack_cursor(
    query: &ActionQuery<'_>,
    rules: &RuleSet,
    actor_id: u64,
    target: TargetKind,
    out_of_range: bool,
) -> i32 {
    use crate::sim::combat::combat_weapon::{
        attacker_facts, get_weapon, select_weapon_against_in_query,
    };
    let sim = query.sim;
    let weapon = sim.entities().get(actor_id).and_then(|actor| {
        let object = sim.interner().object_type(actor.type_ref(), rules)?;
        let (weapon, _) = select_weapon_against_in_query(
            rules,
            actor,
            object,
            &attacker_facts(actor, object),
            Some(&target),
            sim.entities(),
            sim.terrain_objects(),
            sim.overlay_grid(),
            sim.session().binary_frame(),
            sim.interner(),
            None,
            Some(sim.house_alliances()),
        )?;
        get_weapon(actor, object, weapon, sim.entities(), rules, sim.interner())
    });
    match (weapon, out_of_range) {
        (Some(weapon), false) => weapon.ares_cursors.attack,
        (Some(weapon), true) => weapon.ares_cursors.attack_out_of_range,
        (None, false) => index::ATTACK,
        (None, true) => index::ATTACK_OUT_OF_RANGE,
    }
}

pub(crate) fn infiltration(
    sim: &crate::sim::world::Simulation,
    rules: &RuleSet,
    infantry_id: u64,
    building_id: u64,
    overrides: &mut CursorOverrides,
) {
    use crate::sim::world::InfiltrateAction;
    if !rules.ares() {
        return;
    }
    match sim.infiltrate_action(infantry_id, building_id, rules) {
        InfiltrateAction::Spy => {
            if let Some(building) = sim
                .entities()
                .get(building_id)
                .and_then(|entity| sim.interner().object_type(entity.type_ref(), rules))
            {
                overrides.set_cursor(building.ares_cursors().spy, action::CAPTURE);
            }
        }
        InfiltrateAction::Sabotage => overrides.set_cursor(index::SABOTAGE, action::CAPTURE),
        _ => {}
    }
    overrides.note_capture();
}

pub(crate) fn cursor_id(cursor: i32, mini: bool) -> CursorId {
    u16::try_from(cursor).map_or(CursorId::Default, |index| CursorId::Ares { index, mini })
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "ares_cursor_tests.rs"]
mod tests;
