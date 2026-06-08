use super::LocomotorShotTarget;
use crate::rules::{ini_parser::IniFile, locomotor_type::LocomotorKind, ruleset::RuleSet};
use crate::sim::components::NavTargetRef;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};
use serde_json::{Value, json};

fn selected_rules(data: &Value) -> RuleSet {
    let mut ini = IniFile::from_str(
        "[VehicleTypes]\n0=TELE\n1=MTNK\n[AircraftTypes]\n0=ORCA\n1=BEAG\n\
         [InfantryTypes]\n0=E1\n[Warheads]\n0=LocomotorBeam\n\
         [BuildingTypes]\n0=PreparedReloadPad\n[PreparedReloadPad]\n\
         Strength=1000\nUnitReload=yes\nFoundation=1x1\n[Clear]\nBuildable=yes\n",
    );
    for layer in data["inputs"]["layers"].as_array().unwrap() {
        let Some(sections) = layer["sections"].as_object() else {
            continue;
        };
        let mut text = String::new();
        for (section, values) in sections {
            text.push_str(&format!("[{section}]\n"));
            for (key, value) in values.as_object().unwrap() {
                text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
            }
        }
        ini.merge(&IniFile::from_str(&text));
    }
    let rules = RuleSet::from_ini(&ini).unwrap();
    for (name, native) in data["inputs"]["types"].as_object().unwrap() {
        let object = rules.object(name).unwrap();
        assert_eq!(
            object.strength, native["strength"],
            "{name}: reader strength"
        );
        assert_eq!(object.size, native["size"], "{name}: reader Size");
        if let Some(landable) = native["landable"].as_bool() {
            assert_eq!(object.landable, landable, "{name}: reader Landable");
            assert_eq!(
                object.airport_bound, native["airport_bound"],
                "{name}: reader AirportBound"
            );
        }
    }
    rules
}

struct Scene {
    sim: Simulation,
    firer: u64,
    victim: u64,
    pad: Option<u64>,
}

fn kind_name(kind: LocomotorKind) -> &'static str {
    match kind {
        LocomotorKind::Fly => "fly",
        LocomotorKind::Drive => "drive",
        LocomotorKind::Walk => "walk",
        LocomotorKind::Jumpjet => "jumpjet",
        _ => panic!("unexpected fixture locomotor {kind:?}"),
    }
}

impl Scene {
    fn new(data: &Value, row: &Value, rules: &RuleSet) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
        intern_rule_type_ids(&mut sim.interner, rules);
        let mut spawn = |name, at: &Value| {
            let x = at[0].as_i64().unwrap() as i32;
            let y = at[1].as_i64().unwrap() as i32;
            let id = sim
                .spawn_object_at_height(
                    name,
                    "Americans",
                    (x / 256) as u16,
                    (y / 256) as u16,
                    0,
                    0,
                    rules,
                )
                .unwrap();
            sim.remove_entity_occupancy(id);
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(x % 256));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(y % 256));
            entity
                .position
                .set_exact_z_leptons_for_test(Some(at[2].as_i64().unwrap() as i32));
            entity.locomotor = Some(LocomotorState::from_object_type(
                rules.object(name).unwrap(),
                0,
            ));

            id
        };
        let firer = spawn("TELE", &data["inputs"]["firer_position"]);
        let victim = spawn(
            row["input"]["type"].as_str().unwrap(),
            &row["before"]["position"],
        );
        let pad = row["input"]["docked"].as_bool().unwrap_or(false).then(|| {
            let id = sim
                .spawn_object("PreparedReloadPad", "Americans", 10, 10, 0, rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(victim)
                .unwrap()
                .seldom
                .radio_contacts
                .set_slot(0, id);
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .seldom
                .radio_contacts
                .set_slot(0, victim);
            id
        });
        sim.resolve_type_handles(rules);

        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 16,
            off_fc: 0,
            off_100: 0,
            off_104: 32,
            off_108: 32,
        }));
        sim.set_playfield_size_height_for_test(Some(16));
        *sim.scenario_rng = crate::sim::rng::SimRng::new(data["inputs"]["seed"].as_u64().unwrap());
        Self {
            sim,
            firer,
            victim,
            pad,
        }
    }

    fn object_ref(&self, id: Option<u64>) -> Value {
        id.map_or(Value::Null, |id| {
            json!({"object": if id == self.firer { "firer" }
                else if id == self.victim { "victim" }
                else if Some(id) == self.pad { "pad" }
                else { panic!("unknown fixture object {id}") }})
        })
    }

    fn assert_state(&self, expected: &Value, context: &str) {
        let plane = self.sim.substrate.entities.get(self.victim).unwrap();
        let loco = plane.locomotor.as_ref().unwrap();
        let coord = crate::sim::movement::ground_pose::position_world_coord(&plane.position);
        let nav = match plane.navigation.nav_com() {
            Some(NavTargetRef::Object { id }) => self.object_ref(Some(id)),
            Some(NavTargetRef::Cell { rx, ry }) => json!({"cell": [rx, ry]}),
            None => Value::Null,
        };
        let actual = json!({
            "position": [coord.x, coord.y, coord.z], "health": plane.health.current(),
            "nav": nav, "source": self.object_ref(plane.lift.source()),
            "target": self.object_ref(self.sim.substrate.entities.get(self.firer).unwrap().lift.target()),
            "lifted": plane.lift.swap_active(), "released": plane.lift.may_end(),
            "crashing": plane.crash.is_crashing(), "manipulated": plane.seldom.drop_credit.being_manipulated(),
            "credit": self.object_ref(plane.seldom.drop_credit.manipulated_by()),
            "active_kind": kind_name(loco.active_kind()),
            "contact": self.object_ref(plane.seldom.radio_contacts.slot(0)),
            "pad_contact": self.object_ref(self.pad.and_then(|id| self.sim.substrate.entities.get(id).unwrap().seldom.radio_contacts.slot(0))),
            "mission": plane.mission.current().raw(), "queued": plane.mission.queued().raw(),
        });
        for (key, value) in actual.as_object().unwrap() {
            assert_eq!(value, &expected[key], "{context}: {key}");
        }
        if let Some(jumpjet) = loco.jumpjet_runtime() {
            let destination = jumpjet.destination();
            assert_eq!(
                json!({
                    "destination": [destination.x, destination.y, destination.z],
                    "moving": jumpjet.moving(), "phase": jumpjet.phase(),
                    "suspended_kind": loco.piggyback().as_ref().map(|old| kind_name(old.active_kind())),
                }),
                expected["jumpjet"],
                "{context}: installed Jumpjet"
            );
        } else {

            assert!(loco.piggyback().is_none(), "{context}: restored original");
        }
    }
}
