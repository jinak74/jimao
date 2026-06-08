use std::ops::ControlFlow;

use crate::map::entities::EntityCategory;

const QUARRY_BITS: u32 = 0x1B978;

pub(crate) const fn quarry_mask(quarry: i32) -> u32 {
    match quarry {
        2 => 0x20,
        3 => 0x40,
        4 => 0x8,
        5 => 0x10,
        6 => 0x1000,
        7 => 0x2000,
        9 => 0x800,
        10 => 0x8000,
        11 => 0x10000,
        _ => 0,
    }
}

pub(super) fn unit_override(mask: u32, class_bits: impl FnOnce() -> u32) -> u32 {
    if mask & QUARRY_BITS == 0 {
        mask | class_bits()
    } else {
        mask
    }
}

pub(super) struct InfantryScanner<C, W, L> {

    pub(super) human: bool,

    pub(super) engineer: bool,

    pub(super) lost_building: L,

    pub(super) armed: bool,

    pub(super) infiltrate: bool,

    pub(super) vehicle_thief: bool,

    pub(super) thief: bool,

    pub(super) c4: bool,

    pub(super) class_bits: C,

    pub(super) primary_warhead_spares_medium_and_wood: W,
}

pub(super) fn infantry_override<C, W, L>(
    mask: u32,
    scanner: InfantryScanner<C, W, L>,
) -> ControlFlow<Option<u64>, u32>
where
    C: FnOnce() -> u32,
    W: FnOnce() -> bool,
    L: FnOnce() -> Option<u64>,
{
    let mut mask = mask;

    if !scanner.human && scanner.engineer {
        if let Some(building) = (scanner.lost_building)() {
            return ControlFlow::Break(Some(building));
        }
        mask |= 0x200;
    }

    if !scanner.armed {
        if !scanner.infiltrate && !scanner.vehicle_thief {
            return ControlFlow::Break(None);
        }
        if scanner.vehicle_thief {
            mask = (mask & !0xA4) | 0x10;
        }
    }

    if mask & QUARRY_BITS == 0 {
        mask |= (scanner.class_bits)();
    }

    if scanner.armed && (scanner.primary_warhead_spares_medium_and_wood)() {
        mask &= !0xB4;
    }

    if scanner.c4 && !scanner.human {
        mask |= 0x20;
    }

    if scanner.thief {
        mask |= 0x240;
    }
    ControlFlow::Continue(mask)
}

pub(super) fn building_override(mask: u32, class_bits: u32) -> u32 {
    mask | class_bits | 1
}

pub(super) fn preamble_rewrite(
    mask: u32,
    category: EntityCategory,
    healer: bool,
    engineer: bool,
    ares: bool,
) -> u32 {

    let infantry_heal = if ares { 0x403C } else { 0x4008 };
    let unit_heal = if ares { 0x403C } else { 0x4010 };
    match category {
        EntityCategory::Infantry if healer => (mask & 3) | infantry_heal,
        EntityCategory::Infantry if engineer => mask & !0x18,
        EntityCategory::Unit if healer => (mask & 3) | unit_heal,
        _ => mask,
    }
}

pub(super) fn flags_for(mask: u32) -> u32 {
    let mut flags = 0;
    if mask & 0x100 != 0 {
        flags = 0x8042;
    }
    if mask & 4 != 0 {
        flags |= 4;
    }
    if mask & 0x1BA60 != 0 {
        flags |= 0x40;
    }
    if mask & 8 != 0 {
        flags |= 0x8000;
    }
    if mask & 0x50 != 0 {
        flags |= 2;
    }
    flags
}

fn class_bit(category: EntityCategory) -> u32 {
    match category {
        EntityCategory::Unit => 2,
        EntityCategory::Aircraft => 4,
        EntityCategory::Structure => 0x40,
        EntityCategory::Infantry => 0x8000,
    }
}

