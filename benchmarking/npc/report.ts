import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as pause } from 'node:timers/promises';
import type * as Vec from '../../src/client/utilities/vector.ts';

/*
 * Count confirmed pickups once per item. Missing targets or another actor's
 * pickups cannot make an incomplete collection look finished.
 */
export function collectionProgress({
  items,
  events,
  simulationStep,
}: {
  items: number;
  events: { at: number; tick?: number; kind: string; itemId: number }[];
  simulationStep?: number;
}) {
  const launch = events.find((event) => event.kind === 'launch');
  const picked = new Set<number>();
  const times: number[] = [];

  for (const event of events) {
    if (event.kind !== 'pickup' || picked.has(event.itemId)) continue;
    picked.add(event.itemId);

    if (launch) times.push(secondsBetween(launch, event, simulationStep));
  }

  const timeAt = (fraction: number) =>
    items > 0 ? (times[Math.ceil(items * fraction) - 1] ?? null) : null;

  return {
    items,
    pickedUp: picked.size,
    complete: picked.size === items,
    pickupSeconds: times,
    t50Seconds: timeAt(0.5),
    t90Seconds: timeAt(0.9),
    completionSeconds: timeAt(1),
  };
}

function secondsBetween(
  from: { at: number; tick?: number },
  to: { at: number; tick?: number },
  simulationStep?: number,
) {
  if (simulationStep === undefined) return (to.at - from.at) / 1000;

  assert(
    from.tick !== undefined && to.tick !== undefined,
    'Expected event ticks',
  );
  return (to.tick - from.tick) * simulationStep;
}

function collectionTimes(values: (number | null)[]) {
  const times = values
    .filter((value) => value !== null)
    .toSorted((a, b) => a - b);
  const samples = times.length;

  return {
    samples,
    mean: samples
      ? times.reduce((sum, value) => sum + value, 0) / samples
      : null,
    median: samples
      ? (times[Math.floor((samples - 1) / 2)] +
          times[Math.floor(samples / 2)]) /
        2
      : null,
    min: samples ? times[0] : null,
    max: samples ? times[samples - 1] : null,
  };
}

/*
 * Every recorded run stays in the success and collected-fraction denominators,
 * including runs without an authoritative outcome. Pickup times require all
 * items; full-trip times also require docking. Each retains its sample count.
 */
export function summarizeNPCCollection({
  scenarios,
  repetitions,
  results,
}: {
  scenarios: string[];
  repetitions: number;
  results: {
    scenario: string;
    endedBecause?: string;
    authoritativeCollection?: {
      collection: ReturnType<typeof collectionProgress>;
      fullTripSeconds?: number | null;
    } | null;
  }[];
}) {
  return scenarios
    .filter((scenario) => scenario.startsWith('collection-'))
    .map((scenario) => {
      const runs = results.filter((result) => result.scenario === scenario);
      const outcomes = runs.map(
        (run) => run.authoritativeCollection?.collection,
      );
      const completed = outcomes.filter((outcome) => outcome?.complete);

      return {
        scenario,
        requestedRuns: repetitions,
        runs: runs.length,
        completedRuns: completed.length,
        completionRate: runs.length ? completed.length / runs.length : null,
        meanCollectedFraction: runs.length
          ? outcomes.reduce(
              (sum, outcome) =>
                sum +
                (outcome && outcome.items > 0
                  ? outcome.pickedUp / outcome.items
                  : 0),
              0,
            ) / runs.length
          : null,
        completionSeconds: collectionTimes(
          completed.map((outcome) => outcome.completionSeconds),
        ),
        fullTripSeconds: collectionTimes(
          runs.map((run) =>
            run.authoritativeCollection?.collection.complete &&
            run.endedBecause === 'docked'
              ? (run.authoritativeCollection.fullTripSeconds ?? null)
              : null,
          ),
        ),
        t50Seconds: collectionTimes(
          outcomes.map((outcome) => outcome?.t50Seconds ?? null),
        ),
        t90Seconds: collectionTimes(
          outcomes.map((outcome) => outcome?.t90Seconds ?? null),
        ),
      };
    });
}

