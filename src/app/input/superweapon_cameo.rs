use super::state::MatchInputState;
use crate::app::types::TargetingMode;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperWeaponView;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SuperWeaponClick {
    None,
    Refused,
    Target,
    Launch(InternedId),
}

impl SuperWeaponClick {

    pub(crate) fn gui_sound(self) -> bool {
        self != Self::None
    }
}

pub(crate) fn press(
    input: &mut MatchInputState,
    gadgets: &mut SidebarGadgetState,
    view: Option<&SuperWeaponView>,
    action: Option<&str>,
    right: bool,
) -> SuperWeaponClick {
    if right {
        if input
            .targeting_mode
            .as_ref()
            .and_then(TargetingMode::as_super_weapon)
            .is_some()
        {
            input.targeting_mode = None;
        }
        return SuperWeaponClick::None;
    }
    let Some(view) = view else {
        return SuperWeaponClick::None;
    };

    if !view.can_fire || !view.can_afford || view.constraints_blocked {
        return SuperWeaponClick::Refused;
    }
    if view.ares_refusal.is_some() {
        return SuperWeaponClick::Refused;
    }

    if view.use_ai_targeting || !action.is_some_and(|action| !action.eq_ignore_ascii_case("none")) {
        return SuperWeaponClick::Launch(view.type_id);
    }
    input.targeting_mode = Some(TargetingMode::SuperWeapon(view.display_name.clone()));
    input.building_placement_preview = None;
    gadgets.disable_cursor_modes();
    SuperWeaponClick::Target
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "superweapon_cameo_tests.rs"]
mod tests;