pub(super) fn admits_class(
    flags: u32,
    category: EntityCategory,
    vehicle_like: impl FnOnce() -> bool,
) -> bool {
    flags & class_bit(category) != 0 || (flags & 2 != 0 && vehicle_like())
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;

    #[test]
    fn team_quarry_masks_derive_the_native_flags() {

        for (mask, flags) in [
            (0x20, 0x40),
            (0x40, 0x42),
            (0x8, 0x8000),
            (0x10, 0x2),
            (0x1000, 0x40),
            (0x2000, 0x40),
            (0x800, 0x40),
            (0x8000, 0x40),
            (0x10000, 0x40),
            (0x100, 0x8042),
            (0x4008, 0x8000),
            (1 | 0xB8, 0x8042),
            (1 | 0x4, 0x4),
            (0, 0),
        ] {
            assert_eq!(flags_for(mask), flags, "mask {mask:#x}");
        }
    }

    #[test]
    fn a_quarry_bit_keeps_the_weapon_class_bits_out() {
        assert_eq!(unit_override(0, || 0xB8), 0xB8);
        assert_eq!(unit_override(1, || 0xBC), 0xBD);
        assert_eq!(unit_override(0x20, || 0xB8), 0x20);
        assert_eq!(unit_override(0x2000, || 0xB8), 0x2000);
        assert_eq!(building_override(0x2000, 0x4), 0x2005);
    }

    fn infantry(
        human: bool,
        armed: bool,
        spares: bool,
    ) -> InfantryScanner<impl FnOnce() -> u32, impl FnOnce() -> bool, impl FnOnce() -> Option<u64>>
    {
        InfantryScanner {
            human,
            engineer: false,
            lost_building: || None,
            armed,
            infiltrate: false,
            vehicle_thief: false,
            thief: false,
            c4: false,
            class_bits: || 0xBC,
            primary_warhead_spares_medium_and_wood: move || spares,
        }
    }

    #[test]
    fn infantry_override_follows_the_native_step_order() {
        use ControlFlow::{Break, Continue};

        assert_eq!(
            infantry_override(1, infantry(false, true, true)),
            Continue(0x9)
        );
        assert_eq!(
            infantry_override(0x20, infantry(false, true, true)),
            Continue(0)
        );
        assert_eq!(
            infantry_override(0x8, infantry(false, true, false)),
            Continue(0x8)
        );

        assert_eq!(
            infantry_override(0x20, infantry(false, false, false)),
            Break(None)
        );
        let mut spy = infantry(false, false, false);
        spy.infiltrate = true;
        assert_eq!(infantry_override(0x20, spy), Continue(0x20));

        let mut tanya = infantry(false, true, false);
        tanya.c4 = true;
        assert_eq!(infantry_override(0x8, tanya), Continue(0x28));
        let mut tanya = infantry(true, true, false);
        tanya.c4 = true;
        assert_eq!(infantry_override(0x8, tanya), Continue(0x8));

        let mut engineer = infantry(false, false, false);
        engineer.engineer = true;
        assert_eq!(infantry_override(0x20, engineer), Break(None));
        let mut engineer = infantry(false, false, false);
        engineer.engineer = true;
        engineer.infiltrate = true;
        assert_eq!(infantry_override(0x20, engineer), Continue(0x220));
    }

    #[test]
    fn a_computer_engineer_returns_its_lost_building_before_the_unarmed_test() {
        use ControlFlow::Break;
        let engineer = |human, lost: Option<u64>| InfantryScanner {
            human,
            engineer: true,
            lost_building: move || lost,
            armed: false,
            infiltrate: false,
            vehicle_thief: false,
            thief: false,
            c4: false,
            class_bits: || 0xBC,
            primary_warhead_spares_medium_and_wood: || false,
        };

        assert_eq!(
            infantry_override(0x20, engineer(false, Some(7))),
            Break(Some(7))
        );
        assert_eq!(infantry_override(0x20, engineer(false, None)), Break(None));

        assert_eq!(
            infantry_override(0x20, engineer(true, Some(7))),
            Break(None)
        );
    }

    #[test]
    fn healers_and_engineers_rewrite_the_mask() {
        use EntityCategory::*;

        assert_eq!(preamble_rewrite(0x21, Infantry, true, false, false), 0x4009);
        assert_eq!(preamble_rewrite(0x22, Unit, true, false, false), 0x4012);
        assert_eq!(preamble_rewrite(0x21, Infantry, true, false, true), 0x403D);
        assert_eq!(preamble_rewrite(0x22, Unit, true, false, true), 0x403E);

        for ares in [false, true] {
            assert_eq!(preamble_rewrite(0x238, Infantry, false, true, ares), 0x220);
            assert_eq!(preamble_rewrite(0x238, Unit, false, true, ares), 0x238);
            assert_eq!(preamble_rewrite(0x21, Aircraft, true, true, ares), 0x21);
        }
    }

    #[test]
    fn the_class_gate_admits_vehicle_like_candidates_under_the_unit_bit() {
        use EntityCategory::*;
        let unasked = || -> bool { panic!("vt+0x80 runs only past a clear class bit") };
        assert!(admits_class(0x8042, Structure, unasked));
        assert!(!admits_class(0x8042, Aircraft, || false));
        assert!(admits_class(0x8042, Aircraft, || true));
        assert!(!admits_class(0x40, Aircraft, unasked));
        assert!(admits_class(0x4, Aircraft, unasked));
        assert!(!admits_class(0x8000, Unit, unasked));
        assert!(!admits_class(0, Infantry, unasked));
    }
}
