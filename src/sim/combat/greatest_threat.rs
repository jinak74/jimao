use std::ops::ControlFlow;

use super::combat_targeting::AttackerSnapshot;
use super::combat_weapon::{
    AttackerFacts, SelectedWeapon, attacker_facts, controlled_transport_house, current_weapon,
    get_weapon, is_ally_by_object, is_armed, is_occupied, occupied_reach_cells,
    passive_scan_class_bits, primary_warhead_spares_medium_and_wood, resolve_selected_weapon,
    resolve_weapon_index, techno_target_facts, weapon_damage_value, what_weapon_should_i_use,
};
use super::threat_mask::{self, InfantryScanner};
use super::threat_range::{ScanRange, scan_range};
use crate::map::cell_index::{
    MAX_CELL_SIDE, NativeCellIdentity, square_ring_cells, square_rings_covering_rect,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::{ObjectType, TargetZoneScanType, VhpScan};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
};
use crate::sim::game_entity::{DistributedFireCandidate, GameEntity};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::movement::coord_cell;
use crate::sim::movement::ground_pose::{object_get_coords, position_world_coord};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::occupancy::{CellObjectMember, OccupancyGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::{ProjectileCoord, cell_ref_target_coord};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::map_rect;
use crate::sim::world::map_size_diamond;
use crate::util::lepton::{lepton_to_cell, lepton_to_cell_packed};
use crate::util::native_x87::{
    MaskedX87Chop53 as ScoreX87, MaskedX87Ordering, MaskedX87Value, NativeF64Bits,
};

const THREAT_SCORE_BASE: f64 = 100_000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct RetargetAfterStop(bool);

impl RetargetAfterStop {

    pub(crate) const fn get(self) -> bool {
        self.0
    }

    pub(crate) fn mark_stopped_cannot_fire(&mut self) {
        self.0 = true;
    }

    pub(crate) fn finish_scan(&mut self, found: bool) {
        if !found {
            self.0 = false;
        }
    }

    pub(crate) fn clear_for_rescue(&mut self) {
        self.0 = false;
    }

    pub(crate) const fn coerce_mask(self, mask: u32) -> u32 {
        if self.0 { (mask & !2) | 1 } else { mask }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ThreatCoefficients {

    pub my_effectiveness: f64,

    pub target_effectiveness: f64,

    pub target_special_threat: f64,

    pub target_strength: f64,

    pub target_distance: f64,
}

impl ThreatCoefficients {

    pub(crate) fn resolve(
        rules: &RuleSet,
        scorer_type: &ObjectType,
        scorer_house_byte_set: bool,
    ) -> Self {
        let general = &rules.general;
        if scorer_house_byte_set {

            let coefficients = scorer_type.threat_coefficients();
            Self {
                my_effectiveness: coefficients.my_effectiveness(),
                target_effectiveness: coefficients.target_effectiveness(),
                target_special_threat: coefficients.target_special_threat(),
                target_strength: coefficients.target_strength(),
                target_distance: coefficients.target_distance(),
            }
        } else {
            Self {
                my_effectiveness: general.dumb_my_effectiveness_coefficient,
                target_effectiveness: general.dumb_target_effectiveness_coefficient,
                target_special_threat: general.dumb_target_special_threat_coefficient,
                target_strength: general.dumb_target_strength_coefficient,
                target_distance: general.dumb_target_distance_coefficient,
            }
        }
    }
}

pub(crate) const HOUSE_SELECTS_OWN_COEFFICIENTS: bool = true;

fn load_threat_double(value: f64) -> MaskedX87Value {
    ScoreX87::load_f64(NativeF64Bits::from_bits(value.to_bits()))
}

fn spill_threat_double(value: MaskedX87Value) -> MaskedX87Value {
    ScoreX87::load_f64(ScoreX87::store_f64_masked_chop(value))
}

fn special_threat_terms(
    score: MaskedX87Value,
    coefficient: MaskedX87Value,
    special_threat_value: f64,
    enemy_bonus: Option<f64>,
) -> MaskedX87Value {
    let score = spill_threat_double(ScoreX87::add(
        ScoreX87::mul(coefficient, load_threat_double(special_threat_value)),
        score,
    ));
    match enemy_bonus {
        Some(bonus) => spill_threat_double(ScoreX87::add(score, load_threat_double(bonus))),
        None => score,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThreatReference {

    NullCoord,

    Coords([i32; 3]),
}

pub(crate) fn calculate_threat_score(
    entities: &EntityStore,
    scorer_id: u64,
    candidate_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    coefficients: ThreatCoefficients,
    reference: ThreatReference,
    scorer_enemy_house: Option<InternedId>,
    frame: i32,
) -> Option<MaskedX87Value> {
    let scorer = entities.get(scorer_id)?;
    let candidate = entities.get(candidate_id)?;
    let pair = ThreatPair {
        frame,
        scorer,
        scorer_type: interner.object_type(scorer.type_ref(), rules)?,
        candidate,
        candidate_type: interner.object_type(candidate.type_ref(), rules)?,
        candidate_allies_scorer: is_ally_by_object(
            alliances,
            interner,
            candidate.owner(),
            scorer.owner(),
        ),
    };

    let candidate_as_target = techno_target_facts(
        candidate,
        pair.candidate_type,
        terrain,
        is_ally_by_object(alliances, interner, scorer.owner(), candidate.owner()),
        frame,
        rules,
        interner,
    );
    let scorer_weapon = resolve_selected_weapon(
        rules,
        scorer,
        pair.scorer_type,
        &attacker_facts(scorer, pair.scorer_type),
        Some(&candidate_as_target),
        entities,
        interner,
    );
    threat_score(
        &pair,
        scorer_weapon.as_ref(),
        entities,
        rules,
        interner,
        terrain,
        coefficients,
        reference,
        scorer_enemy_house,
    )
}

struct ThreatPair<'e, 'r> {

    frame: i32,
    scorer: &'e GameEntity,
    scorer_type: &'r ObjectType,
    candidate: &'e GameEntity,
    candidate_type: &'r ObjectType,
    candidate_allies_scorer: bool,
}

fn threat_score(
    pair: &ThreatPair<'_, '_>,
    scorer_weapon: Option<&SelectedWeapon<'_>>,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    coefficients: ThreatCoefficients,
    reference: ThreatReference,
    scorer_enemy_house: Option<InternedId>,
) -> Option<MaskedX87Value> {
    let &ThreatPair {
        frame,
        scorer,
        scorer_type,
        candidate,
        candidate_type,
        candidate_allies_scorer,
    } = pair;
    let coeff_a = load_threat_double(coefficients.my_effectiveness);
    let coeff_b = load_threat_double(coefficients.target_effectiveness);
    let coeff_c = load_threat_double(coefficients.target_special_threat);
    let coeff_d = load_threat_double(coefficients.target_strength);
    let coeff_e = load_threat_double(coefficients.target_distance);
    let mut score = ScoreX87::load_i32(0);

    let scorer_as_target = techno_target_facts(
        scorer,
        scorer_type,
        terrain,
        candidate_allies_scorer,
        frame,
        rules,
        interner,
    );
    if let Some(selected) = resolve_selected_weapon(
        rules,
        candidate,
        candidate_type,
        &attacker_facts(candidate, candidate_type),
        Some(&scorer_as_target),
        entities,
        interner,
    ) {
        let verses = ScoreX87::load_f64(
            selected
                .warhead
                .interaction(scorer_type.armor_id())
                .multiplier(),
        );
        let mut term = ScoreX87::mul(coeff_b, verses);
        if candidate
            .attack_target
            .target()
            .is_some_and(|target| target == super::TargetKind::Entity(scorer.stable_id()))
        {
            term = ScoreX87::neg(term);
        }
        score = spill_threat_double(term);
    }

    score = special_threat_terms(
        score,
        coeff_c,
        candidate_type.special_threat_value,
        (scorer_enemy_house == Some(candidate.owner()))
            .then_some(rules.general.enemy_house_threat_bonus),
    );

    if let Some(selected) = scorer_weapon {
        let verses = ScoreX87::load_f64(
            selected
                .warhead
                .interaction(candidate_type.armor_id())
                .multiplier(),
        );
        score = spill_threat_double(ScoreX87::add(ScoreX87::mul(coeff_a, verses), score));
    }

    let health_ratio = candidate.health.ratio(candidate_type.strength);
    score = spill_threat_double(ScoreX87::add(ScoreX87::mul(health_ratio, coeff_d), score));

    let (scorer_coord, null_coord) = match reference {
        ThreatReference::NullCoord | ThreatReference::Coords([0, 0, 0]) => {
            (object_get_coords(scorer, terrain), true)
        }
        ThreatReference::Coords([x, y, z]) => (DriveCoord { x, y, z }, false),
    };
    let candidate_coord = object_get_coords(candidate, terrain);
    let distance_leptons = crate::util::native_x87::sqrt_approx_length([
        scorer_coord.x.wrapping_sub(candidate_coord.x),
        scorer_coord.z.wrapping_sub(candidate_coord.z),
        scorer_coord.y.wrapping_sub(candidate_coord.y),
    ]);
    let distance = if null_coord {

        lepton_to_cell(distance_leptons)
    } else {

        distance_leptons
    };
    let range_cells = scorer_weapon.map_or_else(
        || {
            scorer_type
                .guard_range
                .map_or(0, |range| range.to_num::<i32>())
        },

        |selected| selected.weapon.range_leptons / 256,
    );
    let beyond_range = distance.wrapping_sub(range_cells).max(0);
    score = ScoreX87::add(
        ScoreX87::mul(ScoreX87::load_i32(beyond_range), coeff_e),
        score,
    );
    Some(ScoreX87::add(score, load_threat_double(THREAT_SCORE_BASE)))
}

fn rejects_vhp_candidate(mode: VhpScan, estimated_health: i32) -> bool {
    mode == VhpScan::Strong && estimated_health <= 0
}

fn truncate_score(score: MaskedX87Value) -> i32 {

    ScoreX87::ftol_i32_low_masked(score)
}

fn adjust_vhp_score(mode: VhpScan, estimated_health: i32, strength: i32, score: i32) -> i32 {
    if mode != VhpScan::Normal {
        score
    } else if estimated_health <= 0 {
        score / 2
    } else if estimated_health <= strength / 2 {
        score.wrapping_mul(2)
    } else {
        score
    }
}

fn finish_score(score: i32) -> Option<i32> {
    if score == 0 {
        return None;
    }
    Some(score.max(1))
}

fn is_early_return_ring(ring: i32, radius: i32) -> bool {
    ring == radius / 4 || ring == radius / 2
}

fn scan_radius_cells(
    scanner: &GameEntity,
    obj: &ObjectType,
    rules: &RuleSet,
    range: ScanRange,
    weapon_ranges: [i32; 2],
    entities: &EntityStore,
    interner: &StringInterner,
) -> i32 {
    if is_occupied(scanner, obj) {
        return occupied_reach_cells(obj, rules).wrapping_add(1);
    }
    match range {
        ScanRange::Hard(leptons) => lepton_to_cell(leptons),
        ScanRange::CanFireAt => {
            let leptons = if obj.turret_count > 0 && !obj.is_gattling {
                super::combat_weapon::weapon_range(
                    scanner,
                    obj,
                    scanner.current_weapon_number(),
                    entities,
                    rules,
                    interner,
                )
            } else if obj.underwater && obj.organic && obj.self_healing {
                obj.guard_range.map_or(0, |range| range.to_bits() >> 8)
            } else {
                weapon_ranges[0].max(weapon_ranges[1])
            };
            let air_bonus = obj.air_range_bonus.map_or(0, |bonus| bonus.to_bits() >> 8);
            lepton_to_cell(leptons)
                .wrapping_add(lepton_to_cell(air_bonus))
                .wrapping_add(1)
        }

        ScanRange::NoCutoff => 0,
    }
}

#[derive(Clone)]
struct OwnerMemo {
    answers: [Option<(InternedId, bool)>; Self::OWNERS],
}

impl Default for OwnerMemo {
    fn default() -> Self {
        Self {
            answers: [None; Self::OWNERS],
        }
    }
}

impl OwnerMemo {

    const OWNERS: usize = 48;

    fn answer(&mut self, owner: InternedId, ask: impl FnOnce() -> bool) -> bool {
        for slot in &mut self.answers {
            match *slot {
                Some((asked, answer)) if asked == owner => return answer,
                Some(_) => {}
                None => {
                    let answer = ask();
                    *slot = Some((owner, answer));
                    return answer;
                }
            }
        }
        ask()
    }
}

struct ScanContext<'a> {
    entities: &'a EntityStore,

    scanner: &'a GameEntity,

    los: crate::sim::combat::line_of_fire::LineOfFireInputs<'a>,
    rules: &'a RuleSet,
    interner: &'a StringInterner,
    attacker: &'a AttackerSnapshot,
    attacker_obj: &'a ObjectType,
    fog: Option<&'a FogState>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    require_playfield_membership: bool,
    range: ScanRange,
    coefficients: ThreatCoefficients,
    zone_grid: Option<&'a ZoneGrid>,

    mask: u32,

    scan_coord: [i32; 3],
    standing: ScannerStanding<'a>,

    cells: &'a OccupancyGrid,

    healer: bool,

    engineer: bool,

    berserk: bool,

    psycho: bool,

    controller_house: Option<InternedId>,

    fire_world: Option<ScanWorld<'a>>,

    scanner_facts: AttackerFacts,

    harvester_immune: bool,

    frame: i32,

    scanner_web_duration: Option<i32>,

    harvester_unit_ids: Vec<InternedId>,
}

#[derive(Clone, Copy)]
pub(crate) struct ScanWorld<'a> {
    pub(crate) playfield_bounds: Option<PlayfieldBounds>,
    pub(crate) playfield_size_height: Option<i32>,
    pub(crate) display: &'a DisplayLayers,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) raw_occupation: &'a RawCellOccupationGrid,
    pub(crate) entities: &'a EntityStore,
    pub(crate) voxel_anims: &'a VoxelAnimStore,
    pub(crate) interner: &'a StringInterner,
    pub(crate) type_tech_levels: &'a TypeTechLevels,
    pub(crate) terrain_objects: &'a TerrainObjectStore,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) rng: &'a SimRng,
    pub(crate) alliances: &'a HouseAlliances,
    pub(crate) active_wave_links: &'a ActiveWaveLinks,
    pub(crate) teams: &'a TeamScriptVm,
    pub(crate) houses: &'a Houses,
    pub(crate) zone_grid: Option<&'a ZoneGrid>,
    pub(crate) path_grid: Option<&'a PathGrid>,
    pub(crate) terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) overlays: Option<&'a OverlayGrid>,
    pub(crate) power_states: &'a PowerStates,
}

impl<'a> ScanWorld<'a> {

    fn scenario_rng(&self) -> SimRng {
        (*self.rng).clone()
    }

    fn cost_of(&self, owner: InternedId, obj: &ObjectType, rules: &RuleSet) -> i32 {
        cost_of(self.interner, self.houses, owner, obj, rules)
    }

    fn house_is_passive(&self, owner: InternedId) -> bool {
        self.houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive())
    }

    fn can_dock_occupier_garrison(
        &self,
        scanner: &GameEntity,
        building: &GameEntity,
        scanner_obj: &ObjectType,
        building_obj: &ObjectType,
        occupants: &crate::sim::passenger::BuildingOccupants,
        rules: &RuleSet,
    ) -> bool {
        crate::sim::passenger::can_dock_occupier_garrison(
            scanner,
            building,
            scanner_obj,
            building_obj,
            occupants,
            rules,
            self.playfield_bounds,
            self.interner,
            self.type_tech_levels,
            self.alliances,
            self.houses,
            self.terrain,
        )
    }

    fn standing(&self, attacker: &AttackerSnapshot) -> ScannerStanding<'a> {
        let house = self.houses.get(&attacker.owner);
        let policy = self.session.rule_policy();
        let campaign_discovery = policy.uses_campaign_discovery();
        ScannerStanding {
            house,
            human: house.is_none_or(|house| house.is_controlled_by_human(policy)),
            requires_player_discovery: campaign_discovery
                && !self.session.execution_topology().is_lockstep(),
            respects_passive_houses: !campaign_discovery,
            team: (attacker.category != EntityCategory::Structure)
                .then(|| self.teams.team_for_member(attacker.stable_id))
                .flatten()
                .map(|(_, is_base_defense)| is_base_defense),
        }
    }

    fn harvester_immune(&self) -> bool {
        self.session.harvester_immune()
    }

    fn truce_harvester_types(&self, rules: &RuleSet, interner: &StringInterner) -> Vec<InternedId> {
        self.session.truce_harvester_types(rules, interner)
    }

    fn binary_frame(&self) -> u32 {
        self.session.binary_frame()
    }

    fn map_size(&self) -> (u16, u16) {
        (self.session.map_width(), self.session.map_height())
    }

    fn map_rect(&self) -> Option<[i32; 4]> {
        map_rect(self.playfield_bounds, self.playfield_size_height)
    }

    fn size_diamond(&self) -> Option<(i32, i32)> {
        map_size_diamond(self.playfield_bounds, self.playfield_size_height)
    }

    #[allow(clippy::too_many_arguments)]
    fn can_fire_at_target(
        &self,
        rules: &RuleSet,
        interner: &StringInterner,
        attacker_id: u64,
        target: &super::TargetKind,
        terrain: &ResolvedTerrainGrid,
        alliances: Option<&HouseAlliances>,
        los: &super::line_of_fire::LineOfFireInputs<'_>,
    ) -> bool {
        super::can_fire_at_target(
            self.entities,
            self.terrain_objects,
            self.overlays,
            self.session.binary_frame(),
            rules,
            interner,
            attacker_id,
            target,
            terrain,
            alliances,
            los,
        )
    }

    fn display_layer_of(&self, id: u64) -> Option<crate::sim::world::display_layers::DisplayLayer> {
        self.display.layer_of(id)
    }

    fn terrain_members_at(self, cell: (u16, u16)) -> impl Iterator<Item = u64> + 'a {
        self.terrain_objects.members_at(cell)
    }

    fn nearby_passable_cell(&self, seed: (i32, i32), args: NearbyArgs) -> Option<(u16, u16)> {
        nearby_passable_cell(
            self.playfield_bounds,
            self.playfield_size_height,
            self.occupancy,
            self.raw_occupation,
            self.entities,
            self.terrain_objects,
            self.zone_grid,
            self.path_grid,
            self.terrain,
            self.overlays,
            self.session.binary_frame(),
            seed,
            args,
        )
    }

    fn probe_is_illegal(
        &self,
        ctx: &ScanContext<'_>,
        state: &mut ScanState,
        candidate: &GameEntity,
        weapon_index: i32,
    ) -> bool {
        probe_is_illegal(
            ctx,
            state,
            self.occupancy,
            self.entities,
            self.voxel_anims,
            self.interner,
            self.terrain_objects,
            self.session,
            self.alliances,
            self.active_wave_links,
            self.houses,
            self.terrain,
            self.overlays,
            self.power_states,
            candidate,
            weapon_index,
        )
    }
}

