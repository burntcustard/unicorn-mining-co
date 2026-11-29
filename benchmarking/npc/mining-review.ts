import { access, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { miningCaption } from './mining-video.ts';

type Point = { x: number; y: number };

type Body = {
  id: number;
  kind: string;
  position: Point;
  velocity: Point;
  asteroidSource?: number | null;
  surveyCoverage?: [number, number] | null;
  motionParent?: number | null;
};

type Sample = {
  file: string;
  seconds: number;
  worldTick: number;
  activity: string;
  cargo: number;
  minedCargoValue?: number;
  frame: { camera: Point & { width: number; height: number } };
  position: Point;
  velocity: Point;
  motionParent?: number | null;
  input: {
    turn: number;
    thrust: number;
    hornDrill: boolean;
    cargoHatch: boolean;
    searchLight: boolean;
  };
  nominalControls?: { thrust: number; turn: number } | null;
  target: Body | null;
  approachObject: Body | null;
  waypoint: Point | null;
  oreSeam?: Point | null;
  horn?: { position: Point; radius: number; active: boolean } | null;
  surveyedRocks?: { id: number; source: number; coverage: [number, number] }[];
  route?: { kind: 'target' | 'detour' | 'hold'; position: Point } | null;
  nearbyCraft?: (Body & { name?: string; activity?: string })[];
  assistedCutApproach?: boolean;
  terrainTurnAction?: string | null;
  cargoSpace?: number;
  drillHits?: number[];
  drillWork?: Record<
    string,
    {
      hits: number;
      damage: number;
      lastTick: number;
      lastPosition?: Point;
      lastSegment?: number | null;
    }
  >;
  released?: number[];
  waitingBatches?: Record<
    string,
    { released: number; remainingSeams: number; deferredFragments: number }
  >;
  collected?: number[];
  cargoDemanded?: boolean;
  pirate?: {
    id: number;
    activity: string;
    distance: number | null;
    hasSight: boolean;
  } | null;
  evadingFire?: boolean;
  projectileForecast?: {
    tracked: number;
    projected: boolean;
    danger: boolean;
    clear_inputs: number;
  } | null;
  pickupPlan?: string | null;
  pickupForecast?: {
    arrives: boolean;
    safe: boolean;
    hatch?: Point | null;
    aim_offset?: number;
    duration: number;
    closest: number;
    impact?: number;
    catch_mount?: number | null;
    other_catches?: number;
  } | null;
  contacts: {
    by?: number;
    other: number;
    kind: string | null;
    damage: number;
    impact: number;
    ship_part?: {
      kind: string;
      segment?: number | null;
      module?: string | null;
    } | null;
  }[];
};

function review(caption: typeof miningCaption) {
  const samples: Sample[] = JSON.parse(
    document.querySelector('#samples').textContent,
  );
  const slider = document.querySelector('input');
  const image = document.querySelector('img');
  const title = document.querySelector('h2');
  const details = document.querySelector('pre');
  const contact = document.querySelector<HTMLButtonElement>('#contact');
  const flight = document.querySelector<HTMLVideoElement>('#flight');
  const rate = Number(flight?.dataset.frameRate);
  const route = document.querySelector<HTMLElement>('#route');

  const routeLabels = {
    target: ['◇', 'Direct target'],
    detour: ['△', 'Detour'],
    hold: ['□', 'Holding at blocked route'],
  };

  slider.max = String(samples.length - 1);

  const show = (index: number) => {
    slider.value = String(index);
    const sample = samples[Number(slider.value)];
    const camera = sample.frame.camera;
    const forecast = sample.pickupForecast;
    const nominal = sample.nominalControls;
    const visibility = (point: Point | null | undefined) =>
      point &&
      (point.x < camera.x ||
        point.x > camera.x + camera.width ||
        point.y < camera.y ||
        point.y > camera.y + camera.height)
        ? ' (offscreen)'
        : '';

    const describe = (body: Body | null) => {
      if (!body) return '—';
      const distance = Math.hypot(
        body.position.x - sample.position.x,
        body.position.y - sample.position.y,
      );

      return (
        body.kind + ' #' + body.id + ' · ' + distance.toFixed(1) + ' m away'
      );
    };

    const mark = (id: string, point: Point | null) => {
      const marker = document.getElementById(id);

      marker.hidden = !point;

      if (point) {
        marker.style.left = (100 * (point.x - camera.x)) / camera.width + '%';
        marker.style.top = (100 * (point.y - camera.y)) / camera.height + '%';
      }
    };

    mark('objective', sample.target?.position);
    mark('aim', sample.waypoint);
    mark('route', sample.route?.position);
    mark('horn', sample.horn?.position);

    if (sample.route) {
      const [symbol, label] = routeLabels[sample.route.kind];

      route.textContent = symbol;
      route.title = label;
      route.dataset.kind = sample.route.kind;
    }

    const coordinates = (point: Point) =>
      point
        ? [point.x, point.y].map((n) => n.toFixed(1)).join(', ') +
          visibility(point)
        : '—';

    image.src = sample.file;
    title.textContent =
      sample.seconds.toFixed(2) +
      ' s · ' +
      sample.activity +
      ' · tick ' +
      sample.worldTick;

    details.textContent = [
      '○ Objective   ' +
        describe(sample.target) +
        visibility(sample.target?.position),
      ...(sample.target?.asteroidSource != null
        ? ['Rock source   #' + sample.target.asteroidSource]
        : []),
      ...(sample.target?.surveyCoverage
        ? ['Surveyed      ' + sample.target.surveyCoverage.join(' / ')]
        : []),
      'Approaching   ' + describe(sample.approachObject),
      '+ Aim point   ' + coordinates(sample.waypoint),
      ...(sample.oreSeam
        ? ['Observed ore  ' + coordinates(sample.oreSeam)]
        : []),
      ...(sample.horn
        ? [
            'Horn tip      ' +
              coordinates(sample.horn.position) +
              ' · ' +
              sample.horn.radius +
              ' m radius · ' +
              (sample.horn.active ? 'active' : 'off'),
          ]
        : []),
      ...(sample.surveyedRocks ?? [])
        .filter(({ id }) => id !== sample.target?.id)
        .map(
          ({ id, coverage }) =>
            'Nearby scan   #' + id + ' · ' + coverage.join(' / '),
        ),
      'Pilot route   ' +
        (sample.route
          ? routeLabels[sample.route.kind].join(' ') +
            ' · ' +
            coordinates(sample.route.position)
          : '—'),
      'Ship speed    ' +
        Math.hypot(sample.velocity.x, sample.velocity.y).toFixed(1) +
        ' m/s',
      ...(sample.motionParent != null || sample.target?.motionParent != null
        ? [
            'Rotating with station · ship ' +
              (sample.motionParent ?? '—') +
              ' · target ' +
              (sample.target?.motionParent ?? '—'),
          ]
        : []),
      'Controls      thrust ' +
        sample.input.thrust.toFixed(2) +
        ' · turn ' +
        sample.input.turn.toFixed(2),
      ...(nominal &&
      (Math.abs(nominal.thrust - sample.input.thrust) > 0.02 ||
        Math.abs(nominal.turn - sample.input.turn) > 0.02)
        ? [
            'Before limits thrust ' +
              nominal.thrust.toFixed(2) +
              ' · turn ' +
              nominal.turn.toFixed(2),
          ]
        : []),
      ...(sample.assistedCutApproach ? ['Approach      Collision-checked cutter staging'] : []),
      ...(sample.terrainTurnAction ? ['Turn recovery ' + sample.terrainTurnAction] : []),
      'Modules       ' +
        ([
          sample.input.hornDrill && 'drill',
          sample.input.searchLight && 'search light',
          sample.input.cargoHatch && 'cargo hatch',
        ]
          .filter(Boolean)
          .join(', ') || 'idle'),
      'Cargo         ' +
        sample.cargo +
        (sample.cargoSpace === undefined ? '' : '/' + sample.cargoSpace) +
        (sample.minedCargoValue === undefined
          ? ''
          : ' · ' + sample.minedCargoValue + ' UC mined'),
      ...(sample.released?.length
        ? ['Released      ' + sample.released.join(', ')]
        : []),
      ...Object.entries(sample.waitingBatches ?? {}).map(
        ([source, batch]) =>
          'Ore batch     #' +
          source +
          ' · ' +
          batch.released +
          ' released · ' +
          batch.remainingSeams +
          ' known seams left' +
          (batch.deferredFragments
            ? ' · ' + batch.deferredFragments + ' deferred fragments'
            : ''),
      ),
      ...(sample.collected?.length
        ? ['Collected     ' + sample.collected.join(', ')]
        : []),
      ...(sample.pirate
        ? [
            'Pirate        #' +
              sample.pirate.id +
              ' · ' +
              sample.pirate.activity +
              (sample.pirate.distance === null
                ? ''
                : ' · ' + sample.pirate.distance.toFixed(0) + ' m') +
              (sample.pirate.hasSight ? ' · can see the miner' : ''),
          ]
        : []),
      ...(sample.pickupPlan ? ['Pickup plan   ' + sample.pickupPlan] : []),
      ...(forecast
        ? [
            'Forecast      ' +
              (forecast.arrives
                ? 'catch after ' + forecast.duration.toFixed(2) + ' s'
                : 'closest hatch ' + forecast.closest.toFixed(1) + ' m') +
              (forecast.hatch
                ? forecast.hatch.y < 0
                  ? ' · aim port'
                  : ' · aim starboard'
                : '') +
              (typeof forecast.catch_mount === 'number'
                ? ' · catches at mount ' + forecast.catch_mount
                : '') +
              (forecast.other_catches ? ' · ' + forecast.other_catches + ' more in the pass' : '') +
              (forecast.aim_offset
                ? ' · aim ' +
                  Math.abs(forecast.aim_offset).toFixed(1) +
                  ' m outboard'
                : '') +
              (forecast.safe ? '' : ' · collision predicted') +
              (forecast.impact
                ? ' · item impact ' + forecast.impact.toFixed(1) + ' m/s'
                : ''),
          ]
        : []),
      ...(sample.drillHits?.length
        ? ['Drill struck  ' + [...new Set(sample.drillHits)].join(', ')]
        : []),
      ...Object.entries(sample.drillWork ?? {}).map(
        ([id, work]) =>
          'Recent drill  #' +
          id +
          ' · ' +
          work.hits +
          ' hits · ' +
          work.damage.toFixed(1) +
          ' damage · last tick ' +
          work.lastTick +
          (work.lastSegment == null ? '' : ' · segment ' + work.lastSegment) +
          (work.lastPosition ? ' · ' + coordinates(work.lastPosition) : ''),
      ),
      ...(sample.cargoDemanded
        ? ['Pirate        Demanded this cargo in chat']
        : []),
      ...(sample.evadingFire ? ['Retreat       Evading a projected shot'] : []),
      ...(sample.projectileForecast?.projected
        ? [
            'Shot forecast ' +
              sample.projectileForecast.tracked +
              ' tracked' +
              (sample.projectileForecast.danger
                ? ' · impact predicted · ' +
                  sample.projectileForecast.clear_inputs +
                  ' clear alternatives'
                : ' · current approach clear'),
          ]
        : []),
      ...(sample.nearbyCraft ?? []).map((craft) => {
        const distance = Math.hypot(
          craft.position.x - sample.position.x,
          craft.position.y - sample.position.y,
        );

        return (
          'Nearby craft  ' +
          (craft.name || '#' + craft.id) +
          ' · ' +
          distance.toFixed(1) +
          ' m' +
          (craft.activity ? ' · ' + craft.activity : '')
        );
      }),
      ...sample.contacts.map(
        (c) =>
          'Contact       ' +
          (c.kind || 'object') +
          ' #' +
          c.other +
          (c.ship_part
            ? ' · ' +
              (c.ship_part.module ||
                (c.ship_part.kind === 'drillTip'
                  ? 'drill tip'
                  : c.ship_part.kind)) +
              (c.ship_part.segment == null
                ? ''
                : ' segment ' + c.ship_part.segment)
            : '') +
          ' · impact ' +
          c.impact.toFixed(1) +
          ' m/s · damage ' +
          c.damage +
          (c.by ? ' · attributed to pilot #' + c.by : ''),
      ),
    ].join('\n');

    contact.disabled = !samples.slice(index + 1).some(incident);
  };

  const incident = (s: Sample) =>
    s.contacts.some(
      (c) => c.damage > 0 || (c.kind === 'item' && c.impact > 10),
    );

  const goTo = (index: number) => {
    show(index);

    if (flight) flight.currentTime = (Number(slider.value) + 0.5) / rate;
  };

  document
    .querySelector('#prev')
    .addEventListener('click', () => goTo(Number(slider.value) - 1));
  document
    .querySelector('#next')
    .addEventListener('click', () => goTo(Number(slider.value) + 1));
  contact.addEventListener('click', () =>
    goTo(samples.findIndex((s, i) => i > Number(slider.value) && incident(s))),
  );
  slider.addEventListener('input', () => goTo(Number(slider.value)));

  if (flight) {
    const captions = flight.addTextTrack('captions', 'AI telemetry', 'en');

    samples.forEach((sample, index) => {
      captions.addCue(
        new VTTCue(index / rate, (index + 1) / rate, caption(sample)),
      );
    });

    captions.mode = 'showing';

    const presented: VideoFrameRequestCallback = (_, frame) => {
      const index = Math.min(
        samples.length - 1,
        Math.round(frame.mediaTime * rate),
      );

      if (index !== Number(slider.value)) show(index);
      flight.requestVideoFrameCallback(presented);
    };

    flight.requestVideoFrameCallback(presented);
  }

  show(0);
}

export async function writeMiningReview(directory: string, videoRate?: number) {
  let lines: string;

  try {
    lines = await readFile(join(directory, 'frames.jsonl'), 'utf8');
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return;
    throw error;
  }

  if (!lines.trim()) return;
  const samples = '[' + lines.trimEnd().split('\n').join(',') + ']';
  const hasReport = await access(join(directory, 'report.json')).then(
    () => true,
    () => false,
  );

  await writeFile(
    join(directory, 'index.html'),
    `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Mining flight review</title>
<style>
body{margin:1rem auto;padding:0 1rem;max-width:70rem;background:#101721;color:#eef4fa;font:1rem system-ui}
figure{display:table;position:relative;overflow:hidden;margin:0}
figure span{position:absolute;transform:translate(-50%,-50%);font: bold 1.3rem monospace;text-shadow:0 0 .14rem #000;pointer-events:none}
#objective{color:#67fff1}#aim{color:#ffcb62}#horn{color:#ff795e}
#route{font-size:2rem}
[data-kind="target"]{color:#c4e6ff}[data-kind="detour"]{color:#e9a4ff}[data-kind="hold"]{color:#ff998c}
img{display:block;max-height:62vh;max-width:100%;background:#05080d}
video{display:block;max-height:62vh;max-width:100%;margin:0.5rem 0}
nav{display:flex;align-items:center;gap:.5rem;flex-wrap:wrap;margin:1rem 0}
input{flex:1;min-width:6rem}pre{white-space:pre-wrap;line-height:1.5}a{color:#9fd5ff}
</style>
<h1>Mining flight review</h1>
${videoRate ? `<details><summary>Play flight video</summary><video id="flight" controls preload="metadata" data-frame-rate="${videoRate}" src="flight.webm"></video><p><a href="flight.vtt">AI telemetry subtitles</a></p></details>` : ''}
<figure><img alt="Game client following the miner"><span id="objective" title="Objective">○</span><span id="aim" title="Aim point">+</span><span id="horn" title="Horn drill tip" hidden>×</span><span id="route" hidden></span></figure>
<p aria-label="Pilot route markers"><span data-kind="target">◇ Direct target</span> · <span data-kind="detour">△ Detour</span> · <span data-kind="hold">□ Holding at blocked route</span></p>
<nav><button id="prev">Previous</button><input type="range" min="0" value="0" aria-label="Frame"><button id="next">Next</button><button id="contact">Next impact</button></nav>
<h2></h2><pre></pre><p>${hasReport ? '<a href="report.json">Shift report</a> · ' : ''}<a href="frames.jsonl">Frame telemetry</a></p>
<script type="application/json" id="samples">${samples.replaceAll('<', '\\u003c')}</script><script>(${review.toString()})(${miningCaption.toString()})</script></html>`,
  );
}
