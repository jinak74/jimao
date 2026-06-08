use super::{DamageGate, ImmunityInputs};

pub(crate) fn evaluate_early_gates(g: &ImmunityInputs) -> Option<DamageGate> {

    if g.attacker_present && g.type_immune {
        return Some(DamageGate::Nullified {
            clear_damage: false,
        });
    }

    if g.invulnerable {
        return Some(DamageGate::Invulnerable);
    }

    if g.warping_out {
        return Some(DamageGate::Nullified { clear_damage: true });
    }
    None
}

pub(crate) fn evaluate_late_gates(g: &ImmunityInputs) -> DamageGate {

    if g.bunker_blocked {
        return DamageGate::Nullified { clear_damage: true };
    }

    if g.radiation_immune {
        return DamageGate::Nullified { clear_damage: true };
    }

    if g.psychic_immune {
        return DamageGate::Nullified { clear_damage: true };
    }

    if g.poison_immune {
        return DamageGate::Nullified { clear_damage: true };
    }

    if !g
        .ares_house_damage_allowed
        .unwrap_or(g.affects_allies || !g.attacker_present || !g.attacker_is_allied)
    {
        return DamageGate::Nullified { clear_damage: true };
    }

    if g.psychedelic {
        if g.source_house_is_allied || g.psionics_immune || g.target_is_building {
            return DamageGate::Nullified {
                clear_damage: false,
            };
        }
        return DamageGate::MindControlled;
    }
    DamageGate::Pass
}
