use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::world::FrameEffects;
use crate::sim::world::{SimSoundEvent, Simulation};

const SPY_PLANE: &str = "SPYP";

pub(super) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    (rx, ry): (u16, u16),
    frame_effects: &mut FrameEffects<'_>,
) -> bool {

    let world = crate::sim::components::DriveCoord::cell(rx, ry, 0).into();
    sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
    let known_type = rules
        .aircraft_ids
        .iter()
        .any(|id| id.eq_ignore_ascii_case(SPY_PLANE));
    let real_cell = sim.resolved_terrain.as_ref().is_some_and(|terrain| {
        matches!(
            NativeCellQuery::canonical(terrain).lookup((rx as i16, ry as i16)),
            NativeCellIdentity::Real(_)
        )
    });
    let lists = &rules.general.ally_paradrop;
    if !real_cell || lists.infantry.len() != lists.counts.len() {
        return false;
    }
    let mut sent = false;
    for _ in 0..lists.infantry.len() {
        if known_type {
            sent |= super::paradrop::send_planes(
                sim,
                rules,
                owner,
                SPY_PLANE,
                MissionType::SpyplaneApproach,
                (rx, ry),
                super::paradrop::Payload::None,
                frame_effects,
            );
        }
    }
    sent
}

pub(super) fn ares_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    cell: (u16, u16),
    frame_effects: &mut FrameEffects<'_>,
) {
    if !super::is_charged(&sim.super_weapons, owner, sw_type) {
        return;
    }
    let Some(spy_plane) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch().spy_plane())
    else {
        return;
    };
    let Some(plane) = spy_plane.plane.as_deref() else {
        return;
    };
    for _ in 0..spy_plane.count {
        if !super::paradrop::send_planes(
            sim,
            rules,
            owner,
            plane,
            spy_plane.mission,
            cell,
            super::paradrop::Payload::None,
            frame_effects,
        ) {
            break;
        }
    }
}
