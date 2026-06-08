use crate::map::bridge_facts::{BridgeStampFamily, high_bridge_stamp_for_overlay};
use crate::map::cell_index::NativeCellIdentity;
use crate::rules::crate_rules::CrateRules;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::overlay_types::{OverlayTypeFlags, OverlayTypeRegistry};
use crate::rules::terrain_rules::LandType;
use crate::rules::tiberium_type::{TiberiumTypeId, TiberiumTypeRegistry};
use crate::util::direction::DIRECTION_DELTAS;

pub(crate) const NO_OVERLAY: i32 = -1;

const MARK_MAX_SLOPE: u8 = 4;

const MARK_STEEP_SLOPE_EXCEPTION_ID: u8 = 0xB2;

const VEINHOLE_ID: u8 = 0xA7;

const VEINS_ID: u8 = 0x7E;

const SLOPE_RECHECK_ID: u8 = 0x66;

const CELL_ANIM_OFFSET_LEPTONS: i32 = 0x180;

const fn overlay_mark_accepts_slope(overlay_id: u8, slope: u8) -> bool {
    slope <= MARK_MAX_SLOPE || overlay_id == MARK_STEEP_SLOPE_EXCEPTION_ID
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MarkCrateImages {
    pub(crate) water: Option<u8>,
    pub(crate) crate_img: Option<u8>,
    pub(crate) wood: Option<u8>,
}

impl MarkCrateImages {
    pub(crate) fn resolve(rules: &CrateRules, registry: &OverlayTypeRegistry) -> Self {
        let index =
            |name: &Option<String>| name.as_deref().and_then(|name| registry.id_for_name(name));
        Self {
            water: index(&rules.water_crate_img),
            crate_img: index(&rules.crate_img),
            wood: index(&rules.wood_crate_img),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct OverlayMarkRequest<'a> {

    pub(crate) overlay_id: u8,
    pub(crate) flags: &'a OverlayTypeFlags,

    pub(crate) cell: (i16, i16),

    pub(crate) location: [i32; 3],
    pub(crate) registry: &'a OverlayTypeRegistry,

    pub(crate) tiberium_types: Option<&'a TiberiumTypeRegistry>,
    pub(crate) crate_images: MarkCrateImages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayMarkOutcome {

    SlopeRefused,

    WallRefused,

    Marked,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OverlayCellAnim<'a> {

    pub(crate) anim: &'a str,

    pub(crate) location: [i32; 3],

    pub(crate) anim_xy: [i32; 2],

    pub(crate) cell: NativeCellIdentity,
}

pub(crate) trait OverlayMarkHost {
    type Error;
    type CellAnim;

    fn tiberium_error(error: crate::rules::overlay_types::TiberiumImageError) -> Self::Error;

    fn cell(&mut self, coord: (i16, i16)) -> NativeCellIdentity;

    fn coord(&self, cell: NativeCellIdentity) -> (i16, i16);

    fn in_bounds(&mut self, coord: (i16, i16)) -> Result<bool, Self::Error>;

    fn slope(&self, cell: NativeCellIdentity) -> u8;

    fn admits_authored_bridge_grade(&self, _anchor: NativeCellIdentity) -> bool {
        false
    }

    fn identity(&self, cell: NativeCellIdentity) -> i32;

    fn data(&self, cell: NativeCellIdentity) -> u8;

    fn write_identity(
        &mut self,
        cell: NativeCellIdentity,
        overlay_id: u8,
    ) -> Result<(), Self::Error>;

    fn write_data(&mut self, cell: NativeCellIdentity, data: u8) -> Result<(), Self::Error>;

    fn scenario_init(&self) -> bool;

    fn next_scenario_raw(&mut self) -> u32;

    fn passable(
        &mut self,
        cell: NativeCellIdentity,
        speed: SpeedType,
        ignore_occupants: bool,
    ) -> Result<bool, Self::Error>;

    fn set_bridge_direction(
        &mut self,
        anchor: NativeCellIdentity,
        family: BridgeStampFamily,
        direction: u8,
    ) -> Result<(), Self::Error>;

    fn wall_clear_to_build(&mut self, anchor: NativeCellIdentity) -> Result<bool, Self::Error>;

    fn wall_cleanup(&mut self, anchor: NativeCellIdentity) -> Result<(), Self::Error>;

    fn merge_wall_zones(&mut self, anchor: NativeCellIdentity) -> Result<(), Self::Error>;

    fn increment_wall_neighbor_count(
        &mut self,
        cell: NativeCellIdentity,
    ) -> Result<(), Self::Error>;

    fn spawn_cell_anim(
        &mut self,
        request: OverlayCellAnim<'_>,
    ) -> Result<Self::CellAnim, Self::Error>;

    fn tint_cell_anim(&mut self, anim: Self::CellAnim, tiberium: TiberiumTypeId);

    fn recalc(&mut self, cell: NativeCellIdentity) -> Result<(), Self::Error>;

    fn recalc_ordinary(&mut self, cell: NativeCellIdentity) -> Result<(), Self::Error> {
        self.recalc(cell)
    }
}

pub(crate) fn mark_overlay<H: OverlayMarkHost>(
    host: &mut H,
    request: &OverlayMarkRequest<'_>,
) -> Result<OverlayMarkOutcome, H::Error> {
    let id = request.overlay_id;
    let flags = request.flags;

    let anchor = host.cell(request.cell);
    let high = high_bridge_stamp_for_overlay(id);

    if !overlay_mark_accepts_slope(id, host.slope(anchor))
        && !(high.is_some() && host.admits_authored_bridge_grade(anchor))
    {
        return Ok(OverlayMarkOutcome::SlopeRefused);
    }
    if let Some((family, direction)) = high {

        host.set_bridge_direction(anchor, family, direction)?;
    } else if id == VEINHOLE_ID || (id == VEINS_ID && !host.scenario_init()) {

        return finish(host, anchor);
    }

    if flags.land == LandType::Railroad {
        host.write_data(anchor, 0)?;
        host.write_identity(anchor, id)?;
        return finish(host, anchor);
    }
    if flags.wall {
        return mark_wall(host, anchor, id);
    }
    if let Some((tables, trigger)) = LowBridgeTables::for_trigger(id) {
        mark_low_bridge(host, request.cell, tables, trigger)?;
        return finish(host, anchor);
    }

    let scenario_init = host.scenario_init();
    let passable = if scenario_init {
        true
    } else if Some(id) == request.crate_images.water {
        host.passable(anchor, SpeedType::Float, false)?
    } else if Some(id) == request.crate_images.crate_img || Some(id) == request.crate_images.wood {
        host.passable(anchor, SpeedType::Track, false)?
    } else if high.is_some() {
        true
    } else {
        host.passable(anchor, SpeedType::Track, true)?
            && !(id == SLOPE_RECHECK_ID && host.slope(anchor) > MARK_MAX_SLOPE)
    };

    let overridden = !scenario_init
        && u8::try_from(host.identity(anchor))
            .ok()
            .and_then(|existing| request.registry.flags(existing))
            .is_some_and(|existing| existing.overrides);
    if passable && !overridden {

        host.write_identity(anchor, id)?;
        if high.is_none() {
            host.write_data(anchor, 0)?;
        }

        if flags.land == LandType::Tiberium {
            host.write_data(anchor, 1)?;
            germinate(host, request, anchor)?;
        }

        if flags.crate_type {
            host.write_data(anchor, u8::MAX)?;
        }
    }

    if let Some(anim) = flags.cell_anim.as_deref() {

        let anim = host.spawn_cell_anim(OverlayCellAnim {
            anim,
            location: request.location,
            anim_xy: [
                request.location[0].wrapping_add(CELL_ANIM_OFFSET_LEPTONS),
                request.location[1].wrapping_add(CELL_ANIM_OFFSET_LEPTONS),
            ],
            cell: anchor,
        })?;
        let tiberium = match (
            request.tiberium_types,
            u8::try_from(host.identity(anchor)).ok(),
        ) {
            (Some(types), Some(identity)) => request
                .registry
                .tiberium_type_for_overlay(types, identity)
                .map_err(H::tiberium_error)?,
            _ => None,
        };
        if let Some(tiberium) = tiberium {
            host.tint_cell_anim(anim, tiberium);
        }
    }
    if high.is_none() && flags.cell_anim.is_none() {
        host.recalc_ordinary(anchor)?;
        Ok(OverlayMarkOutcome::Marked)
    } else {
        finish(host, anchor)
    }
}

fn finish<H: OverlayMarkHost>(
    host: &mut H,
    anchor: NativeCellIdentity,
) -> Result<OverlayMarkOutcome, H::Error> {
    host.recalc(anchor)?;
    Ok(OverlayMarkOutcome::Marked)
}

fn germinate<H: OverlayMarkHost>(
    host: &mut H,
    request: &OverlayMarkRequest<'_>,
    anchor: NativeCellIdentity,
) -> Result<(), H::Error> {
    let Some(tiberium_types) = request.tiberium_types else {
        return Ok(());
    };
    let receiver = u8::try_from(host.identity(anchor)).ok();
    let origin = host.coord(anchor);
    let germinated = crate::map::tiberium_cell::spread_cell_germinate_without_randomization(
        tiberium_types,
        request.registry,
        receiver,
        origin,
        |coord| {
            let neighbor = host.cell(coord);
            (
                u8::try_from(host.identity(neighbor)).ok(),
                host.data(neighbor),
            )
        },
    )
    .map_err(H::tiberium_error)?;
    match germinated {
        Some(germinated) => host.write_data(anchor, germinated.density),
        None => Ok(()),
    }
}

fn mark_wall<H: OverlayMarkHost>(
    host: &mut H,
    anchor: NativeCellIdentity,
    id: u8,
) -> Result<OverlayMarkOutcome, H::Error> {
    if !host.wall_clear_to_build(anchor)? {
        return Ok(OverlayMarkOutcome::WallRefused);
    }

    host.write_data(anchor, 0)?;
    host.write_identity(anchor, id)?;
    host.wall_cleanup(anchor)?;
    if !host.scenario_init() {
        host.merge_wall_zones(anchor)?;
    }

    for (dx, dy) in DIRECTION_DELTAS {
        let base = host.coord(anchor);
        let neighbor = host.cell((
            base.0.wrapping_add(dx as i16),
            base.1.wrapping_add(dy as i16),
        ));
        host.increment_wall_neighbor_count(neighbor)?;
    }
    finish(host, anchor)
}

struct LowBridgeTables {
    first: u8,

    row_direction: [u8; 4],

    fixed: [u8; 4],

    join_direction: [u8; 4],

    body_base: [u8; 2],

    opposite: [u8; 4],
}

const WOOD_LOW_BRIDGE: LowBridgeTables = LowBridgeTables {
    first: 0x7A,
    row_direction: [4, 4, 2, 2],
    fixed: [0x5C, 0x5E, 0x60, 0x62],
    join_direction: [6, 2, 4, 0],
    body_base: [0x53, 0x4A],
    opposite: [0x60, 0x5C, 0x62, 0x5E],
};

const CONCRETE_LOW_BRIDGE: LowBridgeTables = LowBridgeTables {
    first: 0xE9,
    row_direction: [4, 4, 2, 2],
    fixed: [0xDF, 0xE1, 0xE3, 0xE5],
    join_direction: [6, 2, 4, 0],
    body_base: [0xD6, 0xCD],
    opposite: [0xE3, 0xDF, 0xE5, 0xE1],
};

const LOW_BRIDGE_START_OFFSETS: [(i16, i16); 4] = [(0, -1), (0, -1), (-1, 0), (-1, 0)];

const LOW_BRIDGE_CROSS_ROWS: [[(i16, i16); 3]; 2] =
    [[(-1, 0), (0, 0), (1, 0)], [(0, -1), (0, 0), (0, 1)]];

impl LowBridgeTables {
    fn for_trigger(id: u8) -> Option<(&'static Self, usize)> {
        [&WOOD_LOW_BRIDGE, &CONCRETE_LOW_BRIDGE]
            .into_iter()
            .find(|tables| (tables.first..=tables.first + 3).contains(&id))
            .map(|tables| (tables, usize::from(id - tables.first)))
    }
}

fn step(coord: (i16, i16), direction: u8) -> (i16, i16) {
    let (dx, dy) = DIRECTION_DELTAS[usize::from(direction & 7)];
    (
        coord.0.wrapping_add(dx as i16),
        coord.1.wrapping_add(dy as i16),
    )
}

fn offset(coord: (i16, i16), delta: (i16, i16)) -> (i16, i16) {
    (coord.0.wrapping_add(delta.0), coord.1.wrapping_add(delta.1))
}

fn mark_low_bridge<H: OverlayMarkHost>(
    host: &mut H,
    origin: (i16, i16),
    tables: &LowBridgeTables,
    trigger: usize,
) -> Result<(), H::Error> {
    let start = offset(origin, LOW_BRIDGE_START_OFFSETS[trigger]);
    let row_direction = tables.row_direction[trigger];

    let mut probe = start;
    let mut clear = true;
    for _ in 0..3 {
        let cell = host.cell(probe);
        if host.identity(cell) != NO_OVERLAY {
            clear = false;
        }
        probe = step(probe, row_direction);
    }
    if !clear {
        return Ok(());
    }

    let mut target = start;
    for data in 0..3u8 {
        let cell = host.cell(target);
        host.write_identity(cell, tables.fixed[trigger])?;
        host.write_data(cell, data)?;
        host.recalc(cell)?;
        target = step(target, row_direction);
    }

    let join = tables.join_direction[trigger];
    let opposite = tables.opposite[usize::from(join / 2)];
    let mut search = step(origin, join);
    if !host.in_bounds(search)? {
        return Ok(());
    }
    let found = loop {
        let cell = host.cell(search);
        if host.identity(cell) == i32::from(opposite) && host.data(cell) == 1 {
            break search;
        }
        search = step(search, join);
        if !host.in_bounds(search)? {
            return Ok(());
        }
    };

    let reverse = join.wrapping_sub(4) & 7;
    let mut work = step(found, reverse);
    let rows = (i32::from(work.1) - i32::from(start.1))
        .abs()
        .max((i32::from(work.0) - i32::from(start.0)).abs());
    let cross = usize::from((reverse % 4) / 2);
    for _ in 0..rows {
        for (data, delta) in LOW_BRIDGE_CROSS_ROWS[cross].into_iter().enumerate() {
            let cell = host.cell(offset(work, delta));
            let variant = (host.next_scenario_raw() & 3) as u8;
            host.write_identity(cell, tables.body_base[cross].wrapping_add(variant))?;
            host.write_data(cell, data as u8)?;
            host.recalc(cell)?;
        }
        work = step(work, reverse);
    }
    Ok(())
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Call {
        Identity((i16, i16), u8),
        Data((i16, i16), u8),
        Draw,
        Passable(SpeedType, bool),
        Bridge(BridgeStampFamily, u8),
        ClearToBuild,
        Cleanup,
        MergeZones,
        Increment((i16, i16)),
        Anim([i32; 2]),
        Tint(TiberiumTypeId),
        Recalc((i16, i16)),
    }

    struct MockHost {
        width: i16,
        height: i16,
        identity: Vec<i32>,
        data: Vec<u8>,
        slope: Vec<u8>,
        dummy: (i32, u8),
        dummy_coord: (i16, i16),
        scenario_init: bool,
        passable: bool,
        clear_to_build: bool,
        fail_recalc_at: Option<usize>,
        recalcs: usize,
        calls: Vec<Call>,
    }

    impl MockHost {
        fn new(width: i16, height: i16) -> Self {
            let cells = usize::try_from(width * height).unwrap();
            Self {
                width,
                height,
                identity: vec![NO_OVERLAY; cells],
                data: vec![0; cells],
                slope: vec![0; cells],
                dummy: (NO_OVERLAY, 0),
                dummy_coord: (0, 0),
                scenario_init: false,
                passable: true,
                clear_to_build: true,
                fail_recalc_at: None,
                recalcs: 0,
                calls: Vec::new(),
            }
        }

        fn index(&self, (x, y): (i16, i16)) -> Option<usize> {
            ((0..self.width).contains(&x) && (0..self.height).contains(&y))
                .then(|| usize::try_from(y * self.width + x).unwrap())
        }
    }

    impl OverlayMarkHost for MockHost {
        type Error = &'static str;
        type CellAnim = ();

        fn tiberium_error(_error: crate::rules::overlay_types::TiberiumImageError) -> Self::Error {
            "invalid Tiberium image"
        }

        fn cell(&mut self, coord: (i16, i16)) -> NativeCellIdentity {
            match self.index(coord) {
                Some(index) => NativeCellIdentity::Real(index),
                None => {
                    self.dummy_coord = coord;
                    NativeCellIdentity::Dummy
                }
            }
        }

        fn coord(&self, cell: NativeCellIdentity) -> (i16, i16) {
            match cell {
                NativeCellIdentity::Real(index) => {
                    let width = usize::try_from(self.width).unwrap();
                    ((index % width) as i16, (index / width) as i16)
                }
                NativeCellIdentity::Dummy => self.dummy_coord,
            }
        }

        fn in_bounds(&mut self, coord: (i16, i16)) -> Result<bool, Self::Error> {
            Ok(self.index(coord).is_some())
        }

        fn slope(&self, cell: NativeCellIdentity) -> u8 {
            match cell {
                NativeCellIdentity::Real(index) => self.slope[index],
                NativeCellIdentity::Dummy => 0,
            }
        }

        fn identity(&self, cell: NativeCellIdentity) -> i32 {
            match cell {
                NativeCellIdentity::Real(index) => self.identity[index],
                NativeCellIdentity::Dummy => self.dummy.0,
            }
        }

        fn data(&self, cell: NativeCellIdentity) -> u8 {
            match cell {
                NativeCellIdentity::Real(index) => self.data[index],
                NativeCellIdentity::Dummy => self.dummy.1,
            }
        }

        fn write_identity(
            &mut self,
            cell: NativeCellIdentity,
            overlay_id: u8,
        ) -> Result<(), Self::Error> {
            self.calls
                .push(Call::Identity(self.coord(cell), overlay_id));
            match cell {
                NativeCellIdentity::Real(index) => self.identity[index] = i32::from(overlay_id),
                NativeCellIdentity::Dummy => self.dummy.0 = i32::from(overlay_id),
            }
            Ok(())
        }

        fn write_data(&mut self, cell: NativeCellIdentity, data: u8) -> Result<(), Self::Error> {
            self.calls.push(Call::Data(self.coord(cell), data));
            match cell {
                NativeCellIdentity::Real(index) => self.data[index] = data,
                NativeCellIdentity::Dummy => self.dummy.1 = data,
            }
            Ok(())
        }

        fn scenario_init(&self) -> bool {
            self.scenario_init
        }

        fn next_scenario_raw(&mut self) -> u32 {
            self.calls.push(Call::Draw);
            0
        }

        fn passable(
            &mut self,
            _cell: NativeCellIdentity,
            speed: SpeedType,
            ignore_occupants: bool,
        ) -> Result<bool, Self::Error> {
            self.calls.push(Call::Passable(speed, ignore_occupants));
            Ok(self.passable)
        }

        fn set_bridge_direction(
            &mut self,
            _anchor: NativeCellIdentity,
            family: BridgeStampFamily,
            direction: u8,
        ) -> Result<(), Self::Error> {
            self.calls.push(Call::Bridge(family, direction));
            Ok(())
        }

        fn wall_clear_to_build(
            &mut self,
            _anchor: NativeCellIdentity,
        ) -> Result<bool, Self::Error> {
            self.calls.push(Call::ClearToBuild);
            Ok(self.clear_to_build)
        }

        fn wall_cleanup(&mut self, _anchor: NativeCellIdentity) -> Result<(), Self::Error> {
            self.calls.push(Call::Cleanup);
            Ok(())
        }

        fn merge_wall_zones(&mut self, _anchor: NativeCellIdentity) -> Result<(), Self::Error> {
            self.calls.push(Call::MergeZones);
            Ok(())
        }

        fn increment_wall_neighbor_count(
            &mut self,
            cell: NativeCellIdentity,
        ) -> Result<(), Self::Error> {
            self.calls.push(Call::Increment(self.coord(cell)));
            Ok(())
        }

        fn spawn_cell_anim(&mut self, request: OverlayCellAnim<'_>) -> Result<(), Self::Error> {
            self.calls.push(Call::Anim(request.anim_xy));
            Ok(())
        }

        fn tint_cell_anim(&mut self, (): (), tiberium: TiberiumTypeId) {
            self.calls.push(Call::Tint(tiberium));
        }

        fn recalc(&mut self, cell: NativeCellIdentity) -> Result<(), Self::Error> {
            self.recalcs += 1;
            if Some(self.recalcs) == self.fail_recalc_at {
                return Err("injected Recalc failure");
            }
            self.calls.push(Call::Recalc(self.coord(cell)));
            Ok(())
        }
    }

    fn dense(count: usize, sections: &str) -> (OverlayTypeRegistry, TiberiumTypeRegistry) {
        let mut text = String::from("[Animations]\n0=SPARK\n[OverlayTypes]\n");
        for index in 0..count {
            text.push_str(&format!("{index}=OV{index}\n"));
        }
        text.push_str(sections);
        let ini = IniFile::from_str(&text);
        (
            OverlayTypeRegistry::from_ini(&ini, None),
            TiberiumTypeRegistry::from_ini(&ini),
        )
    }

    fn mark(
        host: &mut MockHost,
        (registry, tiberium_types): &(OverlayTypeRegistry, TiberiumTypeRegistry),
        crate_images: MarkCrateImages,
        cell: (i16, i16),
        overlay_id: u8,
    ) -> Result<OverlayMarkOutcome, &'static str> {
        let request = OverlayMarkRequest {
            overlay_id,
            flags: registry.flags(overlay_id).expect("registered type"),
            cell,
            location: [
                i32::from(cell.0) * 256 + 128,
                i32::from(cell.1) * 256 + 128,
                0,
            ],
            registry,
            tiberium_types: Some(tiberium_types),
            crate_images,
        };
        mark_overlay(host, &request)
    }

    #[test]
    fn slope_gate_refuses_before_any_callback_except_b2() {
        let types = dense(0xB3, "");
        let mut host = MockHost::new(4, 4);
        host.slope[5] = 5;
        assert_eq!(
            mark(&mut host, &types, MarkCrateImages::default(), (1, 1), 0),
            Ok(OverlayMarkOutcome::SlopeRefused)
        );
        assert!(host.calls.is_empty());
        assert_eq!(
            mark(&mut host, &types, MarkCrateImages::default(), (1, 1), 0xB2),
            Ok(OverlayMarkOutcome::Marked)
        );
        assert_eq!(host.identity[5], 0xB2);
    }

    #[test]
    fn ordinary_admission_passes_native_passability_arguments() {

        let types = dense(0x19, "");
        let images = MarkCrateImages {
            water: Some(1),
            crate_img: Some(2),
            wood: Some(3),
        };
        for (id, expected) in [
            (1, Call::Passable(SpeedType::Float, false)),
            (2, Call::Passable(SpeedType::Track, false)),
            (3, Call::Passable(SpeedType::Track, false)),
            (0, Call::Passable(SpeedType::Track, true)),
            (0x18, Call::Bridge(BridgeStampFamily::Nesw, 0)),
        ] {
            let mut host = MockHost::new(4, 4);
            mark(&mut host, &types, images, (1, 1), id).unwrap();
            let asked: Vec<_> = host
                .calls
                .iter()
                .copied()
                .filter(|call| matches!(call, Call::Passable(..) | Call::Bridge(..)))
                .collect();
            assert_eq!(asked, vec![expected], "overlay {id:#04X}");
        }

        let types = dense(2, "[OV1]\nOverrides=yes\n");
        let mut live = MockHost::new(4, 4);
        live.identity[5] = 1;
        assert_eq!(
            mark(&mut live, &types, MarkCrateImages::default(), (1, 1), 0),
            Ok(OverlayMarkOutcome::Marked)
        );
        assert_eq!(
            live.calls,
            vec![Call::Passable(SpeedType::Track, true), Call::Recalc((1, 1))]
        );
        let mut init = MockHost::new(4, 4);
        init.identity[5] = 1;
        init.scenario_init = true;
        mark(&mut init, &types, MarkCrateImages::default(), (1, 1), 0).unwrap();
        assert_eq!(
            init.calls,
            vec![
                Call::Identity((1, 1), 0),
                Call::Data((1, 1), 0),
                Call::Recalc((1, 1)),
            ]
        );
    }

    #[test]
    fn cell_anim_follows_a_written_or_refused_mark_and_reads_the_final_cell() {

        let types = dense(
            148,
            "[OV0]\nTiberium=yes\nLand=Tiberium\nCellAnim=SPARK\n\
             [Tiberiums]\n0=Riparius\n[Riparius]\nImage=1\n",
        );
        let anim_xy = [256 + 128 + 0x180, 256 + 128 + 0x180];
        let mut refused = MockHost::new(4, 4);
        refused.passable = false;
        assert_eq!(
            mark(&mut refused, &types, MarkCrateImages::default(), (1, 1), 0),
            Ok(OverlayMarkOutcome::Marked)
        );
        assert_eq!(
            refused.calls,
            vec![
                Call::Passable(SpeedType::Track, true),
                Call::Anim(anim_xy),
                Call::Recalc((1, 1)),
            ]
        );

        let mut written = MockHost::new(4, 4);
        mark(&mut written, &types, MarkCrateImages::default(), (1, 1), 0).unwrap();
        assert_eq!(
            &written.calls[written.calls.len() - 3..],
            &[
                Call::Anim(anim_xy),
                Call::Tint(TiberiumTypeId(0)),
                Call::Recalc((1, 1)),
            ]
        );
    }

    #[test]
    fn wall_arm_runs_in_native_order_and_refusal_writes_nothing() {

        let types = dense(1, "[OV0]\nWall=yes\n");
        let mut host = MockHost::new(4, 4);
        assert_eq!(
            mark(&mut host, &types, MarkCrateImages::default(), (1, 1), 0),
            Ok(OverlayMarkOutcome::Marked)
        );
        assert_eq!(
            host.calls,
            vec![
                Call::ClearToBuild,
                Call::Data((1, 1), 0),
                Call::Identity((1, 1), 0),
                Call::Cleanup,
                Call::MergeZones,
                Call::Increment((1, 0)),
                Call::Increment((2, 0)),
                Call::Increment((2, 1)),
                Call::Increment((2, 2)),
                Call::Increment((1, 2)),
                Call::Increment((0, 2)),
                Call::Increment((0, 1)),
                Call::Increment((0, 0)),
                Call::Recalc((1, 1)),
            ]
        );

        let mut init = MockHost::new(4, 4);
        init.scenario_init = true;
        mark(&mut init, &types, MarkCrateImages::default(), (1, 1), 0).unwrap();
        assert!(!init.calls.contains(&Call::MergeZones));

        let mut refused = MockHost::new(4, 4);
        refused.clear_to_build = false;
        assert_eq!(
            mark(&mut refused, &types, MarkCrateImages::default(), (1, 1), 0),
            Ok(OverlayMarkOutcome::WallRefused)
        );
        assert_eq!(refused.calls, vec![Call::ClearToBuild]);
    }

    #[test]
    fn railroad_stores_data_first_and_skips_the_cell_anim() {

        let types = dense(1, "[OV0]\nLand=Railroad\nCellAnim=SPARK\n");
        let mut host = MockHost::new(4, 4);
        mark(&mut host, &types, MarkCrateImages::default(), (1, 1), 0).unwrap();
        assert_eq!(
            host.calls,
            vec![
                Call::Data((1, 1), 0),
                Call::Identity((1, 1), 0),
                Call::Recalc((1, 1)),
            ]
        );
    }

    #[test]
    fn low_bridge_host_error_stops_before_later_writes_or_draws() {
        let types = dense(0x7C, "");
        let mut host = MockHost::new(20, 20);
        host.fail_recalc_at = Some(2);
        assert_eq!(
            mark(&mut host, &types, MarkCrateImages::default(), (8, 8), 0x7B),
            Err("injected Recalc failure")
        );
        assert_eq!(
            host.calls,
            vec![
                Call::Identity((8, 7), 0x5E),
                Call::Data((8, 7), 0),
                Call::Recalc((8, 7)),
                Call::Identity((8, 8), 0x5E),
                Call::Data((8, 8), 1),
            ]
        );
    }
}
