use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::map::cell_index::NativeCellIdentity as Cell;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::movement::Code2Chain;
use crate::sim::movement::bump_crush::CrushTarget;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellKey;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayCell;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::cell_content::cell_overlay;

const CHAIN_KEPT: u64 = 1 << 63;

const CHAIN_JAMS: u64 = 1 << 62;

#[derive(Default)]
pub(crate) struct EntryFacts {
    cells: Vec<OnceLock<CellFacts>>,

    cells_claimed: KeptBits,

    plain: Vec<AtomicU32>,

    plain_kept: KeptBits,
    blockers: Vec<OnceLock<BlockerFacts>>,

    blockers_claimed: KeptBits,

    chains: Vec<AtomicU64>,

    chains_kept: KeptBits,
}

impl Clone for EntryFacts {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Default)]
struct KeptBits(Vec<AtomicU64>);

impl KeptBits {
    fn mark(&self, index: usize) {
        let _ = self.claim(index);
    }

    fn claim(&self, index: usize) -> bool {
        let (word, bit) = (&self.0[index / 64], 1u64 << (index % 64));
        word.load(Ordering::Relaxed) & bit == 0 && word.fetch_or(bit, Ordering::Relaxed) & bit == 0
    }

    fn empty_marked(&mut self, len: usize, mut empty: impl FnMut(usize)) {
        for (word_index, word) in self.0.iter_mut().enumerate() {
            let mut bits = std::mem::take(word.get_mut());
            while bits != 0 {
                empty(word_index * 64 + bits.trailing_zeros() as usize);
                bits &= bits - 1;
            }
        }
        self.0.resize_with(len.div_ceil(64), AtomicU64::default);
    }
}

impl std::fmt::Debug for EntryFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntryFacts")
            .field("cells", &self.cells.len())
            .field("blockers", &self.blockers.len())
            .finish()
    }
}

impl EntryFacts {

    pub(crate) fn reset(&mut self, cells: usize, slots: usize) {
        let kept_cells = &mut self.cells;
        self.cells_claimed.empty_marked(cells, |index| {
            kept_cells[index].take();
        });
        self.cells.resize_with(cells, OnceLock::new);
        let plain = &mut self.plain;
        self.plain_kept.empty_marked(cells, |index| {
            *plain[index].get_mut() = 0;
        });
        self.plain.resize_with(cells, AtomicU32::default);
        let blockers = &mut self.blockers;
        self.blockers_claimed.empty_marked(slots, |slot| {
            blockers[slot].take();
        });
        self.blockers.resize_with(slots, OnceLock::new);
    }

    pub(crate) fn reset_chains(&mut self, cells: usize) {
        let chains = &mut self.chains;
        self.chains_kept.empty_marked(2 * cells, |note| {
            *chains[note].get_mut() = 0;
        });
        self.chains.resize_with(2 * cells, AtomicU64::default);
    }

    pub(super) fn cell<R>(
        &self,
        index: usize,
        read: impl Fn() -> CellFacts,
        see: impl FnOnce(&CellFacts) -> R,
    ) -> R {
        Self::keep(
            &self.cells[index],
            &self.cells_claimed,
            index,
            &read,
            |facts| {
                debug_assert!(
                    !crate::sim::touch_log::live_read_check_enabled() || *facts == read(),
                    "real cell {index} changed during a path search"
                );
                see(facts)
            },
        )
    }

