use super::*;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::superweapon::{SuperWeaponInstance, superweapon_views_for_owner};
use crate::sim::world::Simulation;
use crate::ui::sidebar::{self, SidebarAction, SidebarChromeLayoutSpec, SidebarItem, SidebarTab};

fn sidebar_item(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    section: &str,
) -> SidebarItem {
    let views = superweapon_views_for_owner(sim, rules, &owner);
    let cameos = sidebar::cameo_order::CameoStrips::layout_fixture(&[], &[], &views);
    let view = sidebar::build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        sidebar::SidebarFrame::native(800, 600),
        SidebarTab::Defense,
        0,
        0,
        0,
        None,
        &[],
        &[],
        &[],
        None,
        Some(sim.interner()),
        &views,
        &SidebarGadgetState::default(),
        None,
        None,
        None,
        None,
        [None; 2],
        &cameos,
    );
    view.items
        .into_iter()
        .find(|item| item.super_weapon_section.as_deref() == Some(section))
        .expect("visible Super cameo")
}

fn gadget_press(item: &SidebarItem, right: bool) -> SidebarAction {
    let r = item.rect;
    let rect = jimao_gui::Rect::new(r.x as i32, r.y as i32, r.w as i32, r.h as i32);
    let (slot, right_marker) = crate::app::input::chrome_input::press_cameo(
        &[rect],
        r.x as i32 + 2,
        r.y as i32 + 2,
        right,
    )
    .expect("the cameo fires on the press");
    assert_eq!(slot, 0, "the one cameo, id ID_CAMEO_BASE");
    sidebar::hit_test_item(item, right_marker, false)
}

#[path = "superweapon_cameo_retail_tests.rs"]
mod retail_tests;

#[test]
fn use_ai_targeting_cameo_launches_immediately_through_the_normal_press_owner() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for automatic in [false, true] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[SuperWeaponTypes]\n0=Strike\n[Strike]\nType=GenericWarhead\n\
             SW.AITargeting=NoTarget\nSW.UseAITargeting={}\n",
            if automatic { "yes" } else { "no" }
        )))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 0,
            ));
        let id = sim.intern("Strike");
        let mut instance = SuperWeaponInstance::new(id, owner, 0);
        instance.set_is_active_for_test(true);
        instance.set_is_ready_for_test(true);
        sim.super_weapons_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(id, instance);
        let item = sidebar_item(&sim, &rules, owner, "Strike");
        assert!(matches!(
            gadget_press(&item, false),
            SidebarAction::SuperWeaponPress { right: false, .. }
        ));
        let views = superweapon_views_for_owner(&sim, &rules, &owner);
        let mut input = MatchInputState::new(Default::default());
        let result = press(
            &mut input,
            &mut SidebarGadgetState::default(),
            views.first(),
            rules.super_weapon("Strike").unwrap().action.as_deref(),
            false,
        );
        assert_eq!(
            result,
            if automatic {
                SuperWeaponClick::Launch(id)
            } else {
                SuperWeaponClick::Target
            }
        );
        assert_eq!(input.targeting_mode.is_none(), automatic);
    }
}

#[test]
fn ares_drop_cameos_arm_the_paradrop_cursor() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (kind, action) in [
        ("UnitDelivery", ""),
        ("UnitDelivery", "Action=Custom\n"),
        ("AmerParaDrop", "Action=Custom\n"),
        ("ParaDrop", ""),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[SuperWeaponTypes]\n0=Delivery\n[Delivery]\nType={kind}\n{action}"
        )))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        let id = sim.intern("Delivery");
        let mut instance = SuperWeaponInstance::new(id, owner, 0);
        instance.set_is_active_for_test(true);
        instance.set_is_ready_for_test(true);
        sim.super_weapons_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(id, instance);
        let item = sidebar_item(&sim, &rules, owner, "Delivery");
        let SidebarAction::SuperWeaponPress { section, right } = gadget_press(&item, false) else {
            panic!("the {kind} cameo did not forward the click");
        };
        let views = superweapon_views_for_owner(&sim, &rules, &owner);
        let mut input = MatchInputState::new(Default::default());
        let result = press(
            &mut input,
            &mut SidebarGadgetState::default(),
            views.first(),
            rules.super_weapon(&section).unwrap().action.as_deref(),
            right,
        );
        assert_eq!(result, SuperWeaponClick::Target, "{kind} {action}");
        assert_eq!(
            input
                .targeting_mode
                .as_ref()
                .and_then(TargetingMode::as_super_weapon),
            Some("Delivery")
        );
        if kind != "UnitDelivery" {
            assert_eq!(
                crate::app::input::ares_cursor::super_weapon_cursor(&rules, &section, true),
                Some(crate::rules::ares_mouse_cursor::index::PARA_DROP),
            );
        }
    }
}

#[test]
fn superweapon_money_cameo_refuses_before_target_or_direct_launch_but_allows_right_cancel() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for action in ["PsychicReveal", "None"] {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!(
                "[SuperWeaponTypes]\n0=Paid\n[Paid]\nType=PsychicReveal\nAction={action}\nMoney.Amount=-500\n"
            )), &IniFile::empty(),
        ).unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        let id = sim.intern("Paid");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 499, 10,
            ));
        let mut instance = SuperWeaponInstance::new(id, owner, 0);
        instance.set_is_active_for_test(true);
        instance.set_is_ready_for_test(true);
        sim.super_weapons_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(id, instance);
        let mut input = MatchInputState::new(Default::default());
        input.begin_building_placement("BUILDING", 7, owner);
        let mut gadgets = SidebarGadgetState::default();
        gadgets.repair_mode_on = true;
        let views = superweapon_views_for_owner(&sim, &rules, &owner);
        assert!(views[0].can_fire, "native readiness remains independent");
        assert!(!views[0].can_afford);
        let result = press(&mut input, &mut gadgets, views.first(), Some(action), false);
        assert_eq!(result, SuperWeaponClick::Refused);
        assert!(result.gui_sound());
        assert!(
            input
                .targeting_mode
                .as_ref()
                .and_then(TargetingMode::as_building_placement)
                .is_some()
        );
        assert!(gadgets.repair_mode_on);
        input.targeting_mode = Some(TargetingMode::SuperWeapon("Paid".to_owned()));
        assert_eq!(
            press(&mut input, &mut gadgets, views.first(), Some(action), true),
            SuperWeaponClick::None
        );
        assert!(input.targeting_mode.is_none());
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .economy_mut_for_test()
            .add_credits(1);
        let views = superweapon_views_for_owner(&sim, &rules, &owner);
        let result = press(&mut input, &mut gadgets, views.first(), Some(action), false);
        assert_eq!(
            result,
            if action == "None" {
                SuperWeaponClick::Launch(id)
            } else {
                SuperWeaponClick::Target
            }
        );
    }
}