#[derive(Clone, Default)]
struct ScanState {

    allies: OwnerMemo,

    allies_of_scanner: OwnerMemo,

    probe_firer: Option<super::fire_error_world::FirerPart>,

    scenario_rng: Option<SimRng>,

    scenario_draws: u32,

    met_idle_disguise: bool,
}

impl ScanContext<'_> {

    fn computer_detects_disguise(&self, state: &mut ScanState) -> bool {
        let Some(world) = self.fire_world else {
            return false;
        };
        state.scenario_draws += 1;
        disguise_detection_roll(
            state
                .scenario_rng
                .get_or_insert_with(|| world.scenario_rng()),
            self.standing.house,
            self.rules,
        )
    }

    fn cell_list(&self, rx: u16, ry: u16) -> Option<MovementLayer> {
        let occupancy = self.cells.get(rx, ry)?;
        Some(if occupancy.is_empty_on(MovementLayer::Bridge) {
            MovementLayer::Ground
        } else {
            MovementLayer::Bridge
        })
    }

    fn alliances(&self) -> Option<&HouseAlliances> {
        self.los.alliances
    }

    fn is_ally(&self, state: &mut ScanState, candidate: &GameEntity) -> bool {
        self.is_ally_owner(state, candidate.owner())
    }

    fn is_ally_owner(&self, state: &mut ScanState, owner: InternedId) -> bool {
        state.allies.answer(owner, || {
            is_ally_by_object(self.alliances(), self.interner, self.attacker.owner, owner)
        })
    }

    fn allies_scanner(&self, state: &mut ScanState, owner: InternedId) -> bool {
        state.allies_of_scanner.answer(owner, || {
            is_ally_by_object(self.alliances(), self.interner, owner, self.attacker.owner)
        })
    }

    fn offers_first_non_ally(&self) -> bool {
        !self.healer && !self.engineer && !self.attacks_allies() && !self.psycho
    }

    fn house_gates_admit(&self, state: &mut ScanState, candidate: &GameEntity) -> bool {
        self.house_gates_admit_owner(state, candidate.owner())
    }

    fn house_gates_admit_owner(&self, state: &mut ScanState, owner: InternedId) -> bool {
        if self.attacker.scan_mission.only_target_house_enemy()
            && self.standing.enemy() != Some(owner)
        {
            return false;
        }
        self.mask & 0x4000 == 0 || self.is_ally_owner(state, owner)
    }

    fn controller_allies(&self, candidate: &GameEntity) -> bool {
        self.controller_house.is_some_and(|house| {
            crate::sim::combat::combat_weapon::is_ally_by_object(
                self.alliances(),
                self.interner,
                house,
                candidate.owner(),
            )
        })
    }

    fn attacks_allies(&self) -> bool {
        self.attacker_obj.attacks_friendlies() || self.berserk || self.controller_house.is_some()
    }

    fn scans_allies(&self) -> bool {
        self.healer || (self.engineer && !self.standing.human)
    }

    fn offers(&self, state: &mut ScanState, candidate: &GameEntity) -> bool {
        self.offers_owner(state, candidate.owner())
    }

    fn offers_owner(&self, state: &mut ScanState, owner: InternedId) -> bool {
        !self.is_ally_owner(state, owner) || self.scans_allies() || self.attacks_allies()
    }

    fn cell_walk_stops_at(&self, state: &mut ScanState, candidate: &GameEntity) -> bool {

        let obj = || self.interner.object_type(candidate.type_ref(), self.rules);

        let ratio =
            |threshold| obj().map(|obj| candidate.health.compare_ratio(obj.strength, threshold));
        if self.healer {

            return matches!(
                ratio(1.0),
                Some(MaskedX87Ordering::Less | MaskedX87Ordering::Unordered)
            ) && self.is_ally(state, candidate);
        }

        if (!self.is_ally(state, candidate) && self.controller_house.is_none())
            || self.attacker_obj.attacks_friendlies()
            || self.berserk
        {
            return true;
        }

        if self.controller_allies(candidate) {
            return true;
        }

        if self.psycho {
            return true;
        }

        self.engineer
            && self.scanner.mission.current().known() == Some(MissionType::AreaGuard)
            && ratio(self.rules.general.condition_red)
                .is_some_and(|order| order != MaskedX87Ordering::Greater)
            && candidate.category() == EntityCategory::Structure
            && obj()
                .zip(self.fire_world)
                .is_some_and(|(obj, world)| world.cost_of(candidate.owner(), obj, self.rules) > 0)
    }

    fn ally_arm_refuses(
        &self,
        state: &mut ScanState,
        candidate: &GameEntity,
        candidate_obj: &ObjectType,
    ) -> bool {

        if self.psycho || self.attacks_allies() {
            return self.controller_allies(candidate);
        }
        if !self.is_ally(state, candidate) {
            return false;
        }

        if (!self.healer && !self.engineer)
            || matches!(
                candidate.health.compare_ratio(candidate_obj.strength, 1.0),
                MaskedX87Ordering::Equal | MaskedX87Ordering::Unordered
            )
        {
            return true;
        }
        if self.attacker.category != EntityCategory::Unit {
            return false;
        }
        if candidate.category() == EntityCategory::Aircraft {

            let coords = object_get_coords(candidate, self.terrain);
            return crate::sim::movement::air_movement::current_fly_height(candidate, self.terrain)
                > 0
                || self
                    .cells
                    .first_building_on_layer(
                        lepton_to_cell(coords.x) as u16,
                        lepton_to_cell(coords.y) as u16,
                        MovementLayer::Ground,
                    )
                    .is_some();
        }

        !self.rules.ares() && !vehicle_like(self, candidate, candidate_obj)
    }

    fn owner_is_passive(&self, candidate: &GameEntity) -> bool {
        self.fire_world
            .is_some_and(|world| world.house_is_passive(candidate.owner()))
    }

    fn passive_building_exception(
        &self,
        candidate: &GameEntity,
        candidate_obj: &ObjectType,
    ) -> bool {
        if self.standing.human
            || !self.standing.respects_passive_houses
            || candidate.category() != EntityCategory::Structure
            || self.attacker.category != EntityCategory::Infantry
            || self.standing.team == Some(true)
        {
            return false;
        }
        let capture = candidate_obj.needs_engineer
            && self.attacker_obj.engineer
            && candidate.owner() != self.attacker.owner;
        capture
            || (self.attacker_obj.occupier
                && self.fire_world.is_some_and(|world| {
                    let Some(scanner) = self.entities.get(self.attacker.stable_id) else {
                        return false;
                    };
                    world.can_dock_occupier_garrison(
                        scanner,
                        candidate,
                        self.attacker_obj,
                        candidate_obj,
                        candidate.passenger_role().occupants(),
                        self.rules,
                    )
                }))
    }
}

