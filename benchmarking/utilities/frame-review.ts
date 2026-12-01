import { access, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

type Point = { x: number; y: number };

type ReviewSample = {
  file: string;
  frame: { camera: Point & { width: number; height: number } };
  contacts?: { damage: number; kind: string | null; impact: number }[];
};

type ReviewFrame = {
  file: string;
  camera: ReviewSample['frame']['camera'];
  caption: string;
  impact: boolean;
  markers: { label: string; position: Point | null | undefined }[];
};

function review() {
  const frames: ReviewFrame[] = JSON.parse(
    document.querySelector('#frames').textContent,
  );
  const slider = document.querySelector<HTMLInputElement>('#frame');
  const image = document.querySelector('img');
  const caption = document.querySelector('#caption');
  const markers = document.querySelector('#markers');
  const nextImpact = document.querySelector<HTMLButtonElement>('#impact');
  const flight = document.querySelector<HTMLVideoElement>('video');
  const rate = Number(flight?.dataset.frameRate);

  const impacts = frames.flatMap(({ impact }, index) =>
    impact ? [index] : [],
  );

  slider.max = String(frames.length - 1);

  const show = (index: number) => {
    slider.value = String(index);
    const frame = frames[Number(slider.value)];
    const { camera } = frame;

    image.src = frame.file;
    caption.textContent = frame.caption;
    markers.replaceChildren();

    for (const { label, position } of frame.markers) {
      if (!position) continue;
      const marker = document.createElement('span');

      marker.textContent = label;
      marker.style.left = (100 * (position.x - camera.x)) / camera.width + '%';
      marker.style.top = (100 * (position.y - camera.y)) / camera.height + '%';
      markers.append(marker);
    }

    nextImpact.disabled = !impacts.some((impact) => impact > index);
  };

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
  nextImpact.addEventListener('click', () =>
    goTo(impacts.find((index) => index > Number(slider.value))),
  );
  slider.addEventListener('input', () => goTo(Number(slider.value)));

  if (flight) {
    const captions = flight.addTextTrack('captions', 'NPC telemetry', 'en');

    frames.forEach(({ caption }, index) => {
      captions.addCue(new VTTCue(index / rate, (index + 1) / rate, caption));
    });

    captions.mode = 'showing';

    const presented: VideoFrameRequestCallback = (_, frame) => {
      const index = Math.min(
        frames.length - 1,
        Math.round(frame.mediaTime * rate),
      );

      if (index !== Number(slider.value)) show(index);
      flight.requestVideoFrameCallback(presented);
    };

    flight.requestVideoFrameCallback(presented);
  }

  show(0);
}

export async function writeFrameReview<Sample extends ReviewSample>({
  directory,
  caption,
  markers,
  videoRate,
}: {
  directory: string;
  caption: (sample: Sample) => string;
  markers: (sample: Sample) => ReviewFrame['markers'];
  videoRate?: number;
}) {
  const lines = await readFile(join(directory, 'frames.jsonl'), 'utf8').catch(
    (error: NodeJS.ErrnoException) => {
      if (error.code === 'ENOENT') return '';
      throw error;
    },
  );

  if (!lines.trim()) return;

  const frames: ReviewFrame[] = lines
    .trimEnd()
    .split('\n')
    .map((line) => {
      const sample = JSON.parse(line) as Sample;

      return {
        file: sample.file,
        camera: sample.frame.camera,
        caption: caption(sample),
        markers: markers(sample),
        impact:
          sample.contacts?.some(
            ({ damage, kind, impact }) =>
              damage > 0 || (kind === 'item' && impact > 10),
          ) ?? false,
      };
    });

  const hasReport = await access(join(directory, 'report.json')).then(
    () => true,
    () => false,
  );

  await writeFile(
    join(directory, 'index.html'),
    `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>NPC flight review</title>
<style>
body{margin:1rem auto;padding:0 1rem;max-width:70rem;background:#101721;color:#eef4fa;font:1rem system-ui}
figure{display:table;position:relative;overflow:hidden;margin:0}
#markers span{position:absolute;font:bold .8rem monospace;text-shadow:0 0 .3rem black;background:#101721bf;color:#fff;padding:.1rem;pointer-events:none}
img,video{display:block;max-height:62vh;max-width:100%;background:#05080d}
nav{display:flex;gap:.5rem;flex-wrap:wrap;margin:1rem 0}
input{flex:1;min-width:6rem}pre{white-space:pre-wrap}a{color:#9fd5ff}
</style>
<h1>NPC flight review</h1>
${videoRate ? `<details><summary>Play flight video</summary><video controls preload="metadata" data-frame-rate="${videoRate}" src="flight.webm"></video><p><a href="flight.vtt">NPC telemetry subtitles</a></p></details>` : ''}
<figure><img alt="Recorded game frame"><div id="markers" aria-hidden="true"></div></figure>
<nav><button id="prev">Previous</button><input id="frame" type="range" min="0" value="0" aria-label="Frame"><button id="next">Next</button><button id="impact">Next impact</button></nav>
<pre id="caption"></pre>
<p>${hasReport ? '<a href="report.json">Shift report</a> · ' : ''}<a href="frames.jsonl">Frame telemetry file</a></p>
<script type="application/json" id="frames">${JSON.stringify(frames).replaceAll('<', '\\u003c')}</script><script>(${review.toString()})()</script></html>`,
  );
}
