export default (
  <html lang="en-US">
    <head>
      <meta charset="UTF-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1" />
      <title>GameObject Viewer · Unicorn Mining Co.</title>
    </head>
    <body>
      <div class="viewer-controls" role="complementary">
        <header>
          <p class="text-muted text-xs">UNICORN MINING CO.</p>
          <h1 class="text-lg my-4">GameObject Viewer</h1>
        </header>
        <label class="mt-4 mb-2" for="object-type">
          Object type
        </label>
        <select class="text-xs" id="object-type">
          <option value="ship">Ship</option>
          <option value="station">Station</option>
          <option value="navBeacon">Nav Beacon</option>
          <option value="jumpGate">Jump Gate</option>
          <option value="wormhole">Wormhole</option>
          <option value="item">Item</option>
          <option value="asteroid">Asteroid</option>
        </select>
        <label class="mt-4 mb-2" for="spec">
          Spec
        </label>
        <select class="text-xs" id="spec" />
        <fieldset class="my-4">
          <legend>View</legend>
          <label class="mt-4 mb-2">
            <input id="grid" type="checkbox" />
            Coordinate grid
          </label>
          <label class="mt-4 mb-2">
            <input id="mount-points" type="checkbox" />
            Mounting points
          </label>
          <label class="mt-4 mb-2">
            <input id="hitboxes" type="checkbox" />
            Show hitboxes
          </label>
          <label class="mt-4 mb-2">
            <input id="spin" type="checkbox" />
            Spin
          </label>
          <button
            class="text-xs mt-4"
            commandfor="canvas"
            command="--reset-rotation"
          >
            Reset rotation
          </button>
          <label class="mt-4 mb-2" for="zoom">
            Zoom
            <output class="ml-auto" id="zoom-value" for="zoom" />
          </label>
          <input id="zoom" type="range" min="0.25" max="8" step="0.25" />
          <label class="mt-4 mb-2" for="hull-paint">
            Hull color
          </label>
          <select class="text-xs" id="hull-paint" />
        </fieldset>
        <fieldset class="my-4" id="module-controls">
          <legend>Fitted modules</legend>
          <div id="modules" />
        </fieldset>
        <fieldset class="my-4">
          <legend>Effects</legend>
          <button
            class="text-xs mt-4"
            commandfor="canvas"
            command="--replay-effect"
          >
            Replay plasma explosion
          </button>
          <button
            class="text-xs mt-4"
            commandfor="canvas"
            command="--replay-autogun-effect"
          >
            Replay autogun explosion
          </button>
          <label class="mt-4 mb-2">
            <input id="slow-effect" type="checkbox" />
            Slow motion (¼ speed)
          </label>
        </fieldset>
        <p id="source" class="text-muted text-xs mt-6" />
      </div>
      <main>
        <canvas id="canvas" role="img" aria-label="GameObject preview" />
        <output class="text-xs" id="coordinates" hidden />
      </main>
      <script type="module" src="./main.ts" />
    </body>
  </html>
);
