#[cfg(all(test, tests_sim_superweapon))]
#[path = "ion_cannon_tests.rs"]
mod tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::ion_blast::IonBlasts;
use crate::sim::world::ion_blast::add_ion_cannon_blast;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

pub(super) fn launch(
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    ion_blasts: &mut IonBlasts,
    owner: InternedId,
    sw_type: InternedId,
    (rx, ry): (u16, u16),
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    let (x, y) = (i32::from(rx as i16), i32::from(ry as i16));
    let level = crate::sim::cell_rect::get_cellclass_fallback(terrain, x, y).signed_level();
    let coord = [
        x * 256 + 128,
        y * 256 + 128,
        i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS,
    ];
    add_ion_cannon_blast(&mut *ion_blasts, coord);
    let world = crate::sim::components::DriveCoord::cell(rx, ry, 0).into();
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
    true
}
