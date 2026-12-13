import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  collectionProgress,
  readNPCReport,
  retryEarlyCollection,
  summarizeNPCCollection,
  validateNPCActivity,
} from '../../benchmarking/npc/report.ts';
import {
  npcObservations,
  npcTripEvent,
} from '../../benchmarking/npc/observations.ts';

const launch = { at: 1000, kind: 'launch', itemId: 0 };
const events = [
  launch,
  { at: 2000, kind: 'pickup', itemId: 1 },
  { at: 3000, kind: 'external-pickup', itemId: 2 },
  { at: 4000, kind: 'pickup', itemId: 1 },
];

assert.deepEqual(collectionProgress({ items: 2, events }), {
  items: 2,
  pickedUp: 1,
  complete: false,
  pickupSeconds: [1],
  t50Seconds: 1,
  t90Seconds: null,
  completionSeconds: null,
});

assert.deepEqual(
  collectionProgress({
    items: 2,
    events: [...events, { at: 5500, kind: 'pickup', itemId: 2 }],
  }),
  {
    items: 2,
    pickedUp: 2,
    complete: true,
    pickupSeconds: [1, 4.5],
    t50Seconds: 1,
    t90Seconds: 4.5,
    completionSeconds: 4.5,
  },
);

assert.equal(collectionProgress({ items: 0, events: [] }).complete, true);

assert.equal(
  collectionProgress({
    items: 1,
    events: [{ at: 2000, kind: 'pickup', itemId: 1 }],
  }).completionSeconds,
  null,
);

// Retain slow or stuck workers for inspection while rejecting invalid fixtures.
for (const scenario of [
  'collection-courser',
  'collection-finch',
  'collector-crowded',
]) {
  assert.doesNotThrow(() =>
    validateNPCActivity({
      scenario,
      maximumActive: 1,
      events: [{ kind: 'launch' }],
      captureEvents: [],
    }),
  );

  assert.throws(() =>
    validateNPCActivity({
      scenario,
      maximumActive: 0,
      events: [],
      captureEvents: [],
    }),
  );
}

assert.throws(() =>
  validateNPCActivity({
    scenario: 'collector-idle',
    maximumActive: 1,
    events: [],
    captureEvents: [],
  }),
);

const outcome = (times: number[], fullTripSeconds?: number) => ({
  fullTripSeconds,
  collection: collectionProgress({
    items: 2,
    events: [
      launch,
      ...times.map((seconds, index) => ({
        at: launch.at + seconds * 1000,
        kind: 'pickup',
        itemId: index + 1,
      })),
    ],
  }),
});

const summaries = summarizeNPCCollection({
  scenarios: ['collection-courser', 'collection-finch', 'collector-empty'],
  repetitions: 10,
  results: [
    {
      scenario: 'collection-courser',
      endedBecause: 'docked',
      authoritativeCollection: outcome([2, 4], 10),
    },
    {
      scenario: 'collection-courser',
      endedBecause: 'docked',
      authoritativeCollection: outcome([3, 8], 20),
    },
    { scenario: 'collection-courser', authoritativeCollection: outcome([5]) },
    { scenario: 'collection-courser', authoritativeCollection: null },
    { scenario: 'collector-empty' },
  ],
});

assert.deepEqual(summaries, [
  {
    scenario: 'collection-courser',
    requestedRuns: 10,
    runs: 4,
    completedRuns: 2,
    completionRate: 0.5,
    meanCollectedFraction: 0.625,
    completionSeconds: { samples: 2, mean: 6, median: 6, min: 4, max: 8 },
    fullTripSeconds: { samples: 2, mean: 15, median: 15, min: 10, max: 20 },
    t50Seconds: { samples: 3, mean: 10 / 3, median: 3, min: 2, max: 5 },
    t90Seconds: { samples: 2, mean: 6, median: 6, min: 4, max: 8 },
  },
  {
    scenario: 'collection-finch',
    requestedRuns: 10,
    runs: 0,
    completedRuns: 0,
    completionRate: null,
    meanCollectedFraction: null,
    completionSeconds: {
      samples: 0,
      mean: null,
      median: null,
      min: null,
      max: null,
    },
    fullTripSeconds: {
      samples: 0,
      mean: null,
      median: null,
      min: null,
      max: null,
    },
    t50Seconds: { samples: 0, mean: null, median: null, min: null, max: null },
    t90Seconds: { samples: 0, mean: null, median: null, min: null, max: null },
  },
]);

