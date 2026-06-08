use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::tiberium_type::TiberiumTypeRegistry;
use crate::util::direction::DIRECTION_DELTAS;

pub(crate) fn terrain_unlimbo_overlay_fields(
    overlay_id: i32,
    overlay_data: u8,
    is_tiberium: impl FnOnce(i32) -> bool,
) -> (i32, u8) {
    if overlay_id != -1 && is_tiberium(overlay_id) {
        (-1, 0)
    } else {
        (overlay_id, overlay_data)
    }
}

pub(crate) fn tiberium_value(
    overlay_id: Option<u8>,
    overlay_data: u8,
    overlay_registry: &OverlayTypeRegistry,
    tiberium_types: &TiberiumTypeRegistry,
) -> Result<i32, TiberiumImageError> {
    let Some(overlay_id) = overlay_id else {
        return Ok(0);
    };
    let Some(type_id) = overlay_registry.tiberium_type_for_overlay(tiberium_types, overlay_id)?
    else {
        return Ok(0);
    };
    let tiberium = tiberium_types
        .get(type_id)
        .ok_or(TiberiumImageError::MissingType(type_id))?;
    Ok(tiberium
        .value
        .wrapping_mul(i32::from(overlay_data).wrapping_add(1)))
}

pub(crate) const ORE_DENSITY_BY_NEIGHBOR_COUNT: [u8; 12] = [0, 1, 3, 4, 6, 7, 8, 10, 11, 7, 0, 1];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GerminatedCell {

    pub(crate) density: u8,

    pub(crate) value: i32,
}

pub(crate) fn spread_cell_germinate_without_randomization(
    tiberium_types: &TiberiumTypeRegistry,
    overlay_registry: &OverlayTypeRegistry,
    receiver_overlay_id: Option<u8>,
    cell: (i16, i16),
    mut read_neighbor_fields: impl FnMut((i16, i16)) -> (Option<u8>, u8),
) -> Result<Option<GerminatedCell>, TiberiumImageError> {
    let Some(overlay_id) = receiver_overlay_id else {
        return Ok(None);
    };
    let Some(type_id) = overlay_registry.tiberium_type_for_overlay(tiberium_types, overlay_id)?
    else {
        return Ok(None);
    };
    let tiberium_type = tiberium_types
        .get(type_id)
        .ok_or(TiberiumImageError::MissingType(type_id))?;
    let mut matching: i32 = 0;
    for (dx, dy) in DIRECTION_DELTAS {
        let neighbor = (
            cell.0.wrapping_add(dx as i16),
            cell.1.wrapping_add(dy as i16),
        );
        let (neighbor_id, _) = read_neighbor_fields(neighbor);
        let neighbor_type = match neighbor_id {
            Some(id) => overlay_registry.tiberium_type_for_overlay(tiberium_types, id)?,
            None => None,
        };
        if neighbor_type == Some(type_id) {
            matching += 1;
        }
    }

    let divisor = tiberium_type.image().density_levels();
    if divisor == 0 {
        return Err(TiberiumImageError::InvalidDivisor {
            tiberium: type_id,
            field: "density",
            value: divisor,
        });
    }

    let index = matching % divisor;
    let density = ORE_DENSITY_BY_NEIGHBOR_COUNT[index as usize];
    Ok(Some(GerminatedCell {
        density,
        value: tiberium_type.value.wrapping_mul(i32::from(density) + 1),
    }))
}
