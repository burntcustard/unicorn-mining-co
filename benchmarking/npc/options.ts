import { parseArgs } from 'node:util';
import { npcCaptureOptions } from './capture.ts';

const collectionScenarios = [
  'collection-courser',
  'collection-finch',
  'collection-mustang',
] as const;

const scenarios = [
  'collector-empty',
  'collector-idle',
  'collector',
  'collector-crowded-idle',
  'collector-crowded',
  ...collectionScenarios,
] as const;

const minerCounts = [4, 16, 64] as const;
const scaledMinerScenarios = minerCounts.flatMap((count) => [
  `miner-empty-${count}`,
  `miner-active-${count}`,
]);
const availableScenarios = [
  ...scenarios,
  'miner-empty',
  'miner-active',
  ...scaledMinerScenarios,
];

export function minerWorkload(scenario: string) {
  const count = minerCounts.find(
    (count) =>
      scenario === `miner-active-${count}` ||
      scenario === `miner-empty-${count}`,
  );

  return count === undefined
    ? null
    : { count, active: scenario === `miner-active-${count}` };
}

export function parseNPCOptions({ args }: { args: string[] }) {
  const { values } = parseArgs({
    args,
    options: {
      scenario: { type: 'string', default: 'all' },
      seconds: { type: 'string', default: '30' },
      warmup: { type: 'string', default: '15' },
      'gameplay-time': { type: 'boolean', default: false },
      repetitions: { type: 'string', default: '3' },
      concurrency: { type: 'string', default: '1' },
      seed: { type: 'string', default: '1' },
      cores: { type: 'string', default: '2' },
      output: { type: 'string', default: 'benchmarking/_local/npc.json' },
      watch: { type: 'boolean', default: false },
      capture: { type: 'string' },
      video: { type: 'boolean', default: false },
      'samples-per-second': { type: 'string', default: '12' },
      browser: { type: 'string', default: 'chrome' },
      help: { type: 'boolean', default: false },
    },
  });

  const selected = values.scenario.split(',').map((name) => name.trim());
  const seconds = Number(values.seconds);
  const warmup = Number(values.warmup);
  const repetitions = Number(values.repetitions);
  const concurrency = Number(values.concurrency);
  const seed = Number(values.seed);
  const cores = Number(values.cores);

  if (
    selected.some(
      (name) => name !== 'all' && !availableScenarios.includes(name),
    )
  ) {
    throw new Error(`Choose scenarios: all, ${availableScenarios.join(', ')}`);
  }

  if (values['gameplay-time'] && !selected.every(minerWorkload)) {
    throw new Error('Gameplay time requires scaled miner scenarios');
  }

  if (!Number.isFinite(seconds) || seconds < 5 || seconds > 120) {
    throw new Error('Measure between 5 and 120 seconds');
  }

  if (!Number.isFinite(warmup) || warmup < 0 || warmup + seconds >= 170) {
    throw new Error(
      'Keep warmup nonnegative and total warmup plus capture below 170 seconds',
    );
  }

  if (!Number.isInteger(repetitions) || repetitions <= 0) {
    throw new Error('Use a positive integer repetition count');
  }

  if (!Number.isInteger(concurrency) || concurrency < 1 || concurrency > 6) {
    throw new Error('Use between 1 and 6 concurrent NPC runs');
  }

  if (
    concurrency > 1 &&
    selected.some((name) => !name.startsWith('collection-'))
  ) {
    throw new Error(
      'Concurrent runs require collection scenarios; CPU-only scenes run serially',
    );
  }

  if (
    !values.seed.trim() ||
    !Number.isInteger(seed) ||
    seed < 0 ||
    seed > 0xffffffff
  ) {
    throw new Error('Use an integer seed between 0 and 4294967295');
  }

  if (!Number.isInteger(cores) || cores <= 0) {
    throw new Error('Use a positive integer CPU core count');
  }

  if (values.browser !== 'chrome') {
    throw new Error('Choose chrome for NPC watch mode');
  }

  const recording = npcCaptureOptions({
    capture: values.capture,
    video: values.video,
    samplesPerSecond: values['samples-per-second'],
  });

  return {
    scenarios: selected.includes('all')
      ? [...scenarios]
      : [...new Set(selected)],
    seconds,
    warmup,
    gameplayTime: values['gameplay-time'],
    repetitions,
    concurrency,
    seed,
    cores,
    output: values.output,
    watch: values.watch || Boolean(recording.capture),
    ...recording,
    browser: 'chrome' as const,
    help: values.help,
  };
}

/*
 * A window takes the next case from its queue as soon as it is free. When
 * there are more scenarios than windows, each queue covers multiple scenarios.
 */
export function npcLanes(options: ReturnType<typeof parseNPCOptions>) {
  const jobs = Array.from({ length: options.repetitions }, (_, index) => {
    const repetition = index + 1;
    const scenarios =
      repetition % 2 ? options.scenarios : options.scenarios.toReversed();

    return scenarios.map((scenario) => ({
      scenario,
      repetition,
      seed: scenario.startsWith('collection-')
        ? (options.seed + index) >>> 0
        : null,
    }));
  }).flat();

  const scenarios = options.scenarios.toSorted();
  const queueCount = Math.min(options.concurrency, scenarios.length);
  const queues =
    options.concurrency === 1
      ? [jobs]
      : Array.from({ length: queueCount }, (_, lane) =>
          jobs.filter(
            (job) => scenarios.indexOf(job.scenario) % queueCount === lane,
          ),
        );

  return Array.from(
    { length: Math.min(options.concurrency, jobs.length) },
    (_, index) => ({ queue: queues[index % queues.length] }),
  ).toSorted((a, b) =>
    a.queue[0].scenario.localeCompare(b.queue[0].scenario, 'en-US'),
  );
}
