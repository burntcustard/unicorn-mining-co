import {
  writeFile,
  readFile,
  mkdir,
  readdir,
  mkdtemp,
  rm,
} from 'node:fs/promises';
import { extname, join, resolve, sep } from 'node:path';
import { tmpdir } from 'node:os';
import { rolldown } from 'rolldown';
import { buildPlugin, buildPrePlugin } from '../plugins/build-plugins.ts';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import WebSocket from 'ws';
import { autogunAmmo } from '../src/specs/items/autogun-ammo';
import { supplies } from '../src/specs/items/supplies';
import { bounty } from '../src/specs/missions/bounty';
import { controlMessageIds } from '../src/specs/protocol';
import { corralShipOffers } from '../src/specs/stations/market';
import { startingSectorId } from '../src/specs/sectors';
import { exportSectorMap } from '../src/tools/world-viewer/export-sector-map';
import {
  bindingEntries,
  bindingModeLabel,
  hasBindingMode,
} from '../src/client/input/keybindings';

type CdpReply = Record<string, any>;

// Run after a production build, with the standard game server and frontend running.
// Browser interception serves built assets without replacing a running frontend.
const rootDirectory = process.cwd();
const fixturePath = `ui-fixture-${process.pid}`;
const fixtureDirectory = resolve('dist', fixturePath);
const entryId = resolve('src/__dom_fixture.ts');
const fixtureModules = new Map(
  await Promise.all(
    ['dom-ui', 'graphics', 'telemetry', 'hud-layout'].map(
      async (name) =>
        [
          resolve(`src/__${name}_fixture.ts`),
          (await readFile(`tests/fixtures/${name}.ts`, 'utf8')).replaceAll(
            '../../src/',
            `${rootDirectory}/src/`,
          ),
        ] as const,
    ),
  ),
);
const fixtureCode = [...fixtureModules.keys()]
  .map((path) => `export * from '${path}';`)
  .join('\n');

const bundle = await rolldown({
  input: entryId,
  plugins: [
    {
      name: 'dom-fixture',
      resolveId(id) {
        if (id === entryId || fixtureModules.has(id)) return id;
      },
      async load(id) {
        if (id === entryId) return fixtureCode;

        if (fixtureModules.has(id)) return fixtureModules.get(id);

        if (id.endsWith('?raw')) {
          return `export default ${JSON.stringify(await readFile(id.slice(0, -4), 'utf8'))};`;
        }

        if (id.endsWith('.css')) return { code: '', moduleType: 'js' };
      },
    },
    buildPrePlugin(),
    { ...buildPlugin(), generateBundle: undefined },
  ],
});

await mkdir(fixtureDirectory, { recursive: true });

await bundle.write({
  dir: fixtureDirectory,
  format: 'esm',
  minify: true,
  entryFileNames: 'fixture.js',
  chunkFileNames: '[name]-[hash].js',
});

await bundle.close();

const stylesheets = (await readdir('dist'))
  .filter((name) => name.endsWith('.css'))
  // Match real loading order: the entry stylesheet declares CSS layer priority
  // before gameplay and docked component styles arrive.
  .sort((a, b) => {
    const priority = (name: string) =>
      name.startsWith('index-') ? 0 : name.startsWith('docked-') ? 2 : 1;

    return priority(a) - priority(b);
  });

const productionCss = (
  await Promise.all(stylesheets.map((name) => readFile(`dist/${name}`, 'utf8')))
).join('');

assert(
  !/\.mx-1\b/.test(productionCss),
  'production builds remove unused CSS utilities',
);
assert(
  productionCss.includes('.dock-paints') &&
    productionCss.includes('.dock-mission-row') &&
    [
      '.notification',
      '.toast-notifications-expanded',
      '.hud-notification-countdown',
    ].every((selector) => productionCss.includes(selector)),
  'production CSS retains dynamically applied classes',
);
assert(
  /:is\(\.ui-choice,\.ui-tab\):is\([^)]*hover/.test(productionCss),
  'production CSS retains browser interaction states inside functional selectors',
);

await writeFile(
  `${fixtureDirectory}/index.html`,
  `<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1">${stylesheets.map((name) => `<link rel="stylesheet" href="../${name}">`).join('')}</head><body><canvas id="canvas"></canvas><div id="ui" class="hud ui-surface"></div><script type="module" src="fixture.js"></script></body></html>`,
);
const profile = await mkdtemp(join(tmpdir(), 'unicorn-ui-browser-'));
const chrome = spawn(
  process.env.CHROME_BIN || 'chromium',
  [
    ...(process.env.UI_HEADFUL ? [] : ['--headless=new']),
    '--no-sandbox',
    '--no-first-run',
    '--no-default-browser-check',
    // Intercepted documents lack the loopback address-space classification.
    '--disable-features=LocalNetworkAccessChecks',
    '--remote-debugging-port=0',
    `--user-data-dir=${profile}`,
    '--window-size=1280,900',
    'about:blank',
  ],
  { detached: true, stdio: ['ignore', 'ignore', 'pipe'] },
);
let logs = '';

chrome.on('error', (error) => {
  logs += error.message;
});

chrome.stderr.on('data', (chunk) => (logs += chunk));
const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
const sockets: WebSocket[] = [];

const connect = async (url: string) => {
  const ws = new WebSocket(url);

  sockets.push(ws);
  await once(ws, 'open');
  let seq = 0;

  const pending = new Map<
    number,
    { resolve: (result: CdpReply) => void; reject: (error: Error) => void }
  >();

  const events: CdpReply[] = [];
  const listeners: ((event: CdpReply) => void)[] = [];

  ws.on('close', () => {
    pending.forEach(({ reject }) => reject(new Error('Browser disconnected')));
  });

  ws.on('message', (data) => {
    const msg = JSON.parse((data as Buffer).toString());

    if (msg.id) {
      const p = pending.get(msg.id);

      pending.delete(msg.id);
      msg.error
        ? p.reject(new Error(JSON.stringify(msg.error)))
        : p.resolve(msg.result);
    } else {
      events.push(msg);
      listeners.forEach((listener) => listener(msg));
    }
  });

  return {
    events,
    onEvent: (listener: (event: CdpReply) => void) => listeners.push(listener),
    send: (method: string, params: object = {}) =>
      new Promise<CdpReply>((resolve, reject) => {
        const id = ++seq;

        pending.set(id, { resolve, reject });
        ws.send(JSON.stringify({ id, method, params }));
      }),
  };
};

const evaluate = async (
  c: Awaited<ReturnType<typeof connect>>,
  expression: string,
) => {
  const result = await c.send('Runtime.evaluate', {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });

  assert(
    !result.exceptionDetails,
    result.exceptionDetails?.exception?.description,
  );
  return result.result.value;
};

