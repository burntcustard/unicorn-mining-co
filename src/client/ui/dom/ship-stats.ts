import { flight } from '../../../specs/control-ship';
import { simulationStep } from '../../../specs/simulation';
import type { Ship } from '../../objects/ship';
import type { Module } from '../../objects/modules/module';

export const shipStats = (ship: Ship, candidate?: Module | typeof Module) => {
  const mass = ship.mass + (candidate?.mass || 0);
  const working =
    candidate && (candidate.health || candidate.healthActivated) >= 1
      ? candidate
      : undefined;
  const thruster = working?.forwardThrust ? working : undefined;
  let powerCapacity = working?.powerCapacity ?? 0;
  let thrusterPower = ship.thrusterPower;

  if (candidate) {
    let generation = working?.powerGenerated ?? 0;
    let systems = thruster ? 0 : (working?.power ?? 0);
    let thrusters = thruster?.powerActivated ?? 0;

    for (const { module, value } of ship.powerEntries) {
      powerCapacity += module.powerCapacity ?? 0;
      generation += module.powerGenerated ?? 0;

      if (module.forwardThrust) {
        thrusters += value;
      } else {
        systems += value;
      }
    }

    const stored = Math.max(0, Math.min(powerCapacity, ship.storedPower));
    const available = generation + stored / simulationStep;

    thrusterPower =
      thrusters > 0
        ? Math.max(0, Math.min(1, (available - systems) / thrusters))
        : 1;
  } else {
    powerCapacity = ship.powerCapacity;
  }

  const mountCount = ship.thrusterMountCount;
  const scale = mountCount
    ? (ship.launchThrottle ** 2 * ship.fuelThrottle * thrusterPower) /
      mountCount
    : 0;
  const forward =
    (ship.rawForwardThrust + (thruster?.forwardThrust ?? 0)) * scale;
  const rotational =
    (ship.rawRotationalThrust + (thruster?.rotationalThrust ?? 0)) * scale;

  return {
    mass,
    powerCapacity,
    acceleration: ship.cockpit ? (flight.thrustScale * forward) / mass : 0,
    maxSpeed:
      (ship.cockpit && flight.speedPerThrust * forward) ||
      flight.uncrewedMaxSpeed,
    turnRate: ship.cockpit
      ? (ship.turnRate *
          rotational *
          ship.angularThrust *
          ship.launchThrottle ** 2 *
          180) /
        (mass * flight.spinDivisor * Math.PI)
      : 0,
  };
};
