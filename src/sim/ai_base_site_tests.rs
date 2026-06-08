use super::*;
use serde_json::Value;

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

fn cell(value: &Value) -> (i16, i16) {
    (int(&value[0]) as i16, int(&value[1]) as i16)
}

struct OneReserved {
    cell: Option<(i16, i16)>,
    lookups: usize,
}

impl SiteWorld for OneReserved {
    fn reserved(&mut self, cell: (i16, i16)) -> bool {
        self.lookups += 1;
        self.cell == Some(cell)
    }

    fn level(&mut self, _cell: (i16, i16)) -> i32 {
        unreachable!("reserved-near reads no level")
    }

    fn clear(&mut self, _rect: CellRect) -> bool {
        unreachable!("reserved-near tests no occupancy")
    }

    fn can_place(&mut self, _site: (i16, i16)) -> bool {
        unreachable!("reserved-near tests no placement")
    }
}

struct Replay<'a> {
    label: &'a str,
    events: Vec<(&'a str, Vec<i64>)>,
    next: usize,
    house: i64,
}

impl<'a> Replay<'a> {
    fn new(row: &'a Value) -> Self {
        let events = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                let mut words = event.as_str().unwrap().split(' ');
                let kind = words.next().unwrap();
                (kind, words.map(|word| word.parse().unwrap()).collect())
            })
            .collect();
        Self {
            label: row["label"].as_str().unwrap(),
            events,
            next: 0,
            house: int(&row["house"]),
        }
    }

    fn take(&mut self, kind: &str) -> &[i64] {
        let Some((native, values)) = self.events.get(self.next) else {
            panic!(
                "{}: native made no {kind} call after event {}",
                self.label, self.next
            );
        };
        assert_eq!(*native, kind, "{}: event {}", self.label, self.next);
        self.next += 1;
        values
    }

    fn cell(&mut self, cell: (i16, i16)) -> (bool, i32) {
        let label = self.label;
        let at = self.next;
        let values = self.take("cell");
        assert_eq!(
            (values[0], values[1]),
            (i64::from(cell.0), i64::from(cell.1)),
            "{label}: cell lookup {at}"
        );
        (values[2] != 0, values[3] as i32)
    }
}

impl SiteWorld for Replay<'_> {
    fn reserved(&mut self, cell: (i16, i16)) -> bool {
        self.cell(cell).0
    }

    fn level(&mut self, cell: (i16, i16)) -> i32 {
        self.cell(cell).1
    }

    fn clear(&mut self, rect: CellRect) -> bool {
        let (label, at, house) = (self.label, self.next, self.house);
        let values = self.take("clear");
        assert_eq!(
            &values[..5],
            &[
                i64::from(rect.x),
                i64::from(rect.y),
                i64::from(rect.width),
                i64::from(rect.height),
                house
            ],
            "{label}: occupancy test {at}"
        );
        values[5] != 0
    }

    fn can_place(&mut self, site: (i16, i16)) -> bool {
        let (label, at) = (self.label, self.next);
        let values = self.take("place");
        assert_eq!(
            (values[0], values[1]),
            (i64::from(site.0), i64::from(site.1)),
            "{label}: placement test {at}"
        );
        values[2] != 0
    }
}

fn origin(row: &Value) -> (i16, i16) {
    let unsigned = |cell: (i16, i16)| (cell.0 as u16, cell.1 as u16);
    let mut house = crate::sim::house_state::HouseState::new(
        crate::sim::intern::InternedId::default(),
        0,
        None,
        false,
        0,
        10,
    );
    house.set_alternate_base_center_for_test(unsigned(cell(&row["alternate"])));
    house.set_base_center_for_test(Some(unsigned(cell(&row["base"]))));
    signed(house.base_origin())
}

fn replay_searches(searches: &[Value], key: impl Fn(&Value) -> Option<CoverageGrid>) -> usize {
    let mut failed = 0;
    for row in searches {
        let perimeter: Vec<(i16, i16)> = row["perimeter"]
            .as_array()
            .unwrap()
            .iter()
            .map(cell)
            .collect();
        let grid = key(row);
        let search = SiteSearch {
            center: cell(&row["center"]),
            origin: origin(row),
            perimeter: &perimeter,
            spacing: int(&row["spacing"]) as i32,
            width: int(&row["width"]) as i32,
            height: int(&row["height"]) as i32,
            extra_border: row["protect"].as_bool().unwrap() || row["extra"].as_bool().unwrap(),
            requires_reservation_proximity: int(&row["game_mode"]) != 0,
            key: grid
                .as_ref()
                .map_or(SiteKey::Ordinary, |grid| SiteKey::Defense {
                    grid,
                    argument: int(&row["argument"]) as i32,
                }),
        };
        let mut replay = Replay::new(row);
        let site = ordinary_site(&mut replay, &search);
        assert_eq!(site, cell(&row["answer"]), "{}", replay.label);
        assert_eq!(
            replay.next,
            replay.events.len(),
            "{}: native made more calls",
            replay.label
        );

        if site == (0, 0) && search.center != (0, 0) {
            assert_eq!(int(&row["passes"]), 2, "{}", replay.label);
            failed += 1;
        }
    }
    failed
}

struct EastReserved;

impl SiteWorld for EastReserved {
    fn reserved(&mut self, cell: (i16, i16)) -> bool {
        cell.0 >= 20
    }

    fn level(&mut self, _cell: (i16, i16)) -> i32 {
        0
    }

    fn clear(&mut self, _rect: CellRect) -> bool {
        true
    }

    fn can_place(&mut self, _site: (i16, i16)) -> bool {
        true
    }
}

fn east_search<'a>(perimeter: &'a [(i16, i16)], key: SiteKey<'a>) -> SiteSearch<'a> {
    SiteSearch {
        center: (19, 6),
        origin: (0, 0),
        perimeter,
        spacing: 1,
        width: 1,
        height: 1,
        extra_border: false,
        requires_reservation_proximity: false,
        key,
    }
}

#[test]
fn inner_base_key_orders_the_perimeter_by_the_base_coordinate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let perimeter = [(19, 5), (19, 40)];
    let ordinary = ordinary_site(
        &mut EastReserved,
        &east_search(&perimeter, SiteKey::Ordinary),
    );
    let base = [19 * 256 + 128, 39 * 256 + 128, 0];
    let inner = ordinary_site(
        &mut EastReserved,
        &east_search(&perimeter, SiteKey::InnerBase { base }),
    );
    assert!(ordinary.1 < 10 && inner.1 > 35, "{ordinary:?} {inner:?}");
}
