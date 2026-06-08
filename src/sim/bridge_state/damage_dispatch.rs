use super::DispatchPath;
use super::ordinary;
use super::ramp_repair::Family;

#[cfg(all(test, tests_sim_a_b))]
#[path = "damage_dispatch_tests.rs"]
mod tests;

#[derive(Clone, Copy)]
pub(crate) struct CellFields {
    pub flags: u32,
    pub tile: i32,
    pub overlay: i32,
    pub level: u8,
    pub fixed_deck_z: Option<i32>,
}

pub(crate) trait CellReader {
    type Cell: Copy;
    fn fields(&self, cell: Self::Cell) -> CellFields;

    fn resolve_anchor(&mut self, cell: Self::Cell) -> Option<Self::Cell>;
    fn tile_bases(&self) -> [i32; 2];
    fn middle_tiles(&self) -> Option<[i32; 2]>;
}

pub(crate) trait DamageHost: CellReader {
    fn roll_strength(&mut self) -> i32;
    fn apply(&mut self, path: DispatchPath) -> bool;
    fn detach(&mut self, cell: Self::Cell);
    fn dirty(&mut self, path: DispatchPath);
}

fn middle_matches(tile: i32, base: i32, middle: Option<[i32; 2]>) -> bool {
    let Some(middle) = middle else { return false };
    let relative = tile.wrapping_sub(base).wrapping_add(1);
    middle
        .into_iter()
        .any(|first| (0..4).any(|step| relative == first.wrapping_add(step)))
}

fn in_height_window(fields: CellFields, impact_z_leptons: i32) -> bool {
    if fields.flags & 0x100 == 0 {
        return true;
    }
    let ground_level = i32::from(fields.level as i8);
    let level_height = crate::util::lepton::LEPTONS_PER_LEVEL as i32;
    let deck_z = fields.fixed_deck_z.unwrap_or_else(|| {
        ground_level * level_height + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
    });
    impact_z_leptons > deck_z - 2 * level_height && impact_z_leptons <= deck_z + level_height
}

pub(crate) fn dispatch<H: DamageHost>(
    host: &mut H,
    cell: H::Cell,
    damage: i32,
    impact_z_leptons: i32,
    ion_cannon: bool,
) {
    let initial = host.fields(cell);
    let high_tile = middle_matches(initial.tile, host.tile_bases()[0], host.middle_tiles());
    let anchor = if initial.flags & 0x100 != 0 {
        host.resolve_anchor(cell)
    } else {
        None
    };
    for path in [
        DispatchPath::HighStateMachine,
        DispatchPath::LowStateMachine,
        DispatchPath::LowDirect,
        DispatchPath::HighDirect,
    ] {
        let current = host.fields(cell);
        let matches = match path {
            DispatchPath::HighStateMachine => {
                (high_tile
                    || anchor
                        .is_some_and(|anchor| matches!(host.fields(anchor).overlay, 0x18 | 0x19)))
                    && in_height_window(current, impact_z_leptons)
            }
            DispatchPath::LowStateMachine => {
                (middle_matches(current.tile, host.tile_bases()[1], host.middle_tiles())
                    || anchor
                        .is_some_and(|anchor| matches!(host.fields(anchor).overlay, 0xed | 0xee)))
                    && in_height_window(current, impact_z_leptons)
            }
            DispatchPath::LowDirect => ordinary::standing(current.overlay, Family::Low),
            DispatchPath::HighDirect => ordinary::standing(current.overlay, Family::High),
        };
        if !matches || (!ion_cannon && host.roll_strength() >= damage) {
            continue;
        }
        let attempts = if ion_cannon && path.is_state_machine() {
            4
        } else {
            1
        };
        for _ in 0..attempts {
            if host.apply(path) {
                host.detach(cell);
                break;
            }
        }
        if path.is_state_machine() {
            host.dirty(path);
        }
    }
}

pub(crate) fn select_driver<H: CellReader>(host: &mut H, cell: H::Cell) -> Option<DispatchPath> {
    let fields = host.fields(cell);
    if ordinary::standing(fields.overlay, Family::Low) {
        return Some(DispatchPath::LowDirect);
    }
    if ordinary::standing(fields.overlay, Family::High) {
        return Some(DispatchPath::HighDirect);
    }
    let anchor = if fields.flags & 0x100 != 0 {
        host.resolve_anchor(cell)
    } else {
        None
    };
    if anchor.is_some_and(|anchor| matches!(host.fields(anchor).overlay, 0x18 | 0x19))
        || middle_matches(fields.tile, host.tile_bases()[0], host.middle_tiles())
    {
        Some(DispatchPath::HighStateMachine)
    } else if anchor.is_some_and(|anchor| matches!(host.fields(anchor).overlay, 0xed | 0xee))
        || middle_matches(fields.tile, host.tile_bases()[1], host.middle_tiles())
    {
        Some(DispatchPath::LowStateMachine)
    } else {
        None
    }
}