const incomplete = summarizeNPCCollection({
  scenarios: ['collection-finch'],
  repetitions: 2,
  results: [
    { scenario: 'collection-finch', authoritativeCollection: outcome([1]) },
    { scenario: 'collection-finch' },
  ],
})[0];

assert.equal(incomplete.runs, 2);
assert.equal(incomplete.completionRate, 0);
assert.equal(incomplete.meanCollectedFraction, 0.25);
assert.equal(incomplete.completionSeconds.samples, 0);
assert.equal(incomplete.completionSeconds.mean, null);
assert.equal(incomplete.fullTripSeconds.samples, 0);
assert.equal(incomplete.fullTripSeconds.mean, null);

const trips = summarizeNPCCollection({
  scenarios: ['collection-finch'],
  repetitions: 4,
  results: [
    {
      scenario: 'collection-finch',
      endedBecause: 'docked',
      authoritativeCollection: outcome([2, 5], 12),
    },
    {
      scenario: 'collection-finch',
      endedBecause: 'timeout',
      authoritativeCollection: outcome([3, 8], 20),
    },
    {
      scenario: 'collection-finch',
      endedBecause: 'docked',
      authoritativeCollection: outcome([1]),
    },
    {
      scenario: 'collection-finch',
      endedBecause: 'docked',
      authoritativeCollection: null,
    },
  ],
})[0];

assert.equal(trips.completionSeconds.samples, 2);

assert.deepEqual(trips.fullTripSeconds, {
  samples: 1,
  mean: 12,
  median: 12,
  min: 12,
  max: 12,
});

const directory = await mkdtemp(join(tmpdir(), 'npc-report-test-'));
const previousManifest = process.env.NPC_BENCHMARK_FIXTURE;

