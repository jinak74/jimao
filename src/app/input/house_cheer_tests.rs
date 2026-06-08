use super::{MatchInputState, PreparedSavedLocalView};
use crate::app::input::commands::queue_house_cheer_in_sim;
use crate::app::input::hotkeys::{HotkeyBindings, HotkeyCommand, HotkeyResolution};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::command::{Command, CommandEnvelope, CommandRecord};
use crate::sim::command_queue::LocalCommandStage;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::util::save_codec;
use serde_json::{Value, json};
use winit::keyboard::{Key, KeyLocation, ModifiersState};

fn fixture(house_index: usize) -> (Simulation, InternedId) {
    let mut sim = Simulation::new();
    for index in 0..=house_index {
        let owner = sim.intern(&format!("CheerFixture{index}"));
        sim.houses_mut_for_test().register(HouseState::new(
            owner,
            0,
            None,
            index == house_index,
            0,
            10,
        ));
    }
    let owner = sim.houses().order()[house_index];
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));

    sim.session_mut_for_test().set_tick_for_test(10_000);
    (sim, owner)
}

fn rules_with_rate(rate: i64) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nMaximumCheerRate={rate}\n"
    )))
    .unwrap()
}

fn event_header(event: &CommandEnvelope) -> Value {
    let Command::SynchronizedRecord { record } = &event.payload else {
        panic!("the OutList holds only native records here");
    };
    json!({
        "opcode": record.opcode(),
        "house_index": record.house_id(),
        "frame": record.frame_stamp(),
    })
}
