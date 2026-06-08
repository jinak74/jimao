use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;

pub(crate) fn apply_unit_facing(
    entities: &mut EntityStore,
    updates: &[crate::sim::combat::UnitFacingUpdate],
    rules: &RuleSet,
    interner: &StringInterner,
    binary_frame: u32,
) {
    for update in updates {
        let id = update.entity_id;
        let Some(entity) = entities.get(id) else {
            continue;
        };
        let rot = interner
            .object_type(entity.type_ref(), rules)
            .map(|obj| obj.turret_rot)
            .unwrap_or(5);
        let before = UnitFacing::of(entity);
        let mut after = before;
        after.apply(update, rot, binary_frame);

        if after != before {
            let entity = entities
                .get_mut(id)
                .expect("a facing update's unit was just read");
            let initial_latch = entity.turret_rotation_latch.is_set();
            let latch = apply_steps(
                &mut entity.body_facing,
                entity.barrel_facing.as_mut(),
                update,
                initial_latch,
                rot,
                binary_frame,
            );
            entity.turret_rotation_latch.rotating = latch;
        }
    }
}

pub(crate) fn facing_rests(entity: &GameEntity, rot: i32, binary_frame: u32) -> bool {
    let before = UnitFacing::of(entity);
    if before.latch
        || before.hull.is_rotating(binary_frame)
        || before
            .barrel
            .is_some_and(|barrel| barrel.is_rotating(binary_frame))
    {
        return false;
    }
    let mut after = before;
    after.apply(
        &crate::sim::combat::UnitFacingUpdate {
            entity_id: 0,
            turret_destination: Some(entity.body_facing_current(binary_frame)),
            turret_spins: false,
            hull_destination: None,
            turret_destination_is_idle_return: true,
        },
        rot,
        binary_frame,
    );
    after == before
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct TurretRotationLatch {
    rotating: bool,
}

impl TurretRotationLatch {

    pub(crate) const fn is_set(self) -> bool {
        self.rotating
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, rotating: bool) {
        self.rotating = rotating;
    }
}

#[derive(Clone, Copy, PartialEq)]
struct UnitFacing {

    hull: crate::sim::movement::FacingClass,

    barrel: Option<crate::sim::movement::FacingClass>,

    latch: bool,
}

impl UnitFacing {

    fn of(entity: &GameEntity) -> Self {
        Self {
            hull: entity.body_facing,
            barrel: entity.barrel_facing,
            latch: entity.turret_rotation_latch.is_set(),
        }
    }

    fn apply(
        &mut self,
        update: &crate::sim::combat::UnitFacingUpdate,
        rot: i32,
        binary_frame: u32,
    ) {
        self.latch = apply_steps(
            &mut self.hull,
            self.barrel.as_mut(),
            update,
            self.latch,
            rot,
            binary_frame,
        );
    }
}

fn apply_steps(
    hull: &mut crate::sim::movement::FacingClass,
    mut barrel: Option<&mut crate::sim::movement::FacingClass>,
    update: &crate::sim::combat::UnitFacingUpdate,
    initial_latch: bool,
    rot: i32,
    binary_frame: u32,
) -> bool {

    if let Some(desired) = update.hull_destination {
        hull.set(desired, binary_frame);
        let raw_destination = hull.destination();
        if let Some(barrel) = barrel.as_deref_mut() {
            barrel.set_rot(rot);
            barrel.set(raw_destination, binary_frame);
        }
    }

    if let Some(desired) = update.turret_destination
        && !update.turret_destination_is_idle_return
        && let Some(barrel) = barrel.as_deref_mut()
    {
        barrel.set_rot(rot);
        barrel.set(desired, binary_frame);
    }

    if update.turret_spins {
        if let Some(barrel) = barrel.as_deref_mut() {
            let current = barrel.current(binary_frame);
            let destination = crate::sim::movement::turret::turret_spin_destination(current);
            barrel.set_rot(rot);
            barrel.set(destination, binary_frame);
        }
        return initial_latch;
    }

    let latch = barrel
        .as_deref()
        .is_some_and(|barrel| barrel.is_rotating(binary_frame));

    if let Some(desired) = update.turret_destination
        && update.turret_destination_is_idle_return
        && let Some(barrel) = barrel
    {
        barrel.set_rot(rot);
        barrel.set(desired, binary_frame);
    }
    latch
}
