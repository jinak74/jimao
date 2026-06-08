use std::collections::BTreeSet;

use super::Simulation;
use super::substrate::ObjectKind;
use crate::sim::anim_class::{AnimStore, AnimTouchReader, is_local_anim_id};
use crate::sim::entity_store::EntityStore;
use crate::sim::particles::{ParticleSystemStore, ParticleTouchReader};
use crate::sim::projectile::ProjectileStore;
use crate::sim::spawn_manager::SpawnManagerStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::touch_log::Touched;
use crate::sim::wave::WaveStore;
use crate::util::lookup_hash::LookupMap;

const PARALLEL_FROM: usize = 256;

const POOLED_TASK: usize = 128;

pub(crate) struct ListenerStores<'a> {
    pub(crate) entities: &'a mut EntityStore,
    pub(crate) anims: &'a mut AnimStore,
    pub(crate) particle_systems: &'a mut ParticleSystemStore,
    pub(crate) projectiles: &'a mut ProjectileStore,
    pub(crate) waves: &'a mut WaveStore,
    pub(crate) terrain: &'a mut TerrainObjectStore,
    pub(crate) spawn_managers: &'a SpawnManagerStore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Holds {

    names: Vec<u64>,

    every: bool,
}

impl Holds {

    fn names_of(holds: Option<&Self>) -> &[u64] {
        match holds {
            Some(holds) => &holds.names,
            None => &[],
        }
    }
}