try {
  process.env.NPC_BENCHMARK_FIXTURE = join(directory, 'fixture.json');
  await writeFile(
    process.env.NPC_BENCHMARK_FIXTURE,
    JSON.stringify({ directory }),
  );

  await writeFile(
    join(directory, 'npc-1.json'),
    JSON.stringify({
      scenario: 'collection-finch',
      seed: 42,
      layout: [{ x: -200, y: 300 }],
      itemTypes: ['gold', 'diamond'],
      items: 2,
      maximumActive: 1,
      deposited: 0,
      events: [
        { At: 1000, Kind: 'launch', ShipID: 1, ItemID: 0 },
        { At: 1500, Kind: 'pickup', ShipID: 1, ItemID: 10 },
        { At: 2500, Kind: 'pickup', ShipID: 1, ItemID: 11 },
      ],
    }),
  );

  const request = {
    shipId: 1,
    scenario: 'collection-finch',
    seed: 42,
    start: 1000,
    end: 2000,
  };

  const report = await readNPCReport(request);

  assert.equal(report.seed, 42);
  assert.deepEqual(report.layout, [{ x: -200, y: 300 }]);
  assert.deepEqual(report.itemTypes, ['gold', 'diamond']);
  assert.equal(report.events.length, 3);
  assert.equal(report.captureEvents.length, 2);
  assert.equal(report.collection.pickedUp, 1);
  assert.equal(report.collection.complete, false);
  assert.equal(report.collection.t50Seconds, 0.5);
  assert.equal(report.collection.completionSeconds, null);

  await writeFile(
    join(directory, 'npc-2.json'),
    JSON.stringify({
      ...report,
      simulationStep: 1 / 30,
      events: [
        {
          At: 3000,
          Tick: 30,
          LaunchHeading: 1.5,
          Kind: 'launch',
          ShipID: 1,
          ItemID: 0,
        },
        { At: 5500, Tick: 60, Kind: 'pickup', ShipID: 1, ItemID: 10 },
        { At: 5501, Tick: 90, Kind: 'pickup', ShipID: 1, ItemID: 11 },
        { At: 7000, Tick: 120, Kind: 'dock', ShipID: 1, ItemID: 0 },
      ],
    }),
  );

  const timed = await readNPCReport({
    ...request,
    shipId: 2,
    trip: { id: 1, startTick: 30, endTick: 120 },
  });

  assert.deepEqual(timed.collection.pickupSeconds, [1, 2]);
  assert.equal(timed.fullTripSeconds, 3);

  const limited = await readNPCReport({
    ...request,
    shipId: 2,
    trip: { id: 1, startTick: 30, endTick: 89 },
  });

  assert.equal(limited.collection.pickedUp, 1);
  assert.equal(limited.fullTripSeconds, null);

  const missingLaunch = await readNPCReport({ ...request, start: 1001 });

  assert.equal(missingLaunch.collection.pickedUp, 1);
  assert.equal(missingLaunch.collection.t50Seconds, null);

  await assert.rejects(
    readNPCReport({ ...request, seed: 43 }),
    /must match the requested layout seed/,
  );
  await assert.rejects(
    readNPCReport({ ...request, seed: undefined }),
    /require the requested layout seed/,
  );

  await writeFile(
    join(directory, 'npc-2.json'),
    JSON.stringify({
      scenario: 'collector',
      seed: null,
      layout: null,
      items: 2,
      maximumActive: 1,
      deposited: 0,
      events: report.events.map((event) => ({
        At: event.at,
        Kind: event.kind,
        ShipID: event.shipId,
        ItemID: event.itemId,
      })),
    }),
  );

  const ordinary = await readNPCReport({
    shipId: 2,
    scenario: 'collector',
    start: 1000,
    end: 2000,
  });

  assert.equal(ordinary.collection.complete, true);
  assert.equal(ordinary.collection.completionSeconds, 1.5);

  const early = { shipId: 2, scenario: 'collector', start: 3000, end: 4000 };

  await assert.rejects(readNPCReport(early), /measured window must include/);

  const earlyReport = await readNPCReport({
    ...early,
    allowEarlyCompletion: true,
  });

  assert.equal(earlyReport.completedBeforeCapture, true);
  assert.deepEqual(earlyReport.events, ordinary.events);
  assert.deepEqual(earlyReport.captureEvents, []);
  assert.equal(
    (await readNPCReport({ ...early, start: 2500, allowEarlyCompletion: true }))
      .completedBeforeCapture,
    false,
  );

  await assert.rejects(
    readNPCReport({
      ...early,
      start: 2100,
      end: 2400,
      allowEarlyCompletion: true,
    }),
    /measured window must include/,
  );

  const scenario = 'miner-active-4';

  const readMiners = (captureTicks: { start: number; end: number }) =>
    readNPCReport({ ...request, shipId: 3, scenario, captureTicks });

  await writeFile(
    join(directory, 'npc-3.json'),
    JSON.stringify({
      scenario,
      items: 0,
      maximumActive: 4,
      requestedMiners: 4,
      simulationStep: 0.1,
      catchupBatches: [
        { tick: 10, ticks: 3 },
        { tick: 14, ticks: 3 },
        { tick: 16, ticks: 2 },
      ],
      minerActivity: [
        { tick: 10, roster: 4, airborne: 2, pirates: 0, collectors: 0 },
        { tick: 12, roster: 4, airborne: 4, pirates: 2, collectors: 1 },
        { tick: 16, roster: 3, airborne: 3, pirates: 0, collectors: 0 },
      ],
      events: [
        { At: 950, Tick: 10, Kind: 'launch', ShipID: 7, ItemID: 0 },
        { At: 950, Tick: 10, Kind: 'launch', ShipID: 8, ItemID: 0 },
        { At: 960, Tick: 11, Kind: 'mine', ShipID: 7, ItemID: 10 },
        { At: 970, Tick: 12, Kind: 'launch', ShipID: 9, ItemID: 0 },
        { At: 970, Tick: 12, Kind: 'launch', ShipID: 10, ItemID: 0 },
        { At: 970, Tick: 12, Kind: 'pickup', ShipID: 7, ItemID: 10 },
        { At: 975, Tick: 14, Kind: 'pickup', ShipID: 7, ItemID: 11 },
        { At: 980, Tick: 16, Kind: 'destroyed', ShipID: 7, ItemID: 0 },
      ],
    }),
  );

  const { mining } = await readMiners({ start: 10, end: 14 });

  assert.partialDeepStrictEqual(mining, {
    updateCalls: 2,
    catchupTicks: 2,
    meanAirborne: 3.5,
    mined: { events: 1 },
    pickedUp: { events: 2, miners: 1 },
    destroyed: { events: 0 },
    firstPickupSeconds: { samples: 1, mean: 0.2 },
  });

  // The launches at tick 12 apply to all three ticks of the catch-up.
  assert.partialDeepStrictEqual(
    (await readMiners({ start: 11, end: 14 })).mining,
    {
      updateCalls: 1,
      meanRoster: 4,
      meanAirborne: 4,
    },
  );

  // The destruction at tick 16 only affects the final tick.
  assert.partialDeepStrictEqual(
    (await readMiners({ start: 14, end: 16 })).mining,
    {
      updateCalls: 1,
      meanRoster: 3.5,
      meanAirborne: 3.5,
    },
  );

  await assert.rejects(readMiners({ start: 5, end: 7 }), /miner roster/);
  await assert.rejects(readMiners({ start: 10, end: 11 }), /4 distinct miner/);
  await assert.rejects(readMiners({ start: 10, end: 10 }), /positive miner/);
} finally {
  if (previousManifest === undefined) {
    delete process.env.NPC_BENCHMARK_FIXTURE;
  } else {
    process.env.NPC_BENCHMARK_FIXTURE = previousManifest;
  }

  await rm(directory, { recursive: true, force: true });
}

