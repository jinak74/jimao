#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum LocomotorKind {

    Drive,

    Hover,

    Walk,

    Fly,

    Teleport,

    Ship,

    Jumpjet,

    Rocket,

    Tunnel,

    Mech,
}

impl LocomotorKind {
    #[cfg(test)]
    pub const ALL: [Self; 10] = [
        Self::Drive,
        Self::Hover,
        Self::Walk,
        Self::Fly,
        Self::Teleport,
        Self::Ship,
        Self::Jumpjet,
        Self::Rocket,
        Self::Tunnel,
        Self::Mech,
    ];

    pub const fn table_index(self) -> usize {
        self as usize
    }

    pub const fn clsid(self) -> &'static str {
        INSTALLED_CLSID_KIND_TABLE[self.table_index()].0
    }
}

pub const INSTALLED_CLSID_KIND_TABLE: [(&str, LocomotorKind); 10] = [
    (
        "{4A582741-9839-11D1-B709-00A024DDAFD1}",
        LocomotorKind::Drive,
    ),
    (
        "{4A582742-9839-11D1-B709-00A024DDAFD1}",
        LocomotorKind::Hover,
    ),
    (
        "{4A582744-9839-11D1-B709-00A024DDAFD1}",
        LocomotorKind::Walk,
    ),
    ("{4A582746-9839-11D1-B709-00A024DDAFD1}", LocomotorKind::Fly),
    (
        "{4A582747-9839-11D1-B709-00A024DDAFD1}",
        LocomotorKind::Teleport,
    ),
    (
        "{2BEA74E1-7CCA-11D3-BE14-00104B62A16C}",
        LocomotorKind::Ship,
    ),
    (
        "{92612C46-F71F-11D1-AC9F-006008055BB5}",
        LocomotorKind::Jumpjet,
    ),
    (
        "{B7B49766-E576-11D3-9BD9-00104B972FE8}",
        LocomotorKind::Rocket,
    ),
    (
        "{4A582743-9839-11D1-B709-00A024DDAFD1}",
        LocomotorKind::Tunnel,
    ),
    (
        "{55D141B8-DB94-11D1-AC98-006008055BB5}",
        LocomotorKind::Mech,
    ),
];

pub fn kind_from_clsid(text: &str) -> Option<LocomotorKind> {
    let normalized = text
        .trim()
        .strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
        .unwrap_or_else(|| text.trim());

    if let Some(kind) = INSTALLED_CLSID_KIND_TABLE
        .iter()
        .find(|(clsid, _)| clsid[1..clsid.len() - 1].eq_ignore_ascii_case(normalized))
        .map(|(_, kind)| *kind)
    {
        return Some(kind);
    }

    #[cfg(feature = "phobos")]
    {
        kind_from_alias(text)
    }
    #[cfg(not(feature = "phobos"))]
    {
        None
    }
}

#[cfg(feature = "phobos")]
fn kind_from_alias(text: &str) -> Option<LocomotorKind> {
    let text = text.trim();
    if text.starts_with('{') {
        return None;
    }
    Some(match text.to_ascii_lowercase().as_str() {
        "drive" => LocomotorKind::Drive,
        "jumpjet" => LocomotorKind::Jumpjet,
        "hover" => LocomotorKind::Hover,
        "rocket" => LocomotorKind::Rocket,
        "walk" => LocomotorKind::Walk,
        "fly" => LocomotorKind::Fly,
        "teleport" => LocomotorKind::Teleport,
        "ship" => LocomotorKind::Ship,
        "tunnel" => LocomotorKind::Tunnel,
        "mech" => LocomotorKind::Mech,
        _ => return None,
    })
}

pub const DEFAULT_INSTALLED_KIND: LocomotorKind = LocomotorKind::Teleport;

pub fn resolve_installed_kind(value: Option<&str>) -> LocomotorKind {
    value
        .and_then(kind_from_clsid)
        .unwrap_or(DEFAULT_INSTALLED_KIND)
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Default,
)]
pub enum SpeedType {

    Foot = 0,

    #[default]
    Track,

    Wheel,

    Hover,

    Winged,

    Float,

