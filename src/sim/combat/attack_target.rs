use super::*;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TargetKind {

    Entity(u64),

    Cell(u16, u16),
}

impl From<crate::sim::components::NavTargetRef> for TargetKind {

    fn from(target: crate::sim::components::NavTargetRef) -> Self {
        use crate::sim::components::NavTargetRef;
        match target {
            NavTargetRef::Cell { rx, ry } => Self::Cell(rx, ry),
            NavTargetRef::Object { id } => Self::Entity(id),
        }
    }
}

impl From<TargetKind> for crate::sim::components::NavTargetRef {

    fn from(target: TargetKind) -> Self {
        match target {
            TargetKind::Entity(id) => Self::Object { id },
            TargetKind::Cell(rx, ry) => Self::cell(rx, ry),
        }
    }
}

impl TargetKind {

    pub(crate) const fn object_id(self) -> Option<u64> {
        match self {
            Self::Entity(id) => Some(id),
            Self::Cell(..) => None,
        }
    }

    pub(crate) fn projectile_target(
        self,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> crate::sim::projectile::ProjectileTarget {
        use crate::sim::projectile::ProjectileTarget;
        match self {
            Self::Entity(id) if terrain_objects.objects().contains_key(&id) => {
                ProjectileTarget::Terrain(id)
            }
            Self::Entity(id) => ProjectileTarget::Entity(id),

            Self::Cell(rx, ry) => {
                match resolved_terrain.and_then(|terrain| self.cell_identity(terrain)) {
                    Some(crate::map::cell_index::NativeCellIdentity::Dummy) => {
                        ProjectileTarget::DummyCell
                    }
                    _ => ProjectileTarget::Cell { rx, ry },
                }
            }
        }
    }

    pub(crate) fn cell_identity(
        self,
        terrain: &ResolvedTerrainGrid,
    ) -> Option<crate::map::cell_index::NativeCellIdentity> {
        let Self::Cell(x, y) = self else {
            return None;
        };
        Some(terrain.native_fixed_cell_index(x as i16, y as i16).map_or(
            crate::map::cell_index::NativeCellIdentity::Dummy,
            crate::map::cell_index::NativeCellIdentity::Real,
        ))
    }

    pub(crate) fn tarcom_cell(self, terrain: Option<&ResolvedTerrainGrid>) -> Option<(u16, u16)> {
        let Self::Cell(rx, ry) = self else {
            return None;
        };
        Some(
            match terrain.filter(|terrain| {
                self.cell_identity(terrain)
                    == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
            }) {
                Some(terrain) => {
                    let (x, y) = terrain.shared_cell_dummy().snapshot().coord;
                    (x as u16, y as u16)
                }
                None => (rx, ry),
            },
        )
    }

    pub(crate) fn cell_target_coord(
        self,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> Option<crate::sim::projectile::ProjectileCoord> {
        let Self::Cell(rx, ry) = self else {
            return None;
        };
        let off_map = terrain.filter(|terrain| {
            self.cell_identity(terrain) == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
        });
        Some(match off_map {
            Some(terrain) => {
                crate::sim::projectile::dummy_cell_target_coord(&terrain.shared_cell_dummy())
            }
            None => crate::sim::projectile::cell_target_coord(terrain, rx, ry),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TarCom {
    target: Option<TargetKind>,
}

impl TarCom {

    pub const fn target(self) -> Option<TargetKind> {
        self.target
    }

    pub(crate) fn set(&mut self, target: Option<TargetKind>, _: crate::sim::game_entity::NameNote) {
        self.target = target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, target: Option<TargetKind>) {
        self.set(target, crate::sim::game_entity::NameNote::fixture());
    }
}

pub(super) fn target_coords(entity: &GameEntity) -> (u16, u16, SimFixed, SimFixed) {
    target_xy_coords(crate::sim::movement::ground_pose::object_center_xy(entity))
}

fn target_xy_coords([x, y]: [i32; 2]) -> (u16, u16, SimFixed, SimFixed) {
    (
        (x / 256) as u16,
        (y / 256) as u16,
        SimFixed::from_num(x % 256),
        SimFixed::from_num(y % 256),
    )
}

pub(super) fn cell_center_coords(rx: u16, ry: u16) -> (u16, u16, SimFixed, SimFixed) {
    (rx, ry, SimFixed::from_num(128), SimFixed::from_num(128))
}

pub(crate) fn target_present(
    target: Option<TargetKind>,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
) -> bool {
    match target {
        None => false,
        Some(TargetKind::Cell(..)) => true,
        Some(TargetKind::Entity(id)) => {
            if let Some(target) = entities.get(id) {
                !target.death.is_dying() && target.health.current() > 0
            } else {
                terrain_objects
                    .objects()
                    .get(&id)
                    .is_some_and(|target| target.object_alive() && target.health() != 0)
            }
        }
    }
}

pub(crate) fn resolve_target_coords(
    target: &TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<(u16, u16, SimFixed, SimFixed)> {
    match *target {
        TargetKind::Entity(id) => {
            entities.get(id).map(target_coords).or_else(|| {

                let target = terrain_objects.objects().get(&id)?.world_coord();
                Some(target_xy_coords([target.x, target.y]))
            })
        }
        TargetKind::Cell(..) => target
            .tarcom_cell(terrain)
            .map(|(rx, ry)| cell_center_coords(rx, ry)),
    }
}

pub fn object_distance_to(
    source: u64,
    target: &TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<i32> {
    let planar = |(rx, ry, sx, sy): (u16, u16, SimFixed, SimFixed)| {
        [
            i32::from(rx) * 256 + sx.to_num::<i32>(),
            i32::from(ry) * 256 + sy.to_num::<i32>(),
        ]
    };

    let from = if let Some(bullet) = projectiles.get(source) {
        let coord = bullet.position();
        [coord.x, coord.y]
    } else {
        planar(resolve_target_coords(
            &TargetKind::Entity(source),
            entities,
            terrain_objects,
            terrain,
        )?)
    };
    let to = planar(resolve_target_coords(
        target,
        entities,
        terrain_objects,
        terrain,
    )?);

    let foundation = match *target {
        TargetKind::Entity(id) => entities
            .get(id)
            .filter(|building| building.category() == EntityCategory::Structure)
            .map(|building| {
                let (width, height) = building.seldom.type_facts.foundation().dimensions();
                (i32::from(width), i32::from(height))
            }),
        TargetKind::Cell(..) => None,
    };
    Some(crate::util::native_x87::object_planar_distance(
        from, to, foundation,
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub fn install_entity_attack_target_for_test(
    entities: &mut EntityStore,
    attacker_id: u64,
    target_id: u64,
) -> bool {
    if entities.get(target_id).is_none() {
        return false;
    }
    let attacker = match entities.get_mut(attacker_id) {
        Some(a) => a,
        None => return false,
    };

    crate::sim::mission::concrete_effects::represented_assign_target_admitted(
        attacker,
        Some(TargetKind::Entity(target_id)),
        Some(TargetKind::Entity(target_id)),
        RuleSet::empty_for_test().ares_form(),
        RuleSet::empty_for_test().npatch_fixes(),
    );

    true
}

#[cfg(any(test, feature = "test-support"))]
pub fn install_cell_attack_target_for_test(
    entities: &mut EntityStore,
    attacker_id: u64,
    target_rx: u16,
    target_ry: u16,
    rules: Option<&RuleSet>,
    interner: &StringInterner,
) -> bool {

    let has_weapon = match entities.get(attacker_id) {
        Some(a) => rules.is_some_and(|rules| {
            interner
                .object_type(a.type_ref(), rules)
                .is_some_and(|obj| combat_weapon::is_armed(a, obj, entities, rules, interner))
        }),
        None => return false,
    };

    if !has_weapon {

        log::warn!(
            "ForceAttackCell rejected for unarmed attacker {} (target cell {},{})",
            attacker_id,
            target_rx,
            target_ry
        );
        return false;
    }

    let attacker = match entities.get_mut(attacker_id) {
        Some(a) => a,
        None => return false,
    };

    crate::sim::mission::concrete_effects::represented_assign_target(
        attacker,
        Some(TargetKind::Cell(target_rx, target_ry)),

        rules.is_some_and(RuleSet::ares_form),
        rules.is_some_and(RuleSet::npatch),
    );
    true
}

pub(super) fn attack_world_z_leptons(
    target: TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> i32 {
    match target {
        TargetKind::Entity(entity_id) => entities
            .get(entity_id)
            .map(|entity| object_world_z_leptons(entity, terrain))
            .or_else(|| {
                terrain_objects
                    .objects()
                    .get(&entity_id)
                    .map(|target| target.world_coord().z)
            })
            .unwrap_or(0),

        TargetKind::Cell(..) => target.cell_target_coord(terrain).map_or(0, |coord| coord.z),
    }
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;

    #[test]
    fn an_off_map_cell_tarcom_is_the_shared_fallback_cellclass() {
        use crate::map::resolved_terrain::ResolvedTerrainGrid;
        use crate::sim::projectile::ProjectileTarget;
        let mut sim = crate::sim::world::Simulation::new();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        ));
        let target = TargetKind::Cell(40, 41);
        assert_eq!(
            target.projectile_target(&sim.terrain_objects, sim.resolved_terrain.as_ref()),
            ProjectileTarget::DummyCell
        );
        assert_eq!(
            TargetKind::Cell(3, 4)
                .projectile_target(&sim.terrain_objects, sim.resolved_terrain.as_ref()),
            ProjectileTarget::Cell { rx: 3, ry: 4 }
        );

        assert_eq!(
            crate::sim::world::resolve_event_token(
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                Some(target)
            ),
            Some(target)
        );
        let terrain = sim.resolved_terrain.as_ref().unwrap();
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (40, 41));

        crate::sim::projectile::cell_ground_coord(Some(terrain), 45, 46);
        let coord = target.cell_target_coord(Some(terrain)).unwrap();
        assert_eq!((coord.x, coord.y), (45 * 256 + 128, 46 * 256 + 128));
        assert_eq!(
            resolve_target_coords(
                &target,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref()
            )
            .map(|(rx, ry, ..)| (rx, ry)),
            Some((45, 46))
        );
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (45, 46));
    }

    #[derive(serde::Serialize)]
    struct AttackTargetBefore {
        target: TargetKind,
    }

    #[test]
    fn tarcom_saves_the_bytes_of_the_optional_attack_target_it_replaced() {
        for target in [
            None,
            Some(TargetKind::Entity(7)),
            Some(TargetKind::Cell(1, 2)),
        ] {
            let before = target.map(|target| AttackTargetBefore { target });
            assert_eq!(
                crate::util::save_codec::serialize(&TarCom { target }).unwrap(),
                crate::util::save_codec::serialize(&before).unwrap(),
                "{target:?}"
            );
        }
    }
}
