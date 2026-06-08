use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ares_veterancy::PromotedRank;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy::{LEVEL_ELITE, LEVEL_UNSAMPLED, LEVEL_VETERAN};
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::world::FrameChannel;
use crate::sim::world::entity_object_type;
use crate::sim::world::object_placement_scope_active;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

impl Simulation {

    pub(crate) fn update_ares_veterancy(
        &mut self,
        id: u64,
        silent: bool,
        flash: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let mut level = entity.veterancy.level();
        let cached = entity.veterancy.rank_cache();
        if cached == level {
            return;
        }

        if cached != LEVEL_UNSAMPLED
            && let Some(object) = entity_object_type(&self.interner, entity, rules)
        {
            let ext = object.ares_veterancy();
            if ext.include_passengers() {
                let raw = entity.veterancy.raw();

                let passengers = entity
                    .passenger_role()
                    .cargo()
                    .map(|cargo| cargo.passengers().to_vec())
                    .unwrap_or_default();
                for passenger in passengers {
                    let trainable = self
                        .substrate
                        .entities
                        .get(passenger)
                        .and_then(|entity| entity_object_type(&self.interner, entity, rules))
                        .is_some_and(|object| object.trainable);
                    if !trainable {
                        continue;
                    }
                    if let Some(entity) = self.substrate.entities.get_mut(passenger) {
                        entity.veterancy.inherit_raw(raw);
                    }
                    self.update_ares_veterancy(passenger, true, false, rules, effects);
                }
            }
            let rank = match level {
                LEVEL_VETERAN => Some(PromotedRank::Veteran),
                LEVEL_ELITE => Some(PromotedRank::Elite),
                _ => None,
            };
            if let Some(rank) = rank {
                let elite = rank == PromotedRank::Elite;
                let global_sound = if elite {
                    rules.general.upgrade_elite_sound.as_deref()
                } else {
                    rules.general.upgrade_veteran_sound.as_deref()
                };

                let sound = object
                    .promotion_sound_override(elite)
                    .unwrap_or(global_sound);
                let flash_frames = ext.flash(rank).unwrap_or(if elite {
                    rules.general.elite_flash_timer
                } else {
                    rules.ares_veterancy().veteran_flash_timer()
                });
                let eva = object.promotion_eva(elite);
                if let Some(target) = ext.promote_type(rank).cloned()
                    && self.convert_techno_type(id, &target, rules, effects)
                    && let Some(entity) = self.substrate.entities.get_mut(id)
                    && entity.veterancy.add_promotion_experience(
                        ext.promote_experience(rank),
                        rules.general.veteran_cap,
                    )
                {
                    level = entity.veterancy.level();
                    entity.recompute_ares_attached_stats(rules, &self.interner);
                }
                if !silent {
                    emit_ares_promotion(
                        &self.substrate.entities,
                        &mut self.interner,
                        &mut self.sound_events,
                        self.resolved_terrain.as_ref(),
                        id,
                        sound,
                        eva,
                    );
                }
                if flash
                    && flash_frames > 0
                    && let Some(entity) = self.substrate.entities.get_mut(id)
                {
                    entity.flashing.start(flash_frames);
                }
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.veterancy.store_level(level);
        }

    }
}

fn emit_ares_promotion(
    entities: &EntityStore,
    interner: &mut StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    sound: Option<&str>,
    eva: Option<&str>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let type_id = entity.type_ref();
    let source = entity
        .passenger_role()
        .transporter()
        .and_then(|transporter| entities.get(transporter))
        .unwrap_or(entity);
    let world = crate::sim::movement::ground_pose::object_location(source, terrain).into();
    let sound_id = sound.map(|name| interner.intern(name));
    let eva = eva.map(|name| interner.intern(name));
    sounds.emit(SimSoundEvent::UnitPromoted {
        owner,
        sound_id,
        type_id,
        world,
        eva,
    });
}

pub(crate) fn update_ares_academy_membership(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    added: bool,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure
        || (!added && !entity.lifecycle.cell_marked())
        || !entity_object_type(interner, entity, rules)
            .is_some_and(|object| object.academy().is_academy())
    {
        return;
    }
    let owner = entity.owner();
    if let Some(house) = houses.get_mut(&owner) {
        house.update_ares_academy(id, added);
    }
}

pub(crate) fn apply_ares_academy(
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    houses: &Houses,
    techno: &mut crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) {
    use crate::map::entities::EntityCategory;
    use crate::rules::ares_veterancy::AcademyClass;
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
    if object_placement_scope_active(object_placement_scope_depth) || !object.trainable {
        return;
    }
    let Some(house) = houses.get(&techno.owner()) else {
        return;
    };
    let class = match techno.category() {
        EntityCategory::Infantry => AcademyClass::Infantry,
        EntityCategory::Aircraft => AcademyClass::Aircraft,
        EntityCategory::Structure => AcademyClass::Building,
        EntityCategory::Unit if object.considered_aircraft => AcademyClass::Aircraft,
        EntityCategory::Unit if object.organic => AcademyClass::Infantry,
        EntityCategory::Unit => AcademyClass::Vehicle,
    };
    let reference = crate::rules::superweapon_type::TechnoTypeReference {
        category: object.category,
        id: object.id.clone(),
    };
    let mut bonus = NativeF64Bits::POSITIVE_ZERO;
    for &academy in house.ares_academies() {
        let Some(candidate) = entities
            .get(academy)
            .and_then(|building| entity_object_type(interner, building, rules))
            .and_then(|building| building.academy().bonus_for(&reference, class))
        else {
            continue;
        };
        if X87::compare(X87::load_f64(candidate), X87::load_f64(bonus))
            == MaskedX87Ordering::Greater
        {
            bonus = candidate;
        }
    }
    techno
        .veterancy
        .apply_academy_bonus(bonus, rules.general.veteran_cap);
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_veterancy_tests.rs"]
mod tests;
