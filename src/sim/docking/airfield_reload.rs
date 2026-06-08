use crate::rules::ruleset::RuleSet;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) trait ReloadHost {

    fn capacity(&mut self) -> usize;

    fn contact(&mut self, slot: usize) -> Option<u64>;

    fn roger(&mut self, contact: u64, message: RadioMessage) -> bool;

    fn full_strength(&mut self, contact: u64) -> bool;

    fn mission(&mut self, contact: u64) -> MissionId;

    fn queue_sleep(&mut self, contact: u64);

    fn release(&mut self, contact: u64);

    fn queue_guard(&mut self);
}

pub(crate) fn reload_visit(reload_rate: f64, host: &mut impl ReloadHost) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
    let enter = MissionId::from_known(MissionType::Enter);
    let sleep = MissionId::from_known(MissionType::Sleep);
    let mut serviced = false;
    let mut slot = 0;
    while slot < host.capacity() {
        if let Some(contact) = host.contact(slot) {
            let release = if host.roger(contact, RadioMessage::QueryReloaded)
                && host.full_strength(contact)
            {
                true
            } else if host.mission(contact) == enter
                || !host.roger(contact, RadioMessage::NeedToMove)
            {
                false
            } else {
                serviced = true;
                if host.mission(contact) != sleep {
                    host.queue_sleep(contact);
                    false
                } else {
                    !host.roger(contact, RadioMessage::Reload)
                        && !host.roger(contact, RadioMessage::RepairTick)
                }
            };
            if release {
                host.release(contact);
            }
        }
        slot += 1;
    }
    if serviced {
        let minutes = X87::load_f64(NativeF64Bits::from_bits(reload_rate.to_bits()));
        return X87::ftol_i32_low_masked(X87::mul(minutes, X87::load_i32(900)));
    }
    host.queue_guard();
    3
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct DockReloadTimers {
    frames: Vec<i32>,
}

impl DockReloadTimers {
    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    fn get(&self, slot: usize) -> i32 {
        self.frames.get(slot).copied().unwrap_or(0)
    }

    fn set(&mut self, slot: usize, frame: i32) {
        if self.frames.len() <= slot {
            self.frames.resize(slot + 1, 0);
        }
        self.frames[slot] = frame;
    }
}

pub(crate) trait AresReloadHost: ReloadHost {

    fn frame(&mut self) -> i32;

    fn reload_rate(&mut self, contact: u64) -> f64;

    fn timers(&mut self) -> &mut DockReloadTimers;
}

pub(crate) fn ares_reload_visit(host: &mut impl AresReloadHost) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
    let enter = MissionId::from_known(MissionType::Enter);
    let sleep = MissionId::from_known(MissionType::Sleep);
    let mut serviced = false;
    let mut slot = 0;
    while slot < host.capacity() {
        if let Some(contact) = host.contact(slot) {
            let mut release =
                host.roger(contact, RadioMessage::QueryReloaded) && host.full_strength(contact);
            if !release {
                let mission = host.mission(contact);
                if mission == enter || !host.roger(contact, RadioMessage::NeedToMove) {
                    slot += 1;
                    continue;
                }
                serviced = true;
                if mission != sleep {
                    host.timers().set(slot, 0);
                    host.queue_sleep(contact);
                    slot += 1;
                    continue;
                }
                let now = host.frame();
                let due = host.timers().get(slot);
                if due > now {
                    slot += 1;
                    continue;
                }
                let minutes = X87::load_f64(NativeF64Bits::from_bits(
                    host.reload_rate(contact).to_bits(),
                ));
                let frames = X87::ftol_i32_low_masked(X87::mul(minutes, X87::load_i32(900)));
                host.timers().set(slot, now.wrapping_add(frames));
                if due != now {
                    slot += 1;
                    continue;
                }
                release = !host.roger(contact, RadioMessage::Reload)
                    && !host.roger(contact, RadioMessage::RepairTick);
            }
            if release {
                host.release(contact);
                host.timers().set(slot, -1);
            }
        }
        slot += 1;
    }
    if serviced {
        return 1;
    }
    host.queue_guard();
    3
}

pub(crate) fn mission_reload(
    sim: &mut Simulation,
    rules: &RuleSet,
    dock: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let mut host = WorldReload {
        sim,
        rules,
        dock,
        effects: effects.reborrow(),
        detached_timers: DockReloadTimers::default(),
    };
    if rules.ares_form() {
        ares_reload_visit(&mut host)
    } else {
        reload_visit(rules.general.reload_rate, &mut host)
    }
}

struct WorldReload<'a> {
    sim: &'a mut Simulation,
    rules: &'a RuleSet,
    dock: u64,
    effects: FrameEffects<'a>,

    detached_timers: DockReloadTimers,
}

impl AresReloadHost for WorldReload<'_> {
    fn frame(&mut self) -> i32 {
        self.sim.session.binary_frame() as i32
    }

    fn reload_rate(&mut self, contact: u64) -> f64 {
        let general = self.rules.general.reload_rate;
        self.sim
            .substrate
            .entities
            .get(contact)
            .and_then(|entity| self.sim.object_type(entity.type_ref(), self.rules))
            .map_or(general, |object| {
                object.techno_combat().ammo().reload_rate(general)
            })
    }

    fn timers(&mut self) -> &mut DockReloadTimers {
        match self.sim.substrate.entities.get_mut(self.dock) {
            Some(building) => &mut building.seldom.ares.ares_dock_reload_timers,
            None => &mut self.detached_timers,
        }
    }
}

impl ReloadHost for WorldReload<'_> {
    fn capacity(&mut self) -> usize {
        self.sim
            .substrate
            .entities
            .get(self.dock)
            .map_or(0, |building| building.seldom.radio_contacts.capacity())
    }

    fn contact(&mut self, slot: usize) -> Option<u64> {
        self.sim
            .substrate
            .entities
            .get(self.dock)
            .and_then(|building| building.seldom.radio_contacts.slot(slot))
    }

    fn roger(&mut self, contact: u64, message: RadioMessage) -> bool {
        radio::transmit(
            self.sim,
            self.dock,
            contact,
            message,
            RadioPayload::default(),
            self.rules,
            &mut self.effects,
        ) == RadioResponse::Roger
    }

    fn full_strength(&mut self, contact: u64) -> bool {
        self.sim
            .substrate
            .entities
            .get(contact)
            .is_some_and(|entity| {
                self.sim
                    .object_type(entity.type_ref(), self.rules)
                    .is_some_and(|object| entity.health.current() == object.strength)
            })
    }

    fn mission(&mut self, contact: u64) -> MissionId {
        self.sim
            .substrate
            .entities
            .get(contact)
            .map_or(MissionId::NONE, |entity| entity.mission.effective())
    }

    fn queue_sleep(&mut self, contact: u64) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(contact) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                MissionId::from_known(MissionType::Sleep),
            );
        }
    }

    fn release(&mut self, contact: u64) {
        crate::sim::world::enter_idle_mode(
            self.sim,
            contact,
            self.rules,
            Some(self.rules.overlay_registry()),
            &mut self.effects,
        );
        let now = self.sim.session.binary_frame();
        let _ = self.sim.substrate.mission_assign_exact(
            contact,
            MissionId::from_known(MissionType::Guard),
            now,
        );
    }

    fn queue_guard(&mut self) {
        if let Some(building) = self.sim.substrate.entities.get_mut(self.dock) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                building,
                MissionId::from_known(MissionType::Guard),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "airfield_reload_tests.rs"]
mod tests;
