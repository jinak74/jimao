use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::intern::InternedId;
use crate::sim::power_system::PowerStates;

pub(super) fn activate(
    power_states: &mut PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
) {
    let Some(launch) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch())
    else {
        return;
    };
    power_states.house_mut(owner).activate_battery(
        launch.battery_power(),
        launch.battery_keep_online(),
        launch.battery_overpower(),
    );
}

pub(super) fn deactivate(
    power_states: &mut PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
) {
    let Some(launch) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch())
    else {
        return;
    };
    power_states.house_mut(owner).deactivate_battery(
        launch.battery_power(),
        launch.battery_keep_online(),
        launch.battery_overpower(),
    );
}
