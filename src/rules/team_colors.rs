use std::collections::{BTreeMap, BTreeSet};

use crate::rules::color_scheme::{ColorSchemeEntry, hsv_to_rgb};
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::skirmish_colors::SkirmishColorMode;

pub const MAX_TEAM_COLORS: usize = 15;

const WARM_END: u8 = 48;

const WARM_START: u8 = 210;

const MIN_CHROMA: u8 = 90;

const MIN_SEPARATION: i32 = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnemyTeamPalette {
    entries: Vec<HouseColorIndex>,
}

impl EnemyTeamPalette {

    pub fn from_rules(colors: SkirmishColorMode, schemes: &[ColorSchemeEntry]) -> Self {
        let mut candidates: Vec<(usize, [u8; 3], [u8; 3])> = Vec::new();
        for priority in colors.lobby_priorities() {
            let entry = colors.entry_for_priority(i32::from(priority));
            let Some(scheme) = schemes.get(entry) else {
                continue;
            };
            if candidates.iter().any(|&(seen, _, _)| seen == entry) {
                continue;
            }
            let hsv = scheme.hsv;
            if !is_warm(hsv[0]) || hsv[1] < MIN_CHROMA || hsv[2] < MIN_CHROMA {
                continue;
            }
            candidates.push((entry, hsv, hsv_to_rgb(hsv)));
        }
        if candidates.is_empty() {
            return Self::default();
        }

        candidates.sort_by_key(|&(entry, hsv, _)| (red_distance(hsv[0]), entry));

        let mut picked: Vec<(usize, [u8; 3])> = vec![(candidates[0].0, candidates[0].2)];
        while picked.len() < MAX_TEAM_COLORS && picked.len() < candidates.len() {
            let next = candidates
                .iter()
                .filter(|(entry, _, _)| !picked.iter().any(|&(taken, _)| taken == *entry))
                .map(|&(entry, _, rgb)| (entry, rgb, separation(rgb, &picked)))
                .max_by_key(|&(entry, _, distance)| (distance, std::cmp::Reverse(entry)));
            let Some((entry, rgb, distance)) = next else {
                break;
            };
            if distance < MIN_SEPARATION * MIN_SEPARATION {
                break;
            }
            picked.push((entry, rgb));
        }
        Self {
            entries: picked
                .into_iter()
                .map(|(entry, _)| HouseColorIndex(u8::try_from(entry).unwrap_or(0)))
                .collect(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_entries(entries: &[HouseColorIndex]) -> Self {
        Self {
            entries: entries.to_vec(),
        }
    }

    pub fn entries(&self) -> &[HouseColorIndex] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn team_color(&self, rank: usize) -> Option<HouseColorIndex> {
        if self.entries.is_empty() {
            return None;
        }
        let index = if rank < self.entries.len() {
            rank
        } else {
            stable_index(&format!("team{rank}"), self.entries.len())
        };
        self.entries.get(index).copied()
    }

    pub fn teamless_color(
        &self,
        owner: &str,
        taken: &[HouseColorIndex],
    ) -> Option<HouseColorIndex> {
        if self.entries.is_empty() {
            return None;
        }
        let free: Vec<HouseColorIndex> = self
            .entries
            .iter()
            .copied()
            .filter(|entry| !taken.contains(entry))
            .collect();
        let pool = if free.is_empty() {
            &self.entries
        } else {
            &free
        };
        pool.get(stable_index(owner, pool.len())).copied()
    }
}

pub fn enemy_team_ranks(
    teams: impl IntoIterator<Item = u8>,
    local_team: Option<u8>,
) -> BTreeMap<u8, usize> {
    let mut present: BTreeSet<u8> = teams.into_iter().collect();
    if let Some(local) = local_team {
        present.remove(&local);
    }
    present
        .into_iter()
        .enumerate()
        .map(|(rank, team)| (team, rank))
        .collect()
}

fn stable_index(key: &str, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash % len as u64) as usize
}

fn is_warm(hue: u8) -> bool {
    hue <= WARM_END || hue >= WARM_START
}

fn red_distance(hue: u8) -> i16 {
    let hue = i16::from(hue);
    hue.min(255 - hue)
}

fn separation(rgb: [u8; 3], picked: &[(usize, [u8; 3])]) -> i32 {
    picked
        .iter()
        .map(|&(_, other)| {
            let dr = i32::from(rgb[0]) - i32::from(other[0]);
            let dg = i32::from(rgb[1]) - i32::from(other[1]);
            let db = i32::from(rgb[2]) - i32::from(other[2]);
            dr * dr + dg * dg + db * db
        })
        .min()
        .unwrap_or(0)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    fn scheme(name: &str, hsv: [u8; 3]) -> ColorSchemeEntry {
        ColorSchemeEntry {
            name: name.to_owned(),
            hsv,
        }
    }

    fn retail_like() -> (SkirmishColorMode, Vec<ColorSchemeEntry>) {
        let raw: &[(&str, [u8; 3])] = &[
            ("LightGold", [25, 255, 255]),
            ("Gold", [43, 239, 255]),
            ("LightGrey", [0, 0, 240]),
            ("Grey", [0, 0, 131]),
            ("Red", [20, 255, 184]),
            ("DarkRed", [0, 230, 255]),
            ("Orange", [25, 230, 255]),
            ("Magenta", [221, 102, 255]),
            ("Purple", [201, 201, 189]),
            ("LightBlue", [119, 143, 255]),
            ("DarkBlue", [153, 214, 212]),
            ("NeonBlue", [185, 156, 238]),
            ("DarkSky", [131, 200, 230]),
            ("Green", [104, 241, 195]),
            ("DarkGreen", [81, 200, 210]),
            ("NeonGreen", [0, 0, 0]),
            ("Yellow", [38, 159, 255]),
            ("JimBurgundy", [250, 255, 120]),
            ("JimRose", [249, 135, 252]),
            ("JimHotPink", [227, 255, 255]),
            ("JimPlum", [229, 255, 170]),
            ("JimBrown", [23, 255, 144]),
            ("JimTan", [18, 150, 195]),
            ("JimBronze", [41, 240, 190]),
            ("JimLime", [54, 255, 235]),
            ("JimOlive", [49, 159, 140]),
            ("JimNeonGreen", [84, 255, 255]),
            ("JimForest", [86, 251, 120]),
            ("JimMint", [107, 120, 255]),
            ("JimSeaGreen", [113, 210, 200]),
            ("JimTeal", [123, 255, 145]),
            ("JimAzure", [138, 255, 215]),
            ("JimRoyalBlue", [168, 255, 215]),
            ("JimNavy", [165, 210, 125]),
            ("JimSteelBlue", [139, 240, 125]),
            ("JimPeriwinkle", [166, 120, 255]),
            ("JimViolet", [188, 255, 255]),
            ("JimLavender", [185, 120, 175]),
            ("JimOrchid", [204, 165, 255]),
        ];
        let schemes: Vec<ColorSchemeEntry> =
            raw.iter().map(|&(name, hsv)| scheme(name, hsv)).collect();

        let extras: Vec<u8> = (16..38).collect();
        (SkirmishColorMode::with_extra_entries(&extras), schemes)
    }

    fn palette() -> (EnemyTeamPalette, Vec<ColorSchemeEntry>) {
        let (colors, schemes) = retail_like();
        (EnemyTeamPalette::from_rules(colors, &schemes), schemes)
    }

    #[test]
    fn the_palette_is_warm_distinct_and_starts_at_red() {
        let (palette, schemes) = palette();
        let entries = palette.entries();
        assert!(!entries.is_empty(), "retail rules list warm colours");
        assert!(entries.len() <= MAX_TEAM_COLORS);

        let mut seen = Vec::with_capacity(entries.len());
        for (slot, &entry) in entries.iter().enumerate() {
            assert!(!seen.contains(&entry), "slot {slot} repeats an entry");
            seen.push(entry);
            let hsv = schemes[usize::from(entry.0)].hsv;
            assert!(
                is_warm(hsv[0]),
                "slot {slot} takes a hue outside the warm end: {hsv:?}"
            );
            assert!(hsv[1] >= MIN_CHROMA && hsv[2] >= MIN_CHROMA);
        }

        let first = schemes[usize::from(entries[0].0)].hsv[0];
        let nearest = entries
            .iter()
            .map(|entry| red_distance(schemes[usize::from(entry.0)].hsv[0]))
            .min()
            .unwrap();
        assert_eq!(red_distance(first), nearest);
    }

    #[test]
    fn enemy_teams_rank_from_red_whatever_their_team_number() {
        let (palette, schemes) = palette();
        let ranks = enemy_team_ranks([0, 1, 2, 3], Some(0));
        assert_eq!(ranks.get(&1), Some(&0));
        assert_eq!(ranks.get(&2), Some(&1));
        assert_eq!(ranks.get(&3), Some(&2));
        assert_eq!(ranks.get(&0), None, "the local team draws no enemy colour");

        let first = palette.team_color(0).unwrap();
        assert_eq!(first, palette.entries()[0]);

        let first_hue = schemes[usize::from(first.0)].hsv[0];
        assert!(red_distance(first_hue) <= 8, "team A reads as red");
    }

    #[test]
    fn teams_past_the_palette_repeat_stably() {
        let (palette, _) = palette();
        let len = palette.entries().len();
        for rank in len..len + 20 {
            let color = palette.team_color(rank).expect("a reused entry");
            assert!(palette.entries().contains(&color));
            assert_eq!(palette.team_color(rank), Some(color), "stable per rank");
        }
    }

    #[test]
    fn teamless_houses_take_free_colours_then_share() {
        let (palette, _) = palette();
        let entries = palette.entries().to_vec();
        let mut taken: Vec<HouseColorIndex> = vec![entries[0], entries[1]];
        let mut handed = Vec::new();
        for owner in ["Computer1", "Computer2", "Computer3"] {
            let color = palette.teamless_color(owner, &taken).unwrap();
            assert!(entries.contains(&color));
            assert!(!taken.contains(&color), "{owner} takes a free colour");
            assert_eq!(
                palette.teamless_color(owner, &taken),
                Some(color),
                "stable per owner"
            );
            taken.push(color);
            handed.push(color);
        }

        let full: Vec<HouseColorIndex> = entries.clone();
        assert!(palette.teamless_color("Computer4", &full).is_some());
    }

    #[test]
    fn a_palette_without_warm_colours_is_empty() {
        let schemes = vec![
            scheme("Green", [85, 230, 255]),
            scheme("Blue", [170, 230, 255]),
        ];
        let palette =
            EnemyTeamPalette::from_rules(SkirmishColorMode::with_extra_entries(&[]), &schemes);
        assert!(palette.is_empty());
        assert_eq!(palette.team_color(0), None);
        assert_eq!(palette.teamless_color("Computer1", &[]), None);
    }

    #[test]
    fn the_palette_is_deterministic() {
        let (colors, schemes) = retail_like();
        assert_eq!(
            EnemyTeamPalette::from_rules(colors, &schemes),
            EnemyTeamPalette::from_rules(colors, &schemes)
        );
        assert_eq!(
            enemy_team_ranks([3, 1, 2], Some(9)),
            enemy_team_ranks([1, 2, 3], None)
        );
    }
}