    pub(super) fn plain(&self, index: usize, read: impl Fn() -> PlainCell) -> PlainCell {
        let kept = &self.plain[index];
        let cell = match kept.load(Ordering::Relaxed) {
            0 => {
                let cell = read();
                self.plain_kept.mark(index);
                kept.store(cell.0, Ordering::Relaxed);
                cell
            }
            bits => PlainCell(bits),
        };
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled() || cell == read(),
            "real cell {index} changed during a path search"
        );
        cell
    }

    pub(super) fn blocker(&self, slot: usize, read: impl Fn() -> BlockerFacts) -> BlockerFacts {
        Self::keep(
            &self.blockers[slot],
            &self.blockers_claimed,
            slot,
            &read,
            |&facts| {
                debug_assert!(
                    !crate::sim::touch_log::live_read_check_enabled() || facts == read(),
                    "the entity in slot {slot} changed during a path search"
                );
                facts
            },
        )
    }

    pub(crate) fn code2_chain(
        &self,
        index: usize,
        layer: MovementLayer,
        unlisted: Option<u64>,
        walk: impl Fn() -> Result<Code2Chain, String>,
    ) -> Result<bool, String> {
        let note = match layer {
            MovementLayer::Ground => 2 * index,
            MovementLayer::Bridge => 2 * index + 1,
            MovementLayer::Air | MovementLayer::Underground => {
                return walk().map(|chain| chain.jams);
            }
        };
        let kept = &self.chains[note];
        let word = kept.load(Ordering::Relaxed);
        if word & CHAIN_KEPT != 0
            && unlisted.is_none_or(|mover| word & Code2Chain::name_bit(mover) == 0)
        {
            let jams = word & CHAIN_JAMS != 0;
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled()
                    || walk().map(|chain| chain.jams) == Ok(jams),
                "the code-2 chain from real cell {index} changed during a path search"
            );
            return Ok(jams);
        }
        let chain = walk()?;
        if chain.shared && word & CHAIN_KEPT == 0 {
            self.chains_kept.mark(note);
            let jams = if chain.jams { CHAIN_JAMS } else { 0 };
            kept.store(CHAIN_KEPT | jams | chain.named, Ordering::Relaxed);
        }
        Ok(chain.jams)
    }

    fn keep<T: Copy, R>(
        kept: &OnceLock<T>,
        claimed: &KeptBits,
        index: usize,
        read: impl Fn() -> T,
        see: impl FnOnce(&T) -> R,
    ) -> R {
        if let Some(facts) = kept.get() {
            return see(facts);
        }
        let facts = read();
        if claimed.claim(index) {
            let _ = kept.set(facts);
        }
        see(&facts)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CellFacts {
    pub(super) coord: (i16, i16),
    pub(super) level: i8,
    pub(super) slope: u8,
    pub(super) flags: u32,

    pub(super) ground: (u8, Option<InternedId>),
    pub(super) deck: (u8, Option<InternedId>),
    pub(super) in_playfield: bool,
    pub(super) overlay: OverlayCell,
    pub(super) terrain_object: bool,

    pub(super) ground_listed: bool,
    pub(super) deck_listed: bool,
    pub(super) speed_costs: SpeedCostProfile,
}

impl CellFacts {

    pub(super) fn of(
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        index: usize,
    ) -> Self {
        let terrain = resolved_terrain.expect("live cell-entry terrain");
        let cell = Cell::Real(index);
        let c = &terrain.cells()[index];
        let key = RawCellKey::from_native(terrain, cell);
        let raw = raw_occupation;
        let terrain_object = terrain_objects.cell_index().get(&(c.rx, c.ry)).copied();
        let listed = |layer| {
            occupancy
                .cell_objects(c.rx, c.ry, layer, terrain_object)
                .next()
                .is_some()
        };
        Self {
            coord: terrain.native_cell_coord(cell),
            level: c.level as i8,
            slope: c.slope_type,
            flags: terrain.native_cell_flags(cell),
            ground: raw.occupant_at(key, MovementLayer::Ground),
            deck: raw.occupant_at(key, MovementLayer::Bridge),
            in_playfield: crate::sim::cell_rect::retained_cell_is_in_playfield(
                cell,
                playfield_bounds,
                &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            ),
            overlay: cell_overlay(resolved_terrain, overlays, cell),
            terrain_object: terrain_object.is_some(),
            ground_listed: listed(MovementLayer::Ground),
            deck_listed: listed(MovementLayer::Bridge),
            speed_costs: c.speed_costs,
        }
    }

    pub(super) fn listed(&self, layer: MovementLayer) -> bool {
        match layer {
            MovementLayer::Ground => self.ground_listed,
            MovementLayer::Bridge => self.deck_listed,
            MovementLayer::Air | MovementLayer::Underground => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlainCell(u32);

impl PlainCell {

    const KNOWN: u32 = 1 << 31;

    const FLAT: u32 = 1 << 30;

    const EMPTY: u32 = 1 << 29;

    const OVERLAY: u32 = 1 << 28;

    const SPEEDS: [SpeedType; 8] = [
        SpeedType::Foot,
        SpeedType::Track,
        SpeedType::Wheel,
        SpeedType::Hover,
        SpeedType::Winged,
        SpeedType::Float,
        SpeedType::Amphibious,
        SpeedType::FloatBeach,
    ];

    pub(super) fn new(facts: &CellFacts, tube: bool) -> Self {
        let flat = facts.flags & 0x100 == 0 && !tube;
        let empty = flat && facts.ground == (0, None) && !facts.ground_listed && facts.in_playfield;

        let rows = Self::SPEEDS
            .iter()
            .enumerate()
            .map(|(n, &speed)| {
                facts
                    .speed_costs
                    .cost_for_speed_type(speed)
                    .map_or(0, |cost| {
                        (1 << (8 + n)) | (u32::from(!cost.is_zero()) << (16 + n))
                    })
            })
            .fold(0, |rows, row| rows | row);
        Self(
            Self::KNOWN
                | if flat { Self::FLAT } else { 0 }
                | if empty { Self::EMPTY } else { 0 }
                | if facts.overlay.overlay_id.is_some() {
                    Self::OVERLAY
                } else {
                    0
                }
                | rows
                | u32::from(facts.level as u8),
        )
    }

    pub(super) fn flat(self) -> bool {
        self.0 & Self::FLAT != 0
    }

    pub(super) fn empty(self) -> bool {
        self.0 & Self::EMPTY != 0
    }

    pub(super) fn overlay(self) -> bool {
        self.0 & Self::OVERLAY != 0
    }

    pub(super) fn level(self) -> i8 {
        self.0 as u8 as i8
    }

    pub(super) fn speed_row(speed: SpeedType) -> Option<u32> {
        Self::SPEEDS
            .iter()
            .position(|&known| known == speed)
            .map(|n| n as u32)
    }

    pub(super) fn row_nonzero(self, n: u32) -> Option<bool> {
        (self.0 >> (8 + n) & 1 != 0).then_some(self.0 >> (16 + n) & 1 != 0)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Blocker<'a> {
    Kept(BlockerFacts),
    Live(&'a GameEntity, u32),
}

impl Blocker<'_> {
    pub(super) fn category(&self) -> EntityCategory {
        match *self {
            Self::Kept(facts) => facts.crush.category,
            Self::Live(b, _) => b.category(),
        }
    }

    pub(super) fn invulnerable(&self) -> bool {
        self.crush().iron_curtained
    }
}

macro_rules! blocker_facts {
    (|$b:ident, $frame:ident| $($(#[$doc:meta])* $fact:ident: $ty:ty = $read:expr,)*) => {

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) struct BlockerFacts {
            $($(#[$doc])* pub(super) $fact: $ty,)*
        }

        impl BlockerFacts {

            pub(super) fn of($b: &GameEntity, $frame: u32) -> Self {
                Self { $($fact: $read,)* }
            }
        }

        impl Blocker<'_> {
            $(

                #[allow(dead_code, unused_variables)]
                pub(super) fn $fact(&self) -> $ty {
                    match *self {
                        Self::Kept(facts) => facts.$fact,
                        Self::Live($b, $frame) => $read,
                    }
                }
            )*
        }
    };
}

blocker_facts! { |b, frame|
    owner: InternedId = b.owner(),
    type_ref: InternedId = b.type_ref(),

    crush: CrushTarget = CrushTarget::from_entity(b, frame),

    position: DriveCoord = crate::sim::movement::ground_pose::position_world_coord(&b.position),
    rx: u16 = b.position.rx(),
    facing: u16 = b.body_facing_current(frame),

    moving: Option<bool> = crate::sim::movement::motion_query::is_moving(b),
    nav_com: bool = b.navigation.nav_com().is_some(),
    rotating: bool = b.body_facing.is_rotating(frame),
    warped_out: bool = b.is_warped_out(),
    fully_cloaked: bool = b.cloak().is_some_and(|s| s.is_fully_cloaked()),
    disguised: bool = b.seldom.disguise.as_ref().is_some_and(|s| s.is_disguised()),
    open_gate: bool = b.is_open_gate(),
    bunker_occupied: bool = b.bunker.occupant().is_some(),
    foot_occupation: bool = b.foot_occupation_enabled(),
    occupant_slot_a4: bool =
        crate::sim::movement::drive_track::occupant_slot_a4_answers_true(b),
}

#[cfg(any(test, feature = "test-support"))]
impl EntryFacts {

    pub(crate) fn fitted(
        entities: &crate::sim::entity_store::EntityStore,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> Self {
        let mut facts = Self::default();
        let cells = resolved_terrain.map_or(0, |terrain| terrain.cells().len());
        facts.reset(cells, entities.slot_count());
        facts.reset_chains(cells);
        facts
    }
}

#[cfg(test)]
impl EntryFacts {

    pub(crate) fn is_empty(&self) -> bool {
        [
            &self.cells_claimed,
            &self.plain_kept,
            &self.blockers_claimed,
            &self.chains_kept,
        ]
        .iter()
        .all(|kept| kept.0.iter().all(|word| word.load(Ordering::Relaxed) == 0))
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    fn cell_facts(level: i8) -> CellFacts {
        CellFacts {
            coord: (1, 2),
            level,
            slope: 0,
            flags: 0,
            ground: (0, None),
            deck: (0, None),
            in_playfield: true,
            overlay: OverlayCell::default(),
            terrain_object: false,
            ground_listed: false,
            deck_listed: false,
            speed_costs: SpeedCostProfile::default(),
        }
    }

    fn blocker(id: u64, rx: u16) -> BlockerFacts {
        BlockerFacts::of(&GameEntity::test_default(id, "MTNK", "Americans", rx, 0), 0)
    }

    fn shared_walk(jams: bool) -> Code2Chain {
        Code2Chain {
            jams,
            named: 0,
            shared: true,
        }
    }

    #[test]
    fn a_reset_forgets_every_fact_the_last_batch_kept() {
        let mut facts = EntryFacts::default();
        facts.reset(130, 70);
        facts.reset_chains(130);
        for index in [0, 63, 64, 129] {
            facts.cell(index, || cell_facts(1), |_| ());
            facts.plain(index, || PlainCell(PlainCell::KNOWN | 1));
            let jams = || Ok(shared_walk(true));
            assert_eq!(
                facts.code2_chain(index, MovementLayer::Bridge, None, jams),
                Ok(true)
            );
        }
        facts.blocker(69, || blocker(1, 5));
        facts.reset(130, 10);
        facts.reset(130, 70);
        facts.reset_chains(130);
        for index in [0, 63, 64, 129] {
            assert_eq!(facts.cell(index, || cell_facts(2), |kept| kept.level), 2);
            assert_eq!(facts.cells[index].get(), Some(&cell_facts(2)));
            assert_eq!(
                facts.plain(index, || PlainCell(PlainCell::KNOWN | 2)),
                PlainCell(PlainCell::KNOWN | 2)
            );
            let clears = || Ok(shared_walk(false));
            assert_eq!(
                facts.code2_chain(index, MovementLayer::Bridge, None, clears),
                Ok(false)
            );
        }
        assert_eq!(facts.blocker(69, || blocker(2, 9)).rx, 9);
        assert_eq!(facts.blockers[69].get(), Some(&blocker(2, 9)));
    }

    #[test]
    fn an_ask_before_the_claimer_keeps_answers_from_its_own_read() {
        let mut facts = EntryFacts::default();
        facts.reset(1, 1);
        assert!(facts.cells_claimed.claim(0));
        assert!(facts.blockers_claimed.claim(0));
        assert_eq!(facts.cell(0, || cell_facts(4), |&own| own), cell_facts(4));
        assert_eq!(facts.blocker(0, || blocker(1, 7)), blocker(1, 7));
        assert!(facts.cells[0].get().is_none());
        assert!(facts.blockers[0].get().is_none());
    }

    #[test]
    fn searches_asking_at_once_read_side_by_side() {
        use std::sync::atomic::AtomicUsize;
        let mut facts = EntryFacts::default();
        facts.reset(1, 1);
        let reading = AtomicUsize::new(0);

        let side_by_side = || {
            reading.fetch_add(1, Ordering::SeqCst);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while reading.load(Ordering::SeqCst) % 2 != 0 {
                assert!(
                    std::time::Instant::now() < deadline,
                    "a search waited for the other's read"
                );
                std::thread::yield_now();
            }
        };
        let at_once = |ask: &(dyn Fn(&dyn Fn()) + Sync)| {
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| ask(&side_by_side));
                }
            });
        };
        at_once(&|wait| {
            let first = std::cell::Cell::new(true);
            let kept = facts.cell(
                0,
                || {
                    if first.replace(false) {
                        wait();
                    }
                    cell_facts(3)
                },
                |&kept| kept,
            );
            assert_eq!(kept, cell_facts(3));
        });
        at_once(&|wait| {
            let first = std::cell::Cell::new(true);
            let kept = facts.blocker(0, || {
                if first.replace(false) {
                    wait();
                }
                blocker(1, 5)
            });
            assert_eq!(kept, blocker(1, 5));
        });
    }
}
