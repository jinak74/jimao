use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
#[cfg(debug_assertions)]
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::SpeedRules;
use crate::sim::world::idle_sleep::IdleSleep;
use crate::sim::world::idle_sleep::extension_steps_unsorted;

impl Simulation {

    #[inline]
    pub(crate) fn quiet(&self, id: u64) -> bool {
        self.substrate.entities.is_quiet(id)
    }
}

pub(super) fn quiet_candidate(
    entities: &EntityStore,
    interner: &StringInterner,
    idle_sleep: &IdleSleep,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    speed: SpeedRules<'_>,
) -> Option<bool> {
    if extension_steps_unsorted(rules)
        || !idle_sleep.is_on()
        || entities.category_of(id) != Some(EntityCategory::Unit)
        || entities.is_quiet(id)
    {
        return None;
    }
    let frame = binary_frame;
    let entity = entities.get(id)?;
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| rests(entity, object, speed, frame, rules.ares()))
        .then(|| crate::sim::movement::motion_query::ground_process_rests(entity, frame))
}

#[cfg(debug_assertions)]
pub(super) fn check_quiet(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    if !entities.is_quiet(id) {
        return;
    }
    let frame = binary_frame;
    let entity = entities.get(id).expect("a quiet unit is stored");
    let object = interner
        .object_type(entity.type_ref(), rules)
        .expect("a quiet unit has its type");
    let speed = SpeedRules::new(rules, interner, houses);
    assert!(
        rests(entity, object, speed, frame, rules.ares()),
        "quiet unit {id} ({}) no longer rests on frame {frame}",
        interner.resolve(entity.type_ref())
    );
}

pub(crate) fn rests(
    entity: &GameEntity,
    object: &ObjectType,
    speed: SpeedRules<'_>,
    frame: u32,
    ares: bool,
) -> bool {
    entity.category() == EntityCategory::Unit

        && !object.is_gattling
        && !object.turret_spins

        && object.idle_rate == 0
        && !object.deploy_to_land

        && entity.attack_target.target().is_none()
        && entity.navigation.nav_com().is_none()

        && entity.health.current() == object.strength

        && !crate::sim::movement::motion_query::is_moving_now(entity, speed, frame)
        && !entity.move_sound.is_active()
        && entity.lifecycle.object_alive()
        && !entity.lifecycle.in_limbo()
        && !entity.death.is_dying()

        && !entity.needs_warp_ai()

        && entity.active_tube().is_none()
        && !entity.unit_death_counter.running()

        && entity.drain.is_idle()

        && entity
            .invulnerability
            .as_ref()
            .is_none_or(|curtain| !curtain.updates(frame as i32))

        && !entity.veterancy.rank_changed()
        && !crate::sim::rocking::updates(entity)
        && !entity.voxel_recoil_moves()
        && entity.door_rests()

        && entity.behind_anim().is_none()

        && !entity.is_falling_down()
        && !entity.falling_edge_pending()

        && !entity.navigation.destination_setter_owed()

        && entity.bomb().is_none()
        && entity.slave_manager().is_none()
        && entity.capture_manager().is_none()
        && entity.spawn_manager().is_none()
        && entity.cloak().is_none()
        && !super::techno_ai_cloak::cloak_producer_ticks(entity, object, ares)

        && entity.native_stage().rests()

        && entity.mission_leaf.foot_idle_entry_latch() == 0

        && entity.pending_entry().is_none()
        && entity.parasite.eater().is_none()

        && entity.miner().is_none_or(|miner| !miner.harvesting())

        && super::unit_post::facing_rests(entity, object.turret_rot, frame)
}
