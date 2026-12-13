export default (
  <html lang="en-US">
    <head>
      <meta charset="UTF-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1" />
      <title>Gemetric Font Viewer</title>
    </head>
    <body>
      <div class="viewer-controls" role="complementary">
        <header>
          <p class="text-muted text-xs">UNICORN MINING CO.</p>
          <h1 class="text-lg my-4">Font Viewer</h1>
        </header>
        <label class="mt-4 mb-2" for="background">
          Background color
        </label>
        <input id="background" type="color" value="#332255" />
        <label class="mt-4 mb-2" for="outline">
          Outline color
        </label>
        <input id="outline" type="color" value="#000000" />
        <label class="mt-4 mb-2" for="outline-opacity">
          Outline opacity
          <output
            class="ml-auto"
            id="outline-opacity-value"
            for="outline-opacity"
          >
            46.7% [7]
          </output>
        </label>
        <input
          id="outline-opacity"
          type="range"
          min="0"
          max="15"
          step="1"
          value="7"
        />
        <label class="mt-4 mb-2" for="text">
          Text color
        </label>
        <input id="text" type="color" value="#ffffff" />
        <label class="mt-4 mb-2" for="size">
          Font size
          <output class="ml-auto" id="size-value" for="size">
            3rem
          </output>
        </label>
        <input
          id="size"
          type="range"
          min="0.75"
          max="8"
          step="0.125"
          value="3"
        />
        <label class="mt-4 mb-2" for="font-weight">
          Font weight
        </label>
        <select id="font-weight">
          <option value="200">Extra Light (200)</option>
          <option value="300">Light (300)</option>
          <option value="400" selected>
            Regular (400)
          </option>
          <option value="500">Medium (500)</option>
        </select>
        <label class="mt-4 mb-2">
          <input id="font-metrics" type="checkbox" checked />
          Font metrics
        </label>
        <ul class="metrics-key text-xs my-4">
          <li style="--metric-color: var(--metric-top)">Top</li>
          <li style="--metric-color: var(--metric-ascent)">Ascent</li>
          <li style="--metric-color: var(--metric-baseline)">Baseline</li>
          <li style="--metric-color: var(--metric-descent)">Descent</li>
          <li style="--metric-color: var(--metric-bottom)">Bottom</li>
        </ul>
        <p id="status" class="text-muted text-xs mt-6" role="status">
          Generating Gemetric…
        </p>
      </div>
      <main class="content">
        <div aria-labelledby="uppercase-label" role="region">
          <h2 class="text-muted text-xs my-4" id="uppercase-label">
            Uppercase
          </h2>
          <p
            id="uppercase"
            class="specimen"
            contenteditable="plaintext-only"
            spellcheck="false"
            role="textbox"
            aria-multiline="true"
            aria-labelledby="uppercase-label"
          />
        </div>
        <div class="mt-8" aria-labelledby="lowercase-label" role="region">
          <h2 class="text-muted text-xs my-4" id="lowercase-label">
            Lowercase
          </h2>
          <p
            id="lowercase"
            class="specimen"
            contenteditable="plaintext-only"
            spellcheck="false"
            role="textbox"
            aria-multiline="true"
            aria-labelledby="lowercase-label"
          />
        </div>
        <div class="mt-8" aria-labelledby="notifications-label" role="region">
          <h2 class="text-muted text-xs my-4" id="notifications-label">
            Notification icons
          </h2>
          <p
            id="notifications"
            class="specimen"
            contenteditable="plaintext-only"
            spellcheck="false"
            role="textbox"
            aria-multiline="true"
            aria-labelledby="notifications-label"
          />
        </div>
        <div class="mt-8" aria-labelledby="symbols-label" role="region">
          <h2 class="text-muted text-xs my-4" id="symbols-label">
            Other glyphs
          </h2>
          <p
            id="symbols"
            class="specimen"
            contenteditable="plaintext-only"
            spellcheck="false"
            role="textbox"
            aria-multiline="true"
            aria-labelledby="symbols-label"
          />
        </div>
      </main>
      <script type="module" src="./main.ts" />
    </body>
  </html>
);