/*
 * Render plain cells without the inspection quotes or implicit index heading
 * added by console.table. Keep units beside the displayed durations.
 */
export function formatNPCCollection(
  summary: ReturnType<typeof summarizeNPCCollection>,
) {
  const duration = (seconds: number | null) =>
    seconds === null ? '—' : `${seconds.toFixed(2)}s`;

  const entries = summary.map((entry, index) => ({
    index: String(index),
    scenario: entry.scenario,
    runs: `${entry.runs}/${entry.requestedRuns}`,
    'pickups complete': `${entry.completedRuns}/${entry.runs}`,
    'items collected':
      entry.meanCollectedFraction === null
        ? '—'
        : `${Math.round(100 * entry.meanCollectedFraction)}%`,
    'mean pickup': duration(entry.completionSeconds.mean),
    'median pickup': duration(entry.completionSeconds.median),
    'trips complete': `${entry.fullTripSeconds.samples}/${entry.runs}`,
    'mean full-trip': duration(entry.fullTripSeconds.mean),
    'median full-trip': duration(entry.fullTripSeconds.median),
  }));

  if (!entries.length) return '';

  const rows = [Object.keys(entries[0]), ...entries.map(Object.values)];
  const widths = rows[0].map((_, index) =>
    Math.max(...rows.map((row) => row[index].length)),
  );
  const border = (left: string, middle: string, right: string) =>
    left + widths.map((width) => '─'.repeat(width + 2)).join(middle) + right;
  const row = (cells: string[]) =>
    `│ ${cells.map((cell, index) => cell.padEnd(widths[index])).join(' │ ')} │`;

  return [
    border('┌', '┬', '┐'),
    row(rows[0]),
    border('├', '┼', '┤'),
    ...rows.slice(1).map(row),
    border('└', '┴', '┘'),
  ].join('\n');
}

/*
 * Round emitted elapsed times while retaining full precision for calculations.
 */
export function serializeNPCReport(report: unknown, space?: number) {
  return JSON.stringify(
    report,
    (key, value: unknown) =>
      key === 'elapsedSeconds' && typeof value === 'number'
        ? Number(value.toFixed(2))
        : value,
    space,
  );
}

/*
 * The compiler fixture writes after disconnect so disk I/O cannot affect the
 * measured window. Keep both the complete encounter and window-specific work.
 */
