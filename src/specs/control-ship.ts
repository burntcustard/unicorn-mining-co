export const flight = {
  lowFuelThreshold: 0.05,
  lowFuelSpeed: 0.5,
  lowFuelUsage: 0.25,
  fuelPrice: 0.2,
  thrustScale: (220 * 4175) / 9,
  massPerPhysicsUnit: 4175 / 9,
  steeringEase: 0.5,
  spinDivisor: 16,
  // Seconds between departures from the same station, across all its bays.
  stationLaunchInterval: 2.5,
  launchDuration: 3,
  launchHalfThreshold: 0.05,
  launchHalfEnd: 2,
  launchThrottle: 0.5,
  speedPerThrust: 17,
  uncrewedMaxSpeed: 180,
  angularInertiaScale: 1.5,
} as const;
