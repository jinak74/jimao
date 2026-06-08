use super::CarrierLink;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::passenger::remove_gunner;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation,
    UninitContext,
};
use crate::util::lepton;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureRoute {
    Vehicle,
    LandedAircraft,
    Paradrop,

    Absorber,

    Hospital,

    Carryall,

    DeathEscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureFailure {
    NoCargo,
    MissingPassenger,
    NotReady,
    Placement,
    GroundReveal(RevealOutcome),
    ParachuteAttach,
    ParachuteReveal(RevealOutcome),
}

pub fn depart_cargo_head(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    route: DepartureRoute,
    attempt: impl FnOnce(&mut Simulation, u64, &mut FrameEffects<'_>) -> Result<(), DepartureFailure>,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    let transport = sim
        .substrate
        .entities
        .get_mut(transport_id)
        .ok_or(DepartureFailure::NoCargo)?;
    let cargo = transport
        .passenger_role_mut()
        .cargo_mut()
        .ok_or(DepartureFailure::NoCargo)?;
    let removed = cargo.unload_first();

    let emptied = matches!(
        route,
        DepartureRoute::Vehicle | DepartureRoute::LandedAircraft | DepartureRoute::DeathEscape
    ) && cargo.is_empty();
    if emptied {

        remove_gunner(
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &mut sim.power_states,
            rules,
            transport_id,
            removed.map(|(id, _)| id),
        );
    }
    let (passenger_id, passenger_size) = removed.ok_or(DepartureFailure::NoCargo)?;
    if route == DepartureRoute::Hospital
        && let Some(passenger) = sim.substrate.entities.get_mut(passenger_id)
    {
        passenger.passenger_role_mut().clear_carrier_relation();
    }

    let prior = sim
        .substrate
        .entities
        .get(passenger_id)
        .and_then(|passenger| passenger.passenger_role().carrier_link());
    let link = CarrierLink {
        transport_id,
        open_topped: prior.is_some_and(|link| link.open_topped),
    };
    let result = attempt(sim, passenger_id, effects);

    if let Err(failure) = result.as_ref()
        && route != DepartureRoute::Hospital
    {
        restore_departure(
            sim,
            rules,
            link,
            passenger_id,
            passenger_size,
            route,
            *failure,
            effects,
        );
    }
    result
}

fn restore_departure(
    sim: &mut Simulation,
    rules: &RuleSet,
    link: CarrierLink,
    passenger_id: u64,
    passenger_size: f64,
    route: DepartureRoute,
    failure: DepartureFailure,
    effects: &mut FrameEffects<'_>,
) {
    let reveal_outcome = match failure {
        DepartureFailure::GroundReveal(outcome) | DepartureFailure::ParachuteReveal(outcome) => {
            Some(outcome)
        }
        _ => None,
    };
    if reveal_outcome == Some(RevealOutcome::AlreadyRevealed) {

        let _ = sim.techno_limbo_with_context(
            passenger_id,
            UninitContext::new(rules).with_effects(effects),
        );
    }
    match route {
        DepartureRoute::Paradrop => match failure {
            DepartureFailure::MissingPassenger => {
                sim.substrate.clear_radio_contacts_for(passenger_id)
            }
            DepartureFailure::NotReady | DepartureFailure::Placement => {}
            DepartureFailure::ParachuteAttach | DepartureFailure::ParachuteReveal(_) => {
                sim.substrate.clear_radio_contacts_for(passenger_id);
                if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
                    if matches!(failure, DepartureFailure::ParachuteReveal(_)) {
                        passenger.finish_fall();
                    }
                    passenger.passenger_role_mut().set_carrier_link(link);
                }
            }
            DepartureFailure::NoCargo | DepartureFailure::GroundReveal(_) => {
                unreachable!("invalid paradrop departure phase")
            }
        },
        DepartureRoute::DeathEscape | DepartureRoute::Hospital => {
            unreachable!("this departure route never reattaches its passenger")
        }
        DepartureRoute::Vehicle
        | DepartureRoute::LandedAircraft
        | DepartureRoute::Absorber
        | DepartureRoute::Carryall => {
            assert!(
                matches!(
                    failure,
                    DepartureFailure::MissingPassenger
                        | DepartureFailure::Placement
                        | DepartureFailure::GroundReveal(_)
                ),
                "invalid ground departure phase"
            );
            if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
                passenger.passenger_role_mut().set_carrier_link(link);
            }
        }
    }
    let transport_id = link.transport_id;
    let _ = sim.add_cargo_passenger_chain(
        transport_id,
        &[(passenger_id, passenger_size)],
        UninitContext::new(rules).with_effects(effects),
    );
    if route == DepartureRoute::Absorber {

        Simulation::techno_clear_discovery_on_conceal(
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            passenger_id,
        );
    }

    if route == DepartureRoute::Vehicle
        || (route == DepartureRoute::LandedAircraft
            && !matches!(failure, DepartureFailure::GroundReveal(_)))
    {
        super::receive_gunner(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.substrate,
            &sim.houses,
            rules,
            transport_id,
            passenger_id,
        );
    }
}

pub fn exit_cell_position(
    entities: &EntityStore,
    passenger_id: u64,
    rx: u16,
    ry: u16,
    z: u8,
) -> RevealPosition {
    let sub_cell = entities
        .get(passenger_id)
        .and_then(|passenger| passenger.sub_cell());
    let (sub_x, sub_y) = lepton::subcell_lepton_offset(sub_cell);
    RevealPosition::new(rx, ry, z, None, sub_x, sub_y)
}

#[cfg(any(test, feature = "test-support"))]
pub fn depart_cargo_head_at_for_test(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    route: DepartureRoute,
    rx: u16,
    ry: u16,
    z: u8,
) -> Result<(), DepartureFailure> {
    depart_cargo_head(
        sim,
        rules,
        transport_id,
        route,
        |sim, passenger, _| {
            let position = exit_cell_position(&sim.substrate.entities, passenger, rx, ry, z);
            reveal_unloaded_passenger(
                sim,
                rules,
                transport_id,
                passenger,
                position,
                PlacementEvidence::MarkSucceeded,
                None,
                &mut FrameEffects::default(),
            )
        },
        &mut FrameEffects::default(),
    )
}

pub fn reveal_unloaded_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    passenger_id: u64,
    position: RevealPosition,
    placement: PlacementEvidence,
    unlimbo_facing: Option<u8>,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
        debug_assert_eq!(
            passenger.passenger_role().inside_transport_id(),
            Some(transport_id)
        );
        passenger.passenger_role_mut().clear_carrier_relation();
    }
    let outcome = sim.try_reveal_entity_with_context(
        passenger_id,
        RevealRequest {
            position,
            placement,
            logic_eligible: true,
        },
        UninitContext::new(rules)
            .with_effects(effects)
            .with_unlimbo_facing(unlimbo_facing),
    );
    match outcome {
        RevealOutcome::Revealed { .. } => Ok(()),
        other => Err(DepartureFailure::GroundReveal(other)),
    }
}