assert.throws(() =>
  validateNPCActivity({
    scenario: 'collector',
    maximumActive: 1,
    events: [{ kind: 'launch' }],
    captureEvents: [],
  }),
);

// A rejected full-window attempt is retained separately and never counts as a result.
const rejected: number[] = [];
const valid: number[] = [];
let attempts = 0;

await retryEarlyCollection({
  run: async () => (++attempts < 3 ? attempts : void valid.push(attempts)),
  record: async (attempt) => {
    rejected.push(attempt);
  },
});

assert.deepEqual(rejected, [1, 2]);
assert.deepEqual(valid, [3]);

await assert.rejects(
  retryEarlyCollection({
    run: async () => 4,
    record: async (attempt) => {
      rejected.push(attempt);
    },
  }),
  /three attempts/,
);

assert.deepEqual(rejected, [1, 2, 4, 4, 4]);
assert.deepEqual(valid, [3]);

const docking = {
  type: 'chat' as const,
  channel: 0,
  sender: 'NPC benchmark',
  senderRole: 'friendly',
  text: '/npc-benchmark-docked 281474976710965 2100',
};

assert.deepEqual(
  npcTripEvent({
    ...docking,
    text: '/npc-benchmark-launched 281474976710965 1200',
  }),
  { kind: 'launched', id: 281474976710965, tick: 1200 },
);

assert.deepEqual(npcTripEvent(docking), {
  kind: 'docked',
  id: 281474976710965,
  tick: 2100,
});

assert.equal(npcTripEvent({ ...docking, sender: 'Another player' }), undefined);
assert.equal(
  npcTripEvent({ ...docking, text: '/npc-benchmark-docked 0 12' }),
  undefined,
);

const observations = npcObservations();

observations.observe({ ships: [] });

for (const [position, cargo, visible] of [
  [{ x: 0, y: 0 }, 0, true],
  [{ x: 3, y: 4 }, 3, false],
] as const) {
  observations.observe({
    ships: [{ id: 7, position, cargo, state: 'Collecting', visible }],
  });
}

assert.deepEqual(observations.summary(), {
  samples: 3,
  'occupied-samples': 2,
  'maximum-active': 1,
  ships: [
    {
      'ship-id': 7,
      samples: 2,
      'visible-samples': 1,
      'path-distance': 5,
      'maximum-cargo': 3,
      states: ['Collecting'],
    },
  ],
});
