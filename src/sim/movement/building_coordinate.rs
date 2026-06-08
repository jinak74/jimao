use crate::rules::object_type::ObjectType;
use crate::sim::components::DriveCoord;
use crate::sim::radio::Contacts;

pub(crate) fn factory_exit_track_coordinate(
    current: DriveCoord,
    object: &ObjectType,
) -> DriveCoord {
    let (dx, dy) = crate::sim::docking::building_dock::foundation_exit_pair(&object.foundation, 10)
        .expect("every native foundation exit row retains30 pair slots");
    let x = ((current.x / 256) as i16)
        .wrapping_add(dx as i16)
        .wrapping_sub(1);
    let y = ((current.y / 256) as i16).wrapping_add(dy as i16);
    DriveCoord {
        x: i32::from(x) * 256 + 128,
        y: i32::from(y) * 256 + 128,
        z: 0,
    }
}

pub(crate) fn war_factory_exit_cell(location: DriveCoord) -> (u16, u16) {
    (
        ((location.x / 256) as i16).wrapping_add(4) as u16,
        ((location.y / 256) as i16).wrapping_add(1) as u16,
    )
}

pub(super) fn navigation_coordinate(
    current: DriveCoord,
    center: DriveCoord,
    object: &ObjectType,
    contacts: &Contacts,
    requester: Option<u64>,
    requester_coordinate: impl FnOnce() -> Result<DriveCoord, String>,
) -> Result<DriveCoord, String> {

    if !(object.helipad || object.unit_repair || object.bunker) {
        return Ok(center);
    }
    dock_coordinate(
        current,
        center,
        object,
        contacts,
        requester,
        requester_coordinate,
    )
}

pub(crate) fn dock_coordinate(
    current: DriveCoord,
    center: DriveCoord,
    object: &ObjectType,
    contacts: &Contacts,
    requester: Option<u64>,
    requester_coordinate: impl FnOnce() -> Result<DriveCoord, String>,
) -> Result<DriveCoord, String> {

    if object.weeder {
        return Ok(DriveCoord {
            x: i32::from(((current.x / 256) as i16).wrapping_add(2)) * 256 + 128,
            y: i32::from(((current.y / 256) as i16).wrapping_add(1)) * 256 + 128,
            z: current.z,
        });
    }

    if object.refinery {
        return Ok(DriveCoord {
            x: center.x.wrapping_add(128),
            ..center
        });
    }
    if object.bunker && requester.is_some() {
        let target = requester_coordinate()?;
        let facing = crate::util::direction_tables::facing16_between(
            [center.x, center.y],
            [target.x, target.y],
        );

        let direction = crate::util::direction_tables::round_facing16_to_8(facing);
        return Ok(DriveCoord {
            x: center
                .x
                .wrapping_add(if direction < 128 { 128 } else { -128 }),
            y: center.y.wrapping_add(if (64..192).contains(&direction) {
                128
            } else {
                -128
            }),
            z: center.z,
        });
    }
    if !(object.helipad || object.unit_repair) {
        return Ok(center);
    }
    let slot = match object.number_of_docks {
        0 => None,
        1 => Some(0),
        count => requester
            .and_then(|id| contacts.find_slot(id))
            .filter(|&slot| (slot as i64) < i64::from(count)),
    };

    let (x, y, z) = slot
        .and_then(|slot| object.pads.get(slot))
        .map_or((0, 0, 0), |pad| pad.lepton_offset);
    Ok(DriveCoord {
        x: center.x.wrapping_add(x),
        y: center.y.wrapping_add(y),
        z: center.z.wrapping_add(z),
    })
}

pub(crate) fn exit_coordinate(
    current: DriveCoord,
    object: &ObjectType,
    centre: impl FnOnce() -> DriveCoord,
) -> DriveCoord {
    let Some((x, y, z)) = object.exit_coord.filter(|&coord| coord != (0, 0, 0)) else {
        return centre();
    };
    DriveCoord {
        x: current.x.wrapping_add(x),
        y: current.y.wrapping_add(y),
        z: current.z.wrapping_add(z),
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "building_coordinate_tests.rs"]
mod tests;
