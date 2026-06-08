use super::publication::CellCoord;

pub(crate) trait BridgeOccupantHost {
    type Cell: Copy + Eq;
    type Object: Copy;
    type Error;

    fn coord(&self, cell: Self::Cell) -> CellCoord;
    fn lookup(&mut self, coord: CellCoord) -> Self::Cell;
    fn ground_head(&self, cell: Self::Cell) -> Option<Self::Object>;
    fn next_object(&self, object: Self::Object) -> Option<Self::Object>;
    fn is_foot(&self, object: Self::Object) -> bool;
    fn is_techno(&self, object: Self::Object) -> bool;
    fn type_is_jumpjet(&mut self, object: Self::Object) -> Result<bool, Self::Error>;

    fn admission(&mut self, object: Self::Object, cell: Self::Cell) -> Result<i32, Self::Error>;
    fn abstract_kind(&mut self, object: Self::Object) -> Result<i32, Self::Error>;
    fn current_health(&self, object: Self::Object) -> i32;

    fn receive_damage(&mut self, object: Self::Object, damage: i32) -> Result<(), Self::Error>;

    fn ground_probe(&mut self, cell: Self::Cell) -> Result<[i32; 3], Self::Error>;

    fn is_at_coord(&mut self, object: Self::Object, probe: [i32; 3]) -> Result<bool, Self::Error>;
}

pub(crate) fn recheck_occupants<H: BridgeOccupantHost>(
    host: &mut H,
    selected: H::Cell,
    damage_mode: u8,
) -> Result<(), H::Error> {
    let mut current = host.ground_head(selected);
    while let Some(object) = current {

        let next = host.next_object(object);
        if host.admission(object, selected)? == 7
            || (damage_mode != 0 && host.is_techno(object) && host.type_is_jumpjet(object)?)
            || host.abstract_kind(object)? == 2
        {
            host.receive_damage(object, host.current_health(object))?;
        }
        current = next;
    }

    let probe = host.ground_probe(selected)?;
    for x in -2..=2i16 {
        for y in -2..=2i16 {

            let center = host.coord(selected);
            let cell = host.lookup((center.0.wrapping_add(x), center.1.wrapping_add(y)));
            if cell == selected {
                continue;
            }
            let mut current = host.ground_head(cell);
            while let Some(object) = current {
                if host.is_foot(object)
                    && host.is_at_coord(object, probe)?
                    && host.admission(object, selected)? == 7
                {
                    host.receive_damage(object, host.current_health(object))?;
                }

                current = host.next_object(object);
            }
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "occupants_tests.rs"]
mod tests;