#[derive(Debug, Clone, Copy)]
struct WalkArgs {

    flags: u32,

    zone: Option<u32>,

    reference: ThreatReference,
}

#[derive(Debug, Clone, Copy)]
struct ScannerStanding<'a> {

    house: Option<&'a crate::sim::house_state::HouseState>,

    human: bool,

    requires_player_discovery: bool,

    respects_passive_houses: bool,

    team: Option<bool>,
}

impl<'a> ScannerStanding<'a> {

    fn resolve(world: Option<ScanWorld<'a>>, attacker: &AttackerSnapshot) -> Self {
        let Some(world) = world else {
            return Self {
                house: None,
                human: true,
                requires_player_discovery: false,
                respects_passive_houses: true,
                team: None,
            };
        };
        world.standing(attacker)
    }

    fn enemy(&self) -> Option<InternedId> {
        self.house.and_then(|house| house.enemy_house())
    }
}

fn disguise_detection_roll(
    rng: &mut SimRng,
    house: Option<&crate::sim::house_state::HouseState>,
    rules: &RuleSet,
) -> bool {
    let roll = rng.next_range_i32_inclusive(0, 99);
    roll <= house.map_or(0, |house| {
        house.difficulty_value(&rules.general.disabled_disguise_detection_percent)
    })
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ThreatScanOutcome {

    target: Option<super::TargetKind>,
    foot_wrapper_entered: bool,
    collected: Option<Vec<DistributedFireCandidate>>,

    scenario_rng: Option<SimRng>,

    met_idle_disguise: bool,
}

impl ThreatScanOutcome {
    pub(crate) fn take_collected(&mut self) -> Option<Vec<DistributedFireCandidate>> {
        self.collected.take()
    }

    pub(crate) fn take_scenario_rng(&mut self) -> Option<SimRng> {
        self.scenario_rng.take()
    }

    pub(crate) const fn drew_scenario_rng(&self) -> bool {
        self.scenario_rng.is_some()
    }

    pub(crate) const fn met_idle_disguise(&self) -> bool {
        self.met_idle_disguise
    }

    pub(crate) const fn target(&self) -> Option<super::TargetKind> {
        self.target
    }

    pub(crate) const fn object(&self) -> Option<u64> {
        match self.target {
            Some(target) => target.object_id(),
            None => None,
        }
    }

    pub(crate) const fn foot_wrapper_entered(&self) -> bool {
        self.foot_wrapper_entered
    }
}

pub(crate) fn greatest_threat(
    entities: &EntityStore,
    occupancy: &OccupancyGrid,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker: &AttackerSnapshot,
    attacker_obj: &ObjectType,
    fog: Option<&FogState>,
    terrain: Option<&ResolvedTerrainGrid>,
    require_playfield_membership: bool,
    zone_grid: Option<&ZoneGrid>,
    los: crate::sim::combat::line_of_fire::LineOfFireInputs<'_>,
    fire_world: Option<ScanWorld<'_>>,
    scan_coord: Option<[i32; 3]>,
) -> ThreatScanOutcome {

    let Some(scanner) = entities.get(attacker.stable_id) else {
        return ThreatScanOutcome::default();
    };
    let scan_coord = scan_coord.unwrap_or_else(|| {
        let DriveCoord { x, y, z } = object_get_coords(scanner, terrain);
        [x, y, z]
    });
    let facts = attacker_facts(scanner, attacker_obj);
    let standing = ScannerStanding::resolve(fire_world, attacker);
    let healer = weapon_damage_value(scanner, attacker_obj, entities, rules, interner) < 0;
    let controller_house = controlled_transport_house(entities, rules, interner, scanner);

    let lost_building = || {
        let building = standing.house?.lost_building()?;
        let from = object_get_coords(scanner, terrain);
        let to = object_get_coords(entities.get(building)?, terrain);
        let distance = crate::util::native_x87::sqrt_approx_length([
            from.x.wrapping_sub(to.x),
            from.z.wrapping_sub(to.z),
            from.y.wrapping_sub(to.y),
        ]);
        (distance < 0xF00).then_some(building)
    };
    let (mask, foot_wrapper_entered) = match scanner_mask(
        rules,
        attacker,
        attacker_obj,
        facts,
        |index| get_weapon(scanner, attacker_obj, index, entities, rules, interner),
        standing.human,
        healer,
        scanner,
        entities,
        interner,
        lost_building,
    ) {
        ControlFlow::Continue(scan) => scan,

        ControlFlow::Break(target) => {
            return ThreatScanOutcome {
                target: target.map(super::TargetKind::Entity),
                foot_wrapper_entered: false,
                collected: None,
                scenario_rng: None,
                met_idle_disguise: false,
            };
        }
    };

    if rules.ares()
        && foot_wrapper_entered
        && standing.human
        && scanner.mission.effective().known() == Some(crate::sim::mission::MissionType::Guard)
    {
        let combat = attacker_obj.techno_combat().combat();
        let blocked = !combat.can_passive_acquire_guard()
            || (!combat.can_passive_acquire_cloak()
                && (crate::sim::world::techno_ai_cloak::ares_foot_is_cloakable(
                    scanner,
                    attacker_obj,
                    rules.ares(),
                )
                .unwrap_or(false)
                    || crate::sim::combat::veterancy::has_weapon_ability(
                        scanner.veterancy.rank_kind(),
                        attacker_obj,
                        crate::rules::object_type::Ability::Cloak,
                    )));
        if blocked {
            return ThreatScanOutcome {
                target: None,
                foot_wrapper_entered: false,
                collected: None,
                scenario_rng: None,
                met_idle_disguise: false,
            };
        }
    }
    let result = |target: Option<u64>, collected, state: ScanState| ThreatScanOutcome {
        target: target.map(super::TargetKind::Entity),
        foot_wrapper_entered,
        collected,
        scenario_rng: state.scenario_rng,
        met_idle_disguise: state.met_idle_disguise,
    };

    let mut collected = attacker_obj
        .distributed_fire
        .then(crate::sim::game_entity::take_spare_fire_candidates);

    let weapon_ranges = if mask & 3 != 0
        && attacker_obj
            .guard_range
            .is_none_or(|range| range.to_bits() == 0)
    {
        std::array::from_fn(|index| {
            super::combat_weapon::weapon_range(
                scanner,
                attacker_obj,
                index as i32,
                entities,
                rules,
                interner,
            )
        })
    } else {
        [0, 0]
    };

    let range = scan_range(
        attacker_obj,
        mask,
        weapon_ranges,
        healer,
        scanner.mission.current().known(),
    );
    let flags = threat_mask::flags_for(mask);

    let flat = mask & 3 == 0;

    let scanner_zone = if mask & 1 == 0
        && !matches!(
            attacker.category,
            EntityCategory::Structure | EntityCategory::Aircraft
        ) {
        zone_grid
            .zip(terrain)
            .and_then(|(zones, terrain)| {
                zones.get_zone_id_native(
                    terrain,
                    (attacker.pos_rx, attacker.pos_ry),
                    attacker_obj.movement_zone,

                    true,
                )
            })

            .filter(|&zone| zone != u32::MAX)
    } else {
        None
    };

    let harvester_immune = fire_world.is_some_and(|world| world.harvester_immune());
    let ctx = ScanContext {
        entities,
        scanner,
        los,
        rules,
        interner,
        attacker,
        attacker_obj,
        fog,
        terrain,
        require_playfield_membership,
        range,
        coefficients: ThreatCoefficients::resolve(
            rules,
            attacker_obj,
            HOUSE_SELECTS_OWN_COEFFICIENTS,
        ),
        zone_grid,
        mask,
        scan_coord,
        standing,
        cells: occupancy,
        healer,
        engineer: attacker.category == EntityCategory::Infantry && attacker_obj.engineer,
        berserk: scanner.berserk.is_active(),
        psycho: attacker.category == EntityCategory::Infantry
            && scanner
                .infantry
                .as_ref()
                .is_some_and(|state| state.is_psycho()),
        controller_house,
        fire_world,
        scanner_facts: facts,
        harvester_immune,
        harvester_unit_ids: fire_world.map_or_else(Vec::new, |world| {
            world.truce_harvester_types(rules, interner)
        }),
        frame: fire_world.map_or(0, |world| world.binary_frame() as i32),
        scanner_web_duration: scanner_web_duration(
            scanner,
            attacker_obj,
            entities,
            rules,
            interner,
        ),
    };
    let mut state = ScanState::default();

    if flat {
        let target = global_list_scan(&ctx, &mut state, flags, scanner_zone);
        return result(target, collected, state);
    }

    let radius = scan_radius_cells(
        scanner,
        attacker_obj,
        rules,
        range,
        weapon_ranges,
        entities,
        interner,
    );
    if radius <= 0 {

        return result(None, collected, state);
    }

    let cx = i32::from((scan_coord[0] / 256) as i16);
    let cy = i32::from((scan_coord[1] / 256) as i16);

    let scan_air = mask & 4 != 0;
    let mut best: Option<u64> = None;

    let mut best_score: i32 = -1;
    let mut walk = WalkArgs {
        flags,

        zone: None,

        reference: ThreatReference::NullCoord,
    };

    let air_center =
        scan_air.then(|| crate::sim::cell_rect::get_cellclass_fallback(terrain, cx, cy));

    let air_walk = WalkArgs {
        flags: flags | 0x8002,
        ..walk
    };
    let air_extent = terrain
        .map(|terrain| (terrain.width(), terrain.height()))
        .or_else(|| fire_world.map(|world| world.map_size()));
    let airborne = air_center
        .as_ref()
        .zip(air_extent)
        .map(|(center, extent)| entities.airborne_in_query_order(center, radius, extent))
        .into_iter()
        .flatten();
    for candidate_id in airborne {
        if candidate_id == attacker.stable_id {
            continue;
        }
        let Some(candidate) = entities.get(candidate_id) else {
            continue;
        };

        if (ctx.is_ally(&mut state, candidate) && !ctx.attacks_allies())
            || !ctx.house_gates_admit(&mut state, candidate)
            || !candidate.lifecycle.cell_marked()
            || crate::sim::occupancy::cell_list_layer_for_entity(candidate, terrain).is_some()
        {
            continue;
        }
        let Some(score) = evaluate_candidate(&ctx, &mut state, air_walk, candidate) else {
            continue;
        };

        if let Some(entries) = &mut collected {
            entries.push(DistributedFireCandidate {
                target: Some(super::TargetKind::Entity(candidate_id)),
                score,
            });
        }
        if score > best_score {
            best_score = score;
            best = Some(candidate_id);
        }
    }

    if mask & 0x10 != 0 {
        walk.flags |= 4;
    }
    if mask == 5 {
        return result(best, collected, state);
    }

    let mut wall: Option<((i16, i16), i32)> = None;

    let rings = radius.min(
        fire_world
            .and_then(|world| world.map_rect())
            .map_or(i32::from(MAX_CELL_SIDE), |rect| {
                square_rings_covering_rect((cx, cy), rect)
            }),
    );
    for ring in 0..rings {
        for (x, y) in square_ring_cells((cx, cy), ring) {

            let coord = (x as i16, y as i16);
            if let Some((width, height)) = fire_world.and_then(|world| world.size_diamond())
                && !crate::map::playfield::size_diamond_contains(width, height, coord)
            {
                continue;
            }
            if let Some(candidate_id) = scan_cell_for_target(&ctx, &mut state, coord, scanner_zone)
                && let Some(candidate) = entities.get(candidate_id)

                && let Some(score) = evaluate_candidate(&ctx, &mut state, walk, candidate)
                    .filter(|_| ctx.house_gates_admit(&mut state, candidate))
            {

                if let Some(entries) = &mut collected {
                    entries.push(DistributedFireCandidate {
                        target: Some(super::TargetKind::Entity(candidate_id)),
                        score,
                    });
                }
                if score > best_score {
                    best_score = score;
                    best = Some(candidate_id);
                }
            }

            if best.is_none() {
                let score = wall_threat_score(&ctx, &mut state, coord);
                if score > wall.map_or(0, |(_, best)| best) {
                    wall = Some((coord, score));
                }
            }
        }
        if best.is_some() && is_early_return_ring(ring, radius) {
            return result(best, collected, state);
        }

        if let Some(((x, y), _)) = wall {
            return ThreatScanOutcome {
                target: Some(super::TargetKind::Cell(x as u16, y as u16)),
                ..result(None, collected, state)
            };
        }
    }
    result(best, collected, state)
}

fn wall_threat_score(ctx: &ScanContext<'_>, state: &mut ScanState, cell: (i16, i16)) -> i32 {
    let Some(house) = ctx.standing.house.filter(|_| !ctx.standing.human) else {
        return 0;
    };
    if !ctx.rules.general.difficulty_rows[house.difficulty().table_index()].destroy_walls {
        return 0;
    }
    let (Some(grid), Some(registry), Some(world), Some(terrain)) = (
        ctx.los.overlay_grid,
        ctx.los.overlay_registry,
        ctx.fire_world,
        ctx.terrain,
    ) else {
        return 0;
    };
    let overlay = grid.cell(cell.0 as u16, cell.1 as u16);
    if !overlay
        .overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.wall)
    {
        return 0;
    }
    let target = super::TargetKind::Cell(cell.0 as u16, cell.1 as u16);
    if !world.can_fire_at_target(
        ctx.rules,
        ctx.interner,
        ctx.scanner.stable_id(),
        &target,
        terrain,
        ctx.alliances(),
        &ctx.los,
    ) {
        return 0;
    }
    let Some(weapon) = super::combat_weapon::current_weapon(
        ctx.scanner,
        ctx.attacker_obj,
        ctx.entities,
        ctx.rules,
        ctx.interner,
    ) else {
        return 0;
    };
    let Some(warhead) = ctx.rules.weapon_warhead(weapon) else {
        return 0;
    };
    let fired_at_ground = weapon.projectile.is_none()
        || ctx
            .rules
            .weapon_projectile(weapon)
            .is_some_and(|projectile| projectile.ag);
    if !fired_at_ground || !warhead.wall {
        return 0;
    }
    if overlay
        .wall_owner
        .is_none_or(|owner| ctx.is_ally_owner(state, owner))
    {
        return 0;
    }
    let from = object_get_coords(ctx.scanner, Some(terrain));
    let (x, y) = (i32::from(cell.0) * 256 + 128, i32::from(cell.1) * 256 + 128);
    let distance = crate::util::native_x87::sqrt_approx_length([
        from.x.wrapping_sub(x),
        from.z,
        from.y.wrapping_sub(y),
    ]);
    super::combat_weapon::weapon_range(
        ctx.scanner,
        ctx.attacker_obj,
        0,
        ctx.entities,
        ctx.rules,
        ctx.interner,
    )
    .wrapping_sub(distance)
}

