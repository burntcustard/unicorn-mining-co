// Distances are in meters. Timers are in simulation seconds.
export const minerSpec = {
  enabled: true,
  name: 'miner',
  ship: 'mustang',
  operatingRadius: 10_000,
  threatRadius: 1_000,
  checkInterval: 5,
  launchIntervalMin: 240,
  launchIntervalMax: 360,
  // Set an item definition ID such as diamond to specialize the miner.
  itemFilter: null as string | null,
} as const;