    Amphibious,

    FloatBeach,

    Invalid = -1,
}

impl SpeedType {

    pub(crate) fn read_vehicle_pass(
        self,
        section: &crate::rules::ini_parser::IniSection,
        crusher: bool,
    ) -> Self {
        let current = section.read_speed_type("SpeedType", self);
        let default = if current == Self::Invalid {
            if crusher { Self::Track } else { Self::Wheel }
        } else {
            current
        };
        section.read_speed_type("SpeedType", default)
    }

    pub const ALL_WITH_LAND_ROWS: &[SpeedType] = &[
        SpeedType::Foot,
        SpeedType::Track,
        SpeedType::Wheel,
        SpeedType::Hover,
        SpeedType::Float,
        SpeedType::Amphibious,
        SpeedType::FloatBeach,
    ];

    pub fn from_ini(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "foot" => Self::Foot,
            "track" => Self::Track,
            "wheel" => Self::Wheel,
            "float" => Self::Float,
            "amphibious" => Self::Amphibious,
            "winged" => Self::Winged,
            "floatbeach" => Self::FloatBeach,
            "hover" => Self::Hover,
            _ => Self::Invalid,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Invalid => "Invalid",
            Self::Foot => "Foot",
            Self::Track => "Track",
            Self::Wheel => "Wheel",
            Self::Float => "Float",
            Self::Amphibious => "Amphibious",
            Self::Winged => "Winged",
            Self::FloatBeach => "FloatBeach",
            Self::Hover => "Hover",
        }
    }

    pub fn cycle_next(&self) -> SpeedType {
        let list = Self::ALL_WITH_LAND_ROWS;
        let idx = list.iter().position(|s| s == self).unwrap_or(0);
        list[(idx + 1) % list.len()]
    }

    pub fn cycle_prev(&self) -> SpeedType {
        let list = Self::ALL_WITH_LAND_ROWS;
        let idx = list.iter().position(|s| s == self).unwrap_or(0);
        list[(idx + list.len() - 1) % list.len()]
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[repr(i8)]
#[derive(Default)]
pub enum MovementZone {

    Invalid = -1,

    #[default]
    Normal = 0,

    Crusher = 1,

    Destroyer = 2,

    AmphibiousDestroyer = 3,

    AmphibiousCrusher = 4,

    Amphibious = 5,

    Subterranean = 6,

    Infantry = 7,

    InfantryDestroyer = 8,

    Fly = 9,

    Water = 10,

    WaterBeach = 11,

    CrusherAll = 12,
}

impl MovementZone {

    pub fn from_ini(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "normal" => Self::Normal,
            "crusher" => Self::Crusher,
            "destroyer" => Self::Destroyer,
            "amphibiousdestroyer" => Self::AmphibiousDestroyer,
            "amphibiouscrusher" => Self::AmphibiousCrusher,
            "amphibious" => Self::Amphibious,

            "subterannean" | "subterranean" => Self::Subterranean,
            "infantry" => Self::Infantry,
            "infantrydestroyer" => Self::InfantryDestroyer,
            "fly" => Self::Fly,
            "water" => Self::Water,
            "waterbeach" => Self::WaterBeach,
            "crusherall" => Self::CrusherAll,
            _ => {
                log::warn!(
                    "Unknown MovementZone '{}', preserving binary invalid row -1",
                    value
                );
                Self::Invalid
            }
        }
    }

    pub fn matrix_row(self) -> Option<usize> {
        if self == Self::Invalid {
            None
        } else {
            Some(self as usize)
        }
    }

    pub fn all_ground() -> &'static [MovementZone] {
        &[
            MovementZone::Normal,
            MovementZone::Crusher,
            MovementZone::Destroyer,
            MovementZone::AmphibiousDestroyer,
            MovementZone::AmphibiousCrusher,
            MovementZone::Amphibious,
            MovementZone::Subterranean,
            MovementZone::Infantry,
            MovementZone::InfantryDestroyer,
            MovementZone::Fly,
            MovementZone::Water,
            MovementZone::WaterBeach,
            MovementZone::CrusherAll,
        ]
    }

    pub fn can_use_bridges(&self) -> bool {
        !matches!(
            self,
            MovementZone::Water
                | MovementZone::WaterBeach
                | MovementZone::Fly
                | MovementZone::Invalid
        )
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    const DORMANT_CLSID_TUNNEL: &str = "4A582743-9839-11D1-B709-00A024DDAFD1";
    const DORMANT_CLSID_DROPPOD: &str = "4A582745-9839-11D1-B709-00A024DDAFD1";

    #[test]
    fn dormant_clsids_absent_from_retail_inis() {
        for name in ["rulesmd.ini"] {
            let Some(text) = crate::rules::retail_ini_fixture::retail_ini_text(name) else {
                return;
            };
            let upper = text.to_ascii_uppercase();
            for (label, clsid) in [
                ("Tunnel", DORMANT_CLSID_TUNNEL),
                ("DropPod", DORMANT_CLSID_DROPPOD),
            ] {
                let hits = upper.matches(clsid).count();
                assert_eq!(
                    hits, 0,
                    "{name} references the {label} locomotor CLSID {clsid} {hits} time(s), \
                     which no retail type selected"
                );
            }
        }
    }

    #[test]
    fn installed_table_resolves_every_row_with_and_without_braces() {
        for &(clsid, kind) in &INSTALLED_CLSID_KIND_TABLE {
            assert_eq!(kind_from_clsid(clsid), Some(kind), "CLSID: {clsid}");
            assert_eq!(
                kind_from_clsid(&clsid[1..clsid.len() - 1]),
                Some(kind),
                "braceless CLSID: {clsid}"
            );
            assert_eq!(resolve_installed_kind(Some(clsid)), kind);
        }
    }

    #[test]
    fn retail_locomotor_keys_select_only_installed_kinds() {

        let Some(rulesmd) = crate::rules::retail_ini_fixture::retail_ini_text("rulesmd.ini") else {
            return;
        };
        let mut histogram = std::collections::BTreeMap::new();
        let mut locomotor_key_total = 0usize;
        for raw_line in rulesmd.lines() {
            let line = raw_line.split_once(';').map_or(raw_line, |(body, _)| body);
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if !key.trim().eq_ignore_ascii_case("Locomotor") {
                continue;
            }
            locomotor_key_total += 1;
            if let Some(kind) = kind_from_clsid(value.trim()) {
                *histogram.entry(kind).or_insert(0usize) += 1;
            }
        }
        let expected = std::collections::BTreeMap::from([
            (LocomotorKind::Walk, 60),
            (LocomotorKind::Drive, 52),
            (LocomotorKind::Ship, 13),
            (LocomotorKind::Jumpjet, 9),
            (LocomotorKind::Fly, 8),
            (LocomotorKind::Teleport, 6),
            (LocomotorKind::Hover, 4),
            (LocomotorKind::Rocket, 3),
        ]);
        assert_eq!(histogram, expected);
        assert_eq!(locomotor_key_total, 155);
    }

    #[test]
    fn six_stock_teleport_sections_resolve_to_teleport() {
        for section_value in [
            "{4A582747-9839-11d1-B709-00A024DDAFD1}",
            "{4A582747-9839-11d1-B709-00A024DDAFD1}",
            "{4A582747-9839-11d1-B709-00A024DDAFD1}",
            "{4A582747-9839-11d1-B709-00A024DDAFD1}",
            "{4A582747-9839-11d1-B709-00A024DDAFD1}",
            "{4A582747-9839-11D1-B709-00A024DDAFD1}",
        ] {
            assert_eq!(
                resolve_installed_kind(Some(section_value)),
                LocomotorKind::Teleport
            );
        }
    }

    #[test]
    fn absent_and_unparseable_values_take_the_constructor_seed() {
        assert_eq!(resolve_installed_kind(None), DEFAULT_INSTALLED_KIND);
        for bad in ["", "not-a-guid", "{00000000-0000-0000-0000-000000000000}"] {
            assert_eq!(kind_from_clsid(bad), None);
            assert_eq!(resolve_installed_kind(Some(bad)), DEFAULT_INSTALLED_KIND);
        }
    }

    #[test]
    fn tunnel_clsid_selects_the_tunnel_class() {
        for value in [
            "{4A582743-9839-11d1-B709-00A024DDAFD1}",
            "{4A582743-9839-11D1-B709-00A024DDAFD1}",
        ] {
            assert_eq!(resolve_installed_kind(Some(value)), LocomotorKind::Tunnel);
        }
    }

    #[test]
    fn authored_mech_clsid_installs_its_own_class() {

        let mech = "{55D141B8-DB94-11D1-AC98-006008055BB5}";
        assert_eq!(resolve_installed_kind(Some(mech)).clsid(), mech);
    }

    #[test]
    fn gsi_04_04_movement_zone_parser_accepts_retail_labels_and_subterranean_alias() {
        assert_eq!(MovementZone::from_ini("Normal"), MovementZone::Normal);
        assert_eq!(MovementZone::from_ini("crusher"), MovementZone::Crusher);
        assert_eq!(MovementZone::from_ini("DESTROYER"), MovementZone::Destroyer);
        assert_eq!(
            MovementZone::from_ini("AmphibiousCrusher"),
            MovementZone::AmphibiousCrusher
        );
        assert_eq!(
            MovementZone::from_ini("AmphibiousDestroyer"),
            MovementZone::AmphibiousDestroyer
        );
        assert_eq!(MovementZone::from_ini("Infantry"), MovementZone::Infantry);
        assert_eq!(
            MovementZone::from_ini("InfantryDestroyer"),
            MovementZone::InfantryDestroyer
        );
        assert_eq!(MovementZone::from_ini("Fly"), MovementZone::Fly);
        assert_eq!(
            MovementZone::from_ini("Subterannean"),
            MovementZone::Subterranean
        );
        assert_eq!(
            MovementZone::from_ini("Amphibious"),
            MovementZone::Amphibious
        );
        assert_eq!(MovementZone::from_ini("Water"), MovementZone::Water);
        assert_eq!(
            MovementZone::from_ini("WaterBeach"),
            MovementZone::WaterBeach
        );
        assert_eq!(
            MovementZone::from_ini("CrusherAll"),
            MovementZone::CrusherAll
        );
        assert_eq!(
            MovementZone::from_ini("Subterranean"),
            MovementZone::Subterranean
        );
        assert_eq!(
            MovementZone::from_ini("Subterrannean"),
            MovementZone::Invalid
        );
    }

    #[test]
    fn test_movement_zone_unknown_preserves_invalid_row() {
        assert_eq!(MovementZone::from_ini("invalid"), MovementZone::Invalid);
        assert_eq!(MovementZone::Invalid.matrix_row(), None);
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_locomotor_aliases_select_their_kinds() {
        for (alias, kind) in [
            ("Drive", LocomotorKind::Drive),
            ("jumpJET", LocomotorKind::Jumpjet),
            ("Hover", LocomotorKind::Hover),
            ("Rocket", LocomotorKind::Rocket),
            ("walk", LocomotorKind::Walk),
            ("Fly", LocomotorKind::Fly),
            ("Teleport", LocomotorKind::Teleport),
            ("Ship", LocomotorKind::Ship),
            ("tunnel", LocomotorKind::Tunnel),
        ] {
            assert_eq!(kind_from_clsid(alias), Some(kind), "alias {alias}");
            assert_eq!(resolve_installed_kind(Some(alias)), kind, "alias {alias}");
        }
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_dormant_and_unknown_aliases_keep_the_teleport_seed() {
        for value in ["Chrono", "DropPod", "droppod", "{Drive}"] {
            assert_eq!(kind_from_clsid(value), None, "{value}");
            assert_eq!(resolve_installed_kind(Some(value)), DEFAULT_INSTALLED_KIND);
        }
    }

    #[cfg(not(feature = "phobos"))]
    #[test]
    fn locomotor_aliases_require_the_phobos_feature() {
        assert_eq!(kind_from_clsid("Drive"), None);
        assert_eq!(
            resolve_installed_kind(Some("Drive")),
            DEFAULT_INSTALLED_KIND
        );
    }
}