fn scanner_mask<'r>(
    rules: &'r RuleSet,
    attacker: &AttackerSnapshot,
    attacker_obj: &ObjectType,
    facts: AttackerFacts,
    get_weapon: impl Fn(i32) -> Option<&'r WeaponType>,
    human: bool,
    healer: bool,
    scanner: &GameEntity,
    entities: &EntityStore,
    interner: &StringInterner,
    lost_building: impl FnOnce() -> Option<u64>,
) -> ControlFlow<Option<u64>, (u32, bool)> {
    let literal = attacker.scan_mission.literal_mask();
    let class_bits = || passive_scan_class_bits(rules, attacker_obj, facts, &get_weapon);
    let mask = match attacker.category {
        EntityCategory::Unit => threat_mask::unit_override(literal, class_bits),
        EntityCategory::Infantry => threat_mask::infantry_override(
            literal,
            InfantryScanner {
                human,
                engineer: attacker_obj.engineer,
                lost_building,
                armed: is_armed(scanner, attacker_obj, entities, rules, interner),
                infiltrate: attacker_obj.infiltrate,
                vehicle_thief: attacker_obj.vehicle_thief,
                thief: attacker_obj.thief,
                c4: super::veterancy::holds_c4(
                    super::veterancy::rank_from_u16(attacker.veterancy),
                    attacker_obj,
                ),
                class_bits,
                primary_warhead_spares_medium_and_wood: || {
                    primary_warhead_spares_medium_and_wood(rules, attacker_obj, attacker.veterancy)
                },
            },
        )?,
        EntityCategory::Structure => threat_mask::building_override(literal, class_bits()),
        EntityCategory::Aircraft => literal,
    };

    let foot_wrapper_entered = matches!(
        attacker.category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    let mask = if foot_wrapper_entered {
        scanner.seldom.foot_retarget_after_stop.coerce_mask(mask)
    } else {
        mask
    };
    ControlFlow::Continue((
        threat_mask::preamble_rewrite(
            mask,
            attacker.category,
            healer,
            attacker_obj.engineer,
            rules.ares(),
        ),
        foot_wrapper_entered,
    ))
}

fn global_list_scan(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    flags: u32,
    zone: Option<u32>,
) -> Option<u64> {
    let mut best: Option<u64> = None;

    let mut best_score: i32 = -1;
    let mut keep = |candidate: &GameEntity, score: i32| {
        if score > best_score {
            best_score = score;
            best = Some(candidate.stable_id());
        }
    };
    let mut walk = WalkArgs {
        flags,
        zone: None,
        reference: ThreatReference::NullCoord,
    };
    if flags & 4 != 0 {

        for candidate in ctx.entities.values_of_category(EntityCategory::Aircraft) {
            if (ctx.is_ally(state, candidate) && !ctx.attacks_allies())
                || !ctx.house_gates_admit(state, candidate)
            {
                continue;
            }
            if let Some(score) = evaluate_candidate(ctx, state, walk, candidate) {
                keep(candidate, score);
            }
        }
    }
    if ctx.mask & 0x10 != 0 {
        walk.flags |= 4;
    }
    walk.zone = zone;

    walk.reference = ThreatReference::Coords(ctx.scan_coord);

    let mut admitted = ctx
        .entities
        .values_of_owners(|id, owner| flat_walk_admits(ctx, state, id, owner));
    let mut short: [Option<&GameEntity>; SIDE_BY_SIDE_CANDIDATES] = [None; SIDE_BY_SIDE_CANDIDATES];
    let mut gathered = 0;
    for (slot, candidate) in short.iter_mut().zip(admitted.by_ref()) {
        *slot = Some(candidate);
        gathered += 1;
    }
    if gathered < SIDE_BY_SIDE_CANDIDATES {

        drop(admitted);
        for candidate in short.into_iter().flatten() {
            if let Some(score) = evaluate_candidate(ctx, state, walk, candidate) {
                keep(candidate, score);
            }
        }
        return best;
    }
    let candidates: Vec<&GameEntity> = short.into_iter().flatten().chain(admitted).collect();
    for (candidate, score) in candidates
        .iter()
        .zip(flat_scores(ctx, state, walk, &candidates))
    {
        if let Some(score) = score {
            keep(candidate, score);
        }
    }
    best
}

const SIDE_BY_SIDE_CANDIDATES: usize = 256;

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static SERIAL_FLAT_SCORES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FLAT_WALKS_SIDE_BY_SIDE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn flat_scores(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidates: &[&GameEntity],
) -> Vec<Option<i32>> {
    #[cfg(any(test, feature = "test-support"))]
    let serial = SERIAL_FLAT_SCORES.get();
    #[cfg(not(any(test, feature = "test-support")))]
    let serial = false;
    if !serial
        && candidates.len() >= SIDE_BY_SIDE_CANDIDATES
        && let Some(terrain) = ctx.terrain
    {
        let dummy = terrain.shared_cell_dummy();
        let scored =
            crate::sim::parallel::map_with(candidates, state.clone(), |state, candidate| {
                let draws = state.scenario_draws;
                let (score, stamped) =
                    dummy.detached_stamps(|| evaluate_candidate(ctx, state, walk, candidate));
                let drew = state.scenario_draws != draws;
                (
                    score,
                    stamped,
                    drew,
                    std::mem::take(&mut state.met_idle_disguise),
                )
            });
        if scored.iter().all(|&(_, stamped, drew, _)| drew || !stamped) {
            let stream = state.scenario_rng.clone();
            let draws = state.scenario_draws;
            let met_idle_disguise = state.met_idle_disguise;
            let scores: Option<Vec<_>> = scored
                .into_iter()
                .zip(candidates)
                .map(|((score, _, drew, met), candidate)| {
                    if met {
                        state.met_idle_disguise = true;
                    }
                    if !drew {
                        return Some(score);
                    }
                    let (score, stamped) =
                        dummy.detached_stamps(|| evaluate_candidate(ctx, state, walk, candidate));
                    (!stamped).then_some(score)
                })
                .collect();
            if let Some(scores) = scores {
                #[cfg(any(test, feature = "test-support"))]
                FLAT_WALKS_SIDE_BY_SIDE.set(FLAT_WALKS_SIDE_BY_SIDE.get() + 1);
                return scores;
            }
            state.scenario_rng = stream;
            state.scenario_draws = draws;
            state.met_idle_disguise = met_idle_disguise;
        }
    }
    candidates
        .iter()
        .map(|candidate| evaluate_candidate(ctx, state, walk, candidate))
        .collect()
}

fn flat_walk_admits(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    id: u64,
    owner: InternedId,
) -> bool {

    if !ctx.offers_owner(state, owner) {
        return false;
    }

    if let Some(world) = ctx.fire_world
        && world.display_layer_of(id)
            != Some(crate::sim::world::display_layers::DisplayLayer::GROUND)
    {
        return false;
    }
    ctx.house_gates_admit_owner(state, owner)
}

fn scan_cell_for_target(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    coord: (i16, i16),
    zone: Option<u32>,
) -> Option<u64> {
    let (rx, ry) = if let Some(terrain) = ctx.terrain {
        let cell = terrain.native_cell_identity(coord);
        let NativeCellIdentity::Real(index) = cell else {

            return None;
        };
        (terrain.cells()[index].rx, terrain.cells()[index].ry)
    } else {
        (u16::try_from(coord.0).ok()?, u16::try_from(coord.1).ok()?)
    };
    // Empty occupancy cannot yield an entity target; skip zone work.
    let layer = ctx.cell_list(rx, ry)?;

    if let Some(zone) = zone
        && ctx
            .zone_grid
            .zip(ctx.terrain)
            .is_some_and(|(zones, terrain)| {
                zones
                    .get_zone_id_native(
                        terrain,
                        (coord.0 as u16, coord.1 as u16),
                        ctx.attacker_obj.movement_zone,
                        true,
                    )
                    .is_some_and(|cell_zone| cell_zone != zone)
            })
    {
        return None;
    }
    if !ctx.offers_first_non_ally() {
        return walk_cell_list(ctx, state, rx, ry, layer);
    }

    let offered = ctx
        .cells
        .cell_objects(rx, ry, layer, None)
        .find_map(|member| match member {
            CellObjectMember::Entity(id) if id != ctx.attacker.stable_id => ctx
                .entities
                .owner_of(id)
                .filter(|&owner| !ctx.is_ally_owner(state, owner))
                .map(|_| id),
            _ => None,
        });

    if cfg!(debug_assertions) && crate::sim::touch_log::live_read_check_enabled() {
        let full = walk_cell_list(ctx, state, rx, ry, layer);
        assert!(
            offered == full,
            "the owner-column walk disagrees with the full walk at ({rx}, {ry})"
        );
    }
    offered
}

fn walk_cell_list(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    rx: u16,
    ry: u16,
    layer: MovementLayer,
) -> Option<u64> {
    let terrain = ctx
        .fire_world
        .into_iter()
        .flat_map(|world| world.terrain_members_at((rx, ry)));
    let mut held = None;
    for member in ctx.cells.cell_objects(rx, ry, layer, terrain) {
        let CellObjectMember::Entity(id) = member else {

            held = None;
            continue;
        };
        if id == ctx.attacker.stable_id {
            continue;
        }
        let Some(candidate) = ctx.entities.get(id) else {
            continue;
        };
        held = Some(candidate);
        if ctx.cell_walk_stops_at(state, candidate) {
            break;
        }
    }
    held.filter(|held| ctx.offers(state, held))
        .map(GameEntity::stable_id)
}

fn candidate_beyond_cutoff(
    scanner: DriveCoord,
    candidate: DriveCoord,
    candidate_high_flying: bool,
    range: i32,
) -> bool {
    range > 0 && cutoff_distance(scanner, candidate, candidate_high_flying) > range
}

fn cutoff_distance(scanner: DriveCoord, candidate: DriveCoord, candidate_high_flying: bool) -> i32 {
    let dx = scanner.x.wrapping_sub(candidate.x);
    let dy = scanner.y.wrapping_sub(candidate.y);
    if candidate_high_flying {
        crate::util::native_x87::sqrt_approx_length([dy, dx])
    } else {
        crate::util::native_x87::sqrt_approx_length([dx, scanner.z.wrapping_sub(candidate.z), dy])
    }
}

fn zone_admits(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    scanner_zone: u32,
    weapon_index: i32,
) -> bool {
    let zone_at = |(x, y): (i16, i16)| {
        ctx.zone_grid.zip(ctx.terrain).and_then(|(zones, terrain)| {
            zones.get_zone_id_native(
                terrain,
                (x as u16, y as u16),
                ctx.attacker_obj.movement_zone,
                candidate.on_bridge(),
            )
        })
    };
    if !ctx.rules.phobos() {
        let coords = object_get_coords(candidate, ctx.terrain);
        let cell = (
            lepton_to_cell_packed(coords.x),
            lepton_to_cell_packed(coords.y),
        );
        return zone_at(cell).is_none_or(|zone| zone == scanner_zone);
    }
    let scan_type = ctx.attacker_obj.target_zone_scan_type;
    if scan_type == TargetZoneScanType::Any {
        return true;
    }
    let location = coord_cell(position_world_coord(&candidate.position));
    zone_at(location).is_none_or(|zone| zone == scanner_zone)
        || scan_type == TargetZoneScanType::InRange
            && reaches_from_nearby_cell(ctx, candidate, location, weapon_index)
}

fn reaches_from_nearby_cell(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    (x, y): (i16, i16),
    weapon_index: i32,
) -> bool {

    let Some(world) = ctx.fire_world else {
        return true;
    };
    let speed_type = ctx.attacker_obj.speed_type;
    let args = NearbyArgs {
        allow_bridge_cells: speed_type != SpeedType::Float,
        options: NearbySearchOptions {
            reject_any_overlay: true,
        },
        ..NearbyArgs::plain(
            PassabilityArgs {
                speed_type,
                required_zone_id: None,
                movement_zone: ctx.attacker_obj.movement_zone,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        )
    };

    let Some(cell) = world
        .nearby_passable_cell((i32::from(x), i32::from(y)), args)
        .filter(|&cell| cell != (0, 0))
        .map(|(x, y)| get_cellclass_fallback(ctx.terrain, i32::from(x), i32::from(y)))
        .filter(|cell| matches!(cell, CellRef::Real(_)))
    else {
        return false;
    };

    let Some(weapon) = (weapon_index >= 0)
        .then(|| {
            get_weapon(
                ctx.scanner,
                ctx.attacker_obj,
                weapon_index,
                ctx.entities,
                ctx.rules,
                ctx.interner,
            )
        })
        .flatten()
    else {
        return false;
    };
    let target = object_get_coords(candidate, ctx.terrain);
    let distance_squared = cell_ref_target_coord(ctx.terrain, &cell)
        .distance_from_squared(ProjectileCoord::new(target.x, target.y, target.z));
    let range = f64::from(weapon.range_leptons);
    distance_squared <= range * range
}

fn scanner_web_duration(
    scanner: &GameEntity,
    scanner_type: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Option<i32> {
    [1, 0]
        .into_iter()
        .filter_map(|index| get_weapon(scanner, scanner_type, index, entities, rules, interner))
        .filter_map(|weapon| rules.weapon_warhead(weapon))
        .find_map(|warhead| warhead.webby())
        .map(|web| web.duration)
}

fn evaluate_candidate(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidate: &GameEntity,
) -> Option<i32> {

    let candidate_obj = ctx.interner.object_type(candidate.type_ref(), ctx.rules)?;
    let scanner_facts = &ctx.scanner_facts;
    let candidate_facts = techno_target_facts(
        candidate,
        candidate_obj,
        ctx.terrain,
        ctx.is_ally(state, candidate),
        ctx.frame,
        ctx.rules,
        ctx.interner,
    );

    let weapon_index = what_weapon_should_i_use(
        ctx.rules,
        ctx.attacker_obj,
        scanner_facts,
        Some(&candidate_facts),
        |index| {
            get_weapon(
                ctx.scanner,
                ctx.attacker_obj,
                index,
                ctx.entities,
                ctx.rules,
                ctx.interner,
            )
        },
    );
    let selected = resolve_weapon_index(
        ctx.rules,
        ctx.scanner,
        ctx.attacker_obj,
        weapon_index,
        ctx.entities,
        ctx.interner,
    );

    if ctx.mask & 0x18200 == 0
        && let Some(world) = ctx.fire_world
        && world.probe_is_illegal(ctx, state, candidate, weapon_index)
    {
        return None;
    }

    if rejects_vhp_candidate(ctx.attacker_obj.vhp_scan, candidate.estimated_health.get()) {
        return None;
    }

    if let Some(selected) = &selected

        && !selected.warhead.interaction(candidate_obj.armor_id()).can_passively_acquire()
    {
        return None;
    }

    if ctx.attacker_obj.land_targeting == 2
        && let crate::sim::combat::combat_weapon::TargetFacts::Techno { cell_land_type, .. } =
            &candidate_facts
        && crate::sim::movement::air_movement::is_low_flying(
            candidate,
            ctx.terrain,
            Some((ctx.rules, ctx.interner)),
        )
        && *cell_land_type != crate::rules::terrain_rules::LandType::Water.as_index()
    {
        return None;
    }

    if candidate.health.current() == 0
        || candidate.death.is_dying()
        || candidate.lifecycle.in_limbo()
    {
        return None;
    }

    if crate::sim::cloak_disguise::cloak_rejects_candidate(
        candidate
            .cloak()
            .is_some_and(|cloak| cloak.is_fully_cloaked()),
        ctx.fog.is_some_and(|fog_state| {

            let coords = object_get_coords(candidate, ctx.terrain);
            fog_state.has_sensor_for_house(
                ctx.attacker.owner,
                lepton_to_cell(coords.x) as u16,
                lepton_to_cell(coords.y) as u16,
            )
        }),
        candidate.owner() == ctx.attacker.owner,
    ) {
        return None;
    }

    if ctx.rules.npatch_fixes() && ctx.mask & 0x18200 == 0 {
        let frame = ctx.fire_world.map_or(0, |world| world.binary_frame());
        if crate::sim::superweapon::invulnerability::is_invulnerable(
            candidate.invulnerability.as_ref(),
            frame,
        ) {
            return None;
        }
    }

    if ctx.require_playfield_membership && !candidate.in_playfield() {
        return None;
    }

    if crate::sim::mission::control::current_control(ctx.rules, &candidate.mission)
        .is_some_and(|entry| entry.no_threat)
    {
        return None;
    }

    if crate::sim::movement::air_movement::current_fly_height(candidate, ctx.terrain) < -20 {
        return None;
    }

    if candidate.passenger_role().is_inside_transport() {
        return None;
    }

    if let Some(scanner_zone) = walk.zone
        && !zone_admits(ctx, candidate, scanner_zone, weapon_index)
    {
        return None;
    }

    if ctx.ally_arm_refuses(state, candidate, candidate_obj)
        || candidate.stable_id() == ctx.attacker.stable_id
    {
        return None;
    }

    if ctx.harvester_immune && ctx.harvester_unit_ids.contains(&candidate.type_ref()) {
        return None;
    }

    if ctx.fire_world.is_some_and(|world| {
        world
            .session
            .no_harvester_auto_attack_spares(candidate.category(), candidate_obj)
    }) {
        return None;
    }

    let unarmed_range_ok = || {
        cutoff_distance(
            object_get_coords(ctx.scanner, ctx.terrain),
            object_get_coords(candidate, ctx.terrain),
            crate::sim::movement::air_movement::is_high_flying(
                candidate,
                ctx.terrain,
                Some((ctx.rules, ctx.interner)),
            ),
        ) <= ctx
            .attacker_obj
            .guard_range
            .map_or(0, |range| range.to_bits() >> 8)
    };
    let in_range = match ctx.range {

        ScanRange::Hard(range) => !candidate_beyond_cutoff(
            object_get_coords(ctx.scanner, ctx.terrain),
            object_get_coords(candidate, ctx.terrain),
            crate::sim::movement::air_movement::is_high_flying(
                candidate,
                ctx.terrain,
                Some((ctx.rules, ctx.interner)),
            ),
            range,
        ),
        ScanRange::NoCutoff => true,
        ScanRange::CanFireAt => match (
            &selected,
            is_armed(
                ctx.scanner,
                ctx.attacker_obj,
                ctx.entities,
                ctx.rules,
                ctx.interner,
            ),
        ) {

            (Some(selected), true) => match ctx.terrain {
                Some(terrain) => {

                    let cells = NativeCellQuery::canonical(terrain);
                    let target = super::in_range::RangeTarget::Techno(candidate);
                    let src = super::in_range::fire_source_for_target(
                        ctx.scanner,
                        target,
                        selected.weapon,
                        &cells,
                        (ctx.rules, ctx.interner),
                    )?;
                    super::in_range::compute_range_target(
                        ctx.scanner,
                        src,
                        target,
                        selected.weapon,
                        ctx.rules,
                        ctx.interner,
                        &cells,
                        &ctx.los,
                        Some(ctx.entities),
                    )
                }
                None => super::in_range::mapless_in_range(
                    ctx.scanner,
                    super::in_range::MaplessTarget::Techno(candidate),
                    selected.weapon,
                    ctx.rules,
                    ctx.interner,
                    Some(ctx.entities),
                ),
            },
            _ => unarmed_range_ok(),
        },
    };
    if !in_range {
        return None;
    }

    if ctx.standing.human
        && ctx.standing.requires_player_discovery
        && !candidate.seldom.discovery.owned_by_current_house()
        && !candidate.seldom.discovery.discovered_by_current_house()
        && candidate.category() != EntityCategory::Aircraft
    {
        return None;
    }

    let building = candidate.category() == EntityCategory::Structure;
    if building && candidate_obj.invisible_in_game {
        return None;
    }

    if !threat_mask::admits_class(walk.flags, candidate.category(), || {
        vehicle_like(ctx, candidate, candidate_obj)
    }) {
        return None;
    }

    if !candidate_obj.legal_target {
        return None;
    }

    let considered_enemy = ctx.rules.ares()
        && (candidate_obj.techno_combat().combat().civilian_enemy()
            || (candidate
                .attack_target
                .target()
                .is_some_and(|target| match target {
                    super::TargetKind::Entity(id) => ctx
                        .entities
                        .get(id)
                        .is_some_and(|target| ctx.is_ally(state, target)),
                    _ => false,
                })
                && ctx
                    .rules
                    .ares_techno_combat()
                    .auto_repel(ctx.standing.human)));

    let passive_owner = !considered_enemy
        && ctx.standing.respects_passive_houses
        && ctx.owner_is_passive(candidate);
    if passive_owner && !ctx.passive_building_exception(candidate, candidate_obj) {
        return None;
    }

    if !considered_enemy
        && candidate_obj.insignificant
        && !candidate.seldom.mind_control.is_mind_controlled()
        && (!building || ctx.owner_is_passive(candidate))
        && !ctx.passive_building_exception(candidate, candidate_obj)
    {
        return None;
    }

    if candidate_obj.is_train && ctx.attacker_obj.vehicle_thief {
        return None;
    }

    let candidate_disguised_to_attacker =
        candidate.is_disguised_to(ctx.attacker.owner, ctx.fog, ctx.alliances(), ctx.interner);
    let frame = ctx.fire_world.map_or(0, |world| world.binary_frame());
    let blink = candidate
        .seldom
        .disguise
        .as_ref()
        .map_or(0, |disguise| disguise.blink_remaining(frame));
    match crate::sim::cloak_disguise::disguise_rejects_candidate(
        candidate_disguised_to_attacker,
        ctx.attacker_obj.detect_disguise,
        blink,
        ctx.standing.human,
    ) {
        crate::sim::cloak_disguise::DisguiseGateOutcome::Accept => {}
        crate::sim::cloak_disguise::DisguiseGateOutcome::Reject => {

            if candidate_disguised_to_attacker
                && !ctx.attacker_obj.detect_disguise
                && blink == 0
                && !ctx.standing.human
            {
                state.met_idle_disguise = true;
            }
            return None;
        }
        crate::sim::cloak_disguise::DisguiseGateOutcome::AiDetectionRoll => {
            if !ctx.computer_detects_disguise(state) {
                return None;
            }
        }
    }

    if ctx.mask & 0x100 != 0 {
        return None;
    }
    if ctx.mask & 0x200 != 0 && !(building && candidate_obj.capturable) {
        return None;
    }

    if ctx.standing.team.is_none()
        && ctx.standing.human
        && !vehicle_like(ctx, candidate, candidate_obj)
        && building
        && !ctx.engineer
        && (!is_armed(
            candidate,
            candidate_obj,
            ctx.entities,
            ctx.rules,
            ctx.interner,
        ) || super::threat_posed::live_threat_posed(
            candidate,
            Some(candidate_obj),
            ctx.entities,
            ctx.rules,
            ctx.interner,
        ) == 0)
    {
        return None;
    }

    if ctx.engineer {
        if !building {
            return None;
        }
        if ctx.is_ally(state, candidate)
            && (candidate
                .health
                .compare_ratio(candidate_obj.strength, ctx.rules.general.condition_red)
                == MaskedX87Ordering::Greater
                || ctx.fire_world.map_or_else(
                    || ctx.rules.cost_of(candidate_obj, None),
                    |world| world.cost_of(ctx.scanner.owner(), candidate_obj, ctx.rules),
                ) == 0)
        {
            return None;
        }
    }

    if ctx.mask & 0x40 != 0 && candidate_obj.storage == 0 {
        return None;
    }

    if let Some(terrain) = ctx.terrain
        && bridge_layer_rejects_candidate(
            terrain,
            position_world_coord(&ctx.scanner.position),
            ctx.scanner.on_bridge(),
            position_world_coord(&candidate.position),
            candidate.on_bridge(),
        )
    {
        return None;
    }

    if let Some(duration) = ctx.scanner_web_duration
        && candidate.web_outlasts_quarter(ctx.frame, duration)
    {
        return None;
    }

    let pair = ThreatPair {
        frame: ctx.frame,
        scorer: ctx.scanner,
        scorer_type: ctx.attacker_obj,
        candidate,
        candidate_type: candidate_obj,
        candidate_allies_scorer: ctx.allies_scanner(state, candidate.owner()),
    };
    let score = threat_score(
        &pair,
        selected.as_ref(),
        ctx.entities,
        ctx.rules,
        ctx.interner,
        ctx.terrain,
        ctx.coefficients,
        walk.reference,
        ctx.standing.enemy(),
    );
    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled()
            || score
                == calculate_threat_score(
                    ctx.entities,
                    ctx.attacker.stable_id,
                    candidate.stable_id(),
                    ctx.rules,
                    ctx.interner,
                    ctx.terrain,
                    ctx.alliances(),
                    ctx.coefficients,
                    walk.reference,
                    ctx.standing.enemy(),
                    ctx.frame,
                ),
        "candidate {}: the scan's threat score diverged from a fresh one",
        candidate.stable_id()
    );
    let score = score?;
    let score = truncate_score(score);
    let score = adjust_vhp_score(
        ctx.attacker_obj.vhp_scan,
        candidate.estimated_health.get(),
        candidate_obj.strength,
        score,
    );
    let all_to_hunt = ctx.standing.house.is_some_and(|house| {
        crate::sim::house_strategy::all_to_hunt_score_override(house, candidate.owner()).is_some()
    });
    let score = quarry_terms(
        ctx.mask,
        score,
        all_to_hunt,
        QuarryFacts {
            building,
            power_bonus: candidate_obj.power.max(0),
            max_occupants: candidate_obj.max_number_occupants as i32,
            needs_engineer: candidate_obj.needs_engineer,
            factory: candidate_obj.has_factory(),
            can_be_occupied: candidate_obj.can_be_occupied,
            occupants: candidate.passenger_role().occupants().count(),
            armed: is_armed(
                candidate,
                candidate_obj,
                ctx.entities,
                ctx.rules,
                ctx.interner,
            ),
        },
    )?;
    finish_score(threat_avoidance(ctx, state, candidate, score))
}

fn threat_avoidance(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    candidate: &GameEntity,
    score: i32,
) -> i32 {

    let rings = ctx.rules.combat_damage.fire_supress / 256;
    if rings <= 1
        || !current_weapon(
            ctx.scanner,
            ctx.attacker_obj,
            ctx.entities,
            ctx.rules,
            ctx.interner,
        )
        .is_some_and(|weapon| weapon.supress)
    {
        return score;
    }
    let Some([left, top, width, height]) = ctx.fire_world.and_then(|world| world.map_rect()) else {
        return score;
    };
    let coords = object_get_coords(candidate, ctx.terrain);
    let (cx, cy) = (lepton_to_cell(coords.x), lepton_to_cell(coords.y));

    let cells = ctx.terrain.map(NativeCellQuery::canonical);
    let mut allied_building = |x: i32, y: i32| {
        let (x, y) = (x as i16, y as i16);
        let (x, y) = match &cells {
            Some(cells) => match cells.lookup((x, y)) {
                NativeCellIdentity::Dummy => return false,
                cell => cells.coord(cell),
            },
            None => (x, y),
        };
        ctx.cells
            .first_building_on_layer(x as u16, y as u16, MovementLayer::Ground)
            .and_then(|id| ctx.entities.get(id))
            .is_some_and(|building| ctx.is_ally_owner(state, building.owner()))
    };

    let inside = |(x, y): (i32, i32), ring: i32| {
        let (columns, rows) = (left..left + width, top..top + height);
        if (y - cy).abs() == ring {
            columns.contains(&x) && if y < cy { y >= top } else { y < rows.end }
        } else {
            rows.contains(&y) && if x < cx { x >= left } else { x < columns.end }
        }
    };

    let rings = rings.min(square_rings_covering_rect(
        (cx, cy),
        [left, top, width, height],
    ));
    let halvings = (1..rings)
        .flat_map(|ring| square_ring_cells((cx, cy), ring).map(move |cell| (cell, ring)))
        .filter(|&(cell, ring)| inside(cell, ring) && allied_building(cell.0, cell.1))
        .count();
    (i64::from(score) / (1i64 << halvings.min(40))) as i32
}

#[derive(Debug, Clone, Copy, Default)]
struct QuarryFacts {
    building: bool,

    power_bonus: i32,

    max_occupants: i32,

    needs_engineer: bool,

    factory: bool,

    can_be_occupied: bool,

    occupants: i32,

    armed: bool,
}

fn quarry_terms(mask: u32, score: i32, all_to_hunt: bool, facts: QuarryFacts) -> Option<i32> {
    let mut score = score;
    if all_to_hunt {
        score = 1;
    }

    if mask & 0x800 != 0 && facts.building {
        score = if facts.power_bonus > 0 {
            score.wrapping_add(facts.power_bonus.wrapping_mul(1000))
        } else {
            0
        };
    }

    if mask & 0x8000 != 0 {
        if !facts.building || facts.max_occupants <= 0 {
            return None;
        }
        score = score.wrapping_add(facts.max_occupants.wrapping_mul(1000));
    }

    if mask & 0x10000 != 0 {
        if !facts.building || !facts.needs_engineer {
            return None;
        }
        score = score.wrapping_add(1000);
    }

    if mask & 0x1000 != 0 && facts.building && !facts.factory {
        score = 0;
    }

    if mask & 0x2000 != 0 {
        let admitted = if facts.building && facts.can_be_occupied {
            facts.occupants != 0
        } else {
            facts.armed && facts.building
        };
        if !admitted {
            return None;
        }
    }
    Some(score)
}

fn vehicle_like(ctx: &ScanContext<'_>, candidate: &GameEntity, obj: &ObjectType) -> bool {
    super::vehicle_like(
        candidate.category(),
        obj.non_vehicle,
        obj.is_1x1_with_undeploy(),
        || {
            crate::sim::movement::air_movement::is_low_flying(
                candidate,
                ctx.terrain,
                Some((ctx.rules, ctx.interner)),
            )
        },
    )
}

fn bridge_layer_rejects_candidate(
    terrain: &ResolvedTerrainGrid,
    attacker: DriveCoord,
    attacker_on_bridge: bool,
    candidate: DriveCoord,
    candidate_on_bridge: bool,
) -> bool {
    let cells = NativeCellQuery::canonical(terrain);
    let attacker_cell = cells.lookup_world(attacker.x, attacker.y);
    let candidate_cell = cells.lookup_world(candidate.x, candidate.y);
    cells.flags(attacker_cell) & 0x100 != 0
        && cells.flags(candidate_cell) & 0x100 != 0
        && attacker_on_bridge != candidate_on_bridge
}

fn probe_is_illegal(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    candidate: &GameEntity,
    weapon_index: i32,
) -> bool {
    let Some(firer) = entities.get(ctx.attacker.stable_id) else {
        return false;
    };
    let subject = super::fire_error_world::FireSubject {
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules: ctx.rules,
        fog: ctx.fog.map(|fog| fog.fire_view(alliances)),
        firer,
        obj: ctx.attacker_obj,
        target: Some(super::TargetKind::Entity(candidate.stable_id())),
        weapon_index,
    };
    let firer_part = state
        .probe_firer
        .get_or_insert_with(|| subject.firer_part());
    subject.fire_error_with(firer_part, false) == super::fire_error::FireError::Illegal
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;

    use crate::rules::ini_parser::IniFile;

    use crate::sim::combat::threat_posed::live_threat_posed;
    use crate::sim::intern::test_interner;

    #[test]
    fn ally_memo_asks_again_for_owners_past_its_room() {
        let mut interner = test_interner();
        let owners: Vec<_> = (0..=OwnerMemo::OWNERS)
            .map(|index| interner.intern(&format!("House{index}")))
            .collect();
        let mut memo = OwnerMemo::default();
        let mut asks = 0;
        for _ in 0..2 {
            for (index, &owner) in owners.iter().enumerate() {
                let ally = memo.answer(owner, || {
                    asks += 1;
                    index % 3 == 0
                });
                assert_eq!(ally, index % 3 == 0);
            }
        }
        assert_eq!(asks, OwnerMemo::OWNERS + 2);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_guarding_tank_acquires_an_enemy_290_cells_away() {
        let map = IniFile::from_str(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,160,160\nLocalSize=0,0,160,160\n\
             [HTNK]\nGuardRange=300\n[120mm]\nRange=300\n",
        );
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&map)
        else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 320);
        sim.install_playfield_from_map_header(&crate::map::map_file::parse_header(&map).unwrap());
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        let scanner = sim
            .spawn_object("HTNK", "Russians", 10, 154, 64, rules)
            .unwrap();
        let target = sim
            .spawn_object("MTNK", "Americans", 300, 154, 64, rules)
            .unwrap();
        let pick = crate::sim::world::greatest_threat_represented(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.team_script_vm,
            &sim.houses,
            sim.zone_grid.as_ref(),
            sim.path_grid.as_deref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.power_states,
            rules,
            None,
            scanner,
            super::super::ScanMission::Guard,
            None,
        );
        assert_eq!(
            pick.and_then(super::super::TargetKind::object_id),
            Some(target)
        );
    }

    #[test]
    fn a_hunt_walk_scores_only_what_its_owner_gates_pass() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 64);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        let rhino = sim
            .spawn_object("HTNK", "Russians", 18, 16, 64, rules)
            .expect("rhino");
        let tank = sim
            .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
            .expect("tank");
        for index in 0..300u16 {
            sim.spawn_object(
                "E2",
                "Russians",
                20 + index % 30,
                30 + index / 30,
                64,
                rules,
            )
            .expect("conscript");
        }
        let walks = FLAT_WALKS_SIDE_BY_SIDE.get();
        let pick = sim
            .greatest_threat_represented(
                rules,
                None,
                rhino,
                crate::sim::combat::threat_range::ScanMission::Hunt,
                None,
            )
            .and_then(crate::sim::combat::TargetKind::object_id);
        assert_eq!(pick, Some(tank));
        assert_eq!(
            FLAT_WALKS_SIDE_BY_SIDE.get(),
            walks,
            "the walk scored the conscripts"
        );
    }


    #[test]
    fn guarding_ifv_scans_to_its_selected_gunners_range() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=FV\n1=TARGET\n\
             [FV]\nStrength=200\nArmor=light\nTurretCount=4\nWeaponCount=3\n\
             Weapon1=SHORT\nWeapon2=MEDIUM\nWeapon3=LONG\n\
             [TARGET]\nStrength=200\nArmor=heavy\nPrimary=SHORT\nThreatPosed=10\n\
             [WeaponTypes]\n0=SHORT\n1=MEDIUM\n2=LONG\n\
             [SHORT]\nRange=4\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
             [MEDIUM]\nRange=6\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
             [LONG]\nRange=12\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
             [SHOT]\nInviso=yes\nAG=yes\nAA=no\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .unwrap();
        let object = rules.object("FV").unwrap();
        assert!(object.guard_range.is_none());
        for (slot, distance, expected) in [(2, 9, true), (0, 9, false), (2, 13, false)] {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let ifv = sim
                .spawn_object("FV", "Americans", 10, 16, 0, &rules)
                .unwrap();
            let target = sim
                .spawn_object("TARGET", "Russians", 10 + distance, 16, 0, &rules)
                .unwrap();

            crate::sim::arena_fixture::discover(&mut sim, target);
            sim.substrate
                .entities
                .get_mut(ifv)
                .unwrap()
                .set_gunner_weapon(slot, object, rules.ares());
            let pick = crate::sim::world::greatest_threat_represented(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.power_states,
                &rules,
                None,
                ifv,
                super::super::ScanMission::Guard,
                None,
            )
            .and_then(super::super::TargetKind::object_id);
            assert_eq!(
                pick,
                expected.then_some(target),
                "gunner slot {slot}, target {distance} cells away",
            );
            assert_eq!(
                sim.substrate
                    .entities
                    .get(ifv)
                    .unwrap()
                    .current_weapon_number(),
                slot,
                "the scan only reads gunner selection",
            );
        }
    }

    #[test]
    fn air_prepass_mask_uses_resolved_ifv_slot_elite_fallback_and_gattling_pair() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=FV\n1=GATT\n\
             [FV]\nTurretCount=4\nWeaponCount=3\nWeapon1=GROUND\nWeapon2=AIR\nWeapon3=GROUND\nEliteWeapon3=AIR\n\
             [GATT]\nTurretCount=1\nIsGattling=yes\nWeaponCount=3\nWeapon1=GROUND\nWeapon2=AIR\nWeapon3=GROUND\n\
             [WeaponTypes]\n0=GROUND\n1=AIR\n[GROUND]\nProjectile=AG\n[AIR]\nProjectile=AA\n\
             [AG]\nAG=yes\nAA=no\n[AA]\nAG=yes\nAA=yes\n"
        )).unwrap();
        for (kind, slot, veterancy, expected) in [
            ("FV", 0, 0, false),
            ("FV", 1, 0, true),
            ("FV", 2, 0, false),
            ("FV", 2, 200, true),
            ("FV", 0, 200, false),
            ("GATT", 2, 0, true),
        ] {
            let obj = rules.object(kind).unwrap();
            let mut entity = GameEntity::test_default(1, kind, "Americans", 5, 5);
            entity.veterancy.set_rank_for_test(veterancy);
            entity.set_gunner_selection_for_test(slot, -1);
            let entities = EntityStore::new();
            let interner = test_interner();
            assert_eq!(
                passive_scan_class_bits(&rules, obj, attacker_facts(&entity, obj), |index| {
                    get_weapon(&entity, obj, index, &entities, &rules, &interner)
                }) & 4
                    != 0,
                expected,
                "{kind} slot{slot} veterancy{veterancy}"
            );
        }
    }

    #[test]
    fn native_base_response_threat_uses_the_empty_bunkers_installed_tank() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=BUNKER\n[VehicleTypes]\n0=TANK\n\
             [BUNKER]\nStrength=100\nThreatPosed=31\n\
             [TANK]\nStrength=100\nThreatPosed=7\n",
        ))
        .unwrap();
        let mut building = GameEntity::test_default_of_category(
            1,
            "BUNKER",
            "Owner",
            5,
            5,
            EntityCategory::Structure,
        );
        building.bunker.set_bunker_occupant_for_test(Some(2));
        let tank = GameEntity::test_default(2, "TANK", "Owner", 5, 5);
        let mut entities = EntityStore::new();
        entities.insert(building);
        entities.insert(tank);
        assert_eq!(
            live_threat_posed(
                entities.get(1).unwrap(),
                rules.object("BUNKER"),
                &entities,
                &rules,
                &test_interner(),
            ),
            7,
        );
    }

}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_health_tests.rs"]
mod health_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_engineer_tests.rs"]
mod engineer_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_bridge_tests.rs"]
mod bridge_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_mask_oracle_tests.rs"]
mod mask_oracle_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_scenario_gate_tests.rs"]
mod scenario_gate_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_land_targeting_tests.rs"]
mod land_targeting_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_disguise_tests.rs"]
mod disguise_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_unarmed_tests.rs"]
mod unarmed_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_wall_tests.rs"]
mod wall_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_healer_guard_tests.rs"]
mod healer_guard_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_coefficient_tests.rs"]
mod coefficient_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_avoidance_tests.rs"]
mod avoidance_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_zone_tests.rs"]
mod zone_tests;
