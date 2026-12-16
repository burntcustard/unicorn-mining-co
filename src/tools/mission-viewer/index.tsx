export default (
  <html lang="en-US">
    <head>
      <meta charset="UTF-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1" />
      <title>Mission Viewer - Unicorn Mining Co.</title>
    </head>
    <body>
      <div class="viewer-controls">
        <header>
          <p class="text-muted text-xs">UNICORN MINING CO.</p>
          <h1 class="text-lg my-4">Mission Viewer</h1>
        </header>
        <label class="mt-4 mb-2" for="world">
          World
        </label>
        <select id="world">
          <option value="local">Local world</option>
        </select>
        <p class="text-muted text-sm mt-2" id="source" />
        <p class="text-muted text-sm" id="tick" />
        <button id="refresh" class="mt-4">
          Refresh now
        </button>
        <label class="mt-2">
          <input id="auto" type="checkbox" />
          Auto-refresh
        </label>
        <p id="status" class="text-xs mt-2" role="status" />
        <form id="filters">
          <label class="mt-4 mb-2" for="search">
            Search
          </label>
          <input id="search" type="search" placeholder="Mission or pilot" />
          <label class="mt-4 mb-2" for="sector">
            Issuing sector
          </label>
          <select id="sector" />
          <label class="mt-4 mb-2" for="station">
            Station
          </label>
          <select id="station" />
          <label class="mt-4 mb-2" for="kind">
            Mission type
          </label>
          <select id="kind">
            <option value="">All types</option>
            <option value="ambush">Ambush</option>
            <option value="bounty">Bounty</option>
            <option value="clear">Clear shipping lane</option>
            <option value="delivery">Delivery</option>
            <option value="escort">Escort</option>
            <option value="survey">Field survey</option>
            <option value="fetch">Requisition</option>
          </select>
          <label class="mt-4 mb-2" for="difficulty">
            Difficulty
          </label>
          <select id="difficulty">
            <option value="">All difficulties</option>
            <option>Easy</option>
            <option>Medium</option>
            <option>Hard</option>
          </select>
          <label class="mt-4 mb-2" for="state">
            Status
          </label>
          <select id="state">
            <option value="">All missions</option>
            <option value="offers">Available</option>
            <option value="active">Accepted</option>
          </select>
          <button class="mt-4" type="reset">
            Clear filters
          </button>
        </form>
      </div>
      <main class="content">
        <p id="notice" role="alert">
          Loading mission boards…
        </p>
        <header
          class="flex flex-wrap items-center justify-between gap-3 pb-4"
          id="summary"
          hidden
        >
          <strong id="count" />
          <nav class="flex items-center gap-3" aria-label="Mission boards">
            <button id="previous">Previous</button>
            <span id="page" class="text-sm" />
            <button id="next">Next</button>
          </nav>
        </header>
        <div id="workspace" class="ui-surface" hidden>
          <div id="boards" class="ui-scroll grid gap-8 content-start" />
          <aside
            id="detail"
            class="dock-detail ui-card ui-scroll ui-focus-panel"
            aria-label="Mission details"
            aria-live="polite"
            tabindex="0"
          >
            <div id="briefing" />
            <p id="pilot" class="mt-4" hidden />
            <div data-mission-panel />
            <p id="mission-id" class="mt-4 text-xs text-muted" />
          </aside>
        </div>
      </main>
      <script type="module" src="./main.ts" />
    </body>
  </html>
);
