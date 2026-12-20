# Unicorn Mining Co

A multiplayer space mining game created for [Js13kGames](https://js13kgames.com/) 2026.
[Play Unicorn Mining Co](https://unicorn-mining.co/).

## Gameplay

Use the search light (**L**) to look into asteroids, the drill (**D**) to break out
minerals, and the cargo hatch (**H**) to collect them. Deploy Plasma Accelerators
with **P** and Autoguns with **A**, then hold **Space** to fire when ready. Dock at
stations to sell cargo, refuel, repair, and buy equipment or a different hull.
Your ship and progress are saved to your browser-linked account.

New pilots start docked. Select **Launch** or press **Esc** to depart.
Each station launches one ship every 2.5 seconds. Players and NPCs share
the same queue. If you see **Launch queued**, your ship will leave
automatically when it's your turn. Disconnecting gives up your place.

Press **Tab** to expand the Mini Map. Drag to pan and use **+** or **-** to
zoom. Click a station, portal, or other pilot to target it. Click empty space
to clear the target.

Open **Missions** at any station to accept jobs or manage **Current missions**.
Each station offers up to seven jobs shared by all pilots. Taking a job removes
it from that station’s board for everyone, even if you cancel it later.
Every 10 minutes of world time, a new batch replaces all remaining offers.
Jobs you’ve accepted keep their original deadlines.

The newest job is tracked by default. Select **Track mission** to change which
job the orange Mini Map arrow guides you toward. **Cancel mission** ends the
selected job immediately at any station, free of charge. The starting station
offers mostly easy work and some medium jobs. Other stations can
specialize in medium or hard work or offer several difficulties.

Each mission currently lasts one hour from acceptance. Check **Current
missions** for the remaining time. The clock advances while the world runs,
even if you leave. Expired jobs pay nothing. On cancellation or expiry you
keep your mined ore and return any cargo you still hold for that delivery.
**Losing your ship fails all current missions.** This also applies if you
respawn while stranded. You can still salvage dropped cargo and sell it.

For a requisition, mine the requested ore in the named sector after accepting
the job. Sell it at the issuing station in **Trade**, even in several loads,
or use **Complete mission** there. Either way, you earn the sale price plus
the reward. Look for diamonds and opals in mixed asteroid fields. A single
diamond from a neighboring sector can be an easy assignment.

Check the board for the space each shipment needs. Sell the original items
at the destination through **Trade** or **Missions**. You earn the sale
price for each item and the mission reward when you deliver the last one.
Priority dispatches pay a 10% bonus on the mission reward if you deliver
within the posted time. You always have at least three minutes from mission
start to earn the bonus. If you miss it, you can still earn the base pay
before the mission expires. **High risk** means
a pirate will intercept you near the next gate or the destination station.
Easy jobs never dispatch a pirate.

**Release cargo** ejects everything in hold order, including mission items.
If you release a shipment, recover the original items to finish the job.
If a pirate takes it, intercept them before they reach a station.
Selling at the wrong station pays the regular price and fails the delivery.
The mission also fails if another pilot sells any of the shipment or an
item is destroyed.

For **Escort**, launch and meet the transport outside the issuing station.
Stay inside its dashed orange 500m ring to keep it moving. The ring has
no gravity. If you fall behind, the pilot cuts thrust until you catch up.
On hard missions, follow the transport through the Jump Gate to the
neighboring sector. If you jump first and the transport is already approaching
the gate, wait clear of the exit for it to follow. If you get separated, the
orange arrow guides you back to the transport. You get paid when it docks
at the destination.
A disabled transport can still be pushed into the docking bay. If the ship
is destroyed the job fails, and even a full recovery of its gold pays less
than a successful escort.

For **Ambush**, track the job and look for a dashed loop on the Mini Map
in the assigned sector. The convoy visits at least three stations, excluding
the one that issued the contract. Choose a stretch between them and wait
for the transport. Its guards break formation when attacked and stay close
to defend it. The contract pays when the transport is destroyed, even if
another pilot finishes it. The guards can survive and the gold is yours
to salvage if you can collect it.

| Difficulty | Transport | Escort trip and pirate attacks                        | Ambush defenses                                   | Reward |
| ---------- | --------- | ----------------------------------------------------- | ------------------------------------------------- | ------ |
| Easy       | Finch     | Nearest local station, no mission pirates             | One guard with one gun                            | 180$   |
| Medium     | Kestrel   | Farthest local station, one pirate                    | One or two guards, possible turret                | 360$   |
| Hard       | Kestrel   | One jump, two or three groups of two or three pirates | Two guards, two turrets and shields on every ship | 600$   |

For a bounty, follow the orange arrow to the marked asteroid field. The
pirate patrols between the rocks until they spot you. Destroy their ship
to collect the bounty automatically.

Easy targets fly a Courser with two small cannons. Medium targets fly a Mustang
with one autogun (40%), beam laser (20%), plasma accelerator (20%) or
autogun turret (20%). Hard targets fly an Arrow with two autoguns. The
Mustang carries 400 rounds for either autogun, and the Arrow carries 600.

For a survey, fly within 100m of the marked field center. Sweep your search
light across the full interior of each highlighted asteroid. Return to the
issuing station and select **Complete mission**.

| Survey | Asteroids | Field distance | Jumps | Chance of a high-risk offer |
| ------ | --------- | -------------- | ----- | --------------------------- |
| Easy   | 3–8       | 15–25 km       | 0     | 0%                          |
| Medium | 3–16      | 15–35 km       | 0–1   | 50%                         |
| Hard   | 3–24      | 25–40 km       | 1–2   | 100%                        |

Field distance starts at the issuing station for local jobs and at the
arrival gate for trips to another sector. Check the offer for pirate risk
before accepting. High-risk surveys include hazard pay for a pirate
interception near the field. Carrying mined ore can attract pirates separately.

To clear a shipping lane, destroy the marked obstructions between a station
and another station or a working Jump Gate. Orange markers follow the pieces.
Each asteroid counts once when you destroy its last piece. Local jobs pay
200$, one-jump jobs pay 260$ and two-jump jobs pay 320$ automatically.

Explore other sectors through Jump Gates and wormholes. Target a Jump Gate to
request access in the communications panel. Wormholes are open for travel.
Press **Enter** to chat in your sector or switch to the Global tab.

<details>
<summary>Mining and exploration spoilers</summary>

Mixed asteroid fields contain a variety of minerals. Purple amethyst fields and
gold-rich fields concentrate their respective resources. Rare shipwrecks can
contain gems and messages with coordinates for nearby rich fields.

</details>

## Run locally

1. Clone the repository with `git clone git@github.com:burntcustard/unicorn-mining-co.git`.
2. Install Node 26, stable Rust with Cargo, and a C compiler. Run `npm install`.
3. Start the Rust watcher with `npm run dev:server` (port 3001). It uses incremental builds.
4. In another terminal, run `npm run dev` and open [localhost:3000](http://localhost:3000/).
   Vite proxies game requests and WebSockets to the server.

To try the production build locally, run `npm run build`, start
`npm run start:server`, and open [localhost:3001](http://localhost:3001/).
`npm run preview` can also serve the built frontend with `start:server` running.

## Development tools

Open the URL Vite prints, starting at port 3100. The tools also work with
the game server stopped.

| Tool                 | Command                       |
| -------------------- | ----------------------------- |
| GameObject Viewer    | `npm run tool:object-viewer`  |
| Mission Viewer       | `npm run tool:mission-viewer` |
| Module Viewer        | `npm run tool:module-viewer`  |
| World Viewer         | `npm run tool:world-viewer`   |
| Sound Editor         | `npm run tool:sound-editor`   |
| Gemetric Font Viewer | `npm run tool:font-viewer`    |

The Mission Viewer shows available and accepted missions at every station
in enabled sectors. Select a row to inspect the briefing, preview, time and
reward. The viewer is read-only. **Local world**
uses the running development server or the last save in `.data/world.sqlite`.
The world menu also lists reset archives and periodic backups. Set
`DATABASE_PATH` and `BACKUP_DIRECTORY` to inspect other local saves.
The first snapshot builds the Rust exporter. **Auto-refresh** checks for
changes every five seconds while the tab is visible. Only sectors with
players rotate their boards at the ten-minute refresh.

See [content authoring](.agents/skills/codebase-workflow/SKILL.md#content-authoring)
for catalog and save compatibility checks, and the [font guide](font/README.md) for glyph editing.

## Build and test

- `npm run build` type-checks and builds the browser assets in `dist/` and the Rust server in `bin/server`.
- `npm test` builds and runs the Node tests. Pass a name or path after `--` to select tests.
- `npm run test:server-unit` runs the Rust library tests.
- `npm run test:server-integration` builds the game and runs server integration and parity tests.
- `npm run benchmark:missions` has an [AI pilot](benchmarking/README.md#missions) fly each mission type and check the payout.
- `npm run lint` checks TypeScript, CSS, and Rust. `npm run format:check` checks formatting.

See [package.json](package.json) for all scripts and the
[testing workflow](.agents/skills/codebase-workflow/SKILL.md#testing) for suite options and fixtures.

### Browser tests

Install Chromium once with `npx playwright install chromium --only-shell` or set
`CHROME_BIN` to a local executable.

- `npm run test:client-unit` runs Vitest Browser Mode without a build or game server.
  Filter by filename with `npm run test:client-unit -- docked`.
- `npm run test:client-integration` runs Playwright against the built client.
  Run `npm run build` and start the [local services](#run-locally) first.
  Filter by filename with `npm run test:client-integration -- flight`.

In CI, Vitest runs alongside the production build. The Rust checks pass the
trade fixture's docking packets to Playwright so it can skip compiling the
fixture again. Local docking tests generate those packets with Cargo.
Playwright verifies the packaged client and server using Vite preview and a
separate test database. Deployment uses the same archive after all checks pass.

## Source layout

- `src/specs` holds authored game data and tuning shared by the client and Rust server.
- `src/client` contains browser mechanics, prediction, networking, rendering, audio, and UI.
- `src/server` contains the Rust server and its catalog build integration.
- `tests` contains gameplay, network, and client/server parity tests.

The game renders to HTML canvas. The engine draws on
[Kontra.js](https://straker.github.io/kontra/) by [Steven Lambert](https://stevenklambert.com/).
The physics draws on
[Planck.js](https://github.com/piqnt/planck.js), and [Box2D](https://box2d.org/).
The browser build uses [TypeScript](https://www.typescriptlang.org/),
[Vite](https://vitejs.dev/), and [Terser](https://terser.org/). See the
[chunk loading guide](docs/chunk-loading.md) for the 14 KB gzip budget and loading tiers.

## Project skills

- [Codebase workflow](.agents/skills/codebase-workflow/SKILL.md) covers builds, tests, protocol changes, and content authoring.
- [Code style](.agents/skills/code-style/SKILL.md) covers TypeScript, CSS, and formatting conventions.
- [Code terminology](.agents/skills/code-terminology/SKILL.md) covers naming in gameplay and networking code.
- [Code golfing](.agents/skills/code-golfing/SKILL.md) covers reducing production JavaScript and measuring chunk sizes.
- [Sound design](.agents/skills/sound-design/SKILL.md) covers procedural audio, the Sound Editor, and measurement.
- [Fly deployment](.agents/skills/fly-deployment/SKILL.md) covers releases, first-time setup, and live operations.

## Documentation

- [Persistence and world maintenance](docs/persistence.md)
- [Game terminology](docs/terminology.md)
- [Benchmarks](benchmarking/README.md)
- [Todo](docs/todo.md) and [ideas](docs/ideas.md)

## Deploy on Fly.io

Production runs on one Fly Machine in London with a mounted SQLite volume.
Pushes to `main` trigger the [deploy workflow](.github/workflows/deploy.yml).
See the [Fly deployment skill](.agents/skills/fly-deployment/SKILL.md) for
setup and manual releases, and the [persistence guide](docs/persistence.md) for backups and resets.