export async function readNPCReport({
  shipId,
  scenario,
  seed,
  start,
  end,
  trip,
  allowEarlyCompletion = false,
}: {
  shipId: number;
  scenario: string;
  seed?: number;
  start: number;
  end: number;
  trip?: { id: number; startTick: number; endTick: number };
  allowEarlyCompletion?: boolean;
}) {
  const manifest = JSON.parse(
    await readFile(
      process.env.NPC_BENCHMARK_FIXTURE ||
        'benchmarking/_local/npc-fixture.json',
      'utf8',
    ),
  ) as { directory: string };

  const source = join(manifest.directory, `npc-${shipId}.json`);
  const deadline = Date.now() + 3000;

  let data: {
    scenario: string;
    seed: number | null;
    layout: Vec.Value[] | null;
    itemTypes: string[];
    items: number;
    simulationStep?: number;
    launchStationRotation?: number | null;
    maximumActive: number;
    deposited: number;
    events: {
      At: number;
      Tick?: number;
      LaunchHeading?: number;
      Kind: string;
      ShipID: number;
      ItemID: number;
    }[];
  };

  for (;;) {
    try {
      data = JSON.parse(await readFile(source, 'utf8')) as typeof data;
      break;
    } catch (error) {
      if (Date.now() >= deadline) throw error;
      await pause(100);
    }
  }

  assert.equal(
    data.scenario,
    scenario,
    'The authoritative fixture must match the captured scenario',
  );

  if (scenario.startsWith('collection-')) {
    assert(
      Number.isInteger(seed),
      'Collection reports require the requested layout seed',
    );
    assert.equal(
      data.seed,
      seed,
      'The authoritative fixture must match the requested layout seed',
    );
  }

  const events = (data.events || []).map((event) => ({
    at: event.At,
    tick: event.Tick,
    ...(event.LaunchHeading === undefined
      ? {}
      : { launchHeading: event.LaunchHeading }),
    kind: event.Kind,
    shipId: event.ShipID,
    itemId: event.ItemID,
  }));

  if (trip) {
    assert(
      data.simulationStep > 0,
      'Expected an authoritative simulation step',
    );
    assert(
      events.some(
        (event) =>
          event.kind === 'launch' &&
          event.shipId === trip.id &&
          event.tick === trip.startTick,
      ),
      'The measured trip must include its authoritative launch',
    );
  }

  const captureEvents = events.filter((event) =>
    trip
      ? event.tick >= trip.startTick &&
        event.tick <= trip.endTick &&
        (event.shipId === trip.id || event.kind === 'external-pickup')
      : event.at >= start && event.at <= end,
  );
  const launch = captureEvents.find((event) => event.kind === 'launch');
  const dock = captureEvents.find(
    (event) => event.kind === 'dock' && event.shipId === launch?.shipId,
  );

  const completedBeforeCapture =
    allowEarlyCompletion &&
    scenario === 'collector' &&
    data.maximumActive > 0 &&
    data.items > 0 &&
    !captureEvents.some((event) => event.kind === 'pickup') &&
    collectionProgress({
      items: data.items,
      events: events.filter((event) => event.at < start),
    }).complete;

  if (!completedBeforeCapture) {
    validateNPCActivity({
      scenario,
      maximumActive: data.maximumActive,
      events,
      captureEvents,
    });
  }

  return {
    completedBeforeCapture,
    ...data,
    events,
    captureEvents,
    fullTripSeconds:
      launch && dock ? secondsBetween(launch, dock, data.simulationStep) : null,
    collection: collectionProgress({
      items: data.items,
      events: scenario.startsWith('collection-') ? captureEvents : events,
      simulationStep: data.simulationStep,
    }),
    source,
  };
}

export function validateNPCActivity({
  scenario,
  maximumActive,
  events,
  captureEvents,
}: {
  scenario: string;
  maximumActive: number;
  events: { kind: string }[];
  captureEvents: { kind: string }[];
}) {
  if (scenario === 'miner-active') {
    assert.equal(
      maximumActive,
      1,
      'The active fixture must run exactly one NPC',
    );
    assert.equal(
      events.filter((event) => event.kind === 'launch').length,
      1,
      'The fixture must use the same miner throughout the run',
    );
    assert(
      captureEvents.some((event) => event.kind === 'mine'),
      'The measured window must include ore released by the miner',
    );
  } else if (
    scenario === 'collector' ||
    scenario === 'collector-crowded' ||
    scenario.startsWith('collection-')
  ) {
    assert(maximumActive > 0, 'The active fixture must launch real NPCs');

    if (scenario === 'collector') {
      assert(
        captureEvents.some((event) => event.kind === 'pickup'),
        'The measured window must include authoritative NPC pickups',
      );
    }
  } else {
    assert.equal(maximumActive, 0, 'An idle fixture must not launch NPCs');
    assert.equal(
      events.length,
      0,
      'An idle fixture must not collect its items',
    );
  }
}

/*
 * Retry only known early-completion attempts, recording every rejected window.
 */
export async function retryEarlyCollection<T>({
  run,
  record,
}: {
  run: () => Promise<T | undefined>;
  record: (rejected: T) => Promise<void>;
}) {
  for (let attempt = 0; attempt < 3; attempt++) {
    const rejected = await run();

    if (rejected === undefined) return;
    await record(rejected);
  }

  throw new Error('Collector completed before capture in three attempts');
}
