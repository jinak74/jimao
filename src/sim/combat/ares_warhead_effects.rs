use crate::rules::{
    overlay_types::OverlayTypeRegistry, ruleset::RuleSet, warhead_type::WarheadType,
};
use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
use crate::sim::combat::{DeathEffects, EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::game_entity::ares_cell_spread_items;
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::superweapon::invulnerability::{
    InvulnKind, ares_curtain_duration, ares_curtain_time_left, ares_write_curtain_timer,
};
use crate::sim::world::{FrameEffects, Simulation};

impl Simulation {

    pub(crate) fn apply_ares_iron_curtain_detonation(
        &mut self,
        run: &mut ReceiverRun<'_>,
        coordinate: ProjectileCoord,
        source_house: Option<InternedId>,
        warhead: &WarheadType,
        weapon_damage: i32,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut DeathEffects,
    ) {
        let Some(extension) = warhead.ares_rules() else {
            return;
        };
        let (duration, cap) = extension.combat().iron_curtain();
        if duration == 0 {
            return;
        }
        let warhead_ref = self.interner.intern(&warhead.id);
        for target in ares_cell_spread_items(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            coordinate,
            warhead.cell_spread_f64,
            rules,
        ) {
            let Some(victim) = self.substrate.entities.get(target) else {
                continue;
            };
            if victim.lifecycle.in_limbo()
                || !victim.lifecycle.object_alive()
                || victim.health.current() == 0
            {
                continue;
            }
            let allied = source_house.is_some_and(|source| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&self.house_alliances),
                    &self.interner,
                    source,
                    victim.owner(),
                )
            });
            if !extension.can_affect_house(
                source_house.is_some(),
                source_house == Some(victim.owner()),
                allied,
                warhead.affects_allies,
            ) {
                continue;
            }
            let Some(object) = self.interner.object_type(victim.type_ref(), rules) else {
                continue;
            };
            let verses = f64::from_bits(warhead.interaction(object.armor_id()).multiplier().bits());
            if verses.abs() < 0.001 {
                continue;
            }
            let duration = if duration > 0 {
                ares_curtain_duration(Some(object), duration, InvulnKind::IronCurtain, true)
            } else {
                duration
            };
            let frame = self.session.binary_frame();
            let old = ares_curtain_time_left(victim, frame);
            let new = crate::sim::timer::ares_capped_duration(old, duration, cap);
            if old > 0 {
                if let Some(victim) = self.substrate.entities.get_mut(target) {
                    ares_write_curtain_timer(victim, frame, (new > 0).then_some(new), new > 0);
                }
                continue;
            }
            if new <= 0 {
                continue;
            }
            if weapon_damage != 0 {
                let event = EntityDamageEvent::direct_receiver(
                    target,
                    weapon_damage,
                    0,
                    RAD_NO_ATTACKER,
                    source_house,
                    warhead_ref,
                    ReceiverCallFlags {
                        ignore_defenses: true,
                        arg6: false,
                    },
                );

                let mut pings = Vec::new();
                let death = commit_entities(
                    self,
                    run,
                    &[event],
                    None,
                    rules,
                    overlay_registry,
                    &mut pings,
                );
                effects.append(death);
                effects.under_attack_events.append(&mut pings);
            }
            let Some(category) = self
                .substrate
                .entities
                .get(target)
                .filter(|victim| victim.lifecycle.object_alive())
                .map(|victim| victim.category())
            else {
                continue;
            };
            crate::sim::superweapon::iron_curtain::curtain_object(
                &mut self.substrate,
                &mut self.interner,
                self.session.binary_frame(),
                rules,
                target,
                category,
                source_house,
                new,
            );
            self.apply_call_follow_ups(rules, run.effects());
            if let Some(victim) = self.substrate.entities.get_mut(target) {
                ares_write_curtain_timer(victim, self.session.binary_frame(), Some(new), false);
            }
        }
    }

    pub(crate) fn apply_ares_perma_mc_detonation(
        &mut self,
        target: Option<u64>,
        source_house: Option<InternedId>,
        warhead: &WarheadType,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !warhead
            .ares_combat()
            .is_some_and(|combat| combat.mind_control_permanent())
        {
            return false;
        }
        let (Some(house), Some(target)) = (source_house, target) else {
            return false;
        };

        if !self.substrate.entities.contains(target) {
            return false;
        }
        self.ares_apply_perma_mc(target, house, rules, overlay_registry, effects)
    }
}
