use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;

#[cfg(all(test, tests_sim_superweapon))]
#[path = "money_tests.rs"]
mod tests;

pub(super) fn configuration_supported(sw: &SuperWeaponType) -> bool {
    sw.money_amount == 0
        || (!sw.pre_click
            && !sw.post_click
            && !matches!(
                sw.kind,
                SuperWeaponKind::ChronoSphere | SuperWeaponKind::ChronoWarp
            ))
}

pub(super) fn can_afford(houses: &Houses, owner: InternedId, sw: &SuperWeaponType) -> bool {
    can_transact(houses, owner, sw.money_amount)
}

pub(super) fn can_transact(houses: &Houses, owner: InternedId, amount: i32) -> bool {
    houses.get(&owner).is_some_and(|house| {
        amount > 0 || i64::from(house.economy().available_money()) >= -i64::from(amount)
    })
}

pub(super) fn settle(houses: &mut Houses, owner: InternedId, amount: i32) {
    if amount < 0 {

        let cost = amount.checked_neg().expect("admitted signed cost");
        crate::sim::credit_income::spend_money(houses, owner, cost);
    } else if amount > 0 {
        crate::sim::credit_income::add_credits(houses, owner, amount);
    }
}

pub(super) fn valid_target(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> bool {

    if sw
        .action
        .as_deref()
        .is_none_or(|action| action.eq_ignore_ascii_case("none"))
    {
        return true;
    }
    super::targeting::on_map(playfield_bounds, terrain, cell)
}

pub(super) fn admit(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    if can_afford(houses, owner, sw) {
        return true;
    }
    if houses.contains_key(&owner) {
        sound_events.emit(SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type });
    }
    false
}

pub(super) fn transact(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    if !admit(sound_events, houses, owner, sw_type, sw) {
        return false;
    }
    settle(houses, owner, sw.money_amount);
    true
}