checkUi: try {
  let endpoint;

  for (let n = 0; n < 100; n++) {
    endpoint = logs.match(/DevTools listening on (ws:\/\/[^\s]+)/)?.[1];

    if (endpoint) break;
    await pause(100);
  }

  assert(endpoint, logs);
  const root = await connect(endpoint);

  const { targetId } = await root.send('Target.createTarget', {
    url: 'about:blank',
  });

  const host = new URL(endpoint).host;

  const targets: { id: string; webSocketDebuggerUrl: string }[] = await fetch(
    `http://${host}/json/list`,
  ).then((r) => r.json());

  const c = await connect(
    targets.find((t) => t.id === targetId).webSocketDebuggerUrl,
  );

  const contentTypes: Record<string, string> = {
    '.html': 'text/html',
    '.js': 'text/javascript',
    '.css': 'text/css',
    '.woff2': 'font/woff2',
    '.svg': 'image/svg+xml',
    '.png': 'image/png',
  };

  let heldResource: RegExp;

  c.onEvent(async (event) => {
    if (event.method !== 'Fetch.requestPaused') return;
    const { requestId, request } = event.params;
    const path = new URL(request.url).pathname;

    if (heldResource?.test(path)) return;

    try {
      if (path.startsWith('/api/') || path.startsWith('/game-socket')) {
        await c.send('Fetch.continueRequest', { requestId });
        return;
      }

      const file = resolve('dist', `.${path === '/' ? '/index.html' : path}`);

      let body: Buffer;

      try {
        assert(file.startsWith(`${resolve('dist')}${sep}`));
        body = await readFile(file);
      } catch {
        await c.send('Fetch.fulfillRequest', { requestId, responseCode: 404 });
        return;
      }

      await c.send('Fetch.fulfillRequest', {
        requestId,
        responseCode: 200,
        responseHeaders: [
          {
            name: 'Content-Type',
            value: contentTypes[extname(file)] || 'application/octet-stream',
          },
        ],
        body: body.toString('base64'),
      });
    } catch (error) {
      // A page reload can cancel a paused request while its file is being read.
      if (
        !(
          error instanceof Error &&
          error.message.includes('Invalid InterceptionId.')
        )
      ) {
        throw error;
      }
    }
  });

  await c.send('Fetch.enable', {
    patterns: [{ urlPattern: 'http://localhost:3000/*' }],
  });

  await c.send('Runtime.enable');
  await c.send('Log.enable');
  await c.send('Network.enable');
  await c.send('Page.enable');

  const { identifier: menuFrameScript } = await c.send(
    'Page.addScriptToEvaluateOnNewDocument',
    {
      source: `window.audioContexts = 0;
      window.audioStarts = 0;
      const start = AudioBufferSourceNode.prototype.start;
      AudioBufferSourceNode.prototype.start = function(...args) {
        window.audioStarts++;
        return start.apply(this, args);
      };
      const OriginalAudioContext = AudioContext;
      window.AudioContext = class extends OriginalAudioContext {
        constructor(...args) { super(...args); window.audioContexts++; }
      };
      window.gameFrames = 0;
      const clearRect = CanvasRenderingContext2D.prototype.clearRect;
      CanvasRenderingContext2D.prototype.clearRect = function(...args) {
        if (this.canvas.id === 'canvas') window.gameFrames++;
        if (this.canvas.matches('.ui-preview') && !window.previewFrame) window.previewFrame = performance.now();
        return clearRect.apply(this, args);
      };
      const clear = WebGL2RenderingContext.prototype.clear;
      WebGL2RenderingContext.prototype.clear = function(...args) {
        if (this.canvas.id === 'canvas') window.gameFrames++;
        return clear.apply(this, args);
      };
      new MutationObserver((_, observer) => {
        if (!document.querySelector('.ui-main')) return;
        observer.disconnect();
        requestAnimationFrame(() => { window.menuFrame = performance.now(); });
      }).observe(document, { childList: true, subtree: true });`,
    },
  );

  await c.send('Emulation.setDeviceMetricsOverride', {
    width: 1280,
    height: 800,
    deviceScaleFactor: 1,
    mobile: false,
  });

  await c.send('Page.navigate', { url: 'http://localhost:3000' });
  await pause(700);
  const check = (expression: string) => evaluate(c, expression);

  const waitFor = async (expression: string, message: string) => {
    for (let attempt = 0; attempt < 80; attempt++) {
      if (await check(expression)) return;
      await pause(100);
    }

    assert.fail(
      `${message}\n${JSON.stringify(c.events.filter((event) => /webSocketFrameError|loadingFailed|exceptionThrown/.test(event.method)).slice(-10)).slice(0, 6000)}`,
    );
  };

  const checkScreen = async () => {
    assert.deepEqual(
      await check(`[...document.querySelectorAll('button[command]')]
        .filter(button => !button.command || !button.commandForElement)
        .map(button => button.outerHTML)`),
      [],
      'each command button has a valid command and a live target',
    );

    assert(
      await check(
        `[...document.querySelectorAll('[hidden]')].every(element => !element.getClientRects().length)`,
      ),
      'hidden elements have no layout boxes',
    );
  };

  const pressKey = async (
    key: string,
    {
      shift = false,
      repeat = false,
    }: { shift?: boolean; repeat?: boolean } = {},
  ) => {
    for (const type of ['keyDown', 'keyUp']) {
      await c.send('Input.dispatchKeyEvent', {
        type,
        key,
        code: key,
        modifiers: shift ? 8 : 0,
        autoRepeat: repeat,
        text: key === 'Enter' && type === 'keyDown' ? '\r' : undefined,
        windowsVirtualKeyCode: new Map([
          ['Enter', 13],
          ['Escape', 27],
          ['Tab', 9],
          [' ', 32],
          ['ArrowLeft', 37],
          ['ArrowUp', 38],
          ['ArrowRight', 39],
          ['ArrowDown', 40],
        ]).get(key),
      });
    }
  };

  const hover = async (selector: string) => {
    const [x, y] = await check(`(() => {
      const element = document.querySelector(${JSON.stringify(selector)});
      element.scrollIntoView({ block: 'center' });
      const box = element.getBoundingClientRect();
      return [box.x + box.width / 2, box.y + box.height / 2];
    })()`);

    await c.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    return [x, y];
  };

  const click = async (selector: string) => {
    const [x, y] = await hover(selector);

    await c.send('Input.dispatchMouseEvent', {
      type: 'mousePressed',
      x,
      y,
      button: 'left',
      clickCount: 1,
    });

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseReleased',
      x,
      y,
      button: 'left',
      clickCount: 1,
    });
  };

  const openMenuScreen = async (destination: string) => {
    await click(`[command="--${destination}"]`);
    await waitFor(
      `document.querySelector('#ui > :not([hidden]) header h2')?.textContent.toLowerCase() === '${destination}'`,
      `${destination} screen loads after activation`,
    );
  };

  const checkShipPreview = async () => {
    await waitFor(
      `(() => {
        const canvas = document.querySelector('.ui-preview');
        return canvas && !canvas.hidden && canvas.width > 300 && getComputedStyle(canvas).opacity === '1';
      })()`,
      'the deferred ship preview finishes loading and fading in',
    );
    const bounds = await check(`(() => {
      const canvas = document.querySelector('.ui-preview');
      const box = canvas.getBoundingClientRect();
      const { width, height } = canvas;
      const pixels = canvas.getContext('2d').getImageData(0, 0, width, height).data;
      let left = width, right = 0, top = height, bottom = 0;
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < width; x++) {
          if (!pixels[(y * width + x) * 4 + 3]) continue;
          left = Math.min(left, x);
          right = Math.max(right, x);
          top = Math.min(top, y);
          bottom = Math.max(bottom, y);
        }
      }
      return [right - left, bottom - top, box.left, left, top, width - right, height - bottom];
    })()`);

    assert(bounds[0] > 300 && bounds[1] > 300, 'ship renders at a large size');
    assert(bounds[2] >= 640, 'ship occupies the right side of the menu');
    assert(
      bounds.slice(3).every((margin: number) => margin > 0),
      'ship is not clipped',
    );
  };

  const checkPanelPadding = () =>
    check(`Array.from(document.querySelectorAll('.ui-card:not(.hud-stores-panel)')).every(panel => {
      const style = getComputedStyle(panel);
      const expected = panel.classList.contains('hud-map') ? [0, 0, 0, 0]
        : panel.classList.contains('hud-telemetry') ? [12, 12, 12, 12]
        : panel.matches('.hud-credits, .hud-sector') ? [8, 18, 6, 18]
        : panel.classList.contains('chat-panel') ? [12, 18, 18, 18]
        : panel.matches(':is(.toast-notifications, .hud-notification-exits) > .notification') ? [12, 48, 12, 48]
        : panel.classList.contains('notification') ? [20, 48, 20, 48]
        : [16, 16, 16, 16];
      return ['padding-top', 'padding-right', 'padding-bottom', 'padding-left'].every((side, index) =>
        style.getPropertyValue(side) === expected[index] + 'px');
    })`);

  const capture = async (name: string) => {
    assert(
      await checkPanelPadding(),
      `${name}: panels retain their intended padding`,
    );

    await check(
      `new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))`,
    );
    const { data } = await c.send('Page.captureScreenshot', { format: 'png' });

    const directory = process.env.UI_CAPTURE_DIR || profile;

    await mkdir(directory, { recursive: true });
    await writeFile(`${directory}/${name}.png`, Buffer.from(data, 'base64'));
  };

  const errors = () =>
    c.events
      .filter((e) => e.method === 'Runtime.exceptionThrown')
      .map(
        (e) =>
          e.params.exceptionDetails.exception?.description ||
          e.params.exceptionDetails.text,
      );

  if (
    !process.env.UI_DOCK_ONLY &&
    !process.env.UI_HUD_ONLY &&
    !process.env.UI_HANGAR_ONLY
  ) {
    assert(
      await check(
        `document.querySelectorAll('.hud').length === 1 && !document.querySelector('#ui-root')`,
      ),
    );
    assert.equal(errors().length, 0, errors().join('\n'));
    assert(
      await check(`!!document.querySelector('.ui-main')`),
      'the main menu mounts before startup checks',
    );
    assert.deepEqual(
      await check(`(() => {
        const surface = document.createElement('div');
        surface.className = 'ui-surface';
        surface.innerHTML = '<p class="text-muted mt-4 mr-2 mb-2">Muted paragraph</p><span class="text-muted">Muted caption</span>';
        document.body.append(surface);
        const paragraph = getComputedStyle(surface.firstElementChild);
        const caption = getComputedStyle(surface.lastElementChild);
        const result = [paragraph.marginTop, paragraph.marginRight,
          paragraph.marginBottom, paragraph.marginLeft, paragraph.color === caption.color];
        document.body.removeChild(surface);
        return result;
      })()`),
      ['16px', '8px', '8px', '0px', true],
      'directional margin utilities retain their spacing, and muted paragraphs match muted captions',
    );
    await checkScreen();
    await capture('menu');
    assert.deepEqual(
      await check(
        `performance.getEntriesByType('resource').filter(entry => entry.name.endsWith('.js') && entry.startTime <= window.menuFrame).map(entry => new URL(entry.name).pathname.match(/\\/(audio-context|index)-[\\w-]+\\.js$/)?.[1] || entry.name).sort()`,
      ),
      ['audio-context', 'index'],
      'only the JavaScript entry and shared audio context are requested before the first menu frame',
    );
    assert(
      !c.events.some(
        (event) =>
          event.method === 'Network.requestWillBeSent' &&
          /\/menu-screens-[\w-]+\.js/.test(event.params.request.url),
      ),
      'the initial menu requests no submenu code',
    );
    assert.deepEqual(
      await check(
        `Array.from(document.querySelectorAll('.ui-menu button')).filter(button => button.getClientRects().length).map(button => button.querySelector('span:not([data-trade-action])').textContent.trim())`,
      ),
      ['Play', 'Saves', 'Settings', 'Credits'],
      'the starting menu offers Play, Saves, Settings, and Credits',
    );
    assert(
      await check(`document.activeElement === document.body`),
      'opening the menu does not assign focus',
    );
    assert.equal(
      await check('window.audioContexts'),
      0,
      'preparation does not initialize audio',
    );
    await hover('[command="--credits"]');
    assert.equal(
      await check('window.audioContexts + window.audioStarts'),
      0,
      'hovering before a gesture does not open audio or queue a cue',
    );

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 0,
      y: 0,
    });

    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement === document.querySelector('[command="--play"]')`,
      ),
      'Down starts navigation from an unfocused menu',
    );
    await waitFor(
      `getComputedStyle(document.activeElement, '::before').opacity === '1' && getComputedStyle(document.activeElement.firstElementChild).transform === 'matrix(1, 0, 0, 1, 8, 0)'`,
      'arrow focus uses the main-menu hover appearance',
    );
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement === document.querySelector('[command="--saves"]')`,
      ),
      'Down focuses the next menu item',
    );
    await pressKey('ArrowUp');
    assert(
      await check(
        `document.activeElement === document.querySelector('[command="--play"]')`,
      ),
      'Up focuses the previous menu item',
    );
    await pressKey('ArrowUp');
    assert(
      await check(
        `document.activeElement === document.querySelector('[command="--play"]')`,
      ),
      'Up stops at the first menu item',
    );
    await pressKey('Tab');
    assert(
      await check(
        `document.activeElement === document.querySelector('[command="--saves"]') && getComputedStyle(document.activeElement).outlineStyle === 'none'`,
      ),
      'main-menu keyboard focus uses the highlight without an outline',
    );
    const audioStarts = await check('window.audioStarts');

    await hover('[command="--play"] span');
    assert.equal(
      await check('window.audioStarts'),
      audioStarts + 1,
      'entering a menu button plays one cue',
    );
    const [x, y] = await check(`(() => {
      const box = document.querySelector('[command="--play"]').getBoundingClientRect();
      return [box.left + 5, box.top + box.height / 2];
    })()`);

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x,
      y,
    });

    assert.equal(
      await check('window.audioStarts'),
      audioStarts + 1,
      'moving from the label to its button does not replay the cue',
    );

    await pause(180);
    assert(
      await check(
        `document.activeElement === document.querySelector('[command="--saves"]') && getComputedStyle(document.querySelector('[command="--play"]')).outlineStyle === 'none'`,
      ),
      'hovering main-menu text preserves keyboard focus without adding an outline',
    );
    assert(
      await check(
        `performance.getEntriesByType('resource').some(entry => /gameplay-/.test(entry.name) && entry.startTime >= window.previewFrame)`,
      ),
      'gameplay preparation starts after the preview draws',
    );
    await checkShipPreview();
    assert(
      await check(
        `performance.getEntriesByType('resource').some(entry => entry.name.includes('/ship-preview-') && entry.startTime >= window.menuFrame)`,
      ),
      'the ship preview is requested after the first menu frame',
    );
    await waitFor(
      `!!localStorage.getItem('playerToken')`,
      'preparation receives the new pilot identity',
    );
    assert(
      await check(
        `document.querySelector('.ui-pilot').hidden && !!localStorage.getItem('playerToken') && !localStorage.getItem('unicorn-preview')`,
      ),
      'preparation creates a pilot while preserving the default preview',
    );
    assert(
      c.events.some((event) => event.method === 'Network.webSocketCreated'),
      'the main menu connects to the game server before Play',
    );
    await waitFor(
      `['gameplay', 'docked', 'sound'].every(name => performance.getEntriesByType('resource').some(entry => entry.name.includes('/' + name + '-') && entry.name.endsWith('.js'))) && performance.getEntriesByType('resource').some(entry => /docked-.*\\.css/.test(entry.name))`,
      'the main menu preloads gameplay, docking CSS and audio',
    );
    assert.equal(
      await check('window.gameFrames'),
      0,
      'preparation does not start the game loop',
    );
    assert.equal(
      await check('window.audioContexts'),
      1,
      'arrow navigation initializes the shared audio context',
    );
    assert(
      c.events
        .filter((event) => event.method === 'Network.webSocketFrameReceived')
        .every(
          (event) =>
            Buffer.from(event.params.response.payloadData, 'base64')[1] !==
            0x4d,
        ),
      'the prepared connection receives no world snapshots before Play',
    );
    assert(
      c.events.some(
        (event) =>
          event.method === 'Network.webSocketFrameSent' &&
          Buffer.from(event.params.response.payloadData, 'base64')[3] === 8,
      ),
      'the menu authenticates with a preparation request',
    );
    const preparedSockets = c.events.filter(
      (event) => event.method === 'Network.webSocketCreated',
    ).length;

    await openMenuScreen('settings');
    assert.equal(
      await check(
        `[...document.querySelectorAll('[data-bindings] > *')].find(row => row.textContent.startsWith('Target next object')).textContent.trim()`,
      ),
      'Target next objectt',
      'targeting appears in Settings with T as its default',
    );
    assert.equal(
      await check(
        `[...document.querySelectorAll('[data-bindings] > *')].find(row => row.textContent.startsWith('Toggle movement telemetry')).textContent.trim()`,
      ),
      'Toggle movement telemetryv',
      'telemetry appears in Settings with V as its default',
    );
    assert(
      await check(`(() => {
      const groups = [...document.querySelectorAll('.ui-binding-modes')];
      const expected = ${JSON.stringify(bindingEntries.filter(([, binding]) => hasBindingMode(binding)).map(([label, binding]) => [label, bindingModeLabel(binding.mode)]))};
      return groups.length === expected.length && groups.every((group, index) => {
        const buttons = [...group.querySelectorAll('button')];
        const boxes = buttons.map(button => button.getBoundingClientRect());
        return group.nextElementSibling?.tagName === 'BUTTON' &&
          group.closest('[data-action-group]').firstElementChild.textContent === expected[index][0] &&
          buttons.map(button => button.textContent).join('/') === 'Hold/Toggle' &&
          buttons.find(button => button.getAttribute('aria-pressed') === 'true').textContent === expected[index][1] &&
          boxes.slice(1).every((box, i) => Math.abs(box.left - boxes[i].right + 2) < 0.1);
      });
    })()`),
      'module bindings have two modes with two-pixel overlaps and correct defaults',
    );
    await click('.ui-binding-modes button');
    assert(
      await check(
        `document.querySelector('.ui-binding-modes button').getAttribute('aria-pressed') === 'true' && JSON.parse(localStorage.getItem('unicorn-controls'))[4][1] === 0`,
      ),
      'choosing a mode updates and saves it',
    );
    await click('.ui-binding-modes button:last-child');
    await check(`document.querySelector('#controls-panel').scrollTo(0, 0)`);
    await capture('settings');
    await check(
      `document.querySelector('[data-module-bindings]').scrollIntoView()`,
    );
    await capture('module-bindings');
    assert(
      await check(
        `document.querySelector('#controls-panel').scrollWidth <= document.querySelector('#controls-panel').clientWidth`,
      ),
      'module controls fit without horizontal scrolling',
    );
    const settingsLayout = await check(`(() => {
      const bounds = element => {
        const box = element.getBoundingClientRect();
        return [box.x, box.y, box.width, box.height];
      };
      const panel = document.querySelector('.ui-settings');
      const content = document.querySelector('#controls-panel');
      return [bounds(panel), bounds(panel.querySelector('header')), bounds(panel.querySelector('nav')), bounds(content)];
    })()`);

    assert(
      Math.abs(
        settingsLayout[3][2] - Math.min(settingsLayout[0][2] - 80, 600),
      ) < 1,
      'controls use the shared settings width capped at 600px',
    );
    assert(
      await check(
        `(() => {
          const panel = document.querySelector('#controls-panel');
          const bounds = [...panel.children].map(element => element.getBoundingClientRect());
          return bounds.slice(1).every((box, index) => Math.abs(box.top - bounds[index].bottom - 16 - parseFloat(getComputedStyle(panel.children[index + 1]).marginTop)) < 1)
            && getComputedStyle(panel.querySelector('[command="--reset"]')).marginTop === '0px';
        })()`,
      ),
      'the controls grid spaces instructions, bindings and reset without button margins',
    );
    assert(
      await check(
        `document.querySelector('#settings h2').textContent === 'Settings' && getComputedStyle(document.querySelector('#settings h2')).textTransform === 'uppercase'`,
      ),
      'settings uses readable source text and CSS uppercase styling',
    );
    assert(
      await check(
        `getComputedStyle(document.querySelector('[data-bindings] button')).textTransform === 'uppercase'`,
      ),
      'binding buttons display uppercase without changing their source text',
    );
    await checkScreen();
    await check(
      `document.querySelector('[data-bindings] > :last-child button').focus()`,
    );
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement === document.querySelector('[data-module-bindings] > :first-child').querySelectorAll('button')[2]`,
      ),
      'Down from the final ship binding reaches the first module binding',
    );
    await pressKey('ArrowUp');
    assert(
      await check(
        `document.activeElement === document.querySelector('[data-bindings] > :last-child button')`,
      ),
      'Up from the first module control returns to Ship controls',
    );
    const modeRow = '[data-module-bindings] > div:has(.ui-binding-modes)';
    const modeRows = await check(
      `document.querySelectorAll('${modeRow}').length`,
    );

    for (const column of [0, 1, 2]) {
      await check(
        `document.querySelectorAll('${modeRow}')[0].querySelectorAll('button')[${column}].focus()`,
      );

      for (let row = 1; row < modeRows; row++) {
        await pressKey('ArrowDown');
        assert(
          await check(
            `document.activeElement === document.querySelectorAll('${modeRow}')[${row}].querySelectorAll('button')[${column}]`,
          ),
          `Down retains column ${column} between module rows`,
        );
      }

      for (let row = modeRows - 2; row >= 0; row--) {
        await pressKey('ArrowUp');
        assert(
          await check(
            `document.activeElement === document.querySelectorAll('${modeRow}')[${row}].querySelectorAll('button')[${column}]`,
          ),
          `Up retains column ${column} between module rows`,
        );
      }
    }

    await check(
      `document.querySelector('[data-module-bindings] > :first-child button').focus()`,
    );

    for (const column of [1, 2]) {
      await pressKey('ArrowRight');
      assert(
        await check(
          `document.activeElement === document.querySelector('[data-module-bindings] > :first-child').querySelectorAll('button')[${column}]`,
        ),
        'Right moves across the module row',
      );
    }

    await pressKey('ArrowRight');
    assert(
      await check(
        `document.activeElement === document.querySelector('[data-module-bindings] > :first-child').querySelectorAll('button')[2]`,
      ),
      'Right stops at the end of a module row',
    );

    for (const column of [1, 0]) {
      await pressKey('ArrowLeft');
      assert(
        await check(
          `document.activeElement === document.querySelector('[data-module-bindings] > :first-child').querySelectorAll('button')[${column}]`,
        ),
        'Left moves across the module row',
      );
    }

    await check(
      `[...[...document.querySelectorAll('${modeRow}')].at(-1).querySelectorAll('button')].at(-1).focus()`,
    );
    await pressKey('ArrowDown');
    assert(
      await check(`(() => {
        const row = document.querySelector('[data-module-bindings] > :last-child');
        return row.firstElementChild.textContent === 'Thrust booster'
          && row.querySelectorAll('button').length === 1
          && row.querySelector('button') === document.activeElement;
      })()`),
      'Down reaches the momentary Boost module binding without mode buttons',
    );
    await pressKey('ArrowUp');
    assert(
      await check(
        `document.activeElement === [...[...document.querySelectorAll('${modeRow}')].at(-1).querySelectorAll('button')].at(-1)`,
      ),
      'Up from Boost returns to the previous module binding',
    );
    await pressKey('ArrowDown');
    await pressKey('ArrowDown');
    assert(
      await check(`document.activeElement.matches('[command="--reset"]')`),
    );

    const heldModes =
      '.ui-binding-modes:has(button:first-child[aria-pressed="true"])';

    await check(`(() => {
      document.querySelector('[command="--back"]').focus();
      document.querySelector('${heldModes}').scrollIntoView({ block: 'center' });
    })()`);

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 0,
      y: 0,
    });

    const topModeAtBorder = () =>
      check(`(() => {
      const group = document.querySelector('${heldModes}');
      const hold = group.querySelector('button');
      const box = hold.getBoundingClientRect();
      return document.elementFromPoint(box.right - 1, box.y + box.height / 2)?.textContent;
    })()`);

    assert.equal(
      await topModeAtBorder(),
      'Hold',
      'the pressed Hold button paints above its unpressed neighbor at their shared border',
    );
    await check(`document.querySelector('${heldModes} button').focus()`);
    await pressKey('Tab');
    assert(
      await check(
        `document.activeElement.matches('${heldModes} button:last-child:focus-visible')`,
      ),
    );
    assert.equal(
      await topModeAtBorder(),
      'Toggle',
      'keyboard focus paints the unpressed Toggle button above the pressed Hold button',
    );
    await check(`document.querySelector('[command="--back"]').focus()`);
    await hover(`${heldModes} button:last-child`);
    assert.equal(
      await topModeAtBorder(),
      'Toggle',
      'hover paints the unpressed Toggle button above the pressed Hold button',
    );
    await check('document.activeElement.blur()');
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement === document.querySelector('[commandfor="controls-panel"]')`,
      ),
      'arrow navigation starts in the submenu navigation group',
    );
    const graphicsBox = await check(`(() => {
    const box = document.querySelector('[commandfor="graphics-panel"]').getBoundingClientRect();
    return [box.x + box.width / 2, box.y + box.height / 2];
  })()`);

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: graphicsBox[0],
      y: graphicsBox[1],
    });

    assert(
      await check(
        `document.activeElement === document.querySelector('[commandfor="controls-panel"]')`,
      ),
      'hovering a submenu item preserves the previously focused item',
    );

    const readTabStyle = async () => {
      await waitFor(
        `getComputedStyle(document.querySelector('[commandfor="graphics-panel"]')).borderBottomColor === 'rgb(238, 238, 255)'`,
        'the tab underline finishes its hover or focus transition',
      );
      return check(`(() => {
    const style = getComputedStyle(document.querySelector('[commandfor="graphics-panel"]'));
    return [style.outlineStyle, style.borderBottomWidth, style.borderBottomColor];
  })()`);
    };

    const hoverTab = await readTabStyle();

    assert.deepEqual(hoverTab, ['none', '3px', 'rgb(238, 238, 255)']);

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 0,
      y: 0,
    });

    for (const tab of ['controls', 'graphics']) {
      await check(
        `document.querySelector('[commandfor="${tab}-panel"]').focus()`,
      );
      await pressKey('ArrowUp');
      assert(
        await check(`document.activeElement.matches('[command="--back"]')`),
        `Up from the ${tab} tab moves to Back`,
      );
      await check(
        `document.querySelector('[commandfor="${tab}-panel"]').focus()`,
      );
      await pressKey('ArrowDown');
      assert(
        await check(
          `document.activeElement === document.querySelector('[data-bindings] button')`,
        ),
        `Down from the ${tab} tab moves to the selected Controls panel`,
      );
    }

    await pressKey('ArrowUp');
    assert(
      await check(
        `document.activeElement.matches('[commandfor="controls-panel"]')`,
      ),
    );
    await pressKey('ArrowUp');
    assert(await check(`document.activeElement.matches('[command="--back"]')`));
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement.matches('[commandfor="controls-panel"]')`,
      ),
    );

    await check(
      `document.querySelector('[commandfor="controls-panel"]').focus()`,
    );
    await pressKey('ArrowLeft');
    assert(
      await check(
        `document.activeElement.matches('[commandfor="controls-panel"]')`,
      ),
      'Left stops at Controls',
    );
    await pressKey('ArrowRight');
    assert(
      await check(
        `document.activeElement.matches('[commandfor="graphics-panel"]')`,
      ),
      'Right moves from Controls to Graphics',
    );
    await pressKey('ArrowRight');
    assert(
      await check(
        `document.activeElement === document.querySelector('[commandfor="graphics-panel"]') && document.activeElement.matches(':focus-visible')`,
      ),
      'Right stops at Graphics and retains visible keyboard focus',
    );
    assert.deepEqual(
      await readTabStyle(),
      hoverTab,
      'keyboard focus uses the same visible underline as hover',
    );
    assert(
      await check(
        `getComputedStyle(document.querySelector('[commandfor="controls-panel"]')).borderBottomColor !== getComputedStyle(document.querySelector('[commandfor="graphics-panel"]')).borderBottomColor`,
      ),
      'the selected tab remains visually distinct from the focused tab',
    );
    assert(
      await check(
        `document.querySelector('[commandfor="controls-panel"]').getAttribute('aria-current') === 'page'`,
      ),
      'moving focus does not change selection',
    );
    await pressKey('Enter');

    assert(
      await check(
        `document.querySelector('[commandfor="graphics-panel"]').getAttribute('aria-current') === 'page'`,
      ),
      'Enter selects the focused section',
    );
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement.matches('[name="graphic"][value="0"]')`,
      ),
    );
    await pressKey('ArrowUp');
    assert(
      await check(
        `document.activeElement.matches('[commandfor="graphics-panel"]')`,
      ),
      'Up from the Graphics panel returns to its selected tab',
    );
    await pressKey('ArrowUp');
    assert(await check(`document.activeElement.matches('[command="--back"]')`));
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement.matches('[commandfor="graphics-panel"]')`,
      ),
      'Down from Back returns to the selected Graphics tab',
    );
    await pressKey('ArrowDown');

    for (const selector of [
      '[name="graphic"][value="1"]',
      '[name="graphic"][value="2"]',
      '[name="backdrop-blur"]',
      '[name="hide-ui"]',
      '[name="renderer"]',
      '[name="resolution"]',
      '[name="hud-resolution"]',
    ]) {
      await pressKey('ArrowDown');
      assert(
        await check(`document.activeElement.matches('${selector}')`),
        `Down reaches ${selector} in the Graphics panel`,
      );
    }

    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.matches('[name="resolution"]')`),
    );
    await check(`document.querySelector('[name="renderer"]').focus()`);
    await pressKey('Enter');
    await pressKey('ArrowDown');
    await pressKey('Enter');
    assert(
      await check(
        `document.querySelector('[name="renderer"]').value === 'webgl'`,
      ),
      'an open graphics selector still accepts arrow keys to change its value',
    );
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement.matches('[name="resolution"]') && document.querySelector('[name="renderer"]').value === 'webgl'`,
      ),
      'closing a graphics selector restores arrow navigation without changing the selection',
    );
    await check(
      `document.querySelector('[name="renderer"]').value = 'canvas'; document.querySelector('[name="renderer"]').dispatchEvent(new Event('change', { bubbles: true }))`,
    );
    await checkScreen();
    assert.equal(
      await check(
        `document.querySelectorAll('#graphics-panel [name="graphic"]').length`,
      ),
      3,
      'the indexed graphics preferences remain starfield, clouds, and sparkles',
    );
    assert.equal(
      await check(`document.querySelector('[name="backdrop-blur"]').checked`),
      true,
      'backdrop blur defaults to on',
    );

    for (const enabled of [false, true]) {
      await check(
        `document.querySelector('[name="backdrop-blur"]').checked = ${enabled}; document.querySelector('[name="backdrop-blur"]').dispatchEvent(new Event('change', { bubbles: true }));`,
      );
      assert.equal(
        await check(`localStorage.getItem('unicorn-backdrop-blur')`),
        String(enabled),
      );
      assert.equal(
        await check(
          `document.querySelector('.hud').style.getPropertyValue('--ui-backdrop-filter')`,
        ),
        enabled ? 'blur(4px)' : 'none',
        'blur changes apply immediately',
      );
    }

    assert.deepEqual(
      await check(
        `[...document.querySelector('[name="renderer"]').options].map(option => option.value)`,
      ),
      ['canvas', 'webgl'],
      'either renderer is available independently of browser',
    );
    await check(
      `document.querySelector('[name="renderer"]').value = 'webgl'; document.querySelector('[name="renderer"]').dispatchEvent(new Event('change', { bubbles: true }));`,
    );
    assert.equal(
      await check(`localStorage.getItem('unicorn-renderer')`),
      'webgl',
    );
    assert(
      await check(
        `document.querySelector('.ui-status').textContent.includes('Reload')`,
      ),
    );
    await check(
      `document.querySelector('[name="renderer"]').value = 'canvas'; document.querySelector('[name="renderer"]').dispatchEvent(new Event('change', { bubbles: true }));`,
    );
    assert.equal(
      await check(`document.querySelector('[name="hud-resolution"]').value`),
      'native',
      'HUD defaults to native display resolution',
    );

    for (const value of ['world', 'native']) {
      await check(
        `document.querySelector('[name="hud-resolution"]').value = '${value}'; document.querySelector('[name="hud-resolution"]').dispatchEvent(new Event('change', { bubbles: true }));`,
      );
      assert.equal(
        await check(`localStorage.getItem('unicorn-native-hud')`),
        String(value === 'native'),
        'HUD resolution persists independently of world settings',
      );
    }

    assert(
      await check(`(() => {
    const selected = getComputedStyle(document.querySelector('[commandfor="graphics-panel"]'));
    const other = getComputedStyle(document.querySelector('[commandfor="controls-panel"]'));
    return selected.borderBottomColor !== other.borderBottomColor && selected.color !== other.color && selected.webkitTextStrokeWidth === '0px';
  })()`),
      'selected tabs have an accent underline and text without the light-text stroke',
    );
    assert.equal(
      await check(`document.querySelector('[name="hide-ui"]').checked`),
      false,
      'Hide UI defaults to off',
    );
    await check(`document.querySelector('[name="hide-ui"]').click()`);
    assert(
      await check(
        `getComputedStyle(document.querySelector('.hud-panels')).opacity === '0' && getComputedStyle(document.querySelector('.hud')).opacity === '1' && getComputedStyle(document.querySelector('.ui-settings')).opacity === '1' && document.querySelector('[name="hide-ui"]').checked && localStorage.getItem('unicorn-hide-ui') === 'true'`,
      ),
      'Hide UI makes only the in-game HUD transparent while settings stay visible',
    );
    await check(`document.querySelector('[name="hide-ui"]').click()`);
    assert.equal(
      await check(
        `getComputedStyle(document.querySelector('.hud-panels')).opacity`,
      ),
      '1',
      'settings can restore the in-game HUD',
    );
    await capture('graphics');
    assert(
      (await check(
        `document.querySelector('#graphics-panel').getBoundingClientRect().width`,
      )) === settingsLayout[3][2],
      'graphics and controls use the same content width',
    );
    assert.deepEqual(
      await check(`['.ui-settings', '.ui-settings header', '.ui-settings .ui-tabs'].map(selector => {
      const box = document.querySelector(selector).getBoundingClientRect();
      return [box.x, box.y, box.width, box.height];
    })`),
      settingsLayout.slice(0, 3),
      'settings stays fixed when switching between panels',
    );
    await click('[name="graphic"][value="1"]');
    assert(
      await check(
        `JSON.parse(localStorage.getItem('unicorn-graphics'))[1] === false`,
      ),
    );
    assert.equal(
      await check(
        `JSON.parse(localStorage.getItem('unicorn-graphics')).length`,
      ),
      4,
      'graphics saves no glow preference',
    );
    await check(
      `document.querySelector('[name="resolution"]').value = '0.5'; document.querySelector('[name="resolution"]').dispatchEvent(new Event('change', {bubbles:true}));`,
    );
    assert(
      await check(`document.querySelector('#canvas').width === 640`),
      'resolution applies immediately',
    );
    assert(
      await check(`(() => {
        const canvas = document.querySelector('.background-layer');
        return canvas && canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data.some(value => value);
      })()`),
      'the prepared menu redraws its background after graphics changes',
    );
    await check(
      `document.querySelector('[name="resolution"]').value = '1'; document.querySelector('[name="resolution"]').dispatchEvent(new Event('change', {bubbles:true}));`,
    );
    await click('[commandfor="controls-panel"]');
    await click('[data-bindings] button');
    assert(
      await check(`document.querySelector('#change-binding').open`),
      'rebinding opens a modal dialog',
    );
    assert(
      await check(
        `document.querySelector('#binding-prompt').textContent === 'Press a new key for Forward thrust.'`,
      ),
      'dialog names the control being rebound',
    );
    await pressKey('ArrowLeft');
    assert(
      await check(
        `document.querySelector('#change-binding').open && document.querySelector('#change-binding .ui-status').textContent.includes('Turn left')`,
      ),
      'conflicting keys keep the dialog open with feedback',
    );
    await pressKey('Shift');
    assert(
      await check(
        `document.querySelector('#change-binding').open && document.querySelector('#change-binding .ui-status').textContent.includes('Thrust boost')`,
      ),
      'Shift participates in normal binding conflict checks',
    );
    await pressKey('Alt');
    assert(
      await check(
        `document.querySelector('#change-binding').open && document.querySelector('#change-binding .ui-status').textContent.includes('reserved')`,
      ),
      'reserved keys keep the dialog open',
    );

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyDown',
      key: 'q',
      code: 'KeyQ',
    });

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyUp',
      key: 'q',
      code: 'KeyQ',
    });

    assert(
      await check(
        `document.querySelector('[data-bindings] button').textContent === 'q'`,
      ),
    );
    assert(
      await check(
        `!document.querySelector('#change-binding').open && JSON.parse(localStorage.getItem('unicorn-controls'))[0][0][0] === 'q'`,
      ),
      'a valid key is persisted and closes the dialog',
    );
    assert(
      await check(`(() => {
        const buttons = [...document.querySelectorAll('[data-bindings] button')];
        return buttons.every(button => {
          return button.clientWidth > 0 && button.clientHeight > 0 &&
            button.scrollWidth <= button.clientWidth &&
            button.scrollHeight <= button.clientHeight;
        });
      })()`),
      'binding buttons fit their labels without clipping',
    );

    await click('[data-bindings] button');
    await pressKey('Escape');
    assert(
      await check(
        `!document.querySelector('#change-binding').open && document.querySelector('[data-bindings] button').textContent === 'q' && !document.querySelector('[commandfor="controls-panel"]').closest('.ui-settings').hidden`,
      ),
      'Escape cancels only the dialog without changing the binding or leaving settings',
    );
    await pressKey('Enter');
    assert(
      await check(`document.querySelector('#change-binding').open`),
      'native keyboard activation can reopen the dialog',
    );
    await click('#change-binding button');
    assert(
      await check(
        `!document.querySelector('#change-binding').open && document.querySelector('[data-bindings] button').textContent === 'q'`,
      ),
      'Cancel preserves the current binding',
    );
    await click('[command="--reset"]');
    await click('[data-bindings] button');
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.querySelector('[data-bindings] button').textContent === '↓'`,
      ),
      'key capture takes precedence over arrow navigation',
    );
    await click('[command="--reset"]');
    const targetingIndex = await check(`(() => {
      const rows = [...document.querySelectorAll('[data-bindings] > *')];
      const index = rows.findIndex(row => row.textContent.startsWith('Target next object'));
      rows[index].querySelector('button').setAttribute('data-target-binding', '');
      return JSON.parse(localStorage.getItem('unicorn-controls')).findIndex(([keys]) => keys.includes('t'));
    })()`);

    await click('[data-target-binding]');
    await pressKey('n');
    assert.equal(
      await check(
        `JSON.parse(localStorage.getItem('unicorn-controls'))[${targetingIndex}][0][0]`,
      ),
      'n',
      'targeting can be rebound and saved',
    );
    await click('[command="--back"]');
    await openMenuScreen('saves');
    await check(`document.querySelector('[data-import-id]').focus()`);
    await hover('[data-import] [type="submit"]');
    assert(
      await check(
        `document.activeElement === document.querySelector('[data-import-id]')`,
      ),
      'hovering a button preserves text-entry focus',
    );

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 10,
      y: 10,
    });

    assert(
      await check(
        `document.activeElement === document.querySelector('[data-import-id]')`,
      ),
      'hovering the page background preserves text-entry focus',
    );

    await capture('saves');
    assert(
      await check(
        `!document.querySelector('[commandfor="clear-save"][command="show-modal"]').disabled`,
      ),
    );
    const revealWidth = await check(
      `document.querySelector('[command="--reveal"]').getBoundingClientRect().width`,
    );

    await click('[command="--reveal"]');
    assert(
      await check(`(() => {
        const button = document.querySelector('[command="--reveal"]');
        const [show, hide] = button.querySelectorAll('span');
        return document.querySelector('[data-private-id]').type === 'text'
          && button.getAttribute('aria-pressed') === 'true'
          && getComputedStyle(show).opacity === '0'
          && getComputedStyle(hide).opacity === '1';
      })()`),
      'revealing the ID exposes only the Hide label',
    );
    assert.equal(
      await check(
        `document.querySelector('[command="--reveal"]').getBoundingClientRect().width`,
      ),
      revealWidth,
      'the reveal button keeps its width when its label changes',
    );
    await click('[command="--reveal"]');
    assert(
      await check(`(() => {
        const button = document.querySelector('[command="--reveal"]');
        const [show, hide] = button.querySelectorAll('span');
        return document.querySelector('[data-private-id]').type === 'password'
          && button.getAttribute('aria-pressed') === 'false'
          && getComputedStyle(show).opacity === '1'
          && getComputedStyle(hide).opacity === '0';
      })()`),
      'hiding the ID exposes only the Reveal label',
    );
    await check(`Object.defineProperty(navigator, 'clipboard', {
      configurable: true, value: { writeText: async () => { throw Error(); } }
    })`);
    await click('[command="--copy"]');
    await waitFor(
      `document.querySelector('.ui-status').textContent.includes('Copy is unavailable')`,
      'a failed copy offers manual selection',
    );
    assert(
      await check(`document.querySelector('[data-private-id]').type === 'text'
        && getComputedStyle(document.querySelector('[command="--reveal"] span:last-child')).opacity === '1'`),
      'manual copying reveals the ID and updates the button label',
    );
    await check(`delete navigator.clipboard`);
    await click('[command="--reveal"]');

    for (const action of ['--copy', 'show-modal', '--reveal']) {
      for (const [arrow, target] of [
        ['ArrowUp', 'private-id'],
        ['ArrowDown', 'import-id'],
      ]) {
        await check(`document.querySelector('[command="${action}"]').focus()`);
        await pressKey(arrow);
        assert(
          await check(`document.activeElement.matches('[data-${target}]')`),
          `${arrow} moves vertically past the Saves action row from ${action}`,
        );
      }
    }

    await check(`document.querySelector('[command="--copy"]').focus()`);

    for (const action of ['show-modal', '--reveal']) {
      await pressKey('ArrowRight');
      assert(
        await check(`document.activeElement.matches('[command="${action}"]')`),
      );
    }

    for (const action of ['show-modal', '--copy']) {
      await pressKey('ArrowLeft');
      assert(
        await check(`document.activeElement.matches('[command="${action}"]')`),
      );
    }

    await check(
      `document.querySelector('[data-import] [type="submit"]').focus()`,
    );
    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.matches('[data-import-id]')`),
      'Up moves from Verify to the import field',
    );
    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.matches('[command="--copy"]')`),
      'Up enters the Saves action row once',
    );
    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.matches('[data-private-id]')`),
      'Up moves to the saved private ID field',
    );
    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.matches('[command="--back"]')`),
      'Up moves from the saved private ID field to Back',
    );
    await pressKey('ArrowDown');
    assert(await check(`document.activeElement.matches('[data-private-id]')`));
    await pressKey('ArrowDown');
    assert(await check(`document.activeElement.matches('[command="--copy"]')`));
    await pressKey('ArrowDown');
    assert(await check(`document.activeElement.matches('[data-import-id]')`));
    await check(
      `document.activeElement.value = 'abcd'; document.activeElement.setSelectionRange(2, 2)`,
    );
    await pressKey('ArrowLeft');
    assert(
      await check(`document.activeElement.matches('[data-import-id]')
        && document.activeElement.selectionStart === 1`),
      'Left continues to move the text cursor in the import field',
    );
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement.matches('[data-import] [type="submit"]')`,
      ),
    );
    await check(
      `document.querySelector('[data-import-id]').value = 'invalid'; document.querySelector('[data-import]').requestSubmit()`,
    );
    await pause(100);
    assert(
      await check(
        `document.querySelector('[data-import-status]').textContent.includes('valid private ID')`,
      ),
    );
    await click('[command="--back"]');
    await openMenuScreen('credits');
    assert(
      await check(
        `document.querySelector('a[href="mailto:burntcustard@gmail.com"]').getClientRects().length > 0`,
      ),
    );
    await capture('credits');
    await click('[command="--back"]');

    const pilotName = `UI${crypto.randomUUID().slice(0, 8)}`;
    const unicodeName = `${pilotName}🦄<&`;
    const playEvents = c.events.length;

    await click('[command="--play"]');
    await waitFor(
      `!!document.querySelector('#profile-name')`,
      'first Play opens profile creation',
    );
    assert.equal(
      await check('window.gameFrames || 0'),
      0,
      'profile creation waits before entering the world',
    );
    assert(
      await check(
        `document.activeElement === document.querySelector('#profile-name')`,
      ),
      'profile input receives keyboard focus',
    );
    await pressKey('ArrowDown');
    assert(
      await check(
        `document.activeElement.matches('.ui-profile [type="submit"]')`,
      ),
      'Down moves from the profile input to Play',
    );
    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.matches('#profile-name')`),
      'Up returns from Play to the profile input',
    );
    await check(`(() => {
      const input = document.querySelector('#profile-name');
      input.value = '🦄'.repeat(17);
      input.dispatchEvent(new Event('input'));
    })()`);
    assert(
      await check(`!document.querySelector('#profile-name').checkValidity()`),
      '17 Unicode characters are rejected',
    );
    await check(`(() => {
      const input = document.querySelector('#profile-name');
      input.value = '🦄'.repeat(16);
      input.dispatchEvent(new Event('input'));
    })()`);
    assert(
      await check(`document.querySelector('#profile-name').checkValidity()`),
      '16 Unicode characters are accepted',
    );
    await check(`(() => {
      const input = document.querySelector('#profile-name');
      input.value = ${JSON.stringify(unicodeName)};
      input.dispatchEvent(new Event('input'));
    })()`);
    await capture('profile');
    await pressKey('Enter');
    await pause(6500);
    assert.equal(
      c.events
        .slice(playEvents)
        .filter(
          (event) =>
            event.method === 'Network.webSocketFrameSent' &&
            Buffer.from(event.params.response.payloadData, 'base64')[3] === 9,
        ).length,
      1,
      'Play sends one world-entry request on the prepared connection',
    );
    assert.equal(
      c.events.filter((event) => event.method === 'Network.webSocketCreated')
        .length,
      preparedSockets,
      'Play reuses the prepared connection',
    );
    assert(await check('window.gameFrames > 0'), 'Play starts the game loop');
    assert.equal(
      await check('window.audioContexts'),
      1,
      'Play reuses the audio context before the first flight control',
    );
    await waitFor(
      `document.querySelector('#connection-status').hidden`,
      'game connection stays available after profile creation',
    );
    assert(
      await check(`document.querySelector('.hud-telemetry').hidden`),
      'telemetry starts disabled',
    );
    await pressKey('v');
    await waitFor(
      `!document.querySelector('.hud-telemetry').hidden && document.querySelector('.hud-telemetry .telemetry-player')?.textContent.includes('Pos ')`,
      'telemetry shortcut enables production simulation readouts',
    );
    assert(
      await check(`(() => {
        const text = document.querySelector('.hud-telemetry').textContent;
        return ['Frame time ', 'Render time (CPU) ', 'Scale ', 'Offset pos ', 'Screen pos '].every(label => text.includes(label)) && !text.includes('NaN');
      })()`),
      'production telemetry exposes timing, CSS viewport transform, and rendered player pose',
    );
    assert(
      await check(`['simulation', 'rendered'].every(section => {
        const root = document.querySelector('.telemetry-' + section);
        return root.querySelector('strong') && ['Pos ', 'Rotation '].every(label => root.querySelector('.telemetry-player').textContent.includes(label));
      })`),
      'production telemetry groups simulation and rendered player poses under bold headings',
    );
    await capture('telemetry');
    await pressKey('Escape');
    await waitFor(
      `document.querySelector('.ui-main:not([hidden])') && document.querySelector('.hud-panels').hidden`,
      'opening the main menu hides the shared in-game HUD container',
    );
    assert(
      await check(`(() => {
        const panel = document.querySelector('.hud-telemetry');
        return !panel.hidden && panel.parentElement === document.querySelector('.hud-panels') && !panel.getClientRects().length;
      })()`),
      'menu visibility hides enabled telemetry together with the other HUD panels',
    );
    await pressKey('Escape');
    await waitFor(
      `!document.querySelector('.hud-panels').hidden && !document.querySelector('.hud-telemetry').hidden && document.querySelector('.hud-telemetry').getClientRects().length > 0 && document.querySelector('.chat-panel:not([hidden])')`,
      'resuming restores chat and enabled telemetry without toggling it again',
    );
    await pressKey('v', { repeat: true });
    assert(
      !(await check(`document.querySelector('.hud-telemetry').hidden`)),
      'key repeat does not toggle telemetry',
    );

    for (const tag of ['input', 'textarea', 'div']) {
      await check(`(() => {
        const input = document.createElement('${tag}');
        input.id = 'telemetry-typing-test';
        if ('${tag}' === 'div') input.contentEditable = 'true';
        document.body.append(input);
        input.focus();
      })()`);
      await pressKey('v');
      assert(
        !(await check(`document.querySelector('.hud-telemetry').hidden`)),
        `${tag} typing suppresses telemetry`,
      );
      await check(`document.querySelector('#telemetry-typing-test').remove()`);
    }

    await pressKey('Enter');
    await waitFor(
      `document.activeElement?.matches('.chat-panel input')`,
      'chat opens for telemetry keyboard check',
    );
    await pressKey('v');
    assert(
      !(await check(`document.querySelector('.hud-telemetry').hidden`)),
      'chat typing suppresses telemetry',
    );
    await pressKey('Escape');
    await pressKey('v');
    assert(
      await check(`document.querySelector('.hud-telemetry').hidden`),
      'telemetry shortcut disables the panel',
    );
    await check(`(() => {
      window.targetLabels = [];
      window.targetAlphas = [];
      const isHud = canvas => canvas.id === 'canvas' || canvas.classList.contains('foreground-hud');
      const paths = new WeakMap();
      const labels = new WeakMap();
      const moveTo = Path2D.prototype.moveTo;
      Path2D.prototype.moveTo = function(x, y) {
        if (!paths.has(this)) paths.set(this, []);
        paths.get(this).push([x, y]);
        return moveTo.call(this, x, y);
      };
      const stroke = CanvasRenderingContext2D.prototype.stroke;
      CanvasRenderingContext2D.prototype.stroke = function(...args) {
        const path = args[0];
        const points = paths.get(path);
        if (isHud(this.canvas) && this.strokeStyle === '#ee66ff' && points?.length === 6) {
          const transform = this.getTransform();
          const screenPoints = points.map(([x, y]) => new DOMPoint(x, y).matrixTransform(transform));
          window.targetBox = [Math.min(...screenPoints.map(p => p.x)), Math.max(...screenPoints.map(p => p.x)), Math.min(...screenPoints.map(p => p.y)), Math.max(...screenPoints.map(p => p.y))];
          window.targetAlphas.push(this.globalAlpha);
          if (this.globalAlpha === 0.9) window.targetLabelPending = true;
        }
        return stroke.apply(this, args);
      };
      const fillText = CanvasRenderingContext2D.prototype.fillText;
      CanvasRenderingContext2D.prototype.fillText = function(...args) {
        if (!isHud(this.canvas)) labels.set(this.canvas, args[0]);
        if (isHud(this.canvas) && window.targetLabelPending) {
          window.targetLabels.push(args[0]);
          window.targetLabelPending = false;
        }
        return fillText.apply(this, args);
      };
      const drawImage = CanvasRenderingContext2D.prototype.drawImage;
      CanvasRenderingContext2D.prototype.drawImage = function(...args) {
        const label = labels.get(args[0]);
        if (isHud(this.canvas) && window.targetLabelPending && label) {
          window.targetLabels.push(label);
          window.targetLabelPending = false;
        }
        return drawImage.apply(this, args);
      };
    })()`);
    await pressKey('t');
    await pause(100);
    assert.equal(
      await check('window.targetLabels.length'),
      0,
      'rebinding removes T as a hidden target key',
    );
    let hoverPoint: number[];

    for (const y of [100, 300, 500, 700]) {
      for (const x of [100, 300, 500, 700, 900, 1100]) {
        await c.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
        await pause(40);

        if (await check('!!window.targetBox')) {
          hoverPoint = [x, y];
          break;
        }
      }

      if (hoverPoint) break;
    }

    assert(hoverPoint, 'hover finds a visible world object');
    assert.equal(
      await check('window.targetLabels.length'),
      0,
      'hover hides names',
    );
    assert(
      await check('window.targetAlphas.every(alpha => alpha === 0.5)'),
      'hover corners use 50 percent opacity',
    );
    await capture('world-hover');

    for (const type of ['mousePressed', 'mouseReleased']) {
      await c.send('Input.dispatchMouseEvent', {
        type,
        x: hoverPoint[0],
        y: hoverPoint[1],
        button: 'left',
        clickCount: 1,
      });
    }

    await waitFor(
      'window.targetLabels.length > 0',
      'click targeting shows the object name',
    );
    assert.equal(
      await check('window.targetAlphas.at(-1)'),
      0.9,
      'click targeting uses 90 percent opacity',
    );
    await capture('targeting');

    const worldSeed = Number(process.env.WORLD_SEED || 25);

    const galaxy = await exportSectorMap({
      worldSeed: Math.min(0xffffffff, Math.max(0, worldSeed)) >>> 0,
    });

    const startingSectorName = galaxy.sectors.find(
      ({ id }) => id === startingSectorId,
    )!.name;

    assert(
      await check(
        `document.querySelector('.hud-sector [data-sector]').textContent === ${JSON.stringify(startingSectorName)} && document.querySelectorAll('.hud-modules kbd').length > 0`,
      ),
      'live production flight HUD shows sector and fitted module shortcuts',
    );
    assert(
      await check(`(() => {
      const labels = [...document.querySelectorAll('.hud-modules kbd')];
      return labels.every(kbd => kbd.children.length === 0 && kbd.textContent.length > 0);
    })()`),
      'flight shortcuts show only their keys',
    );

    const countSectorMapRequests = () =>
      c.events.filter(
        (event) =>
          event.method === 'Network.webSocketFrameSent' &&
          event.params.response.opcode === 2 &&
          Buffer.from(event.params.response.payloadData, 'base64')[3] ===
            controlMessageIds.galacticMap,
      ).length;
    const sectorMapRequestsBeforeOpen = countSectorMapRequests();

    await check('document.activeElement.blur()');
    await pressKey('m');
    await waitFor(
      `document.querySelector('.sector-map-current')?.textContent === ${JSON.stringify(startingSectorName)} && document.querySelector('.sector-map-plot [role="status"]')?.hidden && document.querySelector('.sector-map-plot canvas')?.width > 1`,
      'M opens the Sector Map with the current sector',
    );
    assert(
      await check(`(() => {
        const button = document.querySelector('.sector-map-screen [command="--back"]');
        return button.closest('footer') && button.classList.contains('ui-control') &&
          button.querySelector('kbd').textContent === 'm' &&
          button.querySelector('span').textContent === 'Close';
      })()`),
      'Sector Map Close uses the shared footer keycap control',
    );
    assert(
      await check(`(() => {
        const canvas = document.querySelector('.sector-map-plot canvas');
        window.drawnSectorMapCanvas = canvas;
        const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
        return pixels.some((value, index) => index % 4 === 3 && value > 0);
      })()`),
      'the first Sector Map is painted',
    );
    const neighbor = galaxy.links
      .find(
        ({ sectors }) =>
          sectors.includes(startingSectorId) &&
          sectors.every((id) => galaxy.enabled.includes(id)),
      )!
      .sectors.find((id) => id !== startingSectorId);

    await check(`(() => {
      const dot = [...document.querySelectorAll('.sector-map-dots button')]
        .find(button => button.value === ${JSON.stringify(neighbor)});
      dot.click();
    })()`);
    await capture('selected-route');
    await pressKey('m');
    await waitFor(
      '!document.querySelector(".sector-map-screen")',
      'M closes the Sector Map',
    );
    await check(`(() => {
      const map = document.querySelector('.hud-map canvas').getContext('2d');
      const fillText = map.fillText;
      map.fillText = function (text, ...args) {
        if (this.fillStyle === '#ffaa33' && this.font.includes('Gemetric') && /^\\d+km$/.test(text)) {
          window.routeIndicatorDrawn = true;
          map.fillText = fillText;
        }
        return fillText.call(this, text, ...args);
      };
    })()`);
    await waitFor(
      'window.routeIndicatorDrawn',
      'the selected gate has an orange distance on the minimap',
    );
    await capture('route-indicator');

    await check(`addEventListener('keydown', (event) => {
      if (event.key !== 'm' || !event.isTrusted) return;
      const canvas = document.querySelector('.sector-map-plot canvas');
      window.sectorMapReusedCanvas = canvas === window.drawnSectorMapCanvas &&
        canvas.getClientRects().length > 0;
      delete window.drawnSectorMapCanvas;
    }, { capture: true, once: true });`);
    await pressKey('m');
    assert(
      await check('window.sectorMapReusedCanvas === true'),
      'M reopens the painted Sector Map canvas in the key event',
    );
    assert.equal(
      countSectorMapRequests(),
      sectorMapRequestsBeforeOpen,
      'opening the Sector Map needs no new network request',
    );
    await pressKey('m');
    await waitFor(
      '!document.querySelector(".sector-map-screen")',
      'M closes the reopened Sector Map',
    );

    assert(
      await check(`(() => {
        const root = document.querySelector('.hud-panels');
        return root.parentElement === document.querySelector('.hud') && document.querySelectorAll('.hud').length === 1 && !document.querySelector('#ui-root') &&
          !document.querySelector('.hud-instruments') &&
          ['.hud-modules', '.hud-stores', '.hud-credits', '.hud-target', '.hud-sector', '.hud-map'].every(selector => document.querySelector(selector).parentElement === root) &&
          document.querySelector('.chat-panel').parentElement === root &&
          ['.toast-notifications', '.center-notifications'].every(selector => document.querySelector(selector).parentElement === root.parentElement);
      })()`),
      'instruments and chat share a HUD container while notifications remain outside it',
    );

    await check(
      `document.querySelector('.hud-modules > button').setAttribute('data-cargo-shortcut', '')`,
    );
    const hatchActive = `document.querySelector('[data-cargo-shortcut]').getAttribute('aria-pressed') === 'true'`;

    await check('document.activeElement.blur()');

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyDown',
      key: 'h',
      code: 'KeyH',
    });

    assert(
      await check(`!(${hatchActive})`),
      'H does not toggle the hatch on keydown',
    );

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyUp',
      key: 'h',
      code: 'KeyH',
    });

    await waitFor(hatchActive, 'a short tap opens the hatch on keyup');

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyDown',
      key: 'h',
      code: 'KeyH',
    });

    await pause(600);
    await waitFor(
      hatchActive,
      'holding H preserves the open hatch while releasing cargo',
    );

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyUp',
      key: 'h',
      code: 'KeyH',
    });

    await pause(150);
    assert(
      await check(hatchActive),
      'releasing a completed hold does not toggle an open hatch',
    );

    await pressKey('h');
    await waitFor(`!(${hatchActive})`, 'a new short tap closes the hatch');

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyDown',
      key: 'h',
      code: 'KeyH',
    });

    assert(
      await check(`!(${hatchActive})`),
      'a pending hold keeps the closed hatch unchanged',
    );
    await pause(600);
    await waitFor(
      hatchActive,
      'a completed hold temporarily opens a closed hatch for cargo release',
    );

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyUp',
      key: 'h',
      code: 'KeyH',
    });

    await waitFor(
      `!(${hatchActive})`,
      'a completed hold leaves the hatch toggle off after keyup',
    );
    await pressKey('h');
    await waitFor(hatchActive, 'a new tap works after a consumed key release');
    await pressKey('h');
    await waitFor(`!(${hatchActive})`, 'another tap closes the hatch');

    const moduleButton = '.hud-modules > button';
    const beforeToggle = await check(
      `document.querySelector('${moduleButton}').getAttribute('aria-pressed')`,
    );

    await click(moduleButton);
    await waitFor(
      `document.querySelector('${moduleButton}').getAttribute('aria-pressed') !== '${beforeToggle}'`,
      'clicking a module shortcut updates predicted and replicated module state',
    );
    await pressKey('h');
    await waitFor(
      `document.querySelector('${moduleButton}').getAttribute('aria-pressed') === '${beforeToggle}'`,
      'keyboard and clickable module controls share state',
    );

    await hover('[data-store="fuel"] > .ui-tooltip');
    assert(
      await check(
        `getComputedStyle(document.querySelector('#hud-fuel-tooltip')).display === 'block' && document.querySelector('#hud-fuel-tooltip').textContent.includes(' L') && !document.querySelector('#hud-fuel-tooltip').textContent.includes('segment')`,
      ),
      'fuel icon reveals the exact fuel volume on hover',
    );
    await capture('hud-fuel-tooltip');

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 600,
      y: 400,
    });

    for (const [width, height] of [
      [1680, 942],
      [800, 700],
    ]) {
      await c.send('Emulation.setDeviceMetricsOverride', {
        width,
        height,
        deviceScaleFactor: 1,
        mobile: false,
      });

      await pause(250);
      assert(
        await check(`['.hud-modules', '.hud-stores', '.hud-credits', '.hud-target', '.hud-sector', '.hud-map'].every(selector => {
        const bounds = document.querySelector(selector).getBoundingClientRect();
        return bounds.left >= 0 && bounds.top >= 0 && bounds.right <= innerWidth && bounds.bottom <= innerHeight;
      })`),
        `flight instruments fit ${width}px viewport`,
      );

      assert(
        await checkPanelPadding(),
        `panels retain their intended padding at ${width}px`,
      );

      assert(
        await check(`(() => {
          const bars = document.querySelectorAll('.hud-stores .ui-power-track');
          return bars.length === 3 && Array.from(bars).every(bar => {
            const store = bar.closest('[data-store]').getBoundingClientRect();
            return bar.getBoundingClientRect().right <= store.right;
          });
        })()`),
        `all meters stay inside their instrument rows at ${width}px`,
      );

      await capture(`hud-${width}`);
    }

    await c.send('Emulation.setDeviceMetricsOverride', {
      width: 1280,
      height: 800,
      deviceScaleFactor: 1,
      mobile: false,
    });

    await pause(250);

    await check(
      `document.querySelector('#canvas').dispatchEvent(new PointerEvent('pointerleave')); window.targetLabels = []; window.targetAlphas = []`,
    );
    await waitFor(
      'window.targetLabels.length > 0',
      'leaving the canvas preserves targeted corners and name',
    );
    assert(
      await check('window.targetAlphas.every(alpha => alpha === 0.9)'),
      'leaving the canvas clears hover while preserving targeting opacity',
    );

    await check('window.targetLabels = []');
    await pressKey('n');
    await waitFor(
      'window.targetLabels.length > 0',
      'the rebound target key targets a world object',
    );
    await capture('docked');
    assert.equal(errors().length, 0, errors().join('\n'));
    const savedPlayerId = await check(`localStorage.getItem('playerToken')`);

    assert(savedPlayerId);

    const namedIdentity = await fetch('http://localhost:3000/api/identity', {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain' },
      body: savedPlayerId,
    }).then((response) => response.json());

    assert.equal(
      namedIdentity[0],
      unicodeName,
      'server stores the original Unicode profile name',
    );

    await c.send('Network.setBlockedURLs', { urls: ['*/api/identity'] });

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyDown',
      key: 'Escape',
      code: 'Escape',
    });

    await c.send('Input.dispatchKeyEvent', {
      type: 'keyUp',
      key: 'Escape',
      code: 'Escape',
    });

    await pause(800);
    await capture('saved-menu');
    assert.equal(
      await check(
        `document.querySelector('.ui-main [data-pilot]').textContent`,
      ),
      `${pilotName}□□&`,
      'main menu shows the saved profile with fallback glyphs',
    );
    await pressKey('Escape', { repeat: true });
    assert(
      await check(`!!document.querySelector('.ui-main')`),
      'holding Escape after opening the menu does not resume gameplay',
    );

    assert.deepEqual(
      await check(
        `Array.from(document.querySelectorAll('.ui-menu button')).filter(button => button.getClientRects().length).map(button => button.querySelector('span:not([data-trade-action])').textContent.trim())`,
      ),
      ['Resume', 'Settings', 'Credits', 'Disconnect'],
      'the running menu offers Disconnect instead of Saves',
    );
    assert(
      await check(`(() => {
      const hint = document.querySelector('[data-resume-hint]');
      return hint.getClientRects().length && hint.querySelector('kbd').textContent === 'Esc' && hint.textContent.trim().endsWith('Resume');
    })()`),
      'Escape hint offers Resume once the game is running',
    );
    assert(await check(`!document.querySelector('.ui-preview').hidden`));
    await checkShipPreview();

    const reopenMenu = async () => {
      await pause(100);

      await c.send('Input.dispatchMouseEvent', {
        type: 'mouseMoved',
        x: 640,
        y: 40,
      });

      if (await check(`Boolean(document.querySelector('.dock-screen'))`)) {
        await pressKey('Escape');
        await pause(800);
        assert(
          await check(`!document.querySelector('.dock-screen, .ui-main')`),
        );
      }

      await pressKey('Escape');
      assert(await check(`Boolean(document.querySelector('.ui-main'))`));
    };

    await pressKey('Escape');
    assert(
      await check(`!document.querySelector('.ui-main')`),
      'Escape resumes from an unfocused main menu',
    );
    await pressKey('Escape', { repeat: true });
    assert(
      await check(`!document.querySelector('.ui-main')`),
      'holding Escape after resuming does not reopen the menu',
    );

    await reopenMenu();
    await pressKey('ArrowDown');
    assert(
      await check(`document.activeElement.matches('.ui-choice')`),
      'the resume menu has keyboard focus for the next Escape check',
    );
    await pressKey('Escape');
    assert(
      await check(`!document.querySelector('.ui-main')`),
      'Escape resumes from a focused main menu',
    );
    await reopenMenu();
    await openMenuScreen('settings');
    await pressKey('Escape');
    assert(
      await check(
        `!document.querySelector('.ui-main').hidden && !document.querySelector('#settings')`,
      ),
      'Escape in a submenu still goes back without resuming',
    );
    await pressKey('Escape', { repeat: true });
    assert(
      await check(`!!document.querySelector('.ui-main')`),
      'holding Escape after leaving a submenu does not resume gameplay',
    );

    await pressKey('Escape');
    assert(await check(`!document.querySelector('.ui-main')`));
    await reopenMenu();
    await click('[command="--play"]');
    assert(
      await check(`!document.querySelector('.ui-main')`),
      'Resume and Escape leave the same menu state',
    );
    assert.equal(
      await check(`localStorage.getItem('playerToken')`),
      savedPlayerId,
    );
    await reopenMenu();
    await c.send('Network.setBlockedURLs', { urls: [] });
    const disconnectPreferences = await check(
      `[localStorage.getItem('unicorn-controls'), localStorage.getItem('unicorn-graphics')]`,
    );
    const disconnectEvents = c.events.length;

    await click('[command="--disconnect"]');
    const disconnectedFrames = await check('window.gameFrames');

    await pause(1000);
    assert.deepEqual(
      await check(
        `Array.from(document.querySelectorAll('.ui-menu button')).filter(button => button.getClientRects().length).map(button => button.querySelector('span:not([data-trade-action])').textContent.trim())`,
      ),
      ['Play', 'Saves', 'Settings', 'Credits'],
      'Disconnect returns to the starting menu',
    );
    assert.equal(
      await check(`localStorage.getItem('playerToken')`),
      savedPlayerId,
    );
    assert.deepEqual(
      await check(
        `[localStorage.getItem('unicorn-controls'), localStorage.getItem('unicorn-graphics')]`,
      ),
      disconnectPreferences,
      'Disconnect preserves preferences',
    );
    assert(
      !c.events
        .slice(disconnectEvents)
        .some((event) => event.method === 'Network.webSocketCreated'),
      'returning to the main menu keeps the existing connection',
    );
    assert.equal(
      await check('window.gameFrames'),
      disconnectedFrames,
      'returning to the main menu keeps the game loop stopped',
    );
    await checkScreen();
    await checkShipPreview();
    await openMenuScreen('saves');
    await check(
      `document.querySelector('[data-import-id]').value = localStorage.getItem('playerToken')`,
    );
    await click('[data-import] [type="submit"]');
    await waitFor(
      `document.querySelector('#import-save').open`,
      'Verify submits the form',
    );
    await click('#import-save button[value="cancel"]');
    assert.equal(
      await check(`localStorage.getItem('playerToken')`),
      savedPlayerId,
    );
    const preferences = await check(
      `[localStorage.getItem('unicorn-controls'), localStorage.getItem('unicorn-graphics')]`,
    );
    const clearEvents = c.events.length;

    await click('[commandfor="clear-save"][command="show-modal"]');
    assert(await check(`document.querySelector('#clear-save').open`));
    assert.equal(
      await check(`localStorage.getItem('playerToken')`),
      savedPlayerId,
    );
    await click('#clear-save button[value="cancel"]');
    assert.equal(
      await check(`localStorage.getItem('playerToken')`),
      savedPlayerId,
    );
    await click('[commandfor="clear-save"][command="show-modal"]');
    await click('#clear-save button[value="confirm"]');
    await pause(1000);
    assert(
      await check(
        `localStorage.getItem('playerToken') !== ${JSON.stringify(savedPlayerId)} && !localStorage.getItem('unicorn-preview')`,
      ),
      'clearing a save replaces the local identity and removes the cached ship',
    );
    assert.deepEqual(
      await check(
        `[localStorage.getItem('unicorn-controls'), localStorage.getItem('unicorn-graphics')]`,
      ),
      preferences,
      'clearing a save preserves keybindings and graphics preferences',
    );
    assert(
      await check(
        `document.querySelector('[command="--play"]').textContent.trim() === 'Play' && document.querySelector('.ui-pilot').hidden`,
      ),
      'clearing a save returns to a fresh main menu',
    );
    await checkShipPreview();
    assert(
      c.events
        .slice(clearEvents)
        .some(
          (event) =>
            event.method === 'Network.webSocketCreated' ||
            (event.method === 'Network.requestWillBeSent' &&
              event.params.request.url.includes('/api/')),
        ),
      'the fresh main menu prepares a new pilot connection',
    );

    const preservedIdentity = await fetch(
      'http://localhost:3000/api/identity',
      {
        method: 'POST',
        body: savedPlayerId,
      },
    );

    assert(preservedIdentity.ok, 'the cleared pilot remains on the server');
    await openMenuScreen('saves');
    assert(
      await check(
        `!document.querySelector('[commandfor="clear-save"][command="show-modal"]').disabled`,
      ),
    );

    await check(
      `localStorage.setItem('playerToken', ${JSON.stringify(savedPlayerId)})`,
    );
    await click('[command="--back"]');
    await c.send('Page.reload');
    await pause(1000);
    await checkShipPreview();
    assert(
      await check('window.gameFrames === 0'),
      'saved-ship preparation leaves the game loop stopped',
    );
    await capture('returning');
    await checkShipPreview();

    await openMenuScreen('credits');
    assert.equal(
      await check('window.audioContexts'),
      1,
      'a mouse click enables audio without keyboard navigation',
    );
    await hover('[command="--back"]');
    await waitFor('window.audioStarts === 1', 'submenu hover plays the cue');
    await hover('.ui-prose a');
    await pause(200);
    assert.equal(await check('window.audioStarts'), 1, 'link hover is silent');
    await click('[command="--back"]');

    const { identifier: previewObserverScript } = await c.send(
      'Page.addScriptToEvaluateOnNewDocument',
      {
        source: `window.previewObservers = 0;
        const OriginalObserver = ResizeObserver;
        window.ResizeObserver = class extends OriginalObserver {
          observe(target, options) {
            if (target.matches('.ui-preview')) window.previewObservers++;
            super.observe(target, options);
          }
        };`,
      },
    );

    await c.send('Network.setBlockedURLs', { urls: ['*/api/identity'] });
    await c.send('Page.reload');
    await pause(1000);
    await checkShipPreview();
    assert.equal(
      await check('window.previewObservers'),
      1,
      'a cached menu preview creates one controller',
    );
    await c.send('Network.setBlockedURLs', { urls: [] });
    await openMenuScreen('settings');
    await click('[command="--back"]');
    await pause(500);
    assert.equal(
      await check('window.previewObservers'),
      1,
      'refreshing cached identity reuses its preview controller',
    );
    assert(
      await check(
        `performance.getEntriesByType('resource').filter(entry => entry.name.includes('/api/identity')).length >= 2`,
      ),
      'returning to the menu retries a failed identity refresh',
    );

    await c.send('Page.removeScriptToEvaluateOnNewDocument', {
      identifier: previewObserverScript,
    });

    await check(`localStorage.removeItem('unicorn-preview')`);
    await c.send('Network.setBlockedURLs', { urls: [] });
    await c.send('Page.reload');
    await pause(1000);
    await checkShipPreview();

    await c.send('Emulation.setDeviceMetricsOverride', {
      width: 1920,
      height: 1080,
      deviceScaleFactor: 1,
      mobile: false,
    });

    await pause(150);
    await checkShipPreview();
    await capture('menu-desktop');

    await check(`localStorage.removeItem('unicorn-preview')`);

    heldResource = /^\/api\/identity$/;

    const identityEvents = c.events.length;

    await c.send('Page.reload');
    await checkShipPreview();
    await waitFor(
      `performance.getEntriesByType('resource').some(entry => /gameplay-/.test(entry.name)) && !!localStorage.getItem('playerToken')`,
      'uncached preview and gameplay load while identity verification is pending',
    );
    const identityRequest = c.events
      .slice(identityEvents)
      .find(
        (event) =>
          event.method === 'Fetch.requestPaused' &&
          event.params.request.url.endsWith('/api/identity'),
      );

    assert(identityRequest, 'saved identity verification is still pending');
    assert.equal(await check('window.gameFrames'), 0);

    await c.send('Fetch.continueRequest', {
      requestId: identityRequest.params.requestId,
    });

    heldResource = /gameplay-.*\.js$/;

    const gameplayEvents = c.events.length;

    await c.send('Page.reload');
    await checkShipPreview();
    const gameplayRequest = c.events
      .slice(gameplayEvents)
      .find(
        (event) =>
          event.method === 'Fetch.requestPaused' &&
          /gameplay-.*\.js$/.test(event.params.request.url),
      );

    assert(gameplayRequest, 'background gameplay request is pending');
    await openMenuScreen('settings');
    await click('[command="--back"]');

    await c.send('Fetch.failRequest', {
      requestId: gameplayRequest.params.requestId,
      errorReason: 'Failed',
    });

    heldResource = undefined;
    assert(
      await check(`!document.querySelector('[command="--play"]').disabled`),
      'a failed preparation leaves the menu interactive',
    );

    const { identifier: playScript } = await c.send(
      'Page.addScriptToEvaluateOnNewDocument',
      {
        source: `new MutationObserver((_, observer) => {
          const play = document.querySelector('.ui-main [command="--play"]');
          if (!play) return;
          observer.disconnect();
          play.click();
          window.playedBeforePreview = true;
        }).observe(document, { childList: true, subtree: true });`,
      },
    );

    await c.send('Page.reload');
    await waitFor(
      `window.playedBeforePreview && !document.querySelector('.ui-main')`,
      'Play starts before the deferred menu preview',
    );

    await c.send('Page.removeScriptToEvaluateOnNewDocument', {
      identifier: playScript,
    });

    assert(
      await check('!window.previewFrame'),
      'playing immediately cancels menu preview rendering',
    );

    await c.send('Emulation.setDeviceMetricsOverride', {
      width: 1280,
      height: 800,
      deviceScaleFactor: 1,
      mobile: false,
    });
  }

  if (process.env.UI_MENU_ONLY) {
    console.log(
      'Production menu: deferred preparation, connection reuse, delayed identity, failed loading, navigation and immediate Play passed.',
    );
    break checkUi;
  }

  await c.send('Page.removeScriptToEvaluateOnNewDocument', {
    identifier: menuFrameScript,
  });

  await c.send('Page.navigate', {
    url: `http://localhost:3000/${fixturePath}/index.html`,
  });

  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await waitFor(
    `!!document.querySelector('.dock-screen')`,
    'the deferred docking screen finishes loading',
  );

  const stack = '.hud > .toast-notifications';
  const centeredNote = '.hud > .center-notifications > .notification';
  const stackCards = `${stack} > .notification:nth-last-child(-n+3)`;
  const stackPanels = `Array.from(document.querySelectorAll('${stackCards}'))`;
  const notificationType = `(panel => ['alert', 'warning', 'success', 'info'].find(type => panel.classList.contains(type)))`;
  const stackTypes = `${stackPanels}.map(${notificationType})`;
  const stackBoxes = `${stackPanels}.map(panel => {
    const shell = getComputedStyle(panel, '::before');
    return {
      ...panel.getBoundingClientRect().toJSON(),
      inset: parseFloat(shell.insetInlineStart),
      border: [shell.borderTopWidth, shell.borderRightWidth, shell.borderBottomWidth, shell.borderLeftWidth],
      inert: panel.inert,
    };
  })`;
  const stackFolded = `(() => {
    const boxes = ${stackBoxes};
    return boxes.length === 3 && boxes.every((box, index) => {
      const next = boxes[index + 1];
      return next
        ? box.inert && box.inset > next.inset && box.top < next.top && box.bottom > next.top
        : !box.inert && Math.abs(box.inset) < 0.5 &&
          Math.abs(box.bottom - document.querySelector('${stack}').getBoundingClientRect().bottom) < 0.5;
    });
  })()`;
  const countdowns = `Array.from(document.querySelectorAll('${stackCards} .hud-notification-countdown'), bar =>
    bar.getAnimations().find(animation => animation.constructor === Animation))`;
  const countdownWidths = `Array.from(document.querySelectorAll('${stackCards} .hud-notification-countdown'), bar => bar.getBoundingClientRect().width)`;
  const newestNote = `${stackCards}:last-child`;

  await c.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 0, y: 0 });
  const previousVisibility = await check(`(() => {
    const panels = document.querySelector('.hud-panels');
    const previous = [panels.hidden, localStorage.getItem('unicorn-hide-ui') === 'true'];
    panels.hidden = true;
    fixture.saveHideUi(false);
    return previous;
  })()`);

  await check('fixture.collectMessageNotification()');
  assert.deepEqual(
    await check(
      `${stackPanels}.map(panel => [${notificationType}(panel), panel.firstElementChild.textContent])`,
    ),
    [
      ['success', 'CARGO FOUND - CYAN UNLOCKED'],
      ['info', 'X 1,200 - Y 400'],
    ],
    'collecting a message item shows its coordinates and paint unlock immediately',
  );
  assert(
    await check(`(() => {
      fixture.showNotificationSamples();
      const timer = (${countdowns}).at(-1);
      return timer.effect.getTiming().delay === 200 && timer.effect.getComputedTiming().progress === 0;
    })()`),
    'the countdown stays full during the toast entrance',
  );
  assert.deepEqual(
    await check(stackTypes),
    ['info', 'warning', 'alert'],
    'only the three most recent stack notifications are displayed',
  );
  assert.deepEqual(
    await check(
      `${countdowns}.map(animation => animation.effect.getTiming().duration)`,
    ),
    [10000, 10000, 10000],
    'each stack notification has a ten-second countdown',
  );
  assert(
    await check(`(() => {
      const panel = document.querySelector('${centeredNote}');
      const box = panel.getBoundingClientRect();
      return panel.classList.contains('alert') && panel.querySelector('h3').textContent === 'AWAY TOO LONG' &&
        panel.querySelector('p').textContent === 'Reload to reconnect' &&
        box.width === document.querySelector('${stack}').getBoundingClientRect().width &&
        Math.abs(box.x + box.width / 2 - innerWidth / 2) < 1 && Math.abs(box.y + box.height / 2 - innerHeight / 2) < 1 &&
        !panel.querySelector('.hud-notification-dismiss, .hud-notification-countdown');
    })()`),
    'a persistent connection alert is centered and has no controls or countdown',
  );

  await waitFor(
    `${stackFolded} && ${countdowns}.every(timer => timer.effect.getComputedTiming().progress > 0)`,
    'collapsed toasts overlap and their countdowns begin after the entrance',
  );
  const collapsed = await check(stackBoxes);

  assert.equal(
    collapsed.at(-1).height,
    76,
    'single-line toasts keep their height',
  );

  assert(
    await check(`(() => {
      const [oldest, middle, newest] = ${stackBoxes};
      const button = document.querySelector('.dock-screen [command="--tab"]');
      const box = button.getBoundingClientRect();
      const x = box.left + box.width / 2;
      const y = box.top + box.height / 2;
      return document.querySelector('.hud-panels').hidden &&
        document.elementFromPoint(x, y)?.closest('button') === button &&
        [oldest, middle, newest].every(card => card.width === newest.width && card.border.every(width => width === '2px')) &&
        Math.abs(newest.x + newest.width / 2 - innerWidth / 2) < 1 &&
        Math.abs(newest.bottom - (innerHeight - parseFloat(getComputedStyle(document.querySelector('.hud')).paddingBottom))) < 1 &&
        !!document.elementFromPoint(newest.x + newest.width / 2, (oldest.top + middle.top) / 2)?.closest('${stack}');
    })()`),
    'the stack is anchored at the HUD bottom center above docking and lets pointer input through outside',
  );

  const dismissColor = `getComputedStyle(document.querySelector('${newestNote} .hud-notification-dismiss')).color`;
  const restingDismissColor = await check(dismissColor);

  await hover(newestNote);
  assert.equal(
    await check(dismissColor),
    'rgb(255, 255, 255)',
    'hovering the toast body highlights its dismiss button',
  );
  await waitFor(
    `${stackBoxes}.every((box, index, boxes) =>
      !box.inert && Math.abs(box.inset) < 0.5 && (!index || Math.abs(box.top - boxes[index - 1].bottom - 8) < 1))`,
    'hover expands the older notifications into panels with gaps',
  );
  const expanded = await check(stackBoxes);

  assert(
    Math.abs(expanded.at(-1).bottom - collapsed.at(-1).bottom) < 0.5,
    'the newest notification stays anchored',
  );
  assert(
    expanded
      .slice(0, -1)
      .every(
        (box: DOMRect, index: number) =>
          box.top < collapsed[index].top &&
          Math.abs(box.height - collapsed[index].height) < 0.5,
      ),
    `older notifications expand upward (${JSON.stringify({ collapsed, expanded })})`,
  );

  const pausedTimes = await check(
    `${countdowns}.map(animation => animation.currentTime)`,
  );

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: expanded[1].x + expanded[1].width / 2,
    y: (expanded[0].bottom + expanded[1].top) / 2,
  });

  await pause(180);
  assert.deepEqual(
    await check(`${countdowns}.map(animation => animation.currentTime)`),
    pausedTimes,
    'hovering a gap keeps every countdown paused at its own remaining time',
  );
  assert.equal(
    await check(dismissColor),
    restingDismissColor,
    'hovering a gap leaves the dismiss button dim',
  );

  await click(newestNote);
  assert.deepEqual(
    await check(stackTypes),
    ['success', 'info', 'warning'],
    'clicking the newest notification body dismisses it and reveals an older one',
  );
  const pausedWidths = await check(countdownWidths);

  await c.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 0, y: 0 });
  await waitFor(
    `${countdownWidths}.every((width, index) => width < ${JSON.stringify(pausedWidths)}[index])`,
    'countdown bars resume shrinking after the pointer leaves',
  );
  await waitFor(stackFolded, 'the stack collapses after the pointer leaves');

  await check('fixture.saveHideUi(true)');
  assert(
    await check(`!document.querySelector('${stack}').getClientRects().length &&
      !!document.querySelector('${centeredNote}').getClientRects().length &&
      !!document.querySelector('.dock-screen').getClientRects().length`),
    'Hide UI hides the stack while docking and the centered connection alert remain visible',
  );
  await check('fixture.saveHideUi(false)');
  assert(
    await check(`!!document.querySelector('${stack}').getClientRects().length`),
    'turning Hide UI off restores the active stack',
  );

  await check(
    `${countdowns}.slice(0, 2).forEach(animation => { animation.currentTime = animation.effect.getComputedTiming().endTime - 50; })`,
  );
  await waitFor(
    `${stackTypes}.join() === 'warning'`,
    'older countdowns expire independently',
  );
  await check(
    `${countdowns}.forEach(animation => { animation.currentTime = animation.effect.getComputedTiming().endTime - 50; })`,
  );
  await waitFor(
    `!document.querySelector('${stack}').getClientRects().length`,
    'the last expiration hides the stack',
  );
  assert(
    await check(
      `!!document.querySelector('${centeredNote}').getClientRects().length`,
    ),
    'expiring the stack leaves the centered connection alert visible',
  );
  await check('fixture.clearNotifications()');
  assert(
    await check(`!document.querySelector('${centeredNote}')`),
    'resetting notifications clears the persistent centered alert',
  );
  assert(
    await check(`(() => {
      fixture.showNotificationSamples(true);
      const centeredCountdown = document.querySelector('${centeredNote} .hud-notification-countdown');
      const timers = [...${countdowns}, ...centeredCountdown.getAnimations()];
      fixture.clearNotifications();
      return timers.length === 3 && timers.every(timer => timer.playState === 'idle') &&
        !document.querySelector('${stack} > .notification, ${centeredNote}');
    })()`),
    'resetting notifications removes both placements and cancels their countdowns',
  );
  assert.equal(
    await check(`(() => {
      fixture.showSaleAfterWarning();
      const receipt = document.querySelector('${newestNote}');
      const padding = receipt.clientHeight - receipt.firstElementChild.offsetHeight;
      fixture.clearNotifications();
      return padding;
    })()`),
    24,
    'a sale following a single-line toast keeps both 12px paddings',
  );
  await check(`document.querySelector('.hud-panels').hidden = ${previousVisibility[0]};
    fixture.saveHideUi(${previousVisibility[1]});`);

  const unitLigatures = await check(`(async () => {
    const units = ['kg', 'm/s', 'm/s²', '°/s'];
    await document.fonts.load('32px Gemetric', units.join(''));
    const canvas = document.createElement('canvas');
    const context = canvas.getContext('2d');
    context.font = '32px Gemetric';
    const host = document.createElement('div');
    host.style.cssText = 'position:absolute;left:-10000px;top:0;font:32px Gemetric;letter-spacing:normal;white-space:nowrap';
    document.body.append(host);
    const span = document.createElement('span');
    host.append(span);
    const measure = (text, enabled) => {
      span.textContent = text;
      span.style.fontVariantLigatures = enabled ? 'normal' : 'none';
      return span.getBoundingClientRect().width;
    };
    const reference = measure('AA', true);
    const results = units.map(text => ({
      text,
      dom: measure(text, true),
      disabled: measure(text, false),
      canvas: context.measureText(text).width,
      preserved: span.textContent === text,
    }));
    host.remove();
    return { reference, results };
  })()`);

  for (const unit of unitLigatures.results) {
    assert(unit.preserved, `${unit.text}: shaping preserves source text`);
    assert(
      Math.abs(unit.dom - unitLigatures.reference) < 0.1 &&
        Math.abs(unit.canvas - unitLigatures.reference) < 0.1,
      `${unit.text}: DOM and Canvas use a two-character unit advance`,
    );

    if (unit.text !== 'kg') {
      assert(
        unit.disabled > unit.dom + 1,
        `${unit.text}: disabling common ligatures restores separate glyphs`,
      );
    }
  }

  const [single, overlap, dimOverlap, blend, opacity] = await check(
    'fixture.checkBeamComposition()',
  );

  assert(single[0] > 0, 'the beam surface contains visible light');
  assert(overlap[0] > single[0], 'overlapping beams brighten');
  const singleWash = (single[0] / 255) * 0.5;
  const overlapWash = (overlap[0] / 255) * 0.5;
  const originalOverlap = 1 - (1 - singleWash) ** 2;
  const share = (overlapWash - singleWash) / (originalOverlap - singleWash);

  assert(share > 0 && share < 1, 'the overlap is a restrained increase');
  assert(
    dimOverlap[0] > overlap[0],
    'a weaker beam crossing at a different position adds light too',
  );
  assert.equal(blend, 'screen');
  assert.equal(opacity, '0.5');

  if (process.env.UI_HANGAR_ONLY) {
    await waitFor(
      `!!document.querySelector('[command="--tab"][value="hangar"]')`,
      'Hangar docking chunk loads',
    );
    await checkHangar();
    assert.equal(errors().length, 0, errors().join('\n'));
    console.log(
      'Production Hangar: ship lists, purchases, piloting, names, confirmations, hull paint, keyboard navigation, and empty hangars passed.',
    );
    break checkUi;
  }

  const graphics = await check('fixture.checkGraphics()');
  const bays = await check('fixture.checkStationBay()');
  const chat = await check('fixture.checkChat()');

  assert.deepEqual(
    await check(`fixture.previewEmptyCanvas()`),
    [true, true, true],
    'zero-sized previews stop drawing and resume after a resize',
  );

  await check(`document.querySelector('.dock-screen').hidden = true`);
  const hud = await check('fixture.checkHud()');

  await check(`document.querySelector('.dock-screen').hidden = false`);
  const telemetry = await check('fixture.checkTelemetry()');

  for (const [behavior, passed] of Object.entries(telemetry)) {
    assert(passed, `telemetry: ${behavior}`);
  }

  assert.deepEqual(
    Object.entries(hud)
      .filter(([, passed]) => !passed)
      .map(([behavior]) => behavior),
    [],
    'HUD checks pass',
  );

  for (const [behavior, passed] of Object.entries(chat)) {
    assert(passed, `chat: ${behavior}`);
  }

  if (process.env.UI_HUD_ONLY) {
    const width = 1280;
    const height = 900;

    await c.send('Emulation.setDeviceMetricsOverride', {
      width,
      height,
      deviceScaleFactor: 1,
      mobile: false,
    });

    assert(
      await check(`(() => {
        let now = 0;
        Object.defineProperty(performance, 'now', { configurable: true, value: () => now });
        let map;
        try {
          fixture.showHudLayout(0);
          map = document.querySelector('.hud-map canvas').getContext('2d');
          const clear = map.clearRect;
          let draws = 0;
          map.clearRect = function (...args) { draws++; return clear.apply(this, args); };
          now = 33;
          fixture.refreshHudLayout(true);
          const beforeInterval = draws;
          now = 34;
          fixture.refreshHudLayout(true);
          const afterInterval = draws;
          now = 66;
          fixture.refreshHudLayout(true);
          const beforeSecondInterval = draws;
          now = 67;
          fixture.refreshHudLayout(true);
          const afterSecondInterval = draws;
          now = 101;
          fixture.refreshHudLayout(false);
          now = 102;
          fixture.refreshHudLayout(true);
          const afterShowing = draws;
          document.querySelector('[command="--toggle"]').click();
          return beforeInterval === 0 && afterInterval === 1 && beforeSecondInterval === 1 && afterSecondInterval === 2 && afterShowing === 3 && draws === 4;
        } finally {
          if (map) delete map.clearRect;
          delete performance.now;
          fixture.hideHudLayout();
        }
      })()`),
      'the map refreshes at 30 Hz, immediately when shown or toggled',
    );

    await check(`fixture.showHudLayout(7)`);
    assert(
      await check(`document.querySelector('.hud-map canvas').width === 300`),
      'the minimap stays visible while sector markers load',
    );
    await check(`fixture.completeHudMap()`);
    assert(
      await check(`document.querySelector('.hud-map canvas').width === 600`),
      'the requested map opens as soon as its sector snapshot arrives',
    );
    await check(`fixture.showHudLayout(7)`);
    await check(`document.querySelector('[command="--toggle"]').click()`);
    await check(`fixture.completeHudMap()`);
    assert(
      await check(`document.querySelector('.hud-map canvas').width === 300`),
      'a second press cancels a pending map request',
    );

    for (const [mode, name] of [
      'flight',
      'target',
      'chat',
      'telemetry',
      'hidden',
      'tooltip',
      'map',
    ].entries()) {
      if (mode === 2) {
        await check(`fixture.applyMissionAction('ACCEPT', 'survey-1')`);
      }

      await check(`fixture.showHudLayout(${mode})`);
      await check('document.fonts.ready.then(() => true)');
      await pause(300);

      if (mode === 2) {
        assert(
          await check(`(() => {
            const chat = document.querySelector('.chat-panel');
            const log = chat.querySelector('.chat-log');
            const mission = document.querySelector('.hud-mission');
            const gap = parseFloat(getComputedStyle(chat.parentElement).rowGap);
            const belowChat = () => {
              const panel = mission.getBoundingClientRect();
              const box = chat.getBoundingClientRect();
              return panel.height > 0 && panel.left === box.left && panel.width === box.width &&
                Math.abs(panel.top - box.bottom - gap) < 0.1;
            };
            log.hidden = true;
            const empty = belowChat();
            log.hidden = false;
            const message = log.firstElementChild;
            const single = belowChat();
            log.append(...Array.from({length: 10}, () => message.cloneNode(true)));
            const full = log.scrollHeight > log.clientHeight && belowChat();
            log.replaceChildren(message);
            return empty && single && full;
          })()`),
          'the tracked mission stays directly below the left edge of chat as messages arrive',
        );
      }

      if (mode === 3) {
        assert(
          await check(`(() => {
            const panel = document.querySelector('.hud-telemetry');
            const chat = document.querySelector('.chat-panel');
            const gap = parseFloat(getComputedStyle(chat.parentElement).rowGap);
            return panel.parentElement === chat.parentElement &&
              getComputedStyle(panel).position === 'static' &&
              !panel.querySelector('output') &&
              Math.abs(panel.getBoundingClientRect().top - chat.getBoundingClientRect().bottom - gap) < 0.1;
          })()`),
          'telemetry uses plain div records in the grid row directly below chat',
        );

        const [x, y] = await check(`(() => {
          const box = document.querySelector('.hud-telemetry').getBoundingClientRect();
          return [box.x + box.width / 2, box.y + box.height / 2];
        })()`);

        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseWheel',
          x,
          y,
          deltaX: 0,
          deltaY: 200,
        });

        await pause(100);

        assert(
          await check(`document.querySelector('.hud-telemetry').scrollTop > 0`),
          'telemetry receives pointer events and scrolls with the mouse wheel',
        );
        await check(`document.querySelector('.hud-telemetry').scrollTop = 0`);
      }

      if (mode === 0) {
        assert(
          await check(`(() => {
            const modules = document.querySelector('.hud-modules');
            const stores = document.querySelector('.hud-stores');
            const map = document.querySelector('.hud-map');
            const buttons = [...modules.children];
            const bounds = element => {
              const rect = element.getBoundingClientRect();
              return JSON.stringify([rect.x, rect.y, rect.width, rect.height]);
            };
            const storesBounds = bounds(stores);
            const mapBounds = bounds(map);
            const gap = parseFloat(getComputedStyle(modules.parentElement).rowGap);
            const stable = [0, 1, 6].every(count => {
              modules.replaceChildren(...Array.from({length: count}, () => buttons[0].cloneNode(true)));
              modules.hidden = count === 0;
              return bounds(stores) === storesBounds && bounds(map) === mapBounds &&
                (!count || Math.abs(stores.getBoundingClientRect().top - modules.getBoundingClientRect().bottom - gap) < 0.1);
            });
            modules.replaceChildren(...buttons);
            modules.hidden = false;
            return stable;
          })()`),
          'stores retain their size and position, module spacing, and minimap alignment as module counts change',
        );
      }

      if (mode === 0 || mode === 6) {
        assert(
          await check(`(() => {
          const panel = document.querySelector('.hud-map');
          const map = panel.getBoundingClientRect();
          const panels = document.querySelector('.hud-panels').getBoundingClientRect();
          const button = panel.querySelector('[command="--toggle"]').getBoundingClientRect();
          const canvas = panel.querySelector('canvas');
          const ctx = canvas.getContext('2d');
          const radius = Math.min(canvas.width, canvas.height) / 2;
          const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
          const circular = getComputedStyle(panel).borderTopLeftRadius === '50%';
          const cornerButton = Math.abs(map.right - panels.right) < 0.1 &&
            Math.abs(map.bottom - panels.bottom) < 0.1 &&
            button.right <= panels.right && button.bottom <= panels.bottom &&
            button.right >= panels.right - 4 && button.bottom >= panels.bottom - 4;
          for (let y = 0; y < canvas.height; y++) {
            for (let x = 0; x < canvas.width; x++) {
              if (Math.hypot(x + 0.5 - radius, y + 0.5 - radius) > radius + 1 &&
                pixels[(y * canvas.width + x) * 4 + 3]) return false;
            }
          }
          return circular && cornerButton;
        })()`),
          'both map sizes are circular and their map and button fit the corner of the HUD',
        );
      }

      if (mode === 0) {
        assert(
          await check(`(() => {
            const button = document.querySelector('[command="--toggle"]');
            return button.classList.contains('ui-control') &&
              button.querySelector('kbd').textContent === 'Tab' &&
              button.children.length === 1 &&
              button.getAttribute('aria-pressed') === 'false';
          })()`),
          'the map toggle uses the shared key control and displays its shortcut',
        );

        const originalPressed = await check(
          `document.querySelector('.hud-modules button').getAttribute('aria-pressed')`,
        );

        for (const active of [false, true]) {
          await check(
            `document.querySelector('.hud-modules button').setAttribute('aria-pressed', '${active}')`,
          );
          await hover('.hud-modules button');
          await pause(150);
          assert(
            await check(`(() => {
              const key = getComputedStyle(document.querySelector('.hud-modules button kbd'));
              return key.borderColor === 'rgb(255, 255, 255)' && key.boxShadow !== 'none' &&
                key.color === '${active ? 'rgb(0, 0, 0)' : 'rgb(255, 255, 255)'}';
            })()`),
            `hover highlights the ${active ? 'selected' : 'unselected'} key with a white border and glow`,
          );

          await c.send('Input.dispatchMouseEvent', {
            type: 'mouseMoved',
            x: 0,
            y: 0,
          });

          await check(
            `document.querySelector('.hud-modules button').focus({ focusVisible: true })`,
          );
          await pause(150);
          assert(
            await check(`(() => {
              const button = document.querySelector('.hud-modules button');
              const key = getComputedStyle(button.querySelector('kbd'));
              return button.matches(':focus-visible') && key.borderColor === 'rgb(255, 255, 255)' && key.boxShadow !== 'none';
            })()`),
            `keyboard focus highlights the ${active ? 'selected' : 'unselected'} key`,
          );
          await check(`document.querySelector('.hud-modules button').blur()`);
        }

        await check(
          `document.querySelector('.hud-modules button').setAttribute('aria-pressed', '${originalPressed}')`,
        );
        await click('[command="--toggle"]');
        assert(
          await check(
            `document.querySelector('[command="--toggle"]').getAttribute('aria-pressed') === 'true' && document.querySelector('[data-map-key]').textContent === 'Tab'`,
          ),
          'the HUD-corner control is clickable and retains its shortcut while selected',
        );
        await click('[command="--toggle"]');
        assert(
          await check(
            `document.querySelector('[command="--toggle"]').getAttribute('aria-pressed') === 'false'`,
          ),
        );
        await pause(150);
      }

      if (mode === 6) {
        assert(
          await check(`(() => {
            const panel = document.querySelector('.hud-map');
            const button = panel.querySelector('[command="--toggle"]');
            const expanded = panel.getBoundingClientRect();
            const animate = () => {
              button.click();
              panel.getBoundingClientRect();
              const transition = panel.getAnimations().find(animation => animation.transitionProperty === 'width');
              if (!transition || transition.effect.getTiming().duration !== 100) return null;
              transition.pause();
              transition.currentTime = transition.effect.getTiming().delay + 50;
              const middle = panel.getBoundingClientRect();
              transition.finish();
              const end = panel.getBoundingClientRect();
              return { middle: [middle.width, middle.right, middle.bottom], end: [end.width, end.height, end.right, end.bottom] };
            };
            const shrink = animate();
            const grow = animate();
            if (!shrink || !grow) return false;
            const compact = shrink.end;
            const anchored = bounds => Math.abs(bounds[1] - expanded.right) < 0.1 && Math.abs(bounds[2] - expanded.bottom) < 0.1;
            return Math.abs(expanded.width - compact[0] * 2) < 0.1 &&
              Math.abs(expanded.height - compact[1] * 2) < 0.1 &&
              Math.abs(expanded.right - compact[2]) < 0.1 &&
              Math.abs(expanded.bottom - compact[3]) < 0.1 &&
              [shrink.middle, grow.middle].every(bounds => bounds[0] > compact[0] && bounds[0] < expanded.width && anchored(bounds)) &&
              Math.abs(grow.end[0] - expanded.width) < 0.1;
          })()`),
          'the map grows and shrinks over 0.1 seconds while retaining its bottom-right anchor',
        );
        await pause(100);
        const before = await check(
          `document.querySelector('.hud-map canvas').toDataURL()`,
        );
        const [x, y] = await check(`(() => {
          const box = document.querySelector('.hud-map canvas').getBoundingClientRect();
          return [box.x + box.width / 2, box.y + box.height / 2];
        })()`);

        await c.send('Input.dispatchMouseEvent', {
          type: 'mousePressed',
          x,
          y,
          button: 'left',
          clickCount: 1,
        });

        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseMoved',
          x: x + 80,
          y: y + 50,
          button: 'left',
          buttons: 1,
        });

        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseReleased',
          x: x + 80,
          y: y + 50,
          button: 'left',
          clickCount: 1,
        });

        assert.notEqual(
          await check(`document.querySelector('.hud-map canvas').toDataURL()`),
          before,
          'dragging moves the map viewport',
        );
        assert(
          await check(
            `!document.querySelector('.hud-map').classList.contains('hud-map-dragging')`,
          ),
          'releasing the pointer ends the map drag',
        );

        await c.send('Input.dispatchMouseEvent', {
          type: 'mousePressed',
          x,
          y,
          button: 'left',
          clickCount: 1,
        });

        const frames = [];

        for (const [moveX, moveY] of [
          [100, 100],
          [1270, 890],
          [100, 890],
          [1270, 100],
          [x, y],
        ]) {
          await c.send('Input.dispatchMouseEvent', {
            type: 'mouseMoved',
            x: moveX,
            y: moveY,
            button: 'left',
            buttons: 1,
          });

          frames.push(
            await check(
              `document.querySelector('.hud-map canvas').toDataURL()`,
            ),
          );
        }

        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseReleased',
          x,
          y,
          button: 'left',
          clickCount: 1,
        });

        await pause(300);
        assert.equal(
          new Set(frames).size,
          frames.length,
          'every rapid movement renders a new viewport immediately',
        );
        assert.equal(
          await check(`document.querySelector('.hud-map canvas').toDataURL()`),
          frames.at(-1),
          'no markers pop in after rapid panning without a server response',
        );
      }

      if (mode === 5) {
        await hover('[data-store="fuel"] .ui-tooltip');
      } else {
        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseMoved',
          x: 0,
          y: 0,
        });
      }

      const filename = `hud-${width}-${name}`;

      await capture(filename);

      if (process.env.UI_CAPTURE_DIR) {
        await writeFile(
          `${process.env.UI_CAPTURE_DIR}/${filename}.json`,
          JSON.stringify(await check('fixture.hudLayoutBounds()')),
        );
      }

      await check('fixture.hideHudLayout()');

      if (mode === 2) {
        await check(`fixture.applyMissionAction('ABANDON', 'survey-1')`);
      }
    }

    console.log(
      'Production HUD: layout, text, controls, chat, telemetry, visibility, and tooltips passed.',
    );
    assert.equal(errors().length, 0, errors().join('\n'));
    break checkUi;
  }

  for (const renderer of ['canvas', 'webgl']) {
    await check(`localStorage.setItem('unicorn-renderer', '${renderer}')`);
    await c.send('Page.reload');
    await pause(250);
    await check(
      `(async () => { window.fixture = await import('./fixture.js'); })()`,
    );

    for (const density of [1, 1.25, 1.5, 2]) {
      await c.send('Emulation.setDeviceMetricsOverride', {
        width: 1280,
        height: 900,
        deviceScaleFactor: density,
        mobile: false,
      });

      const [results, cleared, legacy, world] = await check(
        'fixture.checkHudText()',
      );

      for (const [resolution, width, height, difference, visible] of results) {
        assert.equal(
          width,
          1280 * density,
          'HUD width follows display density',
        );
        assert.equal(
          height,
          900 * density,
          'HUD height follows display density',
        );
        assert(visible, 'HUD text contains visible pixels');
        assert(
          difference < 0.05,
          `${renderer}, density ${density}, world ${resolution}: cached and native text differ by ${difference}`,
        );
      }

      assert(cleared, 'switching HUD resolution clears the previous overlay');
      assert.deepEqual(
        legacy,
        world,
        'legacy HUD resolution follows the world',
      );
    }
  }

  await check(`localStorage.setItem('unicorn-renderer', 'canvas')`);

  await c.send('Emulation.setDeviceMetricsOverride', {
    width: 1280,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
  });

  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );

  bays.forEach(
    ({ rotation, difference }: { rotation: number; difference: number }) => {
      assert(
        difference <= 2,
        `Docking bay at ${rotation}: cached and direct rendering differ by ${difference}`,
      );
    },
  );

  const [initial, minor, major, damaged, resized] = await check(
    'fixture.checkStationGuideCache()',
  );

  assert.equal(initial[0], 1);
  assert.equal(minor[0], 1, 'minor rotation reuses the station guide');
  assert.notEqual(initial[1], minor[1], 'movement and rotation stay smooth');
  assert.equal(major[0], 1, 'a larger turn reuses the station guide');
  assert.equal(damaged[0], 1, 'hull damage does not repaint the station guide');
  assert.equal(resized[0], 2, 'resolution changes refresh native artwork');

  graphics.forEach(
    ({ name, difference }: { name: string; difference: number }) => {
      assert(
        difference <= 2,
        `${name}: WebGL and native canvas pixels differ by ${difference}`,
      );
    },
  );

  if (process.env.UI_GRAPHICS_ONLY) {
    console.log(
      'Production graphics: holes, clips, blending, gradients, transforms, uploads, and frame order passed.',
    );
    break checkUi;
  }

  await pause(250);

  await click('[command="--tab"][value="outfitting"]');

  const instrumentValues = await check('fixture.instrumentPowerRemoval()');

  const instrumentNumber = (value: string) =>
    Number(value.replaceAll(',', '').match(/[\d.]+/)?.[0]);

  assert(
    instrumentNumber(instrumentValues[0][0]) >
      instrumentNumber(instrumentValues[1][0]),
  );
  assert.equal(instrumentValues[0][1], instrumentValues[1][1]);
  assert(
    instrumentNumber(instrumentValues[0][2]) <
      instrumentNumber(instrumentValues[1][2]),
  );
  assert(
    instrumentNumber(instrumentValues[0][3]) <
      instrumentNumber(instrumentValues[1][3]),
  );
  assert(
    instrumentNumber(instrumentValues[0][4]) >
      instrumentNumber(instrumentValues[1][4]),
  );
  assert.deepEqual(
    instrumentValues[2],
    instrumentValues[0],
    'refitting the power plant restores the instrument panel values',
  );

  const powerMount = await check('fixture.beginInstrumentPreview()');

  await click(`[data-loadout] .dock-row[value="mount:${powerMount}"]`);
  const plantKey = await check(
    `Array.from(document.querySelectorAll('[data-candidates] .dock-row')).find(button => button.textContent.includes('Power Plant 2h')).value`,
  );

  for (const width of [1280, 1920]) {
    await c.send('Emulation.setDeviceMetricsOverride', {
      width,
      height: (width * 9) / 16,
      deviceScaleFactor: 1,
      mobile: false,
    });

    assert(
      await check(`(() => {
        const summary = document.querySelector('.dock-power-summary');
        const power = summary.querySelector('h2');
        const handling = document.querySelector('.dock-handling h2');
        const lineHeight = element => getComputedStyle(element).lineHeight;
        return lineHeight(power) === lineHeight(summary)
          && lineHeight(handling) === lineHeight(summary);
      })()`),
      `power and handling headings share the summary line height at ${width}px`,
    );

    await hover(`[data-loadout] .dock-row[value="mount:${powerMount}"]`);
    const beforePreview = await check(`(() => {
      const bounds = (selector) => {
        const { x, y, width, height } = document.querySelector(selector).getBoundingClientRect();
        return [x, y, width, height];
      };
      return [document.querySelector('[data-fitting-preview]').hidden, bounds('.dock-preview'), bounds('.dock-energy')];
    })()`);

    assert(
      beforePreview[0],
      'the fitting preview label is hidden without a candidate',
    );
    await hover(`[data-candidates] .dock-row[value="${plantKey}"]`);
    assert(
      await check(`!document.querySelector('[data-fitting-preview]').hidden`),
    );
    const previewValues =
      await check(`['mass', 'speed', 'acceleration', 'turn', 'storage'].map(name =>
      document.querySelector('[data-instrument-' + name + ']').textContent.trim())`);

    assert(
      instrumentNumber(previewValues[0]) >
        instrumentNumber(instrumentValues[1][0]),
    );
    assert(
      instrumentNumber(previewValues[4]) >
        instrumentNumber(instrumentValues[1][4]),
    );

    const previewLayout = await check(`(() => {
      const rect = (selector) => document.querySelector(selector).getBoundingClientRect();
      const canvas = rect('.dock-preview');
      const panel = rect('.dock-energy');
      const label = rect('[data-fitting-preview]');
      return [[canvas.x, canvas.y, canvas.width, canvas.height],
        [panel.x, panel.y, panel.width, panel.height],
        Math.abs((label.left + label.right) / 2 - (canvas.left + canvas.right) / 2) < 1
          && label.top >= canvas.top && label.bottom <= panel.top
          && canvas.bottom - label.bottom <= 16];
    })()`);

    for (let i = 0; i < 2; i++) {
      assert(
        beforePreview[i + 1].every(
          (value: number, index: number) =>
            Math.abs(value - previewLayout[i][index]) < 1,
        ),
        `previewing does not shift the ${i ? 'instrument panel' : 'ship preview'} at ${width}px`,
      );
    }

    assert(
      previewLayout[2],
      `the fitting preview label sits centered above the panel at ${width}px`,
    );
  }

  await c.send('Emulation.setDeviceMetricsOverride', {
    width: 1280,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
  });

  await check('fixture.endInstrumentPreview()');
  await click('[command="--tab"][value="outfitting"]');

  const checkEnergyLegend = async (highlighted: string[], message: string) => {
    assert(
      await check(`(() => {
        const expected = ${JSON.stringify(highlighted)};
        const items = [...document.querySelectorAll('.dock-energy-legend > span')];
        return items.length === 3 && items.every(item => {
          let opacity = 1;
          for (let node = item; node && !node.matches('.dock-screen'); node = node.parentElement) {
            opacity *= Number(getComputedStyle(node).opacity);
          }
          return !item.hasAttribute('style')
            && opacity === (expected.includes(item.textContent.toLowerCase()) ? 1 : 0.5);
        });
      })()`),
      message,
    );
  };

  for (const name of ['Search Light', 'Power Plant', 'Thruster']) {
    const key =
      await check(`Array.from(document.querySelectorAll('[data-loadout] .dock-row'))
      .find(button => button.textContent.includes('${name}')).value`);

    await click(`[data-loadout] .dock-row[value="${key}"]`);
    await check('fixture.refresh(); fixture.refresh(); fixture.refresh()');
    assert(
      await check(`(() => {
        const output = document.querySelector('[data-output]');
        const storage = document.querySelector('[data-instrument-storage]');
        const bars = [...document.querySelectorAll('.dock-power-label')];
        const readout = (label, value) => {
          let node = value;
          let opacity = 1;
          while (node && !node.matches('.dock-screen')) {
            opacity *= Number(getComputedStyle(node).opacity);
            node = node.parentElement;
          }
          return label.classList.contains('text-muted')
            && getComputedStyle(label).color === 'rgb(187, 187, 204)'
            && getComputedStyle(value).color === 'rgb(238, 238, 255)'
            && opacity === 1;
        };
        return readout(output.previousElementSibling, output)
          && readout(storage.previousElementSibling, storage)
          && bars.length === 2
          && bars.every(bar => readout(bar.children[0], bar.children[1]));
      })()`),
      `${name} keeps power readouts at their normal colors and opacity`,
    );

    if (name !== 'Thruster') {
      assert(
        await check(`(() => {
          const power = document.querySelector('[data-module-power]');
          if (${name === 'Search Light'}) {
            const health = document.querySelector('[data-health-panel]');
            return power.children.length === 2 && [...power.children].every(row =>
              row.className === health.className && [...row.children].every(part =>
                getComputedStyle(part).color === 'rgb(187, 187, 204)'
                && getComputedStyle(part).fontSize === getComputedStyle(health).fontSize));
          }
          const labels = [...power.querySelectorAll('.text-muted')];
          const accent = getComputedStyle(document.querySelector('[data-category]')).color;
          return labels.length === 2 && labels.every(label =>
            getComputedStyle(label).color === 'rgb(187, 187, 204)'
            && label.nextElementSibling.matches('.text-color.text-lg')
            && getComputedStyle(label.nextElementSibling).color === accent);
        })()`),
        `${name} power details retain their intended sizes and colors`,
      );
      await checkEnergyLegend(
        [name === 'Search Light' ? 'utility' : 'core'],
        `${name} highlights its energy category`,
      );
    }

    assert.equal(
      await check(
        `document.querySelectorAll('[data-mass-panel]:not([hidden])').length`,
      ),
      1,
      `${name} shows its mass once after repeated updates`,
    );
    assert(
      await check(`(() => {
        const mass = document.querySelector('[data-mass-panel]');
        const health = document.querySelector('[data-health-panel]');
        return mass.className === health.className
          && mass.textContent.trim().startsWith('Mass')
          && mass.querySelector('[data-mass]').textContent.trim().endsWith(' KG')
          && !document.querySelector('[data-module-power]').textContent.includes('Mass');
      })()`),
      `${name} shows mass in KG as a compact health-style row`,
    );

    assert.equal(
      await check(`document.querySelector('[data-thruster-stats]').hidden`),
      name !== 'Thruster',
      `${name} shows thruster stats only for thrusters`,
    );
    assert(
      await check(`document.querySelector('[data-weapon-stats]').hidden`),
      `${name} does not show weapon stats`,
    );
    assert(
      await check(`document.querySelector('[data-weapon-dps]').hidden`),
      `${name} does not show weapon DPS`,
    );

    if (name === 'Thruster') {
      assert(
        await check(`(() => {
          const [handling, power, fuel] = document.querySelector('[data-thruster-stats]').children;
          const health = document.querySelector('[data-health-panel]');
          const columns = handling.children;
          if (columns.length !== 2) return false;
          const [speed, turn] = columns;
          const a = speed.getBoundingClientRect(), b = turn.getBoundingClientRect();
          return document.querySelector('[data-thruster-stats]').children.length === 3
            && document.querySelector('[data-module-power]').hidden
            && speed.textContent.includes('Max speed') && speed.textContent.includes('m/s')
            && turn.textContent.includes('Turn rate') && turn.textContent.includes('°/s')
            && speed.querySelector('.text-lg') && turn.querySelector('.text-lg')
            && Math.abs(a.y - b.y) < 1 && a.right <= b.left
            && power.className === health.className && power.textContent.includes('Power use') && power.textContent.includes(' MW')
            && fuel.className === health.className && fuel.textContent.includes('Fuel usage') && fuel.textContent.includes('L/min');
        })()`),
        'thruster details show large ship-specific handling columns above compact power and fuel rows',
      );
    }

    if (name === 'Power Plant') {
      assert(
        await check(`(() => {
          const columns = document.querySelector('[data-module-power] > div').children;
          if (columns.length !== 2) return false;
          const [generation, storage] = columns;
          const a = generation.getBoundingClientRect(), b = storage.getBoundingClientRect();
          return generation.textContent.includes('Generation') && generation.textContent.includes(' MW')
            && /^Storage\\s*\\d+ MJ$/.test(storage.textContent.trim())
            && Math.abs(a.y - b.y) < 1 && a.right <= b.left;
        })()`),
        'power plant generation and storage appear side by side',
      );
    }
  }

  await click('.dock-row[value="mount:4"]');
  await checkEnergyLegend(
    ['offense'],
    'selecting the Horn Drill highlights offense',
  );
  assert(
    await check(`(() => {
      const legend = document.querySelector('.dock-energy-legend .text-orange');
      const bars = [...document.querySelectorAll('.dock-energy .ui-power-part')];
      const highlighted = bars.filter(bar => getComputedStyle(bar).opacity === '1');
      return highlighted.length === 2 && highlighted.every(bar =>
        getComputedStyle(legend).color === getComputedStyle(bar).backgroundColor
      );
    })()`),
    'the offense legend and Horn Drill power bar use the same category color',
  );
  await hover('.dock-row[value="mount:5"]');
  await checkEnergyLegend(
    ['utility'],
    'hovering the Search Light highlights utility',
  );
  await hover('[data-title]');
  await checkEnergyLegend(
    ['offense'],
    'leaving the hover restores the selected offense category',
  );
  await hover('.dock-row[value="hull:4"]');
  await checkEnergyLegend(
    ['offense', 'utility'],
    'hovering a hull highlights all of its module categories',
  );
  await click('[command="--tab"][value="outfitting"]');
  await checkEnergyLegend(
    ['core', 'offense', 'utility'],
    'clearing the preview restores all legend colors',
  );

  await click('[command="--tab"][value="outfitting"]');
  await click('.dock-row[value="mount:0"]');
  await click('[command="--item"][value="REMOVE"]');
  const candidate = '[data-candidates] .dock-row[value="shop-laser"]';

  await click(candidate);
  assert(
    await check(`(() => {
      const stats = document.querySelector('[data-weapon-stats]');
      const columns = [...stats.firstElementChild.children];
      const power = document.querySelector('[data-module-power]');
      const dps = document.querySelector('[data-weapon-dps]');
      const boxes = columns.map(column => column.getBoundingClientRect());
      return !stats.hidden && columns.length === 2
        && columns[0].firstElementChild.textContent === 'DPS'
        && Number(columns[0].lastElementChild.textContent) > 0
        && columns[1].textContent.trim() === 'ROF∞'
        && columns.every(column => column.querySelector('.text-lg'))
        && Math.abs(boxes[0].y - boxes[1].y) < 1 && boxes[0].right <= boxes[1].left
        && dps.hidden
        && stats.getBoundingClientRect().bottom <= power.getBoundingClientRect().top
        && document.fonts.check('16px Gemetric', '∞');
    })()`),
    'laser details show large DPS and rate above the power rows',
  );

  if (process.env.UI_CAPTURE_DIR) await capture('docked-laser-stats');

  const [laserMaximum, plasmaMaximum, plasmaRadius] = await check(
    'fixture.weaponDetailData()',
  );
  const laserOfferPrice = await check(
    `Number(document.querySelector('[data-price]').textContent.replaceAll(',', '').slice(0, -1))`,
  );
  const beforeLaserPurchase = await check('fixture.transactionState()');

  await focusDock('[command="--item"][value="BUY"]');
  await pressKey('Enter');

  const boughtLaser = await check('fixture.transactionState()');

  assert.equal(
    boughtLaser[0],
    beforeLaserPurchase[0] - laserOfferPrice,
    'a Beam Laser purchase charges once',
  );
  assert.notEqual(
    boughtLaser[1][0],
    null,
    'buying fits the module into the selected empty slot',
  );
  assert.deepEqual(
    boughtLaser[2],
    beforeLaserPurchase[2],
    'automatic fitting leaves existing cargo untouched',
  );
  assert.deepEqual(
    await check(`(() => {
      const toast = document.querySelector('${newestNote}');
      return [toast?.querySelector('.hud-notification-surtitle')?.textContent, toast?.querySelector('h3')?.textContent, toast?.offsetHeight];
    })()`),
    ['Purchased & Equipped:', 'Beam Laser', 76],
    'purchase and equip shows a full-height receipt with its own surtitle',
  );
  assert(
    await check(
      `document.activeElement.matches('[command="--item"][value="REMOVE"]')`,
    ),
    'buying an empty-slot module focuses its fitted controls',
  );
  await click('[command="--item"][value="REMOVE"]');
  await click(
    '[data-candidates] .dock-row[value="owned-' + boughtLaser[1][0] + '"]',
  );
  assert.equal(
    await check(`document.querySelector('[data-health]').textContent`),
    `${laserMaximum}/${laserMaximum}`,
    'an intact Beam Laser in cargo displays its active health',
  );
  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await pause(250);

  assert(await check(`!!document.querySelector('[data-loadout]')`));
  assert.deepEqual(
    await check(`fixture.previewStability()`),
    [true, true, true, true, true, true, true, true],
    'preview updates retain animation for visual changes and committed fittings while rebuilding other loadout changes',
  );

  await c.send('Input.dispatchMouseEvent', {
    type: 'mousePressed',
    x: 1,
    y: 1,
    button: 'left',
    clickCount: 1,
  });

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseReleased',
    x: 1,
    y: 1,
    button: 'left',
    clickCount: 1,
  });

  assert.deepEqual(
    await check(`fixture.previewAutogunAudio()`),
    [true, true, true, true, true, true, true, true, true, true],
    'outfitting previews play autogun motor and clicks, preserve plasma beeps, and stop motors on replacement, hiding, deselection and destruction',
  );

  assert(
    await check(`(() => {
    const footer = document.querySelector('.dock-footer');
    const launch = footer.querySelector('[command="--launch"]');
    const controls = footer.lastElementChild;
    const keys = [...controls.querySelectorAll('kbd')].map(key => key.textContent);
    return ['↑', '↓', '←', '→', 'Enter', 'Space'].every(key => keys.includes(key))
      && footer.firstElementChild === launch
      && launch.querySelector('kbd').textContent === 'Esc'
      && launch.getBoundingClientRect().right <= controls.getBoundingClientRect().left
      && controls.getBoundingClientRect().right <= footer.getBoundingClientRect().right;
  })()`),
    'the footer places Escape on the left and navigation and selection hints on the right',
  );
  await check(`document.querySelector('[command="--launch"]').focus()`);

  assert(
    await check(`(() => {
    const launch = document.querySelector('[command="--launch"]');
    const icon = launch.querySelector('.dock-launch-icon');
    return document.activeElement === launch && launch.matches(':focus-visible')
      && !launch.disabled
      && getComputedStyle(launch).outlineStyle === 'none'
      && getComputedStyle(icon).opacity === '1' && icon instanceof HTMLCanvasElement
      && icon.getContext('2d').getImageData(0, 0, icon.width, icon.height).data.some(value => value);
  })()`),
    'the Launch action receives keyboard focus and shows the rendered ship',
  );

  const dockTabs = ['overview', 'outfitting', 'trade', 'hangar', 'missions'];

  for (const [index, tab] of dockTabs.entries()) {
    await click(`[command="--tab"][value="${tab}"]`);
    await pressKey('ArrowDown');
    assert(
      await check(
        `!!document.activeElement.closest('${tab === 'trade' ? '[data-trade-stock]' : '[data-sidebar]'}') && !document.activeElement.disabled`,
      ),
      `${tab}: Down enters the active tab's content`,
    );
    await pressKey('ArrowUp');
    assert(
      await check(`document.activeElement.value === '${tab}'`),
      `${tab}: Up from the first content action returns to the active tab`,
    );
    await pressKey('ArrowRight');
    assert(
      await check(
        `document.activeElement.value === '${dockTabs[Math.min(index + 1, dockTabs.length - 1)]}'`,
      ),
      'Right advances through station tabs and stops at the final tab',
    );
    await check(
      `document.querySelector('[command="--tab"][value="${tab}"]').focus()`,
    );
    await pressKey('ArrowLeft');
    assert(
      await check(
        `document.activeElement.value === '${dockTabs[Math.max(index - 1, 0)]}'`,
      ),
      'Left moves through station tabs and stops at the first tab',
    );
  }

  async function focusDock(selector: string) {
    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 10,
      y: 10,
    });

    await check(`document.querySelector(${JSON.stringify(selector)}).focus()`);
  }

  const selectCandidate = async (selector: string, activation = 'Enter') => {
    const transaction = await check('fixture.transactionState()');

    await focusDock(selector);
    await pressKey(activation);
    assert.deepEqual(
      await check('fixture.transactionState()'),
      transaction,
      'selecting a compatible module does not buy, equip, or sell it',
    );
    assert(
      await check(`document.activeElement === (Array.from(document.querySelectorAll('.dock-detail button'))
        .find(button => !button.disabled && button.getAttribute('aria-disabled') !== 'true' && button.getClientRects().length)
        || document.querySelector('.dock-detail'))
        && document.activeElement.matches(':focus-visible')`),
      'Enter and Space focus the first available action, or the card when all actions are disabled',
    );
    assert(
      await check(`(() => {
      const list = document.querySelector('[data-candidate-panel]');
      const card = document.querySelector('.dock-detail');
      return !list.hidden && !card.hidden && card.scrollTop === 0 && list.parentElement === card.parentElement
        && list.getBoundingClientRect().bottom + 24 <= card.getBoundingClientRect().top + 0.1;
    })()`),
      'selecting a compatible module reveals a separate card below the list',
    );
  };

  const expectEmptySlot = async () => {
    assert(
      await check(`document.querySelector('.dock-detail').hidden
        && !document.querySelector('[data-candidate-panel]').hidden
        && document.querySelector('[data-title]').textContent === 'Empty slot'
        && !document.querySelector('[data-candidates] [aria-pressed="true"]')`),
      'an empty slot shows a separate compatible-module list and keeps the unselected card hidden',
    );
  };

  const expectDock = async (condition: string, message = condition) => {
    assert(await check(condition), message);
  };

  const expectFocus = (selector: string, message: string) =>
    expectDock(
      `document.activeElement.matches(${JSON.stringify(selector)})`,
      message,
    );

  const committedDockState = () =>
    check(`[
      [...document.querySelectorAll('.dock-screen .dock-row[aria-pressed="true"]')].map(button => button.value),
      document.querySelector('[command="--tab"][aria-current="page"]').value,
      document.querySelector('[command="--hull-paint"]').getAttribute('aria-pressed'),
      fixture.navigationState()
    ]`);

  const checkDockTabOrder = async () => {
    const committed = await committedDockState();

    for (const shift of [false, true]) {
      await focusDock('[command="--tab"][value="overview"]');
      let visited = 0;

      do {
        await check(`(() => {
          const buttons = [...document.querySelectorAll('.dock-screen button:not(:disabled)')].filter(button => button.getClientRects().length);
          const index = buttons.indexOf(document.activeElement);
          window.nextDockFocus = buttons.at((index + ${shift ? -1 : 1}) % buttons.length);
        })()`);
        await pressKey('Tab', { shift });
        assert(
          await check(`document.activeElement === nextDockFocus`),
          `${shift ? 'Shift+Tab' : 'Tab'} follows visible, enabled controls and wraps inside the station`,
        );
        assert.deepEqual(
          await committedDockState(),
          committed,
          'Tab and Shift+Tab preserve committed selection, the active section, and transactions',
        );

        assert(++visited < 100, 'Tab navigation completes a cycle');
      } while (
        !(await check(
          `document.activeElement.matches('[command="--tab"][value="overview"]')`,
        ))
      );
    }
  };

  const checkDetailArrowNavigation = async () => {
    const committed = await committedDockState();
    const [count, actions, paints] = await check(`(() => {
      const buttons = [...document.querySelectorAll('.dock-detail button:not(:disabled)')]
        .filter(button => button.getClientRects().length);
      window.trappedActions = buttons.filter(button => button.command !== '--paint');
      window.trappedPaints = buttons.filter(button => button.command === '--paint');
      window.trappedButtons = [...trappedActions, ...trappedPaints.slice(0, 1)];
      return [trappedButtons.length, trappedActions.length, trappedPaints.length];
    })()`);

    for (const arrow of ['ArrowDown', 'ArrowUp']) {
      await focusDock('.dock-detail');

      for (let step = 0; step <= count; step++) {
        await pressKey(arrow);
        const index =
          arrow === 'ArrowDown'
            ? Math.min(step, count - 1)
            : Math.max(count - 1 - step, 0);

        assert(
          await check(
            count
              ? `document.activeElement === trappedButtons[${index}]`
              : `document.activeElement.matches('.dock-detail')`,
          ),
          `${arrow} moves vertically through actions and treats paint colors as one row`,
        );
      }
    }

    for (let index = 0; index < actions; index++) {
      await check(`trappedActions[${index}].focus()`);

      for (const arrow of ['ArrowLeft', 'ArrowRight']) {
        await pressKey(arrow);
        assert(
          await check(`document.activeElement === trappedActions[${index}]`),
          `${arrow} does not move vertically through action buttons`,
        );
      }
    }

    for (const arrow of ['ArrowLeft', 'ArrowRight']) {
      if (!paints) break;
      const forward = arrow === 'ArrowRight';

      await check(`trappedPaints[${forward ? 0 : paints - 1}].focus()`);

      for (let step = 1; step <= paints; step++) {
        await pressKey(arrow);
        const index = forward
          ? Math.min(step, paints - 1)
          : Math.max(paints - 1 - step, 0);

        assert(
          await check(`document.activeElement === trappedPaints[${index}]`),
          `${arrow} stays in the paint row and stops at its edge`,
        );
      }
    }

    for (let index = 0; index < paints; index++) {
      await check(`trappedPaints[${index}].focus()`);
      await pressKey('ArrowDown');
      assert(
        await check(`document.activeElement === trappedPaints[${index}]`),
        'Down on a paint color does not move sideways to another color',
      );
      await pressKey('ArrowUp');
      assert(
        await check(
          actions
            ? `document.activeElement === trappedActions.at(-1)`
            : `document.activeElement === trappedPaints[${index}]`,
        ),
        'Up from a paint color moves to the action above or stays in a paint-only panel',
      );
    }

    assert.deepEqual(await committedDockState(), committed);
  };

  const resizeDock = (width: number, height: number) =>
    c.send('Emulation.setDeviceMetricsOverride', {
      width,
      height,
      deviceScaleFactor: 1,
      mobile: false,
    });

  await resizeDock(1440, 900);
  await click('[command="--tab"][value="trade"]');
  const tradeWidth = await check(`
    document.querySelector('[data-trade-stock]').getBoundingClientRect().right -
    document.querySelector('[data-sidebar]').getBoundingClientRect().left
  `);

  await click('[command="--tab"][value="missions"]');
  await checkScreen();
  assert.equal(
    await check(
      `document.querySelector('[data-sidebar]').getBoundingClientRect().width`,
    ),
    tradeWidth,
    'the mission board spans both Trade columns',
  );
  await expectDock(
    `(() => {
      const rows = [...document.querySelectorAll('[data-missions] button')];
      const columns = [...document.querySelector('.dock-mission-heading').children];
      return document.querySelector('.dock-detail [data-title]').textContent === 'Mission Board'
        && document.querySelector('.dock-detail [data-description]').textContent.startsWith('There are 5 missions available at this time.')
        && !document.querySelector('[data-mission-panel] button')
        && columns.map(column => column.textContent).join(' ') === 'Mission Sector Difficulty Reward'
        && rows.length === 5
        && getComputedStyle(rows[1]).boxShadow !== 'none'
        && rows.every((row, i) => !row.textContent.includes('Unicorn Mining Co.')
          && columns.every((column, index) => column.getBoundingClientRect().left === row.children[index].getBoundingClientRect().left)
          && row.textContent.includes(['Easy', 'Medium', 'Medium', 'Hard', 'Easy'][i])
          && row.textContent.includes(['Axius', 'Mentor', 'Mentor', 'Dolon', 'Axius'][i])
          && row.querySelector('.text-xs.text-muted').textContent === ['Local','1 jump','1 jump','2 jumps','Local'][i]
          && !row.textContent.includes('limit')
          && row.querySelector('.dock-mission-description').textContent
          && row.scrollWidth <= row.clientWidth)
        && rows[0].textContent.includes('300$');
    })()`,
    'the board counts offers and aligns objectives, sectors, jump counts, difficulties and rewards',
  );
  await expectDock(
    `[...document.querySelectorAll('[data-missions] button')].every(row => {
      const icon = row.querySelector('canvas');
      return icon?.clientWidth > 0 && icon.getContext('2d').getImageData(0, 0, icon.width, icon.height).data.some(value => value);
    })`,
    'all five mission types use rendered thumbnails',
  );

  for (const [tick, remaining] of [
    [16200, '1 minute'],
    [18000, '10 minutes'],
  ] as const) {
    await check(`fixture.setMissionTick(${tick})`);
    await expectDock(
      `document.querySelector('.dock-detail [data-description]').textContent.endsWith('Available missions reset in ${remaining}.')`,
      'the open board counts down and resets on the world clock',
    );
  }

  if (process.env.UI_CAPTURE_DIR) await capture('docked-missions');
  await pressKey('ArrowDown');
  await pressKey('ArrowDown');
  await pressKey('Enter');
  await expectFocus(
    '[command="--accept"]',
    'selecting a mission focuses Accept',
  );
  await expectDock(
    `(() => {
      const panel = document.querySelector('.dock-detail');
      const icon = panel.querySelector('[data-mission-preview] canvas');
      return !panel.textContent.includes('Mission Board')
        && panel.querySelector('[data-title]').textContent === 'Bounty: Silas Rook'
        && panel.querySelector('[data-location]').textContent === 'Unicorn Mining Co.'
        && panel.querySelector('[data-category]').textContent === 'Medium'
        && panel.textContent.includes('Time limit') && panel.textContent.includes('1h')
        && icon.getAttribute('data-mission-icon') === '${bounty.difficulties.medium.ship}'
        && panel.querySelector('[data-description]').textContent.includes('Silas Rook patrols the marked asteroid field in Mentor')
        && icon.clientWidth > 100 && icon.getContext('2d').getImageData(0, 0, icon.width, icon.height).data.some(value => value);
    })()`,
    'the selected mission replaces the overview with its faction, art and full brief',
  );

  if (process.env.UI_CAPTURE_DIR) await capture('docked-mission-bounty');
  const deliveryRow = '[data-missions] button[value="mission:deliver-1"]';

  await click(deliveryRow);
  await expectDock(
    `(() => {
      const brief = document.querySelector('.dock-detail [data-description]');
      return brief.textContent.length > 240 && brief.innerText.split('\\n\\n').length === 3;
    })()`,
    'the mission panel preserves paragraph breaks in long briefings',
  );
  await check(
    'window.restoreCargo = fixture.tradeNavigationLayout(); fixture.fillCargo()',
  );
  await expectDock(
    `document.querySelector('[command="--accept"]').disabled
      && document.querySelector('[data-mission-panel]').textContent.includes('8 required, 0 free')`,
    'a delivery needs room for the whole shipment',
  );
  await check('restoreCargo()');
  await expectDock(`!document.querySelector('[command="--accept"]').disabled`);
  await check('fixture.missionStatus(true)');
  await expectDock(`document.querySelector('[command="--accept"]').disabled`);
  await check(`fixture.missionStatus(false, 'Cargo full.')`);
  await expectDock(
    `document.querySelector('[data-mission-panel]').textContent.includes('Cargo full.')
      && !document.activeViewTransition`,
    'the selected offer shows a rejected acceptance',
  );

  const acceptMission = async () => {
    await click('[command="--accept"]');
    await check('document.activeViewTransition?.finished');
  };

  await c.send('Emulation.setEmulatedMedia', {
    features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }],
  });

  await expectDock(
    `(async () => {
      const row = document.querySelector('${deliveryRow}');
      const top = row.getBoundingClientRect().top;
      document.querySelector('[command="--accept"]').click();
      const transition = document.activeViewTransition;
      await transition.ready;
      const move = document.getAnimations().find(animation =>
        animation.effect.pseudoElement === '::view-transition-group(dock-accepted)');
      const frames = move.effect.getKeyframes();
      const cancel = document.querySelector('[command="--abandon"]');
      const { x, y, width, height } = cancel.getBoundingClientRect();
      const hit = document.elementFromPoint(x + width / 2, y + height / 2);
      await transition.finished;
      return cancel.contains(hit)
        && new DOMMatrix(frames[0].transform).m42 === top
        && new DOMMatrix(frames.at(-1).transform).m42 === row.getBoundingClientRect().top
        && row.getBoundingClientRect().top < top
        && row === document.querySelector('[data-missions] button');
    })()`,
    'accepting an offer moves it to the top and keeps the mission controls clickable',
  );
  await expectDock(
    `document.querySelector('[data-missions] h2').textContent === 'Current missions'
      && document.querySelector('.dock-detail [data-title]').textContent === 'Mining supplies'
      && document.querySelector('[data-missions] button').textContent.includes('46 min left')
      && document.querySelector('[data-mission-panel]').textContent.includes('Time remaining')
      && document.querySelector('[data-mission-panel]').textContent.includes('46 min')
      && document.querySelector('[data-mission-panel]').textContent.includes('Corral-6 in Mentor - 1 jump')`,
    'accepting an offer shows its active progress',
  );

  await pressKey('Escape');
  await expectFocus(
    '[data-missions] button',
    'Back returns to the active mission',
  );
  await expectDock(
    `document.querySelector('.dock-detail [data-description]').textContent.startsWith('There are 4 missions available at this time.')`,
    'the count excludes the active mission',
  );
  await pressKey('ArrowDown');
  await pressKey('Enter');

  await c.send('Emulation.setEmulatedMedia', {
    features: [{ name: 'prefers-reduced-motion', value: 'reduce' }],
  });

  await click('[command="--accept"]');
  await expectDock(
    `!document.activeViewTransition
      && document.querySelectorAll('[data-missions] section:first-child button').length === 2
      && document.querySelector('[data-missions] section:last-child h2').textContent === 'Available missions'
      && document.querySelector('[data-missions] button').value === 'mission:fetch-1'
      && !document.querySelector('[command="--complete"]')`,
    'reduced motion immediately tracks the new mission and keeps the previous one active',
  );
  await c.send('Emulation.setEmulatedMedia', { features: [] });
  await click(deliveryRow);
  await click('[command="--track"]');
  await expectDock(
    `!document.activeViewTransition
      && document.querySelector('[data-missions] button').value === 'mission:deliver-1'
      && document.querySelector('[data-missions] .dock-mission-description').textContent === 'Deliver to Corral-6. 8 cargo slots.'
      && !document.querySelector('[command="--track"]')`,
    'tracking moves a current mission to the top and preserves its short description',
  );

  if (process.env.UI_CAPTURE_DIR) await capture('docked-mission-active');
  await click('[data-missions] button[value="mission:bounty-1"]');
  await check(`fixture.missionBatch('survey-1', 'clear-1')`);
  await expectDock(
    `document.querySelector('.dock-detail [data-title]').textContent === 'Mission Board'
      && document.querySelector('.dock-detail [data-description]').textContent.includes('2 missions')
      && !document.querySelector('[command="--accept"]')
      && !document.querySelector('[data-missions] button[aria-pressed="true"]')`,
    'an offer claimed by another pilot closes its brief and updates the count',
  );
  await expectFocus(
    '[data-missions] button[value="mission:survey-1"]',
    'focus moves to the next available offer',
  );
  await click(deliveryRow);
  await check('fixture.missionBatch()');
  const noOffers = `document.querySelector('[data-missions] > p')?.textContent === 'No missions available.'`;

  await expectDock(
    `${noOffers}
      && document.querySelector('${deliveryRow}').ariaPressed === 'true'
      && document.querySelector('.dock-detail [data-title]').textContent === 'Mining supplies'
      && !document.querySelector('[command="--abandon"]').disabled`,
    'selling out leaves the selected current mission and its controls intact',
  );

  await check(`fixture.readyMission('fetch-1')`);
  await click('[data-missions] button[value="mission:fetch-1"]');
  await expectDock(
    `document.querySelector('[command="--track"]') && !document.querySelector('[command="--complete"]').disabled
        && !document.querySelector('[command="--abandon"]').disabled`,
    'a ready mission can be completed without tracking it',
  );

  if (process.env.UI_CAPTURE_DIR) await capture('docked-mission-complete');
  await click('[command="--complete"]');
  await expectDock(
    `document.querySelectorAll('[data-missions] section:first-child button').length === 1
      && document.querySelector('[data-missions] button').value === 'mission:deliver-1'`,
    'completing one mission leaves the others active',
  );
  await click('[command="--tab"][value="trade"]');
  const dispatch = '[data-trade-items] button';

  await hover(dispatch);
  await expectDock(
    `document.querySelector('${dispatch}').ariaDisabled !== 'true'
      && document.querySelector('${dispatch} [data-trade-action]').getAttribute('data-trade-action') === 'SELL'
      && document.querySelector('${dispatch} .dock-trade-name').textContent === 'Mining supplies'
      && document.querySelector('${dispatch} .dock-trade-supply').textContent === '8'
      && document.querySelector('[data-trade-value]').textContent === '${supplies.price}$'
      && document.querySelector('.dock-detail [data-description]').textContent.includes('Corral-6')
      && document.querySelector('.dock-detail [data-description]').textContent.includes('fails this mission')
      && fixture.inspect()[1] === 8`,
    'Trade offers the normal unit price and warns about selling at the wrong station',
  );
  await click('[command="--tab"][value="hangar"]');
  await click('[data-owned-ships] button');
  await expectDock(
    `document.querySelector('[commandfor="ship-sale-dialog"]').disabled
      && document.querySelector('[data-hangar-status]').textContent.includes('Deliver the mission cargo')`,
    'the ship carrying a delivery stays in the fleet',
  );
  await click('[command="--tab"][value="missions"]');
  await click('[data-missions] button');
  const cancel = '[data-mission-panel] [command="--abandon"]';

  assert.equal(
    await check(`document.querySelector('${cancel}').textContent`),
    'Cancel mission',
  );
  await click(cancel);
  await expectDock(
    `${noOffers}
      && document.querySelector('.dock-detail [data-description]').textContent === 'Available missions reset in 10 minutes.'
      && !document.querySelector('dialog[open], [data-missions] button, [data-mission-panel] button')
      && fixture.inspect()[1] === 0`,
    'canceling removes the cargo and leaves a sold-out board empty',
  );

  const beforeCancel = await check('fixture.inspect()');

  await check('fixture.missionStatus(true)');
  await expectDock(
    `!document.querySelector('[data-missions]').textContent.trim()
      && document.querySelector('.dock-detail [data-description]').textContent === 'Loading missions…'`,
    'loading a board does not briefly show a sold-out message',
  );
  await check('fixture.missionStatus(false)');
  await check(
    `fixture.missionBatch('fetch-1', 'bounty-1', 'deliver-1', 'survey-1', 'clear-1')`,
  );
  await expectDock(
    `document.querySelectorAll('[data-missions] button').length === 5
      && !document.querySelector('[data-missions] > p')`,
    'new offers appear without leaving the board',
  );

  for (const kind of ['fetch', 'bounty', 'survey', 'clear']) {
    await click(`[data-missions] button[value="mission:${kind}-1"]`);
    await acceptMission();
    await click('[data-missions] button');
    await click(cancel);
    assert.deepEqual(await check('fixture.inspect()'), beforeCancel);
    await expectDock(
      `document.querySelectorAll('[data-missions] section').length === 1
        && !document.querySelector('[data-missions] button[value="mission:${kind}-1"]')
        && !document.querySelector('[command="--abandon"]')`,
      `canceling a ${kind} job does not relist it`,
    );
  }

  await click(deliveryRow);
  await acceptMission();
  await click('[command="--tab"][value="trade"]');
  await check(`fixture.readyMission('deliver-1')`);
  await hover(dispatch);
  await expectDock(
    `document.querySelector('${dispatch} [data-trade-action]').getAttribute('data-trade-action') === 'COMPLETE'
      && document.querySelector('[data-trade-price-label]').textContent === 'Sale + reward'
      && document.querySelector('[data-trade-value]').textContent === '${430 + 8 * supplies.price}$'`,
    'Trade offers the shipment price and mission reward at the destination',
  );
  await click(dispatch);
  assert.equal((await check('fixture.inspect()'))[1], 0);
  await click('[command="--tab"][value="missions"]');
  await check(
    `fixture.missionBatch('fetch-1', 'deliver-1', 'survey-1', 'clear-1', 'courier-1')`,
  );
  await click('[data-missions] button[value="mission:courier-1"]');
  await expectDock(
    `document.querySelector('[data-mission-preview] canvas').getAttribute('data-mission-icon') === 'diamond'`,
  );
  await acceptMission();
  const assigned = await check('fixture.transactionState()[2][0]');
  const courier = '[data-trade-items] button[value="cargo:delivery-courier-1"]';

  await check('fixture.tradeCargo()');
  await click('[command="--tab"][value="trade"]');
  await expectDock(
    `document.querySelector('${courier}').ariaDisabled !== 'true'
      && document.querySelector('${courier} .dock-trade-name').textContent === 'Courier diamond'
      && document.querySelector('[value="cargo:item-0"] .dock-trade-supply').textContent === '1'`,
    'the assigned diamond is separate from ordinary diamonds',
  );
  await click('[value="cargo:item-0"]');
  assert.deepEqual(
    await check('fixture.transactionState()[2]'),
    [assigned],
    'selling ordinary diamonds skips the assigned item',
  );
  await click('[value="shop:item-0"]');
  await check(`fixture.readyMission('courier-1')`);
  await click(courier);
  await expectDock(
    `!document.querySelector('${courier}')
      && fixture.inspect()[1] === 1
      && fixture.transactionState()[2][0] !== ${assigned}`,
    'Trade hands in only the diamond assigned to the courier mission',
  );
  await click('[command="--tab"][value="missions"]');
  await click(deliveryRow);

  for (const [width, height] of [
    [1280, 720],
    [1024, 640],
    [640, 800],
  ]) {
    await resizeDock(width, height);
    await expectDock(
      `[...document.querySelectorAll('.dock-screen,.dock-header,[data-sidebar],.dock-mission-row,.dock-detail')].every(panel => panel.scrollWidth <= panel.clientWidth)`,
      `the board fits at ${width}px`,
    );

    if (width === 1024 && process.env.UI_CAPTURE_DIR) {
      await hover('.dock-detail [data-title]');
      await capture('docked-mission-compact');
    }

    const visibleMargins =
      await check(`[['[data-sidebar]', '.dock-mission-row:last-child'], ['.dock-detail', '[command="--accept"]']].flatMap(([selector, action]) => {
        const panel = document.querySelector(selector);
        panel.scrollTop = panel.scrollHeight;
        const end = panel.querySelector(action).getBoundingClientRect();
        const box = panel.getBoundingClientRect();
        panel.scrollTop = 0;
        return [end.top - box.top, box.bottom - end.bottom];
      })`);

    // Chromium rounds scroll offsets to pixels while the header uses fractional line heights.
    assert(
      visibleMargins.every((space: number) => space > -1),
      `the last mission and the inspector controls are reachable at ${width}px (${visibleMargins})`,
    );
  }

  await resizeDock(1280, 900);

  await click('[command="--tab"][value="outfitting"]');
  await focusDock('[command="--tab"][value="outfitting"]');
  await check('fixture.watchDockActivity()');
  const dockActivity = () => check('fixture.dockActivityState()');
  const activitySelection = await committedDockState();
  let activity = (await dockActivity())[0];

  await pressKey('ArrowDown');
  assert(
    (await dockActivity())[0] > activity,
    'keyboard navigation handled by the docked UI reports player activity',
  );
  assert.deepEqual(await committedDockState(), activitySelection);
  activity = (await dockActivity())[0];
  await hover('[data-outfitting] h2');
  assert(
    (await dockActivity())[0] > activity,
    'docked pointer movement reports activity',
  );
  activity = (await dockActivity())[0];
  await click('[command="--tab"][value="outfitting"]');
  assert((await dockActivity())[0] > activity, 'docked clicks report activity');
  activity = (await dockActivity())[0];
  const [wheelX, wheelY] = await check(`(() => {
    const box = document.querySelector('[data-sidebar]').getBoundingClientRect();
    return [box.x + box.width / 2, box.y + box.height / 2];
  })()`);

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseWheel',
    x: wheelX,
    y: wheelY,
    deltaX: 0,
    deltaY: 100,
  });

  await waitFor(
    `fixture.dockActivityState()[0] > ${activity}`,
    'docked scrolling reports activity',
  );
  assert.equal(
    (await dockActivity())[1],
    0,
    'docked activity preserves neutral flight controls',
  );
  activity = (await dockActivity())[0];
  await check(`fixture.refresh();
    document.querySelector('[data-loadout]').dispatchEvent(new Event('scroll', { bubbles: true }))`);
  assert.equal(
    (await dockActivity())[0],
    activity,
    'passive dock updates do not report activity',
  );
  await check('fixture.stopDockActivity()');

  await click('[command="--tab"][value="trade"]');
  const browsingTrade = await committedDockState();

  await check('window.restoreTradeLayout = fixture.tradeNavigationLayout()');
  assert(
    await check(`(() => {
      const rows = [...document.querySelectorAll('[data-trade-items] button, [data-stock-items] button')];
      const origin = rows[0].getBoundingClientRect().top;
      const step = parseFloat(getComputedStyle(rows[0]).getPropertyValue('--ui-row-height'));
      return rows.every(row => {
        const borderTop = row.getBoundingClientRect().top + parseFloat(getComputedStyle(row, '::before').top);
        const offset = (borderTop - origin) / step;
        return Math.abs(offset - Math.round(offset)) < 0.01;
      });
    })()`),
    'trade row borders stay on the same grid across columns with different group headings',
  );
  assert(
    await check(`(() => {
      const rows = selector => [...document.querySelectorAll(selector + ' button')];
      return rows('[data-trade-items]').findIndex(row => row.value === 'cargo:item-5')
        !== rows('[data-stock-items]').findIndex(row => row.value === 'shop:item-5');
    })()`),
    'the trade navigation fixture places ammunition at different button indices',
  );
  await focusDock('[data-trade-items] .dock-row[value="cargo:item-5"]');
  await pressKey('ArrowRight');
  await expectFocus(
    '[data-stock-items] .dock-row[value="shop:item-5"]',
    'Right reaches the visually nearest Buy row across different group headings',
  );
  await pressKey('ArrowLeft');
  await expectFocus(
    '[data-trade-items] .dock-row[value="cargo:item-5"]',
    'Left reaches the visually nearest Sell row across different group headings',
  );
  await focusDock('[data-trade-items] [data-trade-group="modules"] button');
  await pressKey('ArrowRight');
  await expectFocus(
    '[data-stock-items] .dock-row[value="shop:item-3"]',
    'Right from the module group reaches Opal at the closest visible height',
  );
  await pressKey('ArrowLeft');
  await expectFocus(
    '[data-trade-items] [data-trade-group="modules"] button',
    'Left from Opal reaches the closer module row rather than its button index',
  );
  await check('restoreTradeLayout()');
  await focusDock('[command="--tab"][value="trade"]');

  await pressKey('ArrowDown');
  await expectFocus('[data-trade-items] button', 'Down focuses the Sell list');
  await pressKey('ArrowRight');
  await expectFocus('[data-stock-items] button', 'Right focuses the Buy list');
  assert.deepEqual(
    await committedDockState(),
    browsingTrade,
    'Down then Right browses Trade without selecting an item',
  );

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 10,
    y: 10,
  });

  await check('document.activeElement.blur()');
  assert(
    await check(
      `Array.from(document.querySelectorAll('.dock-trade-price, .dock-trade-supply')).every(label => getComputedStyle(label).visibility === 'visible' && getComputedStyle(label, '::before').content === 'none')`,
    ),
    'idle trade rows show plain prices and supply counts',
  );
  assert(
    await check(`Array.from(document.querySelectorAll('.dock-trade-heading, .dock-trade-row')).every(row => {
      const bounds = Array.from(row.children).slice(-2).map(cell => {
        const range = document.createRange();
        range.selectNodeContents(cell);
        return range.getBoundingClientRect();
      });
      return bounds[1].left - bounds[0].right >= 10 - 0.1;
    })`),
    'trade quantities, prices, and their headings have room between columns',
  );
  assert(
    await check(`Array.from(document.querySelectorAll('.dock-trade-row')).every(row => {
      const bounds = row.getBoundingClientRect();
      const center = (bounds.top + bounds.bottom) / 2;
      return Array.from(row.querySelectorAll('.dock-row-text')).every(text => {
        const cell = text.getBoundingClientRect();
        return Math.abs((cell.top + cell.bottom) / 2 - center) < 3;
      });
    })`),
    'trade names, supply counts, and prices stay vertically centered in their row',
  );
  assert(
    await check(`Array.from(document.querySelectorAll('.dock-trade-row')).every(row => {
      const cells = Array.from(row.children);
      return cells.slice(1).every((cell, index) => {
        const previous = cells[index];
        return Math.abs(previous.getBoundingClientRect().right - cell.getBoundingClientRect().left) < 0.1
          && getComputedStyle(previous).borderRightWidth === '1px'
          && getComputedStyle(cell).borderLeftWidth === '1px';
      });
    })`),
    'adjacent trade cells join their 1px borders into 2px dividers',
  );
  assert(
    await check(
      `Array.from(document.querySelectorAll('.dock-trade-name')).every(name => getComputedStyle(name, '::after').content === 'none')`,
    ),
    'idle item names hide their trade action',
  );

  for (const selector of [
    '[data-trade-items] .dock-row',
    '[data-stock-items] .dock-row',
  ]) {
    const action = selector.startsWith('[data-trade-items]') ? 'SELL' : 'BUY';

    await hover(selector);
    assert.equal(
      await check(
        `getComputedStyle(document.querySelector('${selector} .dock-trade-name'), '::after').content`,
      ),
      `"${action}"`,
      'hovering appends the column action to the item name',
    );
    assert(
      await check(
        `getComputedStyle(document.querySelector('${selector} .dock-trade-price')).visibility === 'visible'`,
      ),
      'hovering an item keeps its price visible',
    );
    await hover(selector + ' .dock-trade-price');
    assert.deepEqual(
      await committedDockState(),
      browsingTrade,
      'hovering a price preserves ownership and selection',
    );
    await focusDock(selector);
    assert.equal(
      await check(
        `getComputedStyle(document.querySelector('${selector} .dock-trade-name'), '::after').content`,
      ),
      `"${action}"`,
      'focusing appends the column action to the item name',
    );
    assert(
      await check(
        `getComputedStyle(document.querySelector('${selector} .dock-trade-price')).visibility === 'visible'`,
      ),
      'focusing an item keeps its price visible',
    );
  }

  for (const selector of [
    '.dock-detail',
    '[command="--tab"][value="overview"]',
    '[data-stock-items] button',
    '[data-trade-items] button',
    '.dock-detail [data-description]',
    '[command="--launch"]',
  ]) {
    await hover(selector);
    assert.deepEqual(
      await committedDockState(),
      browsingTrade,
      'hovering rows, actions, sections, and the footer preserves selection and transactions',
    );
    assert.equal(
      await check(`document.querySelector('[data-back-label]').textContent`),
      'Launch',
      'hovering a Trade card does not enter its detail navigation state',
    );
  }

  await focusDock('[data-trade-items] button');

  for (const key of [
    'ArrowRight',
    'ArrowDown',
    'ArrowUp',
    'ArrowLeft',
    'Tab',
  ]) {
    await pressKey(key);
    assert.deepEqual(
      await committedDockState(),
      browsingTrade,
      `${key} moves focus without committing a Trade selection`,
    );
  }

  await checkDockTabOrder();

  await check('fixture.beamLaser()');
  await click('[data-stock-items] .dock-row[value="shop:item-5"]');
  assert.deepEqual(
    await check(`Array.from(document.querySelectorAll('[data-trade-items] [data-trade-group]'), group => [
      group.getAttribute('data-trade-group'),
      Array.from(group.querySelectorAll('.dock-trade-name'), name => name.textContent),
    ])`),
    [
      ['items', ['Diamond']],
      ['modules', ['Beam Laser']],
      ['ammunition', ['Projectile ammo']],
    ],
    'cargo tables classify items, modules, and ammunition without duplicates',
  );
  await capture('docked-cargo-groups');
  await focusDock(
    '[data-trade-items] [data-trade-group="items"] button:last-child',
  );
  await pressKey('ArrowDown');
  await expectFocus(
    '[data-trade-items] [data-trade-group="modules"] button',
    'Down crosses from items into modules',
  );
  await pressKey('ArrowDown');
  await expectFocus(
    '[data-trade-items] [data-trade-group="ammunition"] button',
    'Down crosses from modules into ammunition',
  );
  await pressKey('ArrowUp');
  await expectFocus(
    '[data-trade-items] [data-trade-group="modules"] button',
    'Up crosses back into modules',
  );
  await pressKey('ArrowDown');
  await pressKey('Enter');
  assert(
    await check(
      `!document.querySelector('[data-trade-items] [data-trade-group="ammunition"]')`,
    ),
    'selling the last ammunition hides its empty table',
  );
  await expectFocus(
    '[data-trade-items] [data-trade-group="modules"] button',
    'removing a cargo table restores focus to remaining cargo',
  );
  await pressKey('Enter');
  assert(
    await check(
      `!document.querySelector('[data-trade-items] [data-trade-group="modules"]')`,
    ),
    'selling the last module hides its empty table',
  );
  await expectFocus(
    '[data-trade-items] [data-trade-group="items"] button',
    'focus stays in cargo after the module table disappears',
  );
  await pressKey('Enter');
  await expectFocus(
    '[command="--tab"][value="trade"]',
    'selling the final cargo group returns focus to the Trade tab',
  );
  assert(
    await check(
      `!document.querySelector('[data-trade-items] [data-trade-group]') && document.querySelector('[data-trade-items]').textContent.includes('No cargo to sell.')`,
    ),
    'empty cargo shows a message without empty table headings',
  );

  for (const activation of ['Enter', ' ', 'click']) {
    await c.send('Page.reload');
    await pause(250);
    await check(
      `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
    );
    await pause(250);
    await check(
      'fixture.setFuel("full", 10000); fixture.tradeCargo(); fixture.tradeCargo()',
    );
    await click('[command="--tab"][value="trade"]');

    const activateTradeRow = async (selector: string) => {
      if (activation === 'click') {
        await check('document.activeElement.blur()');
        await click(selector);
      } else {
        await focusDock(selector);
        await pressKey(activation);
      }
    };

    const checkTradeActionVisibility = async (
      selector: string,
      action: string,
    ) => {
      if (activation === 'click') {
        const rowBorderColor = () =>
          check(`(async () => {
            const row = document.querySelector('${selector}');
            await Promise.all(row.getAnimations({subtree: true}).map(animation => animation.finished.catch(() => {})));
            return getComputedStyle(row, '::before').borderTopColor;
          })()`);
        const hoverBorder = await rowBorderColor();

        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseMoved',
          x: 10,
          y: 10,
        });

        assert.deepEqual(
          await check(`(() => {
            const row = document.querySelector('${selector}');
            return [document.activeElement === row, row.matches(':focus-visible'), row.matches(':hover'),
              getComputedStyle(row.querySelector('.dock-trade-name'), '::after').content];
          })()`),
          [true, false, false, 'none'],
          `mouse-focused ${action} rows hide their action after the pointer leaves`,
        );
        assert.notEqual(
          await rowBorderColor(),
          hoverBorder,
          'mouse focus keeps the idle border after the pointer leaves',
        );
        await hover(selector);
      } else {
        assert(
          await check(
            `document.querySelector('${selector}').matches(':focus-visible')`,
          ),
          'keyboard trade activation retains visible focus',
        );
      }

      assert.equal(
        await check(
          `getComputedStyle(document.querySelector('${selector} .dock-trade-name'), '::after').content`,
        ),
        `"${action}"`,
        'hover and visible keyboard focus show the trade action',
      );
    };

    const expectPointerTradeOverview = async () => {
      assert(
        await check(`!document.activeElement.closest('.dock-screen')
          && document.querySelector('[data-title]').textContent === 'Trade'
          && document.querySelector('[data-detail-preview]').hidden`),
        'removing a clicked Trade row returns to the overview without moving focus',
      );
    };

    const expectPointerTradePreview = async (selector: string) => {
      await hover(selector);
      assert(
        await check(`(() => {
          const row = document.querySelector(${JSON.stringify(selector)});
          return row.matches(':hover') && !row.matches(':focus')
            && document.querySelector('[data-title]').textContent === row.querySelector('.dock-trade-name').textContent
            && !document.querySelector('[data-detail-preview]').hidden;
        })()`),
        'moving to a remaining Trade row previews the item under the pointer',
      );
    };

    const ammoStock = '[data-stock-items] .dock-row[value="shop:item-5"]';

    for (let purchase = 0; purchase < 2; purchase++) {
      const before = await check('fixture.transactionState()');

      await activateTradeRow(ammoStock);
      const after = await check('fixture.transactionState()');

      assert.equal(
        after[2].length,
        before[2].length + 1,
        `${activation} buys one ammunition bundle per activation`,
      );
      assert.equal(after[3].length, before[3].length - 1);
      await checkTradeActionVisibility(ammoStock, 'BUY');
      assert(
        await check(
          `document.querySelector('[data-title]').textContent === 'Projectile ammo' && !!document.querySelector('.dock-detail [data-description]').textContent.trim()`,
        ),
        'buying from a surviving stack retains its inspector and full ammunition description',
      );
    }

    for (const resource of [0, 5]) {
      const row = `[data-trade-items] .dock-row[value="cargo:item-${resource}"]`;

      await focusDock(row);
      const price = await check(
        `document.querySelector('${row} .dock-trade-price').textContent`,
      );

      assert.equal(
        await check(`document.querySelector('[data-trade-value]').textContent`),
        price,
        'the inspector shows the price of one item',
      );
      assert.equal(
        await check(
          `document.querySelector('[data-trade-price-label]').textContent`,
        ),
        'Sell price',
      );
      assert(
        await check(
          `document.querySelector('${row} .dock-trade-name').getAttribute('data-trade-action') === 'SELL'`,
        ),
        'the cargo row offers the Sell action',
      );

      for (let remaining = 1; remaining >= 0; remaining--) {
        const before = await check('fixture.transactionState()');

        await activateTradeRow(row);
        const after = await check('fixture.transactionState()');

        assert.equal(
          after[2].length,
          before[2].length - 1,
          `${activation} sells one cargo item per activation`,
        );
        assert.equal(after[3].length, before[3].length + 1);
        assert.equal(
          after[0] - before[0],
          Number(price.slice(0, -1).replaceAll(',', '')),
        );

        if (remaining) {
          assert.equal(
            await check(
              `document.querySelector('${row} .dock-trade-supply').textContent`,
            ),
            String(remaining),
          );
          await expectFocus(row, 'selling from a stack keeps its row focused');
          await checkTradeActionVisibility(row, 'SELL');
        } else {
          assert(
            await check(`!document.querySelector('${row}')`),
            'selling the last item removes its row',
          );

          if (activation === 'click') await expectPointerTradeOverview();
        }
      }
    }

    await c.send('Page.reload');
    await pause(250);
    await check(
      `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
    );
    await pause(250);
    await check(
      'fixture.setFuel("full", 10000); fixture.beamLaser(); fixture.beamLaser()',
    );
    const stockIds = await check('fixture.moduleStock()');

    await click('[command="--tab"][value="trade"]');
    assert.deepEqual(
      await check(`Array.from(document.querySelectorAll('[data-stock-items] [data-trade-group]'), group => [
        group.getAttribute('data-trade-group'),
        Array.from(group.querySelectorAll('.dock-trade-name'), name => name.textContent),
      ])`),
      [
        ['modules', ['Beam Laser', 'Beam Laser']],
        ['ammunition', ['Projectile ammo']],
      ],
      'station stock separates modules and ammunition into matching trade tables',
    );
    const beforeTrade = await committedDockState();
    const firstStock = `[data-stock-items] .dock-row[value="shop:module-${stockIds[0]}"]`;
    const secondStock = `[data-stock-items] .dock-row[value="shop:module-${stockIds[1]}"]`;

    await focusDock(firstStock);
    await pressKey('ArrowDown');
    await expectFocus(secondStock, 'Down focuses the next stock item');

    if (activation === 'Enter') {
      await hover(firstStock);
      const stockActions = () =>
        check(`['${firstStock}', '${secondStock}'].map(selector => {
          const row = document.querySelector(selector);
          return getComputedStyle(row.querySelector('.dock-trade-name'), '::after').content;
        })`);

      assert.deepEqual(
        await stockActions(),
        ['"BUY"', 'none'],
        'pointer hover shows its trade action and hides the separate keyboard action',
      );
      await pressKey('ArrowRight');
      await expectFocus(
        secondStock,
        'hover preserves the keyboard navigation position',
      );
      assert.deepEqual(
        await stockActions(),
        ['none', '"BUY"'],
        'an arrow key restores the focused trade action and hides the stationary hover action',
      );
    }

    await pressKey('ArrowUp');
    await expectFocus(firstStock, 'Up returns to the previous stock item');
    await pressKey('ArrowLeft');
    await expectFocus(
      '[data-trade-items] .dock-row',
      'Left focuses cargo directly',
    );
    await pressKey('ArrowRight');
    await expectFocus(firstStock, 'Right returns directly to station stock');
    await pressKey('ArrowDown');
    await pressKey('ArrowRight');
    await expectFocus(
      secondStock,
      'Right at the final item column keeps focus on its row',
    );
    assert.deepEqual(
      await committedDockState(),
      beforeTrade,
      'arrow navigation only inspects items',
    );
    const beforePurchase = await check('fixture.transactionState()');

    await check('fixture.replaceTradeCargo()');

    if (activation === 'click') {
      await click(secondStock + ' .dock-trade-price');
    } else {
      await pressKey(activation);
    }

    const purchased = await check('fixture.transactionState()');

    assert(
      purchased[2].includes(stockIds[1]) &&
        !purchased[3].includes(stockIds[1]) &&
        purchased[3].includes(stockIds[0]),
      `${activation} buys exactly the activated row's module instance`,
    );
    assert.equal(purchased[2].length, beforePurchase[2].length + 1);
    assert(purchased[0] < beforePurchase[0]);

    if (activation === 'click') {
      await expectPointerTradeOverview();
      await expectPointerTradePreview(firstStock);
    } else {
      await expectFocus(
        `${ammoStock}:focus-visible`,
        'a keyboard purchase focuses the next station stock row',
      );
    }

    const soldRow = `[data-trade-items] .dock-row[value="cargo:module-${stockIds[1]}"]`;
    const previousCargo = await check(
      `document.querySelector('${soldRow}').previousElementSibling.value`,
    );
    const remainingCargo = `[data-trade-items] .dock-row[value="${previousCargo}"]`;

    await focusDock(soldRow);
    await check('fixture.replaceTradeCargo()');

    if (activation === 'click') {
      await click(soldRow + ' .dock-trade-price');
    } else {
      await pressKey(activation);
    }

    const sold = await check('fixture.transactionState()');

    assert.deepEqual(
      sold.slice(0, 3),
      beforePurchase.slice(0, 3),
      `${activation} sells exactly the activated row's module and restores ownership and balance`,
    );
    assert.equal(sold[3].length, beforePurchase[3].length);
    assert(
      sold[3].includes(stockIds[0]),
      'selling preserves the other stock instance',
    );

    if (activation === 'click') {
      await expectPointerTradeOverview();
      await expectPointerTradePreview(remainingCargo);
    } else {
      await expectFocus(
        `${remainingCargo}:focus-visible`,
        'a keyboard sale focuses the previous cargo row when selling the last row',
      );
    }

    await check('fixture.setFuel("full", 0)');
    await focusDock(firstStock);
    assert(
      await check(
        `document.querySelector('${firstStock}').getAttribute('aria-disabled') === 'true'`,
      ),
      'unaffordable rows remain focusable and marked unavailable',
    );
    const unaffordable = await check('fixture.transactionState()');

    await pressKey('Enter');
    await pressKey(' ');
    await click(firstStock);
    await expectFocus(
      firstStock,
      'unavailable rows remain focusable for inspection',
    );
    assert.deepEqual(
      await check('fixture.transactionState()'),
      unaffordable,
      'unavailable row activation cannot spend credits or transfer cargo',
    );
    await check('fixture.setFuel("full", 10000); fixture.fillCargo()');
    assert(
      await check(
        `Array.from(document.querySelectorAll('[data-stock-items] .dock-row')).every(button => button.getAttribute('aria-disabled') === 'true')`,
      ),
      'full cargo blocks every stock row purchase',
    );
    const fullCargo = await check('fixture.transactionState()');

    await pressKey('Enter');
    await pressKey(' ');
    await click(firstStock);
    assert.deepEqual(await check('fixture.transactionState()'), fullCargo);
  }

  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await pause(250);

  for (const activation of ['Enter', ' ']) {
    for (const tab of dockTabs) {
      await focusDock(`[command="--tab"][value="${tab}"]`);
      await pressKey(activation);
      assert(
        await check(
          `document.querySelector('[command="--tab"][value="${tab}"]').hasAttribute('aria-current')`,
        ),
        `${activation} activates the ${tab} tab`,
      );
      await checkDockTabOrder();
      await focusDock(`[command="--tab"][value="${tab}"]`);
      await pressKey('ArrowUp');
      await expectFocus(
        `[command="--tab"][value="${tab}"]`,
        'Up at the top does not move sideways through tabs',
      );
    }

    await focusDock('[command="--tab"][value="overview"]');
    await pressKey(activation);
    await focusDock('[command="--tab"][value="outfitting"]');
    await pressKey(activation);
    await expectFocus(
      '[command="--tab"][value="outfitting"]',
      'activating Outfitting leaves focus on its tab',
    );
    await pressKey('ArrowDown');
    await expectFocus(
      '.dock-row[value="hull:0"]',
      'Down enters the loadout from the Outfitting tab',
    );

    for (const key of ['hull:0', 'mount:0', 'mount:2']) {
      await focusDock(`[data-loadout] .dock-row[value="${key}"]`);

      for (const arrow of ['ArrowLeft', 'ArrowRight']) {
        await pressKey(arrow);
        await expectFocus(
          `.dock-row[value="${key}"]`,
          'horizontal arrows do not move through loadout rows',
        );
      }

      await pressKey(activation);
      assert(
        await check(`!!document.activeElement.closest('.dock-inspector')`),
        `${activation} opens details or the compatible-module list for an empty slot`,
      );

      if (key === 'mount:2') {
        assert(
          await check(
            `!document.querySelector('[data-candidates] [aria-pressed="true"]')`,
          ),
          'opening an empty slot leaves all compatible modules unselected',
        );
      } else {
        await checkDetailArrowNavigation();
      }

      if (key !== 'hull:0') {
        await check(`window.detailControl = document.activeElement`);
        await pressKey('ArrowRight');
        await pressKey('ArrowLeft');
        assert(
          await check(`document.activeElement === detailControl`),
          'opposite horizontal arrows restore focus within the same panel',
        );
        await checkDockTabOrder();
      } else {
        await pressKey('Tab');
        await expectFocus(
          '[command="--launch"]',
          'Tab from a detail card with no enabled actions reaches the footer',
        );
      }

      await pressKey('Escape');
      await expectFocus(
        `.dock-row[value="${key}"]`,
        'Escape restores the original loadout row after keyboard navigation',
      );
      await pressKey('Escape', { repeat: true });
      assert(
        await check(`!fixture.inspect()[3]`),
        'holding Escape after closing details does not launch',
      );
    }

    await focusDock('[data-loadout] .dock-row[value="mount:0"]');
    await pressKey(activation);
    await check(
      `document.querySelector('[data-loadout]').lastElementChild.lastElementChild.focus()`,
    );
    await check('window.lastLoadoutFocus = document.activeElement');
    await pressKey('ArrowDown');
    await expectFocus(
      '[command="--launch"]',
      'Down from the final loadout row reaches the footer',
    );
    await pressKey('ArrowUp');
    assert(
      await check('document.activeElement === lastLoadoutFocus'),
      'Up from the footer returns to the same loadout row even with details open',
    );
    await pressKey('Escape');

    await focusDock('[command="--tab"][value="hangar"]');
    await pressKey(activation);
    await focusDock('[data-owned-ships] button');
    await pressKey(activation);
    await focusDock('[command="--ship"][value="PAINT"]');
    await pressKey(activation);
    await expectFocus(
      '[command="--paint"]',
      'opening Hull Paint focuses an unlocked swatch',
    );
    assert(
      await check(
        `document.querySelector('[command="--tab"][value="hangar"]').hasAttribute('aria-current')`,
      ),
      'Hull Paint preserves the Hangar tab',
    );
    await checkDetailArrowNavigation();
    await focusDock('[command="--paint"]');
    await check(`window.firstPaint = document.activeElement`);
    await pressKey('ArrowRight');
    assert(
      await check(
        `document.activeElement !== firstPaint && document.activeElement.matches('[command="--paint"]:not(:disabled)')`,
      ),
      'Right moves to the next unlocked paint',
    );
    await pressKey('ArrowLeft');
    assert(
      await check(`document.activeElement === firstPaint`),
      'Left returns to the previous unlocked paint',
    );
    await pressKey(activation);
    assert(
      await check(
        `document.activeElement.getAttribute('aria-pressed') === 'true'`,
      ),
      'Enter and Space apply the focused paint',
    );
    await checkDockTabOrder();
    await pressKey('Escape');
    await expectFocus(
      '[data-owned-ships] button',
      'Escape returns to the owned ship row',
    );

    await click('[command="--tab"][value="overview"]');
    await focusDock('[command="--hull-paint"]');
    await pressKey(activation);
    await pressKey('Escape');
    await expectFocus(
      '[command="--hull-paint"]',
      'Escape returns to the overview paint button',
    );
  }

  await check(`fixture.damageHull()`);
  await click('[command="--tab"][value="hangar"]');
  await click('[data-owned-ships] button');
  await focusDock('[command="--ship"][value="REPAIR"]');
  await pressKey('Enter');
  await expectFocus(
    '[commandfor="ship-sale-dialog"][command="show-modal"]',
    'repairing from Hangar skips the newly disabled Repair All button',
  );
  await check(`fixture.damageHull()`);
  await click('[command="--tab"][value="overview"]');
  await focusDock('[command="--repair-all"]');
  await pressKey(' ');
  await expectFocus(
    '[command="--hull-paint"]',
    'repairing from the overview preserves focus on an enabled action',
  );

  await focusDock('[command="--tab"][value="trade"]');
  await pressKey('Enter');
  await focusDock(
    '[data-stock-items] > .dock-trade-table:last-child button:last-child',
  );
  await pressKey('Tab');
  await expectFocus(
    '[command="--launch"]',
    'Tab from stock skips the informational card and reaches Launch',
  );
  await pressKey('Tab', { shift: true });
  await expectFocus(
    '[data-stock-items] > .dock-trade-table:last-child button:last-child',
    'Shift+Tab returns from Launch to the final stock row',
  );

  await check('fixture.tradeCargo()');
  await focusDock('[data-trade-items] button:last-child');
  await pressKey(' ');
  await expectFocus(
    '[command="--tab"][value="trade"]',
    'selling the last cargo row restores focus to the active tab',
  );
  assert(
    await check(
      `document.querySelector('[data-back-label]').textContent === 'Launch'`,
    ),
    'selling the last cargo closes its detail navigation state',
  );
  await focusDock(
    '[data-stock-items] > .dock-trade-table:last-child button:last-child',
  );
  await pressKey('Tab');
  await expectFocus(
    '[command="--launch"]',
    'Trade cards have no extra focus stops',
  );
  await pressKey('Tab', { shift: true });
  await expectFocus(
    '[data-stock-items] > .dock-trade-table:last-child button:last-child',
    'returning from the footer preserves the current stock row',
  );
  await focusDock('[data-stock-items] .dock-row[value="shop:item-0"]');
  await pressKey('Enter');
  await expectFocus(
    '[data-stock-items] button',
    'buying an entire stock row restores focus to remaining stock',
  );

  await check('document.activeElement.blur()');
  await pressKey('ArrowDown');
  await expectFocus(
    '[command="--tab"][value="trade"]',
    'arrow navigation without focus starts from the active station tab',
  );
  await check('document.activeElement.blur()');
  await pressKey('Tab', { shift: true });
  await expectFocus(
    '[command="--launch"]',
    'Shift+Tab without focus starts at the station footer',
  );

  await focusDock('[command="--tab"][value="outfitting"]');
  await pressKey('Enter');
  await focusDock('.dock-row[value="mount:0"]');
  await pressKey('Enter');
  await check('fixture.damage()');
  await focusDock('[command="--item"][value="FIX"]');
  await pressKey(' ');
  await expectFocus(
    '[command="--item"][value="REMOVE"]',
    'repairing a module moves focus off its disabled Repair action',
  );
  const fittedKeyboardState = await check('fixture.inspect()');

  await pressKey('Enter', { repeat: true });
  assert.deepEqual(
    await check('fixture.inspect()'),
    fittedKeyboardState,
    'repeated Enter does not activate Remove',
  );
  await pressKey('Enter');
  await expectFocus(
    '[data-candidates] button:first-child',
    'Remove focuses the first compatible module with no card selected',
  );
  await expectEmptySlot();
  assert(
    await check(`!document.querySelector('[data-fitting-preview]').hidden`),
  );
  const emptySlotState = await committedDockState();
  const candidateKeys = await check(`[
    ...document.querySelectorAll('[data-candidates] .dock-row')
  ].map(button => button.value)`);

  await check('fixture.watchDockPreview()');

  const fittingState = () => {
    assert.equal(errors().length, 0, errors().join('\n'));
    return check('fixture.fittingPreviewState()');
  };

  const waitForFitting = async (condition: string) => {
    for (let attempt = 0; attempt < 100; attempt++) {
      assert.equal(errors().length, 0, errors().join('\n'));

      if (
        await check(`(() => {
        const [module, active, progress] = fixture.fittingPreviewState();
        return ${condition};
      })()`)
      ) {
        return;
      }

      await pause(50);
    }

    assert.fail(`fitting preview did not settle: ${condition}`);
  };

  const firstCandidate = `[data-candidates] .dock-row[value="${candidateKeys[0]}"]`;
  const secondCandidate = `[data-candidates] .dock-row[value="${candidateKeys[1]}"]`;

  for (const direction of [1, -1]) {
    const arrow = direction > 0 ? 'ArrowDown' : 'ArrowUp';

    await focusDock('[data-candidates]');

    for (let step = 0; step <= candidateKeys.length; step++) {
      await pressKey(arrow);
      const index =
        direction > 0
          ? Math.min(step, candidateKeys.length - 1)
          : Math.max(candidateKeys.length - 1 - step, 0);

      await expectFocus(
        `[data-candidates] .dock-row[value="${candidateKeys[index]}"]`,
        `${arrow} enters the compatible-module list and stops at its end`,
      );
      assert.deepEqual(await committedDockState(), emptySlotState);
      await expectEmptySlot();
    }
  }

  await focusDock('[data-candidates]');
  await hover(firstCandidate);
  await waitForFitting('active && progress === 1');
  const firstFitting = await fittingState();

  await hover(`${firstCandidate} span:last-of-type`);
  assert.deepEqual(
    await fittingState(),
    firstFitting,
    'moving between children within a compatible row keeps it active',
  );
  await hover('[data-candidate-panel] h2');
  const leavingRow = await fittingState();

  assert.equal(leavingRow[0], firstFitting[0]);
  assert.equal(
    leavingRow[1],
    false,
    'leaving an individual compatible row deactivates it inside the same panel',
  );
  assert(leavingRow[2] > 0, 'the outgoing fitting remains while it retracts');
  await waitForFitting('module === null');
  assert.deepEqual(await committedDockState(), emptySlotState);
  await expectEmptySlot();

  await hover(firstCandidate);
  await waitForFitting('active && progress === 1');

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 10,
    y: 10,
  });

  const leavingPanel = await fittingState();

  assert.equal(leavingPanel[0], firstFitting[0]);
  assert.equal(leavingPanel[1], false);
  assert(
    leavingPanel[2] > 0,
    'leaving the panel also retracts the fitting instead of removing it instantly',
  );
  await waitForFitting('module === null');

  await focusDock(firstCandidate);
  await waitForFitting('active && progress === 1');
  await focusDock('[data-candidates]');
  const leavingFocus = await fittingState();

  assert.equal(leavingFocus[0], firstFitting[0]);
  assert.equal(leavingFocus[1], false);
  assert(leavingFocus[2] > 0, 'moving focus off a row plays retraction');
  await waitForFitting('module === null');

  await hover(firstCandidate);
  await waitForFitting('active && progress === 1');
  await hover(secondCandidate);
  const switchingFitting = await fittingState();

  assert.equal(switchingFitting[0], firstFitting[0]);
  assert.equal(switchingFitting[1], false);
  assert(
    switchingFitting[2] > 0,
    'switching compatible rows retracts the outgoing module before replacing it',
  );
  await waitForFitting('active && progress === 1');
  assert.notEqual((await fittingState())[0], firstFitting[0]);
  assert.deepEqual(await committedDockState(), emptySlotState);

  for (const key of candidateKeys) {
    await hover(`[data-candidates] .dock-row[value="${key}"]`);
    assert.deepEqual(
      await committedDockState(),
      emptySlotState,
      'hovering compatible modules preserves the empty-slot selection',
    );
    await expectEmptySlot();
    await focusDock(`[data-candidates] .dock-row[value="${key}"]`);

    for (const arrow of ['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight']) {
      await pressKey(arrow);
      assert.deepEqual(
        await committedDockState(),
        emptySlotState,
        'arrow navigation previews compatible modules without selecting them',
      );
      await expectEmptySlot();
    }
  }

  await checkDockTabOrder();
  await focusDock(`[data-candidates] .dock-row[value="${candidateKeys[0]}"]`);
  await check('fixture.damageHull()');
  await expectFocus(
    `[data-candidates] .dock-row[value="${candidateKeys[0]}"]`,
    'replicated hull changes preserve focus without selecting a candidate',
  );
  await selectCandidate(
    `[data-candidates] .dock-row[value="${candidateKeys[0]}"]`,
    ' ',
  );
  const activatedCandidate = await committedDockState();
  const activatedTitle = await check(
    `document.querySelector('[data-title]').textContent`,
  );

  await click(firstCandidate);
  await expectFocus(
    firstCandidate,
    'clicking a compatible module keeps focus on its row',
  );
  assert(
    await check(`!document.activeElement.matches(':focus-visible')`),
    'clicking a compatible module does not show keyboard focus',
  );
  await waitForFitting('active && progress === 1');
  await hover('[data-title]');
  await waitForFitting('active && progress === 1');
  const leavingSelectedRow = await fittingState();

  assert.equal(leavingSelectedRow[0], firstFitting[0]);
  assert.equal(
    leavingSelectedRow[1],
    true,
    'leaving a mouse-focused row keeps the selected fitting active',
  );
  assert(
    await check(
      `document.activeElement === document.querySelector(${JSON.stringify(firstCandidate)})`,
    ),
    'hovering card content does not blur its focused row',
  );
  await focusDock('.dock-detail');
  await waitForFitting('active && progress === 1');
  assert.equal(
    (await fittingState())[0],
    firstFitting[0],
    'the explicitly selected fitting stays active when focus moves to its card',
  );
  assert.deepEqual(await committedDockState(), activatedCandidate);

  await hover(secondCandidate);
  await waitForFitting('active && progress === 1');
  assert.notEqual(
    (await fittingState())[0],
    firstFitting[0],
    'hovering another candidate temporarily previews it over the selected fitting',
  );
  await hover('[data-title]');
  await waitForFitting('active && progress === 1');
  assert.equal(
    (await fittingState())[0],
    firstFitting[0],
    'leaving another candidate restores the active selected fitting',
  );
  assert.deepEqual(await committedDockState(), activatedCandidate);

  for (const key of candidateKeys) {
    await hover(`[data-candidates] .dock-row[value="${key}"]`);
    await focusDock(`[data-candidates] .dock-row[value="${key}"]`);
    assert.deepEqual(await committedDockState(), activatedCandidate);
    assert.equal(
      await check(`document.querySelector('[data-title]').textContent`),
      activatedTitle,
      'browsing other candidates keeps details on the explicitly selected module',
    );
  }

  await focusDock('[data-candidates] button:last-child');
  await pressKey('ArrowDown');
  await expectFocus(
    '[data-candidates] button:last-child',
    'Down stops at the last compatible module even with a card selected',
  );
  await focusDock(firstCandidate);
  await pressKey('ArrowUp');
  await expectFocus(
    firstCandidate,
    'Up stops at the first compatible module even with a card selected',
  );
  assert.deepEqual(await committedDockState(), activatedCandidate);
  await focusDock('[data-candidates] button:last-child');
  await pressKey('Tab');
  await expectFocus(
    '[command="--item"][value="EQUIP"]',
    'Tab from the last compatible module reaches the selected card actions',
  );
  await waitForFitting('active && progress === 1');
  assert.equal(
    (await fittingState())[1],
    true,
    'moving focus to the selected card restores its active fitting preview',
  );
  assert.deepEqual(await committedDockState(), activatedCandidate);
  await pressKey('ArrowUp');
  assert(
    await check(`document.activeElement === [...document.querySelectorAll('.dock-detail button:not(:disabled)')]
      .filter(button => button.getClientRects().length)[0]`),
    'Up stops at the first card action inside the selected detail panel',
  );
  assert.deepEqual(await committedDockState(), activatedCandidate);
  await checkDetailArrowNavigation();
  await focusDock('[command="--item"][value="EQUIP"]');
  await pressKey('ArrowDown');
  await expectFocus(
    '[command="--item"][value="SELL"]',
    'Down moves from Equip to Sell',
  );
  await focusDock('[command="--item"][value="EQUIP"]');
  await pressKey('Tab', { shift: true });
  await expectFocus(
    '[data-candidates] button:last-child',
    'Shift+Tab leaves the detail panel for the compatible-module list',
  );

  assert(
    await check(`(() => {
      const card = document.querySelector('.dock-detail');
      card.scrollTop = card.scrollHeight;
      return card.scrollTop > 0;
    })()`),
    'the selected module card can scroll independently below the list',
  );
  await selectCandidate(
    `[data-candidates] .dock-row[value="${candidateKeys[1]}"]`,
  );
  await selectCandidate(
    `[data-candidates] .dock-row[value="${candidateKeys[0]}"]`,
  );
  assert.deepEqual(await committedDockState(), activatedCandidate);

  await focusDock('[command="--item"][value="EQUIP"]');
  await waitForFitting('active && progress === 1');
  const beforeEquipping = await fittingState();

  await pressKey(' ');
  await expectFocus(
    '[command="--item"][value="REMOVE"]',
    'equipping a candidate restores an enabled module action',
  );
  assert.deepEqual(
    await check('fixture.inspect()'),
    fittedKeyboardState,
    'Space on Equip fits the selected owned module',
  );
  assert.deepEqual(
    await fittingState(),
    beforeEquipping,
    'equipping the previewed module preserves its deployment without replaying the animation',
  );
  await pressKey('Escape');
  await expectFocus(
    '.dock-row[value="mount:0"]',
    'Escape after refitting returns to its loadout row',
  );
  await focusDock('.dock-row[value="hull:0"]');
  await pressKey('Enter');
  await expectFocus(
    '[command="--item"][value="FIX"]',
    'a damaged hull focuses Repair',
  );
  await checkDetailArrowNavigation();
  await focusDock('[command="--item"][value="FIX"]');
  await pressKey('Enter');
  await expectFocus(
    '.dock-row[value="hull:0"]',
    'repairing the hull returns to its row when no detail actions remain',
  );
  await pressKey('Escape');

  await click('[command="--tab"][value="overview"]');
  await focusDock('[command="--hull-paint"]');
  await pressKey('ArrowUp');
  await expectFocus(
    '[command="--tab"][value="overview"]',
    'Up skips disabled Refuel and Repair All and reaches Overview',
  );
  await focusDock('[command="--hull-paint"]');
  await check('fixture.damageHull()');
  await pressKey('ArrowUp');
  await expectFocus(
    '[command="--repair-all"]',
    'Up reaches Repair All when it becomes available',
  );
  await pressKey('ArrowDown');
  await expectFocus('[command="--hull-paint"]', 'Down returns to Hull Paint');
  await pressKey('Enter');
  await pressKey('ArrowDown');
  await expectFocus(
    '[command="--paint"]',
    'Down stays within the paint controls',
  );
  await pressKey('ArrowUp');
  await expectFocus(
    '[command="--paint"]',
    'Up stays within the paint controls',
  );
  await focusDock('[command="--launch"]');
  await pressKey(' ');
  await expectFocus(
    '[command="--hull-paint"]',
    'Space on Back closes details and restores the opener',
  );
  assert(
    await check('!fixture.inspect()[3]'),
    'Back does not launch while a detail panel is open',
  );

  await click('[command="--tab"][value="outfitting"]');
  await focusDock('.dock-row[value="mount:5"]');
  await check(
    `window.hoverBox = document.activeElement.getBoundingClientRect().toJSON()`,
  );
  const hoverBox = await check('hoverBox');

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: hoverBox.x + hoverBox.width / 2,
    y: hoverBox.y + hoverBox.height / 2,
  });

  await check(`document.querySelector('.dock-row[value="hull:0"]').focus()`);
  await pause(100);
  await expectFocus(
    '.dock-row[value="hull:0"]',
    'scrolling keyboard focus does not hand control to a stationary mouse',
  );
  await pressKey('ArrowDown');
  await expectFocus(
    '.dock-row[value="hull:1"]',
    'arrow navigation continues after scrolling beneath the pointer',
  );

  await check('fixture.setFuel("full", 0)');
  await focusDock('[command="--tab"][value="trade"]');
  await pressKey('Enter');
  await focusDock(
    '[data-stock-items] > .dock-trade-table:last-child button:last-child',
  );
  const unavailableTrade = await committedDockState();

  await pressKey('Enter');
  await pressKey(' ');
  await expectFocus(
    '[data-stock-items] > .dock-trade-table:last-child button:last-child',
    'unaffordable item activation keeps its row focused',
  );
  assert.deepEqual(
    await committedDockState(),
    unavailableTrade,
    'unaffordable activation preserves cargo and credits',
  );

  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await pause(250);
  await focusDock('[command="--tab"][value="outfitting"]');
  await pressKey('Enter');
  const initialTransaction = await check('fixture.transactionState()');

  await focusDock('.dock-row[value="mount:0"]');
  await pressKey('Enter');
  await focusDock('[command="--item"][value="REMOVE"]');
  await pressKey('Enter');
  await expectFocus(
    '[data-candidates] button:first-child',
    'Remove focuses the first compatible module without selecting it',
  );
  await expectEmptySlot();
  await selectCandidate(
    `[data-candidates] .dock-row[value="owned-${initialTransaction[1][0]}"]`,
  );
  await focusDock('[command="--item"][value="EQUIP"]');
  await pressKey('Enter');
  await expectFocus(
    '[command="--item"][value="REMOVE"]',
    'the Equip action returns focus to fitted module controls',
  );
  assert.deepEqual(
    await check('fixture.transactionState()'),
    initialTransaction,
    'removing and equipping preserves credits and module ownership',
  );
  await focusDock('[command="--item"][value="SELL"]');
  await pressKey('Enter');
  await expectFocus(
    '[data-candidates] button:first-child',
    'selling a fitted module focuses replacements for its empty slot',
  );
  await expectEmptySlot();
  assert(
    await check(
      `document.querySelector('[data-back-label]').textContent === 'Back'
        && document.querySelector('[data-loadout] .dock-row[value="mount:0"]').getAttribute('aria-pressed') === 'true'`,
    ),
    'selling a module keeps its vacated slot selected',
  );
  const soldTransaction = await check('fixture.transactionState()');

  assert.equal(soldTransaction[1][0], null);
  assert.equal(
    soldTransaction[2].length,
    0,
    'selling a fitted module leaves no temporary cargo',
  );
  assert.equal(
    soldTransaction[3].length,
    initialTransaction[3].length + 1,
    'the sold module reaches station stock',
  );

  const catalogueKey = await check(
    `document.querySelector('[data-candidates] .dock-row[value^="shop-"]').value`,
  );

  await selectCandidate(`[data-candidates] .dock-row[value="${catalogueKey}"]`);
  await focusDock('[command="--item"][value="BUY"]');
  await pressKey('Enter');
  await expectFocus(
    '[command="--item"][value="REMOVE"]',
    'the Buy action automatically fits the purchased module and focuses Remove',
  );
  const boughtTransaction = await check('fixture.transactionState()');

  assert.equal(
    boughtTransaction[2].length,
    0,
    'the fitted purchase does not occupy cargo',
  );
  assert.notEqual(
    boughtTransaction[1][0],
    null,
    'the purchased instance occupies the selected mount',
  );
  await focusDock('[command="--item"][value="SELL"]');
  await pressKey('Enter');
  await expectFocus(
    '[data-candidates] button:first-child',
    'selling the automatically fitted purchase focuses replacements for its empty slot',
  );
  await expectEmptySlot();
  assert(
    await check(
      `!!document.querySelector('[data-candidates] .dock-row[value="${catalogueKey}"]')`,
    ),
    'the catalogue option returns after selling the last owned copy',
  );
  await pressKey('Escape');

  await focusDock('[command="--tab"][value="trade"]');
  await pressKey('Enter');
  const stockIds = await check('fixture.moduleStock()');

  await focusDock(
    `[data-stock-items] .dock-row[value="shop:module-${stockIds[1]}"]`,
  );
  await check('fixture.replaceTradeCargo()');
  await pressKey('Enter');
  const tradeBought = await check('fixture.transactionState()');

  assert(
    tradeBought[2].includes(stockIds[1]) &&
      tradeBought[3].includes(stockIds[0]) &&
      !tradeBought[3].includes(stockIds[1]),
    'Trade buys the selected instance when identical modules share a name',
  );
  await expectFocus(
    '[data-stock-items] button',
    'buying a module returns to station stock',
  );
  await focusDock(
    `[data-trade-items] .dock-row[value="cargo:module-${stockIds[1]}"]`,
  );
  await check('fixture.replaceTradeCargo()');
  await pressKey('Enter');
  await expectFocus(
    '[command="--tab"][value="trade"]',
    'selling the only cargo module returns to the Trade tab',
  );
  assert.equal((await check('fixture.transactionState()'))[2].length, 0);

  await focusDock(
    `[data-stock-items] .dock-row[value="shop:module-${stockIds[0]}"]`,
  );
  await check(`fixture.withdrawStock(${stockIds[0]})`);
  await expectFocus(
    '[data-stock-items] button',
    'stock disappearing while its row is focused returns to remaining stock',
  );
  assert(
    await check(
      `document.querySelector('[data-back-label]').textContent === 'Launch' && !document.querySelector('[data-stock-items] [aria-pressed="true"]')`,
    ),
    'withdrawn stock clears stale selection and detail navigation',
  );

  await check('fixture.beamLaser(); fixture.beamLaser()');
  const duplicateIds = (await check('fixture.transactionState()'))[2];

  await check('fixture.fillCargo()');
  await focusDock('[data-stock-items] button:first-child');
  await pressKey('Enter');
  assert(
    await check(
      `document.activeElement.getAttribute('aria-disabled') === 'true'`,
    ),
    'Trade disables the Buy row when cargo is full',
  );
  const fullTransaction = await check('fixture.transactionState()');

  await pressKey('Enter');
  assert.deepEqual(
    await check('fixture.transactionState()'),
    fullTransaction,
    'activating an unavailable purchase leaves ownership and credits unchanged',
  );
  await focusDock('[command="--tab"][value="outfitting"]');
  await pressKey('Enter');
  await focusDock('.dock-row[value="mount:1"]');
  await pressKey('Enter');
  assert(
    await check(
      `document.querySelector('[command="--item"][value="REMOVE"]').disabled && !document.querySelector('[command="--item"][value="SELL"]').disabled`,
    ),
    'full cargo disables removal but allows selling an equipped module',
  );
  await pressKey('Escape');
  await focusDock('.dock-row[value="mount:0"]');
  await pressKey('Enter');
  await expectEmptySlot();
  await selectCandidate('[data-candidates] .dock-row[value^="shop-"]');
  assert(
    await check(
      `!document.querySelector('[command="--item"][value="BUY"]').disabled`,
    ),
    'Outfitting can buy directly into an empty mount when cargo is full',
  );
  await selectCandidate(
    `[data-candidates] .dock-row[value="owned-${duplicateIds[1]}"]`,
  );
  await focusDock('[command="--item"][value="EQUIP"]');
  await pressKey('Enter');
  const fittedDuplicate = await check('fixture.transactionState()');

  assert.equal(
    fittedDuplicate[1][0],
    duplicateIds[1],
    'equipping the second identical module uses its exact ID',
  );
  assert(
    fittedDuplicate[2].includes(duplicateIds[0]) &&
      !fittedDuplicate[2].includes(duplicateIds[1]),
    'equipping frees cargo space without taking the other owned copy',
  );
  assert.equal(fittedDuplicate[2].length, fullTransaction[2].length - 1);
  await expectFocus(
    '[command="--item"][value="REMOVE"]',
    'equipping from full cargo leaves an enabled Remove action',
  );
  await pressKey('Enter');
  await expectFocus(
    '[data-candidates] button:first-child',
    'removing an identical module focuses the first candidate with both copies unselected',
  );
  await expectEmptySlot();
  await selectCandidate(
    `[data-candidates] .dock-row[value="owned-${duplicateIds[1]}"]`,
  );
  await focusDock('[command="--item"][value="SELL"]');
  await pressKey('Enter');
  const soldDuplicate = await check('fixture.transactionState()');

  assert(
    soldDuplicate[2].includes(duplicateIds[0]) &&
      !soldDuplicate[2].includes(duplicateIds[1]),
    'selling the second fitting candidate preserves the first copy',
  );
  await expectFocus(
    '[data-candidates] button:first-child',
    'selling from full cargo keeps replacements for the empty slot focused',
  );
  await expectEmptySlot();
  await selectCandidate('[data-candidates] .dock-row[value^="shop-"]');
  await focusDock('[command="--item"][value="BUY"]');
  await pressKey('Enter');
  const rejectedId = (await check('fixture.transactionState()'))[1][0];

  await check(`fixture.rejectPurchase(${rejectedId})`);
  await expectFocus(
    '[data-candidates] button:first-child',
    'a rejected fitted purchase focuses the first compatible module',
  );
  await expectEmptySlot();

  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await pause(250);

  await click('[command="--tab"][value="overview"]');
  const [initialFuel, initialCredits, capacity] = await check(
    'fixture.fuelState()',
  );

  await check('fixture.setFuel(0, 0)');
  const refuelCost = await check('fixture.fuelState()[3]');

  assert(
    await check(`document.querySelector('[command="--refuel"]').disabled`),
    'refuel requires enough credits',
  );

  if (refuelCost > 0) {
    await check(`fixture.setFuel(0, ${refuelCost})`);
    await click('[command="--refuel"]');
    assert.deepEqual(
      await check('fixture.fuelState()'),
      [capacity, 0, capacity, 0],
      'refuel fills the tank and deducts the quoted amount',
    );
  }

  await check(`fixture.setFuel(${capacity - 0.5}, ${initialCredits})`);
  assert(
    await check(`document.querySelector('[command="--refuel"]').disabled`),
    'fuel that rounds to full cannot be refilled',
  );
  await check(`fixture.setFuel(${initialFuel}, ${initialCredits})`);
  await check(`document.activeElement.blur()`);

  const icon = await check(`(() => {
    const svg = document.querySelector('.dock-station-icon svg');
    const matrix = svg.getScreenCTM();
    const holder = svg.parentElement.getBoundingClientRect();
    const path = svg.querySelector('path');
    const length = path.getTotalLength();
    const points = Array.from({length: 1000}, (_, i) => path.getPointAtLength(i * length / 1000));
    return [
      Math.atan2(matrix.b, matrix.a),
      matrix.e - (holder.x + holder.width / 2),
      matrix.f - (holder.y + holder.height / 2),
      points.reduce((sum, point) => sum + point.x, 0) / points.length,
      points.reduce((sum, point) => sum + point.y, 0) / points.length,
    ];
  })()`);

  assert(Math.abs(icon[0]) < 0.00001, 'station icon remains unrotated');
  assert(
    icon.slice(1).every((value: number) => Math.abs(value) < 0.01),
    'station shape stays centered',
  );

  assert.deepEqual(
    await check(`fixture.previewEquivalence()`),
    [true, true, true, true],
    'saved and live ships render identically, idle previews stop drawing, and destroying an animated preview cancels its frame',
  );
  assert.deepEqual(
    await check(`fixture.itemPreviewFraming()`),
    [true, true, true, true],
    'sparkles and extra strokes zoom out without moving the item body off center or clipping the preview',
  );
  assert.deepEqual(
    await check(`fixture.moduleLineWidths()`),
    [[4, 4], [1.25, 1.25], 4],
    'model strokes inherit the default or use the part override without leaking their width',
  );
  assert.deepEqual(
    await check(`fixture.previewOcclusion()`),
    [
      [255, 0, 255, 255],
      [0, 255, 0, 128],
      [0, 0, 255, 128],
      [255, 255, 255, 255],
      [0, 255, 255, 255],
      [0, 0, 0, 0],
    ],
    'selected modules retain their layer, covered pixels stay hidden, and unselected overlaps stay at 50% opacity',
  );
  const [insideSelected, insideCandidate, hullOnly] = await check(
    `fixture.previewInsideHull()`,
  );

  for (const image of [insideSelected, insideCandidate]) {
    assert.deepEqual(image[0], [255, 0, 0, 255]);
    assert.deepEqual(
      image[1],
      [255, 0, 0, 255],
      'the supporting hull does not cover or tint the selected inside module',
    );
    assert.deepEqual(image[2], [0, 255, 0, 128]);
    assert.deepEqual(
      image.slice(3, 5),
      [
        [0, 0, 0, 0],
        [0, 0, 0, 0],
      ],
      'other modules on the supporting hull are fully hidden at every layer',
    );
    assert.deepEqual(
      image[5],
      [255, 0, 255, 128],
      'modules on other hulls remain visible',
    );
    assert.deepEqual(
      image[6],
      [255, 0, 0, 255],
      'an adjacent hull does not cover the selected inside module',
    );
  }

  assert.deepEqual(
    hullOnly[1],
    [0, 255, 0, 255],
    'the supporting hull remains opaque when no inside module is selected',
  );
  assert.deepEqual(
    hullOnly.slice(3, 5),
    [
      [0, 255, 255, 255],
      [0, 0, 255, 255],
    ],
    'other modules return when the inside module is no longer selected',
  );

  assert(
    await check(
      `!document.querySelector('[data-overview]').hidden && document.querySelector('[data-outfitting]').hidden`,
    ),
    'docking starts on Overview',
  );
  await checkScreen();

  await click('[command="--tab"][value="trade"]');
  assert.deepEqual(
    await check(
      `Array.from(document.querySelectorAll('[data-stock-items] .dock-row[value^="shop:"]'), button => button.querySelector('.dock-trade-name').textContent.trim())`,
    ),
    ['Projectile ammo'],
    'Trade stocks ammunition only; modules are purchased in Outfitting',
  );
  assert.equal(
    await check(
      `document.querySelector('[data-stock-items] .dock-trade-supply').textContent`,
    ),
    '300',
    'new stations show 300 ammunition packs in the Supply column',
  );
  assert(
    await check(`(() => {
    const sell = document.querySelector('[data-sidebar]').getBoundingClientRect();
    const buy = document.querySelector('[data-trade-stock]').getBoundingClientRect();
    return Math.abs(sell.width - buy.width) < 1;
  })()`),
    'Trade has equal sell and buy columns',
  );
  await check(
    `document.querySelector('[data-stock-items] .dock-row[value="shop:item-5"]').focus()`,
  );
  assert(
    await check(
      `document.querySelector('[data-title]').textContent === 'Projectile ammo' && !document.querySelector('[data-detail-preview]').hidden && document.querySelector('[data-location]').textContent === document.querySelector('[data-station]').textContent`,
    ),
    'focusing stock previews its item with the station name without selecting it',
  );
  await click('[command="--tab"][value="outfitting"]');
  await pause(100);
  const wholeShip = await check(
    `document.querySelector('.dock-preview').toDataURL()`,
  );

  assert(
    await check(
      `!document.querySelector('.dock-energy').classList.contains('dock-inspecting')`,
    ),
    'outfitting does not automatically select a hull',
  );
  await hover('.dock-row[value="hull:0"]');
  await pause(100);
  await check(`(() => {
    const width = Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, 'width');
    globalThis.thumbnailWrites = 0;
    document.querySelectorAll('[data-hull]').forEach(canvas => {
      Object.defineProperty(canvas, 'width', {
        configurable: true,
        get() { return width.get.call(this); },
        set(value) { globalThis.thumbnailWrites++; width.set.call(this, value); },
      });
    });
  })()`);
  await hover('.dock-row[value="hull:1"]');
  await pause(100);
  await hover('.dock-row[value="hull:0"]');
  await pause(100);
  assert.equal(
    await check('globalThis.thumbnailWrites'),
    0,
    'hovering between hulls reuses unchanged outline thumbnails',
  );
  assert(
    (await check(`document.querySelector('.dock-preview').toDataURL()`)) !==
      wholeShip,
    'hovering a hull highlights it',
  );
  assert(
    await check(
      `document.querySelector('[data-title]').textContent === 'Outfitting'`,
    ),
    'hovering a hull leaves the Outfitting summary card',
  );

  const groupEdges = await check(`(() => {
    const groups = document.querySelectorAll('.dock-group');
    return Array.from(groups).slice(0, 3).map((group, i) => {
      const last = group.lastElementChild, first = groups[i + 1].firstElementChild;
      const above = last.getBoundingClientRect(), below = first.getBoundingClientRect();
      return { x: above.x + above.width / 2, lastY: above.bottom - 1, firstY: below.top + 1,
        last: last.value, first: first.value };
    });
  })()`);

  for (const edge of groupEdges) {
    const points = [
      { y: edge.lastY, key: edge.last },
      { y: edge.firstY, key: edge.first },
    ];

    for (const direction of [points, points.toReversed()]) {
      for (const point of direction) {
        await c.send('Input.dispatchMouseEvent', {
          type: 'mouseMoved',
          x: edge.x,
          y: point.y,
        });

        assert.equal(
          await check(`document.querySelector('.dock-row:hover')?.value`),
          point.key,
          'neighboring group buttons can be inspected from either direction',
        );
        assert(
          await check(
            `document.querySelector('.dock-energy').classList.contains('dock-inspecting')`,
          ),
          'moving between hull groups highlights the hovered preview',
        );
      }
    }
  }

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 640,
    y: 150,
  });

  await pause(100);
  assert(
    (await check(`document.querySelector('.dock-preview').toDataURL()`)) ===
      wholeShip,
    'leaving an unselected hull restores the whole ship at full opacity',
  );
  await check(`(() => {
    window.cueBuffers = [];
    Object.defineProperty(window, 'selectCueStarts', {
      get: () => window.cueBuffers.filter(buffer => buffer === window.selectCueBuffer).length,
    });
    const start = AudioBufferSourceNode.prototype.start;
    AudioBufferSourceNode.prototype.start = function (...args) {
      window.cueBuffers.push(this.buffer);
      return start.apply(this, args);
    };
  })()`);
  await hover('.dock-row[value="hull:0"]');
  await check(`window.hoverCueBuffers = window.cueBuffers.slice()`);
  await click('.dock-row[value="hull:0"]');
  await waitFor(
    `window.cueBuffers.length === window.hoverCueBuffers.length + 1 && document.activeElement.closest('.dock-detail')`,
    'click opens the hull details and plays the select cue',
  );
  await check(`window.selectCueBuffer = window.cueBuffers.at(-1)`);
  assert.equal(
    await check('window.hoverCueBuffers.includes(window.selectCueBuffer)'),
    false,
    'hover does not select a hull',
  );
  assert.equal(
    await check('window.selectCueStarts'),
    1,
    'click plays the select cue once',
  );
  await hover('.dock-row[value="hull:1"]');
  await pause(100);

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 640,
    y: 150,
  });

  await pause(100);
  assert(
    await check(
      `document.querySelector('[data-location]').textContent === 'Hull 01' && document.querySelector('.dock-energy').classList.contains('dock-inspecting')`,
    ),
    'leaving hover restores the selected hull',
  );
  await click('[command="--tab"][value="outfitting"]');
  await check(`document.querySelector('.dock-row[value="mount:2"]').focus()`);
  assert(
    await check(
      `document.querySelector('[data-fitting-preview]').hidden && document.querySelector('[data-title]').textContent === 'Outfitting' && !document.querySelector('[data-candidates] [aria-pressed="true"]')`,
    ),
    'focusing an empty slot does not preview the first compatible module',
  );

  for (const key of ['Enter', ' ']) {
    await check(`document.querySelector('.dock-row[value="mount:2"]').focus()`);
    const selectStarts = await check('window.selectCueStarts');

    await pressKey(key);
    await waitFor(
      `window.selectCueStarts === ${selectStarts + 1} && document.activeElement.matches('[data-candidates] button:first-child')`,
      'keyboard activation opens compatible modules and plays the select cue',
    );

    assert.equal(
      await check('window.selectCueStarts'),
      selectStarts + 1,
      'key release does not repeat the select cue',
    );
    assert(
      await check(
        `document.activeElement.matches('[data-candidates] button:first-child') && !document.querySelector('[data-fitting-preview]').hidden`,
      ),
      'confirming an empty slot focuses and previews the first compatible module',
    );
    await expectEmptySlot();
    await pressKey('Tab');
    await expectFocus(
      '[data-candidates] button:nth-child(2)',
      'Tab advances from the first compatible module to the next',
    );
    await expectEmptySlot();
  }

  await pressKey('Escape');
  assert(
    await check(
      `document.activeElement.value === 'mount:2' && !fixture.inspect()[3] && document.querySelector('[data-back-label]').textContent === 'Launch'`,
    ),
    'Escape returns from compatible modules to the slot without launching',
  );

  for (const activation of ['Enter', 'click']) {
    await focusDock('.dock-row[value="mount:2"]');
    await pressKey('Enter');
    const selected = await check(
      `document.querySelector('[data-candidates] button:first-child').value`,
    );
    const candidate = `[data-candidates] .dock-row[value="${selected}"]`;
    const transaction = await check('fixture.transactionState()');

    if (activation === 'Enter') {
      await focusDock(candidate);
      await pressKey('Enter');
    } else {
      await click(candidate);
    }

    assert(
      await check(
        `document.querySelector(${JSON.stringify(candidate)}).getAttribute('aria-pressed') === 'true'`,
      ),
      `${activation} selects a compatible module`,
    );
    await hover('.dock-row[value="hull:1"]');
    await pressKey('Escape');
    await expectEmptySlot();
    assert(
      await check(`document.activeElement.matches(${JSON.stringify(candidate)})
        && document.querySelector('[data-loadout] .dock-row[value="mount:2"]').getAttribute('aria-pressed') === 'true'
        && document.querySelector('[data-back-label]').textContent === 'Back'
        && !fixture.inspect()[3]`),
      'first Escape clears the compatible module and returns focus to it while retaining the mount',
    );
    assert.deepEqual(await check('fixture.transactionState()'), transaction);
    await pressKey('Escape', { repeat: true });
    await expectEmptySlot();
    assert(
      await check(
        `document.querySelector('[data-loadout] .dock-row[value="mount:2"]').getAttribute('aria-pressed') === 'true'`,
      ),
      'a repeated Escape does not also leave the mount',
    );
    await pressKey('Escape');
    assert(
      await check(`document.activeElement.value === 'mount:2'
        && !document.querySelector('[data-loadout] [aria-pressed="true"]')
        && document.querySelector('[data-back-label]').textContent === 'Launch'
        && !fixture.inspect()[3]`),
      'second Escape leaves the mount and returns focus to its loadout row',
    );
  }

  await click('.dock-row[value="hull:0"]');
  assert(
    await check(
      `document.activeElement.closest('.dock-detail') && document.querySelector('[data-back-label]').textContent === 'Back'`,
    ),
    'confirming a hull enters its detail card',
  );
  await check(
    `document.querySelector('[data-detail-preview]').style.width = '120px'`,
  );
  await waitFor(
    `document.querySelector('[data-detail-preview]').width === 120`,
    'resizing a hull thumbnail refreshes its pixel size without a state update',
  );
  await check(
    `document.querySelector('[data-detail-preview]').style.removeProperty('width')`,
  );
  await waitFor(
    `document.querySelector('[data-detail-preview]').width === 160`,
    'restoring the hull detail size redraws its thumbnail',
  );
  await pressKey('Escape');
  assert(
    await check(
      `document.activeElement.value === 'hull:0' && !fixture.inspect()[3]`,
    ),
    'Escape returns from hull details to its row',
  );

  for (const key of ['hull:0', 'mount:0', 'mount:2']) {
    await click(`.dock-row[value="${key}"]`);

    if (key === 'mount:0') {
      await check(
        `document.querySelector('.dock-row[value="${key}"]').focus()`,
      );
    }

    await hover('.dock-row[value="hull:1"]');
    await pause(100);
    await pressKey('Escape');
    assert(
      await check(
        `document.activeElement.value === '${key}' && !document.querySelector('[data-loadout] [aria-pressed="true"]') && !document.querySelector('[data-candidates] [aria-pressed="true"]') && !fixture.inspect()[3] && document.querySelector('[data-back-label]').textContent === 'Launch'`,
      ),
      'Escape clears selection and fitting candidates and restores the original row focus, even after hovering another row',
    );

    await c.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x: 640,
      y: 150,
    });

    await check(`document.activeElement.blur()`);
    assert(
      await check(
        `!document.querySelector('.dock-energy').classList.contains('dock-inspecting')`,
      ),
      'clearing hover and focus after Escape leaves no persistent preview highlight',
    );
  }

  for (const key of ['hull:0', 'mount:0', 'mount:2']) {
    await click(`.dock-row[value="${key}"]`);

    if (key === 'mount:2') {
      assert(
        await check(
          `!document.querySelector('[data-candidates] [aria-pressed="true"]')`,
        ),
      );
      await expectEmptySlot();
    }

    const committed = await committedDockState();
    const card = await check(
      `document.querySelector('.dock-detail').outerHTML`,
    );

    await hover('.dock-row[value="hull:1"]');
    await pause(100);
    assert.equal(
      await check(`document.querySelector('.dock-detail').outerHTML`),
      card,
      'hover preserves the selected card and candidate',
    );
    assert.deepEqual(await committedDockState(), committed);
    await check(`document.querySelector('.dock-row[value="mount:5"]').focus()`);
    await pressKey('ArrowUp');
    assert.equal(
      await check(`document.querySelector('.dock-detail').outerHTML`),
      card,
      'arrow focus preserves the selected card and candidate',
    );
    assert.deepEqual(await committedDockState(), committed);
    await pressKey('Escape');
    assert(
      await check(
        `document.querySelector('[data-title]').textContent === 'Outfitting'`,
      ),
      'Escape clears the card even though the original row regains focus',
    );
  }

  await click('.dock-row[value="mount:2"]');
  assert(
    await check(
      `document.activeElement.matches('[data-candidates]') && document.querySelector('[data-fitting-preview]').hidden`,
    ),
    'clicking an empty slot focuses the compatible modules without previewing one',
  );
  await expectEmptySlot();
  await pressKey('Tab');
  assert(
    await check(
      `document.activeElement.matches('[data-candidates] button:first-child') && !document.querySelector('[data-fitting-preview]').hidden`,
    ),
    'Tab from the compatible modules list focuses and previews its first item',
  );
  await click('[data-loadout] .dock-row[value="mount:0"]');
  assert(
    await check(
      `document.activeElement.matches('[command="--item"][value="REMOVE"]')`,
    ),
    'selecting a healthy fitted module focuses Remove',
  );
  await check(
    `window.detailButtons = [...document.querySelectorAll('.dock-detail button:not(:disabled)')].filter(button => button.getClientRects().length)`,
  );

  for (let index = 1; index < (await check('detailButtons.length')); index++) {
    await pressKey(
      index >
        (await check(
          `detailButtons.findIndex(button => button.command === '--paint')`,
        ))
        ? 'ArrowRight'
        : 'ArrowDown',
    );
    assert(
      await check(`document.activeElement === detailButtons[${index}]`),
      'Down advances through the module actions and paint buttons',
    );
  }

  await pressKey('ArrowLeft');
  assert(
    await check(`document.activeElement === detailButtons.at(-2)`),
    'Left returns to the preceding paint swatch',
  );
  const beforePreview = await check(`fixture.previewState()`);

  await check(`document.querySelector('.dock-row[value="mount:0"]').focus()`);
  await pressKey('ArrowDown');
  assert(
    await check(`document.activeElement.value === 'hull:2'`),
    'arrows advance through hull/module rows',
  );
  await pressKey('Tab');
  assert(
    await check(`document.activeElement.value === 'hull:3'`),
    'Tab uses native row order',
  );
  await click('.dock-row[value="hull:0"]');
  await pause(100);
  assert.equal(
    await check(`(() => {
      const canvas = document.querySelector('.dock-preview');
      const pixels = canvas.getContext('2d').getImageData(0, Math.floor(canvas.height * .65), canvas.width, Math.floor(canvas.height * .35)).data;
      let alpha = 0;
      for (let i = 3; i < pixels.length; i += 4) alpha = Math.max(alpha, pixels[i]);
      return alpha;
    })()`),
    128,
    'all unselected hulls and modules share one 50% opacity composite, including overlaps',
  );
  await click('.dock-row[value="hull:1"]');
  assert(
    await check(`(() => {
      const canvas = document.querySelector('[data-detail-preview]').getBoundingClientRect();
      const card = document.querySelector('.dock-detail').getBoundingClientRect();
      return Math.abs(canvas.x + canvas.width / 2 - card.x - card.width / 2) < 1;
    })()`),
    'hull thumbnail is centered in its card',
  );
  await capture('docked-hull');
  await click('.dock-row[value="mount:3"]');
  assert(
    await check(
      `!/(NaN|undefined)/.test(document.querySelector('.dock-energy').innerHTML)`,
    ),
    'power totals and bars remain valid when a power plant omits consumption',
  );
  await capture('docked-power-plant');
  await click('.dock-row[value="mount:5"]');
  assert.deepEqual(
    await check(`fixture.previewState()`),
    beforePreview,
    'preview does not activate live modules',
  );
  await check(`fixture.damageHull()`);

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 640,
    y: 150,
  });

  await check(`document.querySelector('[data-loadout] button').focus()`);
  await pressKey('ArrowUp');
  assert(
    await check(
      `document.activeElement.matches('[command="--tab"][value="outfitting"]')`,
    ),
    'Up from the first loadout row reaches the Outfitting tab',
  );
  await click('.dock-row[value="hull:0"]');
  await click('[command="--item"][value="FIX"]');
  const [repairedHull, hullMaximum] = await check('fixture.hullState()');

  assert.equal(repairedHull, hullMaximum);
  await click('.dock-row[value="mount:0"]');
  await click('[command="--item"][value="REMOVE"]');
  await expectEmptySlot();
  await capture('docked-empty-slot');
  assert(
    await check(`!document.querySelector('[data-fitting-preview]').hidden`),
    'removing a module previews the focused replacement without selecting it',
  );
  const autogun = await check(
    `Array.from(document.querySelectorAll('[data-candidates] button')).find(x=>x.textContent.includes('Autogun')).value`,
  );

  const beforeAutogunSelection = await check('fixture.transactionState()');
  const beforeFittingLayout = await check(`(() => {
    const { x, y, width, height } = document.querySelector('.dock-energy').getBoundingClientRect();
    return [x, y, width, height];
  })()`);

  await click(`[data-candidates] .dock-row[value="${autogun}"]`);

  if (process.env.UI_CAPTURE_DIR) await capture('docked-autogun-stats');
  assert(
    await check(`(() => {
      const stats = document.querySelector('[data-weapon-stats]');
      const rate = stats.querySelector('abbr[title="Rate of Fire"]');
      return !stats.hidden && rate?.parentElement.nextElementSibling.textContent.endsWith('/s');
    })()`),
    'projectile weapon details show a finite rate per second',
  );
  assert.equal(
    await check(`document.querySelector('[data-title]').textContent`),
    'Autogun (AMMO:0)',
  );
  assert.deepEqual(
    await check('fixture.transactionState()'),
    beforeAutogunSelection,
    'clicking a shop candidate selects it without buying it',
  );
  assert(
    await check(`!document.querySelector('[data-fitting-preview]').hidden`),
    'an explicitly selected candidate labels power totals as a fitting preview',
  );
  assert.deepEqual(
    await check(`(() => {
      const { x, y, width, height } = document.querySelector('.dock-energy').getBoundingClientRect();
      return [x, y, width, height];
    })()`),
    beforeFittingLayout,
    'showing the fitting preview label preserves the power panel layout',
  );
  await capture('docked-compatible-module');
  await click('[command="--item"][value="BUY"]');
  assert(
    await check(
      `document.querySelector('[command="--item"][value="EQUIP"]').hidden && !document.querySelector('[command="--item"][value="REMOVE"]').hidden`,
    ),
    'buying automatically fits the selected module and shows fitted actions',
  );
  const beforeAmmo = await check(`fixture.inspect()`);

  assert(
    await check(
      `!document.querySelector('[command="--item"][value="BUY_AMMO"]').hidden && document.querySelector('[data-ammo-price]').textContent === '${autogunAmmo.price}$'`,
    ),
    'an ammunition-consuming module offers its stocked ammunition at the pack price',
  );
  await check(
    `document.querySelector('[command="--item"][value="BUY_AMMO"]').focus()`,
  );
  await pressKey('Enter');
  assert.deepEqual(
    await check(`fixture.inspect().slice(0, 3)`),
    [beforeAmmo[0] - autogunAmmo.price, beforeAmmo[1] + 1, true],
    'buying ammunition from the module card charges for one cargo pack and keeps the module fitted',
  );
  assert(
    await check(
      `document.querySelector('[data-title]').textContent === 'Autogun (AMMO:${autogunAmmo.rounds})'`,
    ),
    'buying ammunition keeps the selected module card open',
  );
  await click('[command="--tab"][value="trade"]');
  const ammoCargo = await check(
    `Array.from(document.querySelectorAll('[data-trade-items] .dock-row[value^="cargo:"]')).find(button => button.textContent.includes('Projectile ammo')).value`,
  );

  await click(`[data-trade-items] .dock-row[value="${ammoCargo}"]`);
  assert.deepEqual(await check(`fixture.inspect()`), beforeAmmo);
  await click('[command="--tab"][value="outfitting"]');
  await click('.dock-row[value="mount:0"]');
  assert(
    await check(`document.querySelector('[data-fitting-preview]').hidden`),
    'fitted power totals are no longer a preview',
  );
  await check(`fixture.damage()`);
  assert(
    await check(
      `!document.querySelector('[command="--item"][value="FIX"]').hidden`,
    ),
  );
  await click('[command="--item"][value="FIX"]');
  assert(
    await check(
      `document.querySelector('[command="--item"][value="FIX"]').disabled`,
    ),
  );
  await checkScreen();
  await click('[command="--item"][value="REMOVE"]');
  assert.equal((await check(`fixture.inspect()`))[2], false);
  const beforeRefit = await check(`fixture.inspect()[0]`);
  const ownedAutogun = await check(
    `Array.from(document.querySelectorAll('[data-candidates] button')).find(x=>x.textContent.includes('Autogun')).value`,
  );

  await click(`[data-candidates] .dock-row[value="${ownedAutogun}"]`);
  assert.equal(
    (await check(`fixture.inspect()`))[2],
    false,
    'clicking an owned candidate selects it without equipping it',
  );
  await click('[command="--item"][value="EQUIP"]');
  assert.equal(
    (await check(`fixture.inspect()`))[2],
    true,
    'Equip fits the selected owned compatible module',
  );
  assert.equal(
    await check(`fixture.inspect()[0]`),
    beforeRefit,
    'equipping an owned module does not buy it again',
  );
  assert.deepEqual(
    await check(`(() => {
      const toast = document.querySelector('${newestNote}');
      return [toast?.querySelector('.hud-notification-surtitle')?.textContent, toast?.querySelector('h3')?.textContent];
    })()`),
    ['Equipped:', 'Autogun'],
    'Equip shows a surtitle above the module name',
  );
  await click('[command="--item"][value="REMOVE"]');
  await expectEmptySlot();
  await click(`[data-candidates] .dock-row[value="${ownedAutogun}"]`);
  await click('[command="--item"][value="EQUIP"]');
  await click('[command="--item"][value="SELL"]');
  await expectEmptySlot();
  assert.equal((await check(`fixture.inspect()`))[1], 1);
  await click('[command="--tab"][value="trade"]');
  const soldModule = await check(
    `Array.from(document.querySelectorAll('[data-stock-items] button')).find(button => button.textContent.includes('Autogun') && !button.textContent.includes('Ammo')).value`,
  );

  await hover(`.dock-row[value="${soldModule}"]`);
  await pause(100);
  assert(
    await check(
      `document.querySelector('[data-title]').textContent === 'Autogun' && !document.querySelector('[data-detail-preview]').hidden && document.querySelector('[data-location]').textContent === document.querySelector('[data-station]').textContent`,
    ),
    'hovered sold module shows the station name and a preview',
  );
  assert(
    await check(`!document.querySelector('[data-weapon-dps]').hidden
      && document.querySelector('[data-weapon-dps] [data-dps]').textContent.trim().length > 0
      && !document.querySelector('[data-weapon-stats]').hidden`),
    'Trade also shows compact DPS and prominent damage for weapon modules',
  );
  await capture('docked-trade-module');
  const moduleImage = await check(
    `document.querySelector('[data-detail-preview]').toDataURL()`,
  );
  const beforeBuyback = await check(`fixture.inspect()`);

  await click(`.dock-row[value="${soldModule}"]`);
  assert.equal(
    (await check(`fixture.inspect()`))[1],
    beforeBuyback[1] + 1,
    'Trade can repurchase a sold module',
  );
  await check(`fixture.tradeCargo()`);
  await hover('.dock-row[value="cargo:item-0"]');
  await pause(100);
  assert(
    await check(
      `document.querySelector('[data-title]').textContent === 'Diamond' && document.querySelector('[data-location]').textContent === 'Cargo'`,
    ),
    'hovering a cargo item opens the Trade card labeled Cargo',
  );
  assert.notEqual(
    await check(`document.querySelector('[data-detail-preview]').toDataURL()`),
    moduleImage,
    'item and module previews render different game geometry',
  );
  await capture('docked-trade-item');
  await click('.dock-row[value="cargo:item-0"]');
  await click('.dock-row[value="shop:item-0"]');
  assert(
    await check(
      `Boolean(document.querySelector('.dock-row[value="cargo:item-0"]')) && !document.querySelector('.dock-row[value="shop:item-0"]')`,
    ),
    'buying an item moves it from station stock back to cargo',
  );
  await click(`.dock-row[value="${soldModule.replace('shop:', 'cargo:')}"]`);
  assert.equal(
    await check(`fixture.inspect()[0]`),
    beforeBuyback[0],
    'the Trade round trip restores the balance needed by subsequent Outfitting checks',
  );

  const laserPrice = await check(`fixture.beamLaser()`);
  const laserKey = await check(
    `Array.from(document.querySelectorAll('[data-trade-items] button')).find(button => button.textContent.includes('Beam Laser')).value`,
  );
  const beforeLaserSale = await check(`fixture.inspect()`);

  await focusDock(`.dock-row[value="${laserKey}"]`);
  await check(`fixture.replaceTradeCargo()`);
  await pressKey('Enter');
  assert.deepEqual(
    (await check(`fixture.inspect()`)).slice(0, 2),
    [beforeLaserSale[0] + laserPrice, beforeLaserSale[1] - 1],
    'selling the selected Beam Laser survives replacement by an equivalent replicated module',
  );
  const laserStockKey = await check(
    `Array.from(document.querySelectorAll('[data-stock-items] button')).find(button => button.textContent.includes('Beam Laser')).value`,
  );

  await focusDock(`.dock-row[value="${laserStockKey}"]`);
  await check(`fixture.replaceTradeCargo()`);
  await pressKey('Enter');
  assert.deepEqual(
    (await check(`fixture.inspect()`)).slice(0, 2),
    beforeLaserSale.slice(0, 2),
    'repurchasing the selected Beam Laser survives equivalent station stock replacement',
  );

  const beforeTradeNavigation = await check(`fixture.inspect()`);

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 10,
    y: 10,
  });

  await check(
    `document.querySelector('[data-trade-items] button:last-child').focus()`,
  );
  await pressKey('ArrowRight');
  assert(
    await check(
      `document.activeElement.closest('[data-stock-items]') && !document.querySelector('[data-stock-items] [aria-pressed="true"]')`,
    ),
    'Right focuses the nearest Buy row without selecting it',
  );
  await pressKey('ArrowLeft');
  assert(
    await check(
      `document.activeElement.closest('[data-trade-items]') && !document.querySelector('[data-trade-items] [aria-pressed="true"]')`,
    ),
    'Left focuses a Sell row without selecting it',
  );
  assert.deepEqual(
    await check(`fixture.inspect()`),
    beforeTradeNavigation,
    'column navigation does not buy or sell anything',
  );
  await click('[command="--tab"][value="overview"]');
  await click('[command="--hull-paint"]');
  await click('[data-paints] button:nth-child(6)');
  assert(
    await check(
      `document.querySelector('[data-paints] button:nth-child(6)').getAttribute('aria-pressed') === 'true'`,
    ),
  );
  assert(
    await check(
      `document.querySelector('[command="--hull-paint"]').getAttribute('aria-pressed') === 'true'`,
    ),
    'Hull Paint stays pressed while choosing a paint',
  );

  for (const [button, background] of [
    ['.dock-row[value="hull:0"]', '.dock-preview'],
    ['.dock-row[value="mount:1"]', '.dock-preview'],
    ['[command="--hull-paint"]', '[data-ship-name]'],
  ]) {
    const painting = button === '[command="--hull-paint"]';

    await click(
      `[command="--tab"][value="${painting ? 'overview' : 'outfitting'}"]`,
    );
    await click(button);
    const title = await check(
      `document.querySelector('[data-title]').textContent`,
    );

    for (const content of [
      '[data-location]',
      '[data-title]',
      '.dock-detail [data-description]',
    ]) {
      if (
        !(await check(
          `!!document.querySelector('${content}').getClientRects().length`,
        ))
      ) {
        continue;
      }

      await click(content);
      assert(
        await check(`document.querySelector('${button}').getAttribute('aria-pressed') === 'true'
          && document.querySelector('[data-title]').textContent === ${JSON.stringify(title)}
          && document.querySelector('[data-back-label]').textContent === 'Back'`),
        'clicking card content preserves the selected object and its details',
      );
    }

    const [x, y] = await check(`(() => {
      const box = document.querySelector('.dock-detail').getBoundingClientRect();
      return [box.x + 8, box.y + 8];
    })()`);

    for (const type of ['mousePressed', 'mouseReleased']) {
      await c.send('Input.dispatchMouseEvent', {
        type,
        x,
        y,
        button: 'left',
        clickCount: 1,
      });
    }

    assert(
      await check(`document.querySelector('${button}').getAttribute('aria-pressed') === 'true'
        && document.querySelector('[data-title]').textContent === ${JSON.stringify(title)}`),
      'clicking card padding preserves the selected object and its details',
    );
    await click(background);
    assert(
      await check(`document.querySelector('[data-title]').textContent === '${painting ? 'Station overview' : 'Outfitting'}'
        && !document.querySelector('[data-loadout] [aria-pressed="true"]')
        && document.querySelector('[command="--hull-paint"]').getAttribute('aria-pressed') === 'false'
        && !document.querySelector('.dock-energy').classList.contains('dock-inspecting')
        && document.querySelector('[data-back-label]').textContent === 'Launch'
        && !document.querySelector('.dock-screen :focus')`),
      'clicking outside the card clears selection, inspection and detail focus',
    );
  }

  await click('[command="--tab"][value="outfitting"]');
  await check(
    `document.querySelector('[data-loadout] .dock-row[value="hull:0"]').focus(); window.focusedRow = document.activeElement; fixture.refresh()`,
  );
  assert(
    await check(`document.activeElement === focusedRow`),
    'updates preserve focus',
  );
  await check(
    `window.savedThumbnail = focusedRow.querySelector('canvas'); fixture.damageHull()`,
  );
  const [damagedHull] = await check('fixture.hullState()');

  assert(
    await check(
      `document.activeElement === focusedRow && focusedRow.querySelector('canvas') === savedThumbnail && focusedRow.textContent.includes('${Math.floor(damagedHull)}/${hullMaximum}')`,
    ),
    'changing hull health updates the existing focused row and keeps its thumbnail canvas',
  );

  await c.send('Emulation.setDeviceMetricsOverride', {
    width: 1920,
    height: 1080,
    deviceScaleFactor: 1,
    mobile: false,
  });

  await click('[command="--tab"][value="overview"]');
  await pause(150);
  await capture('docked-overview');
  await click('[command="--tab"][value="outfitting"]');
  await click('.dock-row[value="mount:0"]');
  const plasma = await check(
    `Array.from(document.querySelectorAll('[data-candidates] button')).find(x=>x.textContent.includes('Plasma Accelerator')).value`,
  );

  await c.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x: 640,
    y: 150,
  });

  await check(
    `document.querySelector('[data-candidates] .dock-row[value="${plasma}"]').focus()`,
  );
  await pressKey(' ');
  assert(
    await check(
      `document.querySelector('[data-candidates] [aria-pressed="true"]').value === '${plasma}'`,
    ),
    'Space selects the focused shop module',
  );
  assert(
    await check(`(() => {
      const stats = document.querySelector('[data-weapon-stats]');
      const columns = [...stats.firstElementChild.children];
      return !stats.hidden
        && columns.length === ${plasmaRadius > 0 ? 3 : 2}
        && (${plasmaRadius} <= 0 || columns[2].textContent.trim() === 'AOE${plasmaRadius} m');
    })()`),
    'plasma details retain its explosion radius',
  );
  await expectFocus(
    '[command="--item"][value="BUY"]',
    'Space on a shop module moves focus directly to Buy',
  );
  await pressKey(' ');
  await expectFocus(
    '[command="--item"][value="REMOVE"]',
    'Space on Buy fits the purchased module and focuses Remove',
  );
  await pause(150);
  assert(
    await check(
      `(() => { const row = document.querySelector('.dock-row[value="mount:0"] > :nth-child(2)'), title = document.querySelector('[data-title]'); return [row,title].every(el=>{const range=document.createRange();range.selectNodeContents(el);return range.getClientRects().length===1 && el.scrollWidth<=el.clientWidth+1;}); })()`,
    ),
    'Plasma Accelerator fits in both columns at 16:9',
  );
  assert(
    await check(
      `(() => { const markers = Array.from(document.querySelectorAll('.dock-energy .ui-power-marker')); return markers.length > 0 && markers.every(el=>getComputedStyle(el).opacity==='1'); })()`,
    ),
    'generation markers stay fully opaque',
  );
  assert(
    await check(
      `Array.from(document.querySelectorAll('.dock-screen svg')).every(el=>el.getAttribute('fill')==='none' && el.getAttribute('stroke')==='currentColor' && (!el.getClientRects().length || [el.getBoundingClientRect().width, el.getBoundingClientRect().height].every(size => size === (el.closest('.dock-station-icon') ? 48 : 16))))`,
    ),
    'icons use current-color strokes at the expected sizes',
  );
  assert(
    await check(`(() => {
      const row = document.querySelector('.dock-row[value="mount:0"]');
      const style = getComputedStyle(row);
      return ['borderTopColor', 'borderRightColor', 'borderBottomColor', 'borderLeftColor'].every(key => style[key] !== style.backgroundColor);
    })()`),
    'selected rows preserve all border colors',
  );
  assert(
    await check(
      `document.querySelector('[data-health]').textContent === '${plasmaMaximum}/${plasmaMaximum}'`,
    ),
    'module maximum health is retained across the lazy boundary',
  );

  for (const width of [1280, 1920]) {
    await c.send('Emulation.setDeviceMetricsOverride', {
      width,
      height: (width * 9) / 16,
      deviceScaleFactor: 1,
      mobile: false,
    });

    await pause(100);
    assert(
      await check(`(() => {
        const panel = document.querySelector('.dock-energy').getBoundingClientRect();
        return ['mass', 'speed', 'acceleration', 'turn', 'storage'].every(name => {
          const value = document.querySelector('[data-instrument-' + name + ']');
          const bounds = value.getBoundingClientRect();
          const range = document.createRange();
          range.selectNodeContents(value);
          return range.getClientRects().length === 1
            && value.scrollWidth <= value.clientWidth + 1
            && bounds.left >= panel.left && bounds.right <= panel.right
            && bounds.top >= panel.top && bounds.bottom <= panel.bottom;
        });
      })()`),
      'instrument values fit inside their panel at desktop widths',
    );
    assert(
      await check(`(() => {
        const title = document.querySelector('[data-title]');
        return title.getBoundingClientRect().height <= parseFloat(getComputedStyle(title).lineHeight) + 1 && title.scrollWidth <= title.clientWidth;
      })()`),
      'Plasma Accelerator fits the detail heading on one line at desktop widths',
    );
    await capture(`docked-outfitting-${width}`);
  }

  await check(`document.querySelector('.dock-row[value="mount:5"]').focus()`);
  await pressKey('ArrowUp');
  assert(
    await check(`(() => {
      const style = getComputedStyle(document.activeElement);
      return ['borderRightColor', 'borderBottomColor', 'borderLeftColor'].every(key => style[key] === style.borderTopColor);
    })()`),
    'keyboard focus colors all four row borders',
  );
  await click('.dock-row[value="hull:1"]');
  await pause(1000);
  const inactiveWeapon = await check(
    `document.querySelector('.dock-preview').toDataURL()`,
  );

  await click('.dock-row[value="mount:0"]');
  await pause(100);
  const deployingWeapon = await check(
    `document.querySelector('.dock-preview').toDataURL()`,
  );

  await pause(1000);
  const deployedWeapon = await check(
    `document.querySelector('.dock-preview').toDataURL()`,
  );

  assert(
    deployingWeapon !== inactiveWeapon && deployingWeapon !== deployedWeapon,
    'weapon preview passes through deployment frames',
  );
  await click('.dock-row[value="hull:1"]');
  await pause(100);
  const retractingWeapon = await check(
    `document.querySelector('.dock-preview').toDataURL()`,
  );

  assert(
    retractingWeapon !== inactiveWeapon,
    'weapon preview retracts instead of snapping closed',
  );
  await pause(1000);
  assert(
    (await check(`document.querySelector('.dock-preview').toDataURL()`)) ===
      inactiveWeapon,
    'weapon preview finishes retracting',
  );
  await capture('docked-hull');
  const beforeShieldPurchase = await check('fixture.transactionState()');

  await click('.dock-row[value="mount:2"]');
  assert(
    await check(
      `!document.querySelector('[data-candidates] [aria-pressed="true"]')`,
    ),
  );
  await expectEmptySlot();
  await selectCandidate('[data-candidates] button:first-child');
  const shieldPreview = await committedDockState();

  await hover('[command="--item"][value="BUY"]');
  assert.deepEqual(
    await committedDockState(),
    shieldPreview,
    'moving from the selected candidate to Buy preserves selection without purchasing it',
  );
  assert(
    await check(
      `!document.querySelector('[command="--item"][value="BUY"]').hidden`,
    ),
    'the previewed Buy action stays available when mouse navigation takes over',
  );
  await click('[command="--item"][value="BUY"]');
  const boughtShield = await check('fixture.transactionState()');

  assert(boughtShield[0] < beforeShieldPurchase[0]);
  assert.equal(
    boughtShield[2].length,
    beforeShieldPurchase[2].length,
    'clicking Buy fits the previewed module without consuming cargo space',
  );
  const equippedShield = boughtShield;

  assert.notEqual(
    equippedShield[1][2],
    null,
    'clicking Buy fits the purchased shield to the selected mount',
  );
  assert.equal(equippedShield[2].length, beforeShieldPurchase[2].length);
  await click('.dock-row[value="hull:3"]');
  await pause(300);
  const shieldHeight = () =>
    check(`(() => {
    const canvas = document.querySelector('.dock-preview');
    const pixels = canvas.getContext('2d').getImageData(0,0,canvas.width,canvas.height).data;
    let top = canvas.height, bottom = 0;
    for (let y = 0; y < canvas.height; y++) {
      for (let x = 0; x < canvas.width; x++) {
        if (pixels[(y * canvas.width + x) * 4 + 3] > 240) { top = Math.min(top,y); bottom = Math.max(bottom,y); }
      }
    }
    return bottom-top;
  })()`);
  const closedShield = await shieldHeight();

  await click('.dock-row[value="mount:2"]');
  await pause(70);
  const expandingShield = await shieldHeight();

  await pause(250);
  const expandedShield = await shieldHeight();

  assert(
    expandingShield < expandedShield && closedShield < expandedShield,
    'shield preview expands over time',
  );
  await click('.dock-row[value="hull:3"]');
  await pause(30);
  assert(
    (await shieldHeight()) > closedShield,
    'shield preview shrinks instead of snapping closed',
  );
  await pause(250);
  assert.equal(
    await shieldHeight(),
    closedShield,
    'shield preview finishes shrinking',
  );
  await pressKey('Escape');
  assert.equal(
    (await check(`fixture.inspect()`))[3],
    false,
    'first Escape leaves hull details without launching',
  );
  await pressKey('Escape');
  assert.equal((await check(`fixture.inspect()`))[3], true);
  assert(!(await check(`!!document.querySelector('[data-loadout]')`)));
  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await pause(250);
  await check(`document.activeElement.blur()`);
  await pressKey('Escape');
  assert.equal(
    (await check(`fixture.inspect()`))[3],
    true,
    'Escape requests launch even without a focused station control',
  );
  assert(!(await check(`!!document.querySelector('[data-loadout]')`)));

  for (const tab of dockTabs) {
    for (const activation of ['Enter', ' ', 'Escape']) {
      await c.send('Page.reload');
      await pause(250);
      await check(
        `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
      );
      await pause(250);
      await focusDock(`[command="--tab"][value="${tab}"]`);
      await pressKey('Enter');
      await focusDock('[command="--launch"]');
      await pressKey(activation);
      assert(
        await check(
          `fixture.inspect()[3] && !document.querySelector('.dock-screen')`,
        ),
        `${activation} launches from the ${tab} footer without a selected detail`,
      );
    }
  }

  await c.send('Page.reload');
  await pause(250);
  await check(
    `(async () => { window.fixture = await import('./fixture.js'); fixture.dock(); })()`,
  );
  await pause(250);
  await checkHangar();

  async function checkHangar() {
    await pressKey('Tab');
    await check(`document.querySelector('[command="--launch"]').focus()`);
    assert(
      await check(`(() => {
        const launch = document.querySelector('[command="--launch"]');
        const footer = launch.closest('footer');
        return launch.matches(':focus-visible')
          && getComputedStyle(launch).outlineStyle === 'none'
          && getComputedStyle(launch).userSelect === 'none'
          && getComputedStyle(launch.querySelector('kbd')).boxShadow !== 'none'
          && getComputedStyle(footer).userSelect !== 'none'
          && [...footer.querySelectorAll('.ui-control')].every(element => getComputedStyle(element).userSelect === 'none');
      })()`),
      'footer controls own their styles and Launch highlights its key without a focus outline',
    );
    assert(
      await check(`(() => {
        const canvas = document.querySelector('canvas.dock-launch-icon');
        return canvas && canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data.some(value => value);
      })()`),
      'the Launch button uses a rendered ship thumbnail',
    );
    assert.deepEqual(
      await check('fixture.shipThumbnailRendering()'),
      [true, true, true, true, true, true, true, true],
      'ship thumbnails point 45 degrees counterclockwise with thruster flares but no glow, cache unchanged images, resize, and leave the live ship and renderer unchanged',
    );
    await click('[command="--tab"][value="hangar"]');
    assert.deepEqual(
      await check('fixture.showroomActivation()'),
      [true, true, true, true],
      'for-sale previews activate all modules except search lights without changing the live ship',
    );
    await click('[command="--tab"][value="overview"]');
    await click('[command="--tab"][value="hangar"]');
    assert.equal(
      await check(
        `document.querySelectorAll('[data-owned-ships] button').length`,
      ),
      1,
    );
    assert.equal(
      await check(
        `document.querySelectorAll('[data-ships-for-sale] button').length`,
      ),
      corralShipOffers.length,
    );
    assert(
      await check(`(() => {
        const rows = [...document.querySelectorAll('[data-owned-ships] button, [data-ships-for-sale] button')];
        return rows.every(row => {
          const canvas = row.querySelector('canvas[data-ship-thumbnail]');
          if (!canvas || row.querySelector('svg')) return false;
          const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
          return pixels.some((value, index) => index % 4 === 3 && value > 0);
        });
      })()`),
      'every owned and for-sale ship has a rendered thumbnail instead of a wireframe',
    );
    await hover('[data-ships-for-sale] button');
    assert.equal(
      await check(`document.querySelector('[data-title]').textContent`),
      'Hangar',
      'Hangar details require selecting a ship',
    );
    await focusDock('[data-owned-ships] button');
    await pressKey('ArrowDown');
    await expectFocus(
      '[data-ships-for-sale] button',
      'Down moves between the two Hangar groups',
    );
    await pressKey('ArrowUp');
    await expectFocus('[data-owned-ships] button', 'Up returns to owned ships');
    await pressKey('Enter');

    const fullSale = await check(
      `Number(document.querySelector('[data-ship-sale]').textContent.replace(/\\D/g, ''))`,
    );
    const serviceCost = await check('fixture.damageHangarShip()');
    const netSale = fullSale - serviceCost;

    assert(serviceCost > 0);
    assert.equal(
      await check(
        `Number(document.querySelector('[data-ship-sale]').textContent.replace(/\\D/g, ''))`,
      ),
      netSale,
      'sale label deducts hull repair, module repair, and refueling',
    );

    if (process.env.UI_CAPTURE_DIR) await capture('hangar-owned');
    await click('[commandfor="rename-dialog"][command="show-modal"]');
    assert(await check(`document.querySelector('#rename-dialog').open`));

    for (const name of ['', 'a'.repeat(17), '   ', 'A_B', 'é', '<b> & Ship']) {
      await check(
        `document.querySelector('#ship-name').value = ${JSON.stringify(name)}`,
      );
      await click('#rename-dialog [type="submit"]');
      assert(
        await check(`document.querySelector('#rename-dialog').open`),
        `invalid ship name ${JSON.stringify(name)} stays in the dialog`,
      );
    }

    await check(`document.querySelector('#ship-name').value = 'Blue Finch-42'`);
    await click('#rename-dialog [type="submit"]');
    assert.equal(
      await check(
        `document.querySelector('[data-owned-ships] button .dock-row-text').textContent`,
      ),
      'Blue Finch-42',
    );
    const beforeCancel = await check('fixture.hangarTestState()');

    await click('[commandfor="ship-sale-dialog"][command="show-modal"]');
    assert(await check(`document.querySelector('#ship-sale-dialog').open`));
    const breakdown = await check(`(() => {
      const dialog = document.querySelector('#ship-sale-dialog');
      const values = dialog.querySelector('[data-ship-sale-values]');
      return [
        dialog.querySelector('[data-ship-sale-description]').textContent,
        [...values.querySelectorAll('dt')].map(element => element.textContent),
        [...values.querySelectorAll('dd')].map(element => Number(element.textContent.replace(/[^0-9-]/g, ''))),
        [...values.children].every(element => getComputedStyle(element).fontFamily.includes('Gemetric')),
        [...values.querySelectorAll('.dock-sale-total')].every(element => getComputedStyle(element).borderTopStyle === 'solid'),
      ];
    })()`);

    assert.equal(
      breakdown[0],
      'Are you sure you want to sell Blue Finch-42, including all cargo and fitted modules?',
    );
    assert.deepEqual(breakdown[1], [
      'Ship',
      'Cargo',
      'Modules',
      'Repairs',
      'Refueling',
      'Total',
    ]);
    assert.equal(
      breakdown[2]
        .slice(0, 5)
        .reduce((sum: number, value: number) => sum + value, 0),
      netSale,
    );
    assert.equal(breakdown[2][5], netSale);
    assert(
      breakdown[2][3] < 0 && breakdown[2][4] < 0,
      'service costs are deductions',
    );
    assert(breakdown[3], 'all sale labels and values use Gemetric');
    assert(breakdown[4], 'a rule separates the total from the calculation');
    await click('#ship-sale-dialog [command="close"]');
    assert.deepEqual(
      await check('fixture.hangarTestState()'),
      beforeCancel,
      'Cancel preserves the ship and balance',
    );
    await click('[commandfor="ship-sale-dialog"][command="show-modal"]');
    await pressKey('Escape');
    assert.deepEqual(
      await check('fixture.hangarTestState()'),
      beforeCancel,
      'Escape cancels the sale',
    );
    await click('[commandfor="ship-sale-dialog"][command="show-modal"]');
    await click('#ship-sale-dialog [type="submit"]');
    assert.equal((await check('fixture.hangarTestState()'))[0].length, 0);
    assert.equal(
      (await check('fixture.hangarTestState()'))[2],
      beforeCancel[2] + netSale,
      'confirmed sale pays the displayed condition-adjusted amount',
    );
    await check('fixture.reopenDock()');
    assert(
      await check(`(() => {
        const message = document.querySelector('[data-owned-ships] p');
        return message.textContent === 'You do not own any ships.'
          && getComputedStyle(message).textTransform === 'none'
          && !message.closest('.dock-group');
      })()`),
      'empty owned fleet uses a sentence-case message outside a dock-group',
    );
    assert(
      await check(
        `document.querySelector('[command="--tab"][value="hangar"]').getAttribute('aria-current') === 'page'`,
      ),
      'reopening a shipless berth restores the Hangar screen',
    );
    assert(
      await check(`document.querySelector('[command="--launch"]').disabled`),
      'Launch is disabled without an owned ship',
    );
    await hover('[command="--launch"]');
    assert(
      await check(`(() => {
        const label = document.querySelector('[data-launch-unavailable]');
        return document.querySelector('.dock-launch-icon').hidden
          && label.getClientRects().length > 0
          && label.textContent.trim() === 'Unavailable - no ship'
          && getComputedStyle(label).fontFamily.includes('system-ui')
          && getComputedStyle(label).textTransform === 'none'
          && label.getBoundingClientRect().left >= document.querySelector('[command="--launch"]').getBoundingClientRect().right;
      })()`),
      'shipless Launch has no hovered icon and a permanent regular-font label beside it',
    );
    await pressKey('Escape');
    assert(
      await check(`(() => {
        const dialog = document.querySelector('#launch-dialog');
        const bounds = dialog.getBoundingClientRect();
        return dialog.open
          && dialog.querySelector('p').textContent.trim().replace(/\\s+/g, ' ') === 'Launch unavailable. Visit the hangar to purchase a new ship.'
          && document.activeElement === dialog.querySelector('[command="close"]')
          && Math.abs(bounds.x + bounds.width / 2 - innerWidth / 2) < 2
          && Math.abs(bounds.y + bounds.height / 2 - innerHeight / 2) < 2;
      })()`),
      'shipless Escape opens a centered launch-unavailable dialog focused on Cancel',
    );
    await click('#launch-dialog [command="close"]');
    assert(
      await check(
        `!document.querySelector('dialog[open]') && !!document.querySelector('.dock-screen')`,
      ),
      'Cancel stays docked without an open dialog',
    );
    await pressKey('Escape');
    await pressKey('Escape');
    assert(
      await check(
        `!document.querySelector('dialog[open]') && !!document.querySelector('.dock-screen')`,
      ),
      'Escape dismisses the popup without leaving the station',
    );

    await click('[command="--tab"][value="missions"]');
    await click('[data-missions] button');
    assert(
      await check(`document.querySelector('[command="--accept"]').disabled
        && document.querySelector('[data-mission-panel]').textContent.includes('need a ship')`),
      'shipless pilots can browse offers but cannot accept them',
    );

    for (const tab of ['overview', 'outfitting', 'trade']) {
      await click(`[command="--tab"][value="${tab}"]`);
      assert(
        await check(
          `document.querySelector('[command="--tab"][value="${tab}"]').getAttribute('aria-current') === 'page'`,
        ),
        `shipless players can open ${tab}`,
      );
    }

    assert(
      await check(`(() => {
        const stock = [...document.querySelectorAll('[data-stock-items] button')];
        const explanation = document.querySelector('[data-market-disabled]');
        return stock.length > 0 && stock.every(button => button.disabled)
          && !document.querySelector('[data-trade-stock]').hidden
          && !explanation.hidden
          && explanation.textContent.trim().replace(/\\s+/g, ' ') === 'Market disabled as you have no ship to store items in.';
      })()`),
      'shipless market stock stays visible but disabled with an explanation',
    );
    await hover('[data-stock-items] button');
    assert(
      await check(
        `getComputedStyle(document.querySelector('[data-stock-items] button:hover .dock-trade-name'), '::after').content === 'none'`,
      ),
      'disabled market rows do not show a hovered Buy or Sell label',
    );
    await click('[command="--tab"][value="outfitting"]');
    assert(
      await check(`document.querySelector('.dock-detail [data-description]').textContent === 'No ship to outfit.'
        && document.querySelector('.dock-inspector [command="--tab"]').getClientRects().length > 0
        && !document.querySelector('[data-outfitting]').textContent.includes('You do not own any ships to outfit.')`),
      'shipless Outfitting shows its message and purchase shortcut in the right panel',
    );
    await click('.dock-inspector [command="--tab"]');
    assert(
      await check(
        `document.querySelector('[command="--tab"][value="hangar"]').getAttribute('aria-current') === 'page'`,
      ),
      'Purchase ship opens the Hangar tab',
    );
    await click('[command="--tab"][value="trade"]');
    await pressKey('Escape');
    await click('#launch-dialog [command="--tab"]');
    assert(
      await check(`!document.querySelector('dialog[open]')
        && document.querySelector('[command="--tab"][value="hangar"]').getAttribute('aria-current') === 'page'`),
      'the launch-unavailable Hangar button closes the popup and opens Hangar',
    );
    await check('fixture.fundHangar()');
    await click('.dock-row[value="offer:finch"]');
    await check('fixture.hangarStatus(true)');
    assert(
      await check(`document.querySelector('[data-hangar-status]').hidden
        && document.querySelector('[command="--ship"][value="BUY"]').disabled`),
      'pending purchases lock the Buy button without flashing status text',
    );
    await check(`fixture.hangarStatus(false, 'Purchase rejected')`);
    assert(
      await check(`!document.querySelector('[data-hangar-status]').hidden
        && document.querySelector('[data-hangar-status]').textContent === 'Purchase rejected'`),
      'Hangar transaction errors remain visible',
    );
    await check('fixture.hangarStatus(false)');
    await click('[command="--ship"][value="BUY"]');
    const firstOwned = await check('fixture.hangarTestState()');

    assert(
      await check(`document.querySelector('.dock-row[value="owned:${firstOwned[1]}"]').getAttribute('aria-pressed') === 'true'
        && document.querySelector('.dock-detail [data-description]').textContent === 'Currently piloting this ship.'
        && document.querySelector('[command="--ship"][value="BUY"]').hidden
        && !document.querySelector('[commandfor="ship-sale-dialog"][command="show-modal"]').hidden`),
      'buying immediately selects the new owned ship and shows its management panel',
    );
    assert(
      await check(`document.querySelector('[data-launch-unavailable]').hidden
        && document.querySelector('.dock-inspector [command="--tab"]').hidden`),
      'buying a ship removes shipless notices and the purchase shortcut',
    );
    await click('.dock-row[value="offer:finch"]');
    await click('[command="--ship"][value="BUY"]');
    const twoOwned = await check('fixture.hangarTestState()');

    assert(
      await check(
        `document.querySelector('.dock-row[value="owned:${twoOwned[1]}"]').getAttribute('aria-pressed') === 'true'`,
      ),
      'buying a duplicate selects the newly purchased instance',
    );
    assert.equal(twoOwned[0].length, 2, 'duplicate ship models can be owned');
    assert(
      await check(`[...document.querySelectorAll('[data-owned-ships] canvas')].every(canvas =>
        canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data.some(value => value))`),
      'inactive owned ships keep their own rendered thumbnails',
    );
    assert.notEqual(
      twoOwned[1],
      firstOwned[1],
      'buy automatically pilots the new ship',
    );
    await click(`.dock-row[value="owned:${firstOwned[1]}"]`);
    await click('[command="--ship"][value="PILOT"]');
    assert.equal((await check('fixture.hangarTestState()'))[1], firstOwned[1]);
    assert(
      await check(
        `document.querySelector('[command="--tab"][value="hangar"]').getAttribute('aria-current') === 'page'`,
      ),
      'piloting another ship keeps the Hangar open',
    );
    await click('[command="--ship"][value="PAINT"]');
    await click('[command="--paint"][value="2"]');
    assert(
      await check(
        `document.querySelector('[command="--paint"][value="2"]').getAttribute('aria-pressed') === 'true'`,
      ),
      'Hangar hull paint applies to the selected ship',
    );
    await click('[commandfor="ship-sale-dialog"][command="show-modal"]');
    assert(
      await check(
        `JSON.stringify([...document.querySelectorAll('[data-ship-sale-values] dt')].map(element => element.textContent)) === JSON.stringify(['Ship', 'Cargo', 'Modules', 'Total'])`,
      ),
      'undamaged and fully fueled sales omit service deductions',
    );
    await click('#ship-sale-dialog [type="submit"]');
    assert.equal(
      (await check('fixture.hangarTestState()'))[1],
      twoOwned[1],
      'selling the piloted ship selects another owned ship',
    );
    await click('.dock-row[value="offer:mustang"]');
    assert(
      await check(
        `document.querySelector('[command="--ship"][value="SPECIAL"]').hidden`,
      ),
      'players who can afford a Mustang do not get the special offer',
    );
    await check('fixture.impoverishHangar()');
    await click('.dock-row[value="offer:mustang"]');
    assert(
      await check(`(() => {
        const row = document.querySelector('.dock-row[value="offer:mustang"]');
        const special = document.querySelector('[command="--ship"][value="SPECIAL"]');
        const description = document.querySelector('[data-special-offer]');
        return row.lastElementChild.tagName === 'SPAN'
          && row.lastElementChild.textContent === 'SPECIAL OFFER!'
          && row.lastElementChild.classList.contains('ml-auto')
          && !row.querySelector('small')
          && !/[0-9]/.test(row.textContent)
          && !special.hidden && !special.disabled
          && document.querySelector('[command="--ship"][value="BUY"]').disabled
          && !description.hidden && description.textContent.includes('(123)')
          && getComputedStyle(description).textTransform === 'none';
      })()`),
      'unaffordable Mustang replaces its row price with full-size SPECIAL OFFER!, alongside disabled regular Buy and the offer explanation',
    );
    assert(
      await check(`(() => {
        const label = document.querySelector('.dock-row[value="offer:mustang"] .dock-offer');
        const style = getComputedStyle(label);
        const animation = label.getAnimations()[0];
        animation.pause();
        animation.currentTime = 0;
        const transparent = getComputedStyle(label).textDecorationColor;
        animation.currentTime = 800;
        const visible = getComputedStyle(label).textDecorationColor;
        animation.play();
        return style.animationDuration === '0.8s'
          && style.animationTimingFunction === 'ease-in-out'
          && style.animationDirection === 'alternate'
          && style.animationIterationCount === 'infinite'
          && style.textDecorationLine === 'underline'
          && label.textContent === 'SPECIAL OFFER'
          && label.nextSibling.textContent === '!'
          && getComputedStyle(label.parentElement).textDecorationLine === 'none'
          && parseFloat(style.textDecorationThickness) > 0
          && parseFloat(style.textUnderlineOffset) > parseFloat(style.textDecorationThickness)
          && transparent === 'rgba(0, 0, 0, 0)'
          && visible === style.color
          && style.opacity === '1';
      })()`),
      'only the special-offer underline flashes from transparent to current color with the cargo FULL timing',
    );
    await click('[command="--ship"][value="SPECIAL"]');
    const rescued = await check('fixture.hangarTestState()');

    assert.equal(
      rescued[0].length,
      1,
      'special offer replaces the existing fleet',
    );
    assert.equal(rescued[2], 0, 'special offer consumes all remaining credits');
    assert.notEqual(
      rescued[1],
      twoOwned[1],
      'special offer provides a new ship',
    );
    assert(
      await check(`document.querySelector('.dock-row[value="owned:${rescued[1]}"]').getAttribute('aria-pressed') === 'true'
        && document.querySelector('[data-title]').textContent === 'Mustang'
        && !document.querySelector('dialog[open]')`),
      'special offer immediately selects the new Mustang without confirmation',
    );
  }

  await check('fixture.ammoShip()');
  await click('[command="--tab"][value="outfitting"]');
  await click('.dock-row[value="mount:0"]');
  assert(
    await check(
      `!document.querySelector('[command="--item"][value="BUY_AMMO"]').hidden && !document.querySelector('[command="--item"][value="BUY_AMMO"]').disabled`,
    ),
    'a fitted cannon offers its ammunition',
  );
  const beforeCannonAmmo = await check('fixture.ammoState()');

  await click('[command="--item"][value="BUY_AMMO"]');
  const cannonAmmo = await check('fixture.ammoState()');

  assert.equal(cannonAmmo[0], beforeCannonAmmo[0] - autogunAmmo.price);
  await check('fixture.alternateAmmo()');
  assert.equal(
    await check(`document.querySelector('[data-ammo-price]').textContent`),
    '7$',
  );
  await click('[command="--item"][value="BUY_AMMO"]');
  const otherAmmo = await check('fixture.ammoState()');

  assert.equal(otherAmmo[0], cannonAmmo[0] - 7);
  assert(
    otherAmmo[1].includes(999),
    'buying ammunition uses the selected weapon ammo type',
  );

  console.log(
    'Production UI: navigation, identity, previews, trading, repairs, paint, Hangar purchases, names, confirmations, empty hangars, focus and launch passed.',
  );
  assert.equal(errors().length, 0, errors().join('\n'));
} finally {
  for (const ws of sockets) ws.close();

  if (chrome.pid && chrome.exitCode === null) {
    const exit = once(chrome, 'exit');

    process.kill(-chrome.pid, 'SIGTERM');
    await exit;
  }

  await rm(profile, {
    recursive: true,
    force: true,
    maxRetries: 10,
    retryDelay: 100,
  });

  await rm(fixtureDirectory, { recursive: true, force: true });
}