fn named(names: &mut Vec<u64>, held: impl IntoIterator<Item = Option<u64>>) -> bool {
    names.extend(held.into_iter().flatten());
    false
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ExpiryListeners {
    entities: StoreIndex,
    anims: StoreIndex,
    particle_systems: StoreIndex,
    projectiles: StoreIndex,
    waves: StoreIndex,
    terrain: StoreIndex,

    #[cfg(any(test, feature = "test-support"))]
    fixture_notes: u64,

    detached: bool,
}

#[derive(Debug, Clone, Default)]
struct StoreIndex {

    holds: LookupMap<u64, Holds>,

    named_by: BTreeSet<(u64, u64)>,

    every: BTreeSet<u64>,

    built: bool,

    names: Vec<u64>,
}

impl ExpiryListeners {

    pub(crate) fn detached() -> Self {
        Self {
            detached: true,
            ..Self::default()
        }
    }

    #[inline]
    fn check_attached(&self) {
        debug_assert!(
            !self.detached,
            "read of the pointer-expiry index of a presentation copy of the world: only the live world holds it"
        );
    }

    pub(crate) fn reached_by(
        &mut self,
        stores: ListenerStores<'_>,
        expired: u64,
    ) -> Vec<(u64, ObjectKind)> {
        self.check_attached();
        let ListenerStores {
            entities,
            anims,
            particle_systems,
            projectiles,
            waves,
            terrain,
            spawn_managers,
        } = stores;
        self.refresh_entities(entities, spawn_managers);
        let entities = &*entities;

        let touched = match anims.take_touched(AnimTouchReader::ExpiryListeners) {
            Touched::Ids(ids) => Touched::Ids(
                ids.into_iter()
                    .filter(|&id| !is_local_anim_id(id))
                    .collect(),
            ),
            touched => touched,
        };
        let ids = self.anims.rereads(touched, anims.len(), usize::MAX, || {
            anims.iter().map(|(&id, _)| id).collect()
        });
        self.anims.reread(&ids, |id, names| {
            anims.get(id).map(|anim| named(names, anim.expiry_names()))
        });

        let ids = self.particle_systems.rereads(
            particle_systems.take_touched(ParticleTouchReader::ExpiryListeners),
            particle_systems.len(),
            usize::MAX,
            || particle_systems.iter().map(|(&id, _)| id).collect(),
        );
        self.particle_systems.reread(&ids, |id, names| {
            particle_systems
                .get(id)
                .map(|system| named(names, system.expiry_names()))
        });
        self.refresh_projectiles(projectiles);
        let ids = self
            .waves
            .rereads(waves.take_touched(), waves.len(), usize::MAX, || {
                waves.iter().map(|(&id, _)| id).collect()
            });
        self.waves.reread(&ids, |id, names| {
            waves.get(id).map(|wave| named(names, wave.expiry_names()))
        });
        let ids = self.terrain.rereads(
            terrain.take_touched(),
            terrain.objects().len(),
            usize::MAX,
            || terrain.objects().keys().copied().collect(),
        );
        self.terrain.reread(&ids, |id, names| {
            terrain
                .get(id)
                .map(|_| named(names, [terrain.next_in_cell(id)]))
        });

        let mut found: Vec<u64> = self.entities.reaching(expired).collect();
        found.sort_unstable();
        found.dedup();
        let mut reached: Vec<(u64, ObjectKind)> = Vec::with_capacity(found.len() + 1);
        for id in found {
            if entities.get(id).is_some_and(|entity| {
                Simulation::entity_expiry_listener_acts(entity, id, expired, spawn_managers)
            }) {
                reached.push((id, ObjectKind::Entity));
            } else {
                self.entities.reread(&[id], |id, names| {
                    entities.get(id).map(|entity| {
                        Simulation::entity_expiry_holds(entity, id, spawn_managers, |name| {
                            names.push(name)
                        })
                    })
                });
            }
        }
        if entities.contains(expired) {
            reached.push((expired, ObjectKind::Entity));
        }
        for (index, kind) in [
            (&self.anims, ObjectKind::Anim),
            (&self.particle_systems, ObjectKind::ParticleSystem),
            (&self.projectiles, ObjectKind::Projectile),
            (&self.waves, ObjectKind::Wave),
            (&self.terrain, ObjectKind::Terrain),
        ] {
            reached.extend(index.reaching(expired).map(|id| (id, kind)));
        }

        reached.sort_unstable_by_key(|&(id, _)| id);
        reached.dedup_by_key(|&mut (id, _)| id);
        reached
    }

    pub(crate) fn asked_of_every(
        stores: &ListenerStores<'_>,
        expired: u64,
    ) -> Vec<(u64, ObjectKind)> {
        let names = |names: &[Option<u64>]| names.contains(&Some(expired));
        let mut reached: Vec<(u64, ObjectKind)> = stores
            .entities
            .par_select(|id, entity| {
                Simulation::entity_expiry_listener_acts(entity, id, expired, stores.spawn_managers)
            })
            .into_iter()
            .map(|id| (id, ObjectKind::Entity))
            .collect();
        reached.extend(
            stores
                .anims
                .iter()
                .filter(|(_, anim)| names(&anim.expiry_names()))
                .map(|(&id, _)| (id, ObjectKind::Anim)),
        );
        reached.extend(
            stores
                .particle_systems
                .iter()
                .filter(|(_, system)| system.expiry_names().any(|name| name == Some(expired)))
                .map(|(&id, _)| (id, ObjectKind::ParticleSystem)),
        );
        reached.extend(
            stores
                .projectiles
                .iter()
                .filter(|(_, bullet)| names(&bullet.expiry_names()))
                .map(|(&id, _)| (id, ObjectKind::Projectile)),
        );
        reached.extend(
            stores
                .waves
                .iter()
                .filter(|(_, wave)| names(&wave.expiry_names()))
                .map(|(&id, _)| (id, ObjectKind::Wave)),
        );
        reached.extend(
            stores
                .terrain
                .objects()
                .keys()
                .filter(|&&id| stores.terrain.next_in_cell(id) == Some(expired))
                .map(|&id| (id, ObjectKind::Terrain)),
        );
        reached.sort_unstable_by_key(|&(id, _)| id);
        reached
    }

    fn refresh_entities(&mut self, entities: &mut EntityStore, spawn_managers: &SpawnManagerStore) {
        let unread = entities.take_unread_names();
        #[cfg(any(test, feature = "test-support"))]
        let unread = self.after_fixture_notes(unread);

        let ids = self
            .entities
            .rereads(unread, entities.len(), PARALLEL_FROM, || {
                entities.keys_sorted()
            });
        self.entities.reread_pooled(&ids, |id, names| {
            entities.get(id).map(|entity| {
                Simulation::entity_expiry_holds(entity, id, spawn_managers, |name| names.push(name))
            })
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    fn after_fixture_notes(&mut self, unread: Touched) -> Touched {
        let notes = crate::sim::game_entity::NameNote::fixture_notes();
        if std::mem::replace(&mut self.fixture_notes, notes) == notes {
            unread
        } else {
            Touched::All
        }
    }

    pub(crate) fn projectiles_reached_by(
        &mut self,
        projectiles: &mut ProjectileStore,
        expired: u64,
    ) -> Vec<u64> {
        self.check_attached();
        self.refresh_projectiles(projectiles);
        self.projectiles.reaching(expired).collect()
    }

    fn refresh_projectiles(&mut self, projectiles: &mut ProjectileStore) {
        let ids = self.projectiles.rereads(
            projectiles.take_touched(),
            projectiles.len(),
            usize::MAX,
            || projectiles.iter().map(|(&id, _)| id).collect(),
        );
        self.projectiles.reread(&ids, |id, names| {
            projectiles
                .get(id)
                .map(|bullet| named(names, bullet.expiry_names()))
        });
    }
}

impl StoreIndex {

    fn rereads(
        &mut self,
        touched: Touched,
        stored: usize,
        sort_below: usize,
        stored_ids: impl FnOnce() -> Vec<u64>,
    ) -> Vec<u64> {
        match touched {
            Touched::Ids(mut ids) if self.built && ids.len() < stored => {
                if ids.len() < sort_below {
                    ids.sort_unstable();
                    ids.dedup();
                }
                ids
            }
            _ => {
                self.built = true;
                let ids = stored_ids();
                let mut gone: Vec<u64> = self
                    .holds
                    .keys()
                    .copied()
                    .filter(|id| ids.binary_search(id).is_err())
                    .collect();
                gone.sort_unstable();
                for id in gone {
                    self.replace(id, None);
                }
                ids
            }
        }
    }

    fn reread(&mut self, ids: &[u64], read: impl Fn(u64, &mut Vec<u64>) -> Option<bool>) {
        let mut names = std::mem::take(&mut self.names);
        for &id in ids {
            if let Some(now) = self.change(id, &mut names, |names| read(id, names)) {
                self.replace(id, now);
            }
        }
        names.clear();
        self.names = names;
    }

    fn reread_pooled(
        &mut self,
        ids: &[u64],
        read: impl Fn(u64, &mut Vec<u64>) -> Option<bool> + Sync,
    ) {

        if ids.len() < PARALLEL_FROM {
            return self.reread(ids, read);
        }
        let index = &*self;
        let tasks: Vec<&[u64]> = ids.chunks(POOLED_TASK).collect();

        let changes = crate::sim::parallel::map_with(&tasks, Vec::new(), |names, task| {
            task.iter()
                .filter_map(|&id| {
                    index
                        .change(id, names, |names| read(id, names))
                        .map(|now| (id, now))
                })
                .collect::<Vec<_>>()
        });
        for (id, now) in changes.into_iter().flatten() {
            self.replace(id, now);
        }
    }

    fn change(
        &self,
        id: u64,
        names: &mut Vec<u64>,
        read: impl FnOnce(&mut Vec<u64>) -> Option<bool>,
    ) -> Option<Option<Holds>> {
        names.clear();
        let every = read(names);
        names.sort_unstable();
        names.dedup();
        let held = self.holds.get(&id);
        let unchanged = match every {
            Some(every) => held.map_or(!every && names.is_empty(), |held| {
                held.every == every && held.names == *names
            }),
            None => held.is_none(),
        };
        (!unchanged).then(|| {
            every
                .filter(|&every| every || !names.is_empty())
                .map(|every| Holds {
                    names: names.clone(),
                    every,
                })
        })
    }

    fn reaching(&self, expired: u64) -> impl Iterator<Item = u64> + '_ {
        self.every.iter().copied().chain(
            self.named_by
                .range((expired, 0)..=(expired, u64::MAX))
                .map(|&(_, listener)| listener),
        )
    }

    fn replace(&mut self, id: u64, now: Option<Holds>) {
        let old = self.holds.get(&id);
        if old == now.as_ref() {
            return;
        }
        let every = |holds: Option<&Holds>| holds.is_some_and(|holds| holds.every);

        let (mut left, mut came) = (Holds::names_of(old), Holds::names_of(now.as_ref()));
        loop {
            match (left.first(), came.first()) {
                (None, None) => break,
                (Some(&was), Some(&is)) if was == is => {
                    left = &left[1..];
                    came = &came[1..];
                }
                (Some(&was), Some(&is)) if was < is => {
                    self.named_by.remove(&(was, id));
                    left = &left[1..];
                }
                (Some(&was), None) => {
                    self.named_by.remove(&(was, id));
                    left = &left[1..];
                }
                (_, Some(&is)) => {
                    self.named_by.insert((is, id));
                    came = &came[1..];
                }
            }
        }
        match (every(old), every(now.as_ref())) {
            (true, false) => {
                self.every.remove(&id);
            }
            (false, true) => {
                self.every.insert(id);
            }
            _ => {}
        }
        match now {
            Some(now) => {
                self.holds.insert(id, now);
            }
            None => {
                self.holds.remove(&id);
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
    use crate::sim::capture_manager::CaptureManagerState;
    use crate::sim::combat::{RAD_NO_ATTACKER, TargetKind};
    use crate::sim::components::NavTargetRef;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::InternedId;
    use crate::sim::particles::ParticleSystem;
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget};
    use crate::sim::spawn_manager::{
        SpawnManagerState, SpawnManagerStore, SpawnSlot, SpawnSlotState,
    };
    use crate::sim::timer::CdTimer;
    use crate::sim::wave::Wave;

    #[derive(Default)]
    struct Stores {
        entities: EntityStore,
        anims: AnimStore,
        particle_systems: ParticleSystemStore,
        projectiles: ProjectileStore,
        waves: WaveStore,
        terrain: TerrainObjectStore,
        spawn_managers: SpawnManagerStore,
    }

    impl Stores {
        fn listeners(&mut self) -> ListenerStores<'_> {
            ListenerStores {
                entities: &mut self.entities,
                anims: &mut self.anims,
                particle_systems: &mut self.particle_systems,
                projectiles: &mut self.projectiles,
                waves: &mut self.waves,
                terrain: &mut self.terrain,
                spawn_managers: &self.spawn_managers,
            }
        }
    }

    fn reach(index: &mut ExpiryListeners, stores: &mut Stores, expired: u64) -> Vec<u64> {
        let reached = index.reached_by(stores.listeners(), expired);
        assert_eq!(
            reached,
            ExpiryListeners::asked_of_every(&stores.listeners(), expired),
            "index and stores disagree on {expired}"
        );
        reached.into_iter().map(|(id, _)| id).collect()
    }

    fn anim(id: u64) -> AnimObject {
        AnimObject::new_unattached_for_test(
            id,
            id as i32,
            InternedId::from_index(0),
            AnimWorldCoord { x: 0, y: 0, z: 0 },
            AnimRuntime {
                current_frame: 0,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 1,
                frame_timer: crate::sim::timer::CdTimer::started(0, 1),
                loop_remaining: 0,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                temporal_paused: false,
            },
        )
    }

    fn presentation_anim(id: u64) -> AnimObject {
        let mut anim = anim(id);
        anim.mark_presentation_for_test();
        anim
    }

    fn bullet(stores: &mut Stores, id: u64, source: u64, target: ProjectileTarget) {
        let payload = ProjectilePayload::new(40, InternedId::from_index(3), None, false);
        stores
            .projectiles
            .construct(id, 0, 0, source, target, payload);
    }

    fn retarget(entities: &mut EntityStore, id: u64, target: u64) {
        let entity = entities.get_mut(id).unwrap();
        let note = entity.note_names();
        entity
            .attack_target
            .set(Some(TargetKind::Entity(target)), note);
    }

    fn attacker(id: u64, target: u64) -> GameEntity {
        let mut entity = GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
        entity
            .attack_target
            .set_for_test(Some(TargetKind::Entity(target)));
        entity
    }

    #[test]
    fn the_index_reaches_what_asking_every_entity_reaches() {
        let mut entities = EntityStore::new();
        entities.insert(attacker(1, 3));
        let mut controller = GameEntity::test_default(2, "YURI", "Russians", 12, 12);
        controller.install_capture_manager(Box::new(CaptureManagerState::with_victims_for_test(
            3,
            false,
            &[3],
        )));
        entities.insert(controller);
        entities.insert(GameEntity::test_default(3, "HTNK", "Russians", 14, 14));
        let mut docked = attacker(4, 3);
        docked.mark_live_contact_with(3);
        entities.insert(docked);
        let mut infested = GameEntity::test_default(6, "HTNK", "Russians", 16, 16);
        infested.parasite.set_eater_for_test(Some(8));
        entities.insert(infested);
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        let mut index = ExpiryListeners::default();

        assert_eq!(reach(&mut index, &mut stores, 3), [1, 2, 3, 4, 6]);
        assert_eq!(reach(&mut index, &mut stores, 9), [6]);

        retarget(&mut stores.entities, 1, 4);
        assert_eq!(reach(&mut index, &mut stores, 3), [2, 3, 4, 6]);
        assert_eq!(reach(&mut index, &mut stores, 4), [1, 4, 6]);

        stores.entities.insert(attacker(5, 3));
        assert_eq!(reach(&mut index, &mut stores, 3), [2, 3, 4, 5, 6]);

        stores.entities.remove(4);
        assert_eq!(reach(&mut index, &mut stores, 4), [1, 6]);
        assert_eq!(reach(&mut index, &mut stores, 3), [2, 3, 5, 6]);

        for entity in stores.entities.values_mut() {
            entity.clear_capture_manager();
            entity.parasite.set_eater_for_test(None);
        }
        assert_eq!(reach(&mut index, &mut stores, 3), [3, 5]);
        assert_eq!(reach(&mut index, &mut stores, 4), [1]);
    }

    fn read_entities(index: &mut ExpiryListeners) -> Stores {
        let mut stores = Stores::default();
        for id in 1..=5 {
            stores
                .entities
                .insert(GameEntity::test_default(id, "MTNK", "Americans", 10, 10));
        }
        assert!(reach(index, &mut stores, 20).is_empty());
        stores
    }

    #[test]
    fn a_name_each_kind_of_writer_stores_is_found_at_the_next_expiry() {
        let mut index = ExpiryListeners::default();
        let mut stores = read_entities(&mut index);

        retarget(&mut stores.entities, 1, 20);
        let entity = stores.entities.get_mut(2).unwrap();
        let note = entity.note_names();
        entity
            .navigation
            .publish_nav_com(Some(NavTargetRef::object(21)), note);
        stores
            .entities
            .get_mut(3)
            .unwrap()
            .set_archive_target(Some(TargetKind::Entity(22)));
        stores.entities.hold_parachute_animation(4, 23);
        stores.entities.share();
        let mut fork = stores.entities.fork();
        retarget(&mut fork, 5, 24);
        let writes = fork.take_fork_writes();
        drop(fork);
        stores.entities.unshare();
        stores.entities.commit_writes(writes);
        for (expired, namer) in [(20, 1), (21, 2), (22, 3), (23, 4), (24, 5)] {
            assert_eq!(reach(&mut index, &mut stores, expired), [namer]);
        }
    }

    #[test]
    fn a_cleared_name_is_not_found() {
        let mut index = ExpiryListeners::default();
        let mut stores = read_entities(&mut index);
        let entity = stores.entities.get_mut(1).unwrap();
        let note = entity.note_names();
        entity
            .navigation
            .publish_nav_com(Some(NavTargetRef::object(20)), note);
        assert!(reach(&mut index, &mut stores, 30).is_empty());

        stores.entities.get_mut(1).unwrap().navigation.stop_moving();
        assert!(reach(&mut index, &mut stores, 20).is_empty());
        assert_eq!(
            index
                .entities
                .named_by
                .range((20, 0)..=(20, u64::MAX))
                .count(),
            0
        );
    }

    #[test]
    fn an_entity_stored_again_is_read_whole() {
        let mut index = ExpiryListeners::default();
        let mut stores = read_entities(&mut index);
        retarget(&mut stores.entities, 1, 20);
        assert_eq!(reach(&mut index, &mut stores, 20), [1]);

        let copied = stores.entities.get(1).unwrap().attack_target;
        let mut moved = stores.entities.remove(3).unwrap();
        moved.attack_target = copied;
        stores.entities.insert(moved);
        assert_eq!(reach(&mut index, &mut stores, 20), [1, 3]);
    }

    #[test]
    fn a_spawn_manager_reaches_its_owner_by_its_targets_and_children() {
        let mut launcher = GameEntity::test_default(1, "V3", "Russians", 10, 10);
        let mut manager = SpawnManagerState::for_test(
            InternedId::from_index(0),
            vec![SpawnSlot::for_test(
                Some(5),
                SpawnSlotState::InFlight,
                CdTimer::default(),
                true,
            )],
        );
        manager.set_current_target_for_test(Some(TargetKind::Entity(6)));
        manager.set_queued_target_for_test(Some(TargetKind::Cell(3, 3)));
        launcher.install_spawn_manager(Box::new(manager));
        let mut entities = EntityStore::new();
        entities.insert(launcher);
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        let mut index = ExpiryListeners::default();

        assert_eq!(reach(&mut index, &mut stores, 1), [1]);
        assert_eq!(reach(&mut index, &mut stores, 5), [1]);
        assert_eq!(reach(&mut index, &mut stores, 6), [1]);
        assert!(reach(&mut index, &mut stores, 7).is_empty());

        let launcher = stores.entities.get_mut(1).unwrap();
        let note = launcher.note_names();
        launcher
            .spawn_manager_mut_for_test()
            .unwrap()
            .queue_target(Some(TargetKind::Entity(7)), note);
        assert_eq!(reach(&mut index, &mut stores, 7), [1]);
    }

    #[test]
    fn a_stored_spawn_manager_reaches_its_owner_without_an_entity_cache() {
        let mut launcher = GameEntity::test_default(1, "V3", "Russians", 10, 10);
        launcher.clear_spawn_manager();
        let manager = SpawnManagerState::for_test(
            InternedId::from_index(0),
            vec![SpawnSlot::for_test(
                Some(5),
                SpawnSlotState::InFlight,
                CdTimer::default(),
                true,
            )],
        );
        let mut entities = EntityStore::new();
        entities.insert(launcher);
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        stores.spawn_managers.insert_for_test(1, manager);
        let mut index = ExpiryListeners::default();

        assert_eq!(reach(&mut index, &mut stores, 5), [1]);
    }

    #[test]
    fn many_entities_naming_one_id_are_reread_on_the_worker_pool() {
        let mut entities = EntityStore::new();
        for id in 1..=600 {
            entities.insert(attacker(id, 1000 + id % 3));
        }
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        let mut index = ExpiryListeners::default();
        assert_eq!(reach(&mut index, &mut stores, 1000).len(), 200);

        for id in 1..=600 {
            if id % 2 == 0 {
                retarget(&mut stores.entities, id, 1000);
            }
            stores.entities.get_mut(id).unwrap();
        }
        for id in (5..=600).step_by(5) {
            stores.entities.remove(id);
        }
        for expired in [1000, 1001, 1002, 5] {
            reach(&mut index, &mut stores, expired);
        }

        for id in 1..=400 {
            if stores.entities.contains(id) {
                retarget(&mut stores.entities, id, 1001);
            }
        }
        for expired in [1000, 1001, 1002] {
            reach(&mut index, &mut stores, expired);
        }

        for (id, target) in (1..=250)
            .rev()
            .map(|id| (id, 1002))
            .chain((1..=120).map(|id| (id, 1000 + id % 3)))
        {
            if stores.entities.contains(id) {
                retarget(&mut stores.entities, id, target);
            }
        }
        for expired in [1000, 1001, 1002] {
            reach(&mut index, &mut stores, expired);
        }
    }

    #[test]
    fn the_index_reaches_the_anims_systems_bullets_and_waves_naming_an_id() {
        let mut stores = Stores::default();
        stores
            .entities
            .insert(GameEntity::test_default(3, "HTNK", "Russians", 14, 14));

        stores.anims.insert(anim(10));
        stores.anims.set_owner_entity_for_test(10, Some(3));
        stores.anims.insert(anim(11));
        let mut system =
            ParticleSystem::test_fixture(20, ParticleSystemTypeId(0), glam::IVec3::ZERO);
        system.set_target_ref_for_test(Some(crate::sim::combat::TargetKind::Entity(3)));
        system.set_owner_entity_for_test(Some(4));
        stores.particle_systems.insert(system);
        bullet(&mut stores, 30, 4, ProjectileTarget::Entity(3));
        bullet(
            &mut stores,
            31,
            RAD_NO_ATTACKER,
            ProjectileTarget::Cell { rx: 1, ry: 1 },
        );
        let origin = ProjectileCoord::new(0, 0, 0);
        let mut wave = Wave::new(0, origin, origin);
        wave.set_owner_id_for_test(Some(3));
        wave.set_target_ref_for_test(Some(TargetKind::Entity(4)));
        stores.waves.spawn(40, wave);
        let mut index = ExpiryListeners::default();

        assert_eq!(reach(&mut index, &mut stores, 3), [3, 10, 20, 30, 40]);
        assert_eq!(reach(&mut index, &mut stores, 4), [20, 30, 40]);

        assert_eq!(reach(&mut index, &mut stores, RAD_NO_ATTACKER), [0u64; 0]);

        stores.anims.set_owner_entity_for_test(11, Some(4));
        stores
            .projectiles
            .get_mut(30)
            .unwrap()
            .set_target_for_test(ProjectileTarget::Entity(5));
        assert!(stores.particle_systems.pointer_expired(20, 3));
        stores.waves.remove(40);
        assert_eq!(reach(&mut index, &mut stores, 3), [3, 10]);
        assert_eq!(reach(&mut index, &mut stores, 4), [11, 20, 30]);
        assert_eq!(reach(&mut index, &mut stores, 5), [30]);

        stores.anims = stores.anims.clone();
        stores.anims.remove(10);
        for (_, bullet) in stores.projectiles.iter_mut() {
            bullet.set_source_id_for_test(6);
        }
        assert_eq!(reach(&mut index, &mut stores, 3), [3]);
        assert_eq!(reach(&mut index, &mut stores, 6), [30, 31]);
    }

    #[test]
    fn a_reread_changes_only_the_names_that_came_and_left() {
        let mut index = StoreIndex::default();
        let holds = |names: &[u64], every| {
            Some(Holds {
                names: names.to_vec(),
                every,
            })
        };
        let pairs = |index: &StoreIndex| index.named_by.iter().copied().collect::<Vec<_>>();
        index.replace(5, holds(&[10, 20, 30], false));
        index.replace(6, holds(&[20], true));
        assert_eq!(pairs(&index), [(10, 5), (20, 5), (20, 6), (30, 5)]);

        index.replace(5, holds(&[15, 20, 40], true));
        assert_eq!(pairs(&index), [(15, 5), (20, 5), (20, 6), (40, 5)]);
        assert_eq!(index.reaching(20).collect::<Vec<_>>(), [5, 6, 5, 6]);

        index.replace(6, holds(&[20], false));
        assert_eq!(index.every.iter().copied().collect::<Vec<_>>(), [5]);
        index.replace(5, None);
        assert_eq!(pairs(&index), [(20, 6)]);
        assert!(index.every.is_empty() && !index.holds.contains_key(&5));
    }

    #[test]
    fn a_local_anim_is_not_a_pointer_expiry_listener() {
        let mut stores = Stores::default();
        stores
            .entities
            .insert(GameEntity::test_default(3, "HTNK", "Russians", 14, 14));

        stores.anims.insert(anim(10));
        stores.anims.insert(anim(11));
        let mut index = ExpiryListeners::default();
        assert_eq!(reach(&mut index, &mut stores, 3), [3]);

        let local = stores.anims.allocate_local_id();
        stores.anims.insert(presentation_anim(local));
        stores.anims.set_owner_entity_for_test(local, Some(3));
        let _ = stores
            .anims
            .get_mut(local)
            .expect("the local anim is stored");
        assert_eq!(reach(&mut index, &mut stores, 3), [3]);
    }

    #[test]
    fn awaited_anim_names_share_the_existing_bullet_index_and_rebuilds() {
        let mut stores = Stores::default();

        bullet(&mut stores, 30, RAD_NO_ATTACKER, ProjectileTarget::None);
        bullet(&mut stores, 31, 7, ProjectileTarget::Entity(7));
        stores.projectiles.await_anim(30, Some(7));
        stores.projectiles.await_anim(31, Some(7));
        let mut index = ExpiryListeners::default();
        assert_eq!(reach(&mut index, &mut stores, 7), [30, 31]);
        assert_eq!(
            index.projectiles_reached_by(&mut stores.projectiles, 7),
            [30, 31]
        );
        assert!(
            index
                .projectiles_reached_by(&mut stores.projectiles, 8)
                .is_empty()
        );

        stores.projectiles.await_anim(30, Some(8));
        assert_eq!(reach(&mut index, &mut stores, 7), [31]);
        assert_eq!(reach(&mut index, &mut stores, 8), [30]);
        assert_eq!(
            stores
                .projectiles
                .pointer_expired(30, 8, ProjectileTarget::None, false),
            Some((true, false))
        );
        assert!(reach(&mut index, &mut stores, 8).is_empty());
        assert_eq!(
            stores
                .projectiles
                .pointer_expired(31, 7, ProjectileTarget::None, false),
            Some((true, false))
        );
        assert!(reach(&mut index, &mut stores, 7).is_empty());
        stores.projectiles.await_anim(30, Some(9));
        assert_eq!(reach(&mut index, &mut stores, 9), [30]);
        stores.projectiles.remove(30);
        assert!(reach(&mut index, &mut stores, 9).is_empty());
        stores.projectiles.await_anim(31, Some(10));
        let restored: ProjectileStore = crate::util::save_codec::deserialize(
            &crate::util::save_codec::serialize(&stores.projectiles).unwrap(),
        )
        .unwrap();
        stores.projectiles.await_anim(31, None);
        assert!(reach(&mut index, &mut stores, 10).is_empty());
        stores.projectiles = restored;
        assert_eq!(reach(&mut index, &mut stores, 10), [31]);
        let cloned = stores.projectiles.clone();
        stores.projectiles.await_anim(31, None);
        assert!(reach(&mut index, &mut stores, 10).is_empty());
        stores.projectiles = cloned;
        assert_eq!(reach(&mut index, &mut stores, 10), [31]);
    }
}
