# Player and world persistence

The Rust server runs the simulation in memory. SQLite keeps the durable state
in WAL mode with `synchronous=FULL`. The simulation captures immutable records
and a background writer encodes and commits them.

## Accounts and records

The player ID (`playerId`) is the private account UUID stored in `players.id`.
The browser stores it under the existing `playerToken` localStorage key and
sends it on reconnect. Clearing browser storage loses access to that account.
The server allocates a player number (`playerNumber`) at runtime for the
simulation and game messages. The number can change after a server restart.

Dormant accounts stay in SQLite. Login loads the account and its ships on
demand, and identity preview reads the saved profile directly. A missing account
returns HTTP 404 and a storage read error returns 503. After disconnect, the
server releases the account and ships from memory once the hull is hidden and
the pending save commits. An active pirate encounter can retain the account.

- `players` stores the UUID, display name, role, ban status, sector, join and
  last-seen times, whole playtime seconds and credits, paint unlocks, docking
  history, traversed wormholes, and ship JSON.
- `world` stores the seed, generation digest, tick, RNG state, ID counters,
  and per-sector JSON with NPC controller state and dispatch queues.
- `entities` stores the entity ID, sector, generated flag, and CBOR mechanics
  or a deletion tombstone.

SQLite indexes display names directly using the game's Unicode simple case
folding. A name can belong to only one account, including while its owner is
offline or banned. New accounts can stay unnamed until they choose a name.
Owner lookup has a partial index. The ship record stores the active and stored
hulls, positions, condition, fitted modules, and cargo. A player who sells their
last ship retains a `no_ship` berth record for their station and camera position.
Ships rebuild defaults from specs and resume stationary. World entity records
retain movement. Player and world records share a transaction with the ID
counters, so a cargo transfer and removal of its source commit together.

The top-level ship JSON also holds the account's completed mission count and
current missions, with the tracked job first. Each assignment stores its
destination, chosen briefing template, reward, expiry tick and progress.
Progress includes mined drop IDs, units sold, delivery item IDs, bonus
deadlines, pending interceptions, bounty patrols and loadouts, survey
stages and remaining asteroid targets. Each delivery item keeps the courier’s
account reference on the server through release, pickup and ship loss.
Selling an item at the destination removes its ID from the courier’s
outstanding shipment. A sale by another pilot, a sale at the wrong station
or destruction of an item fails the delivery, even if the courier is offline.
The mission log retains an undelivered notice for the pilot’s next login.
Losing the active ship or respawning while stranded fails all current
assignments. Dropped cargo remains available for salvage. Recovering it
cannot restore a failed delivery.

Convoy assignments record the pilot, transport, cargo, route and defenses.
Each stop identifies its sector and position. A destination station also
has a global entity ID. Escort routes list departure gates in travel order
and end at the destination station. Ambush routes list each station once
and loop back to the first. The mission keeps the transport ID, next stop,
distance traveled and interception schedule. The ship and its crew use
the world entity records and per-sector NPC state. When a transport jumps, it
keeps its identity, cargo and damage. The convoy then heads toward the next stop.

The server restores older single-message dispatches, assigns fields to old
point surveys and reads older clearance records. It also accepts older
saves with a single assignment or no mission log. An undated
assignment gets its full time limit when the pilot returns. Older sealed
shipments become physical freight with the same item IDs. Messages found
in the world still take no cargo space.

Every ten minutes on the world clock, station boards refresh in sectors
with players. Empty sectors keep their offers until a player is present
at a refresh. A station generates up to seven shared offers when a pilot
first views its Missions tab that round. An open tab requests the new
board when the server confirms the next round.

Each sector saves the round, the ordered offers for each opened station
and the IDs of claimed or invalidated offers. An empty board stays empty
across restarts. Accepting a job removes it for everyone until the next
refresh, even if the pilot later cancels it. Active assignments stay with
their pilots.

Edit the [mission specs](../src/specs/missions) to change future offers.
Each mission type groups its settings under `difficulties.easy`,
`difficulties.medium` and `difficulties.hard`. Each entry sets the jump
range, time limit, reward and task details. The station profile limits
which entries can appear. All ranges include both endpoints.

Write alternatives in `longDescription`, using the same
placeholders as the existing templates. Each rendered description supports
up to 2,048 characters including paragraph breaks. The station, current
cycle and offer slot determine which variant appears. The chosen
briefing stays with an accepted mission across reloads.

The offer fixes the reward and `timeLimitMinutes`. Acceptance sets the
expiry tick once on the shared simulation clock. Time passes in every
sector while the world runs, including while a pilot is away. A stopped
world pauses all timers. Delivery speed bonuses have their own earlier
cutoff. On expiry, the server removes only the issued cargo still in the
courier’s hold, with no credit or completion.

The station and cycle seed quantities, cargo, routes and pirate risk.
Accepted jobs save their difficulty, exact quantity and reward. The original
route determines `perJump` pay, even when the pilot takes a shortcut.

- Requisitions set `itemCount` per mineral. A mineral can override the
  jump range, as with the single diamond from a neighboring sector.
- Bounties specify a ship and patrol distances in meters. Sparse sectors
  can use a closer field down to `fallbackMin`.
- Escort and Ambush share [transport specs](../src/specs/missions/convoy.ts).
  The full gold shipment sells for about 70% of the base reward. For Escort,
  `destination` selects the nearest or farthest other station from the
  issuing station, or from the arrival gate after a jump. Escort sets
  the trigger radius in meters, the number of interceptions in `raids` and
  the number of pirates per interception in `raiders`. Each interception
  has a distance threshold along the entire route, including all sectors.
- Ambush uses `jumpWeights` in ascending order from the minimum jump count.
  A medium job favors the local sector (80%) over a neighbor (20%). Hard
  jobs favor one jump (75%), followed by two (20%) and three (5%). When
  the chosen distance has no suitable sector, the generator tries other
  distances in the same range. The convoy stays in that one sector.
  It needs at least three stations besides the one offering the job.
  The offer fixes the number of stations, guards and transport turrets.
- Deliveries select the nearest, farthest or any other station. Cargo
  space, flight distance and hazard pay affect the reward. Only intersector
  shipments with a `riskPremium` roll `pirateChance`. A shipment's optional
  `bonusPercent` applies to the posted reward, excluding cargo sales. The
  server rounds the bonus to the nearest whole credit. It rounds the route
  time up to whole minutes, with a minimum of three minutes from acceptance.
  Older priority dispatches switch to 10% and keep their original start time.
- Surveys quote the distance from the issuer or arrival gate to the field
  center. The posted reward uses this distance, the scan count, an estimate
  based on the field's average number of sides per asteroid, and any hazard
  pay. A high-risk offer keeps its warning after the one interception.
  Opening the board and accepting the survey both check that the field has
  enough intact asteroids and at least one with ore. If the field no longer
  qualifies, the station replaces only that offer and gives it a new ID.
  The pilot must accept the new offer separately.
- Acceptance marks the nearest surviving asteroids to the field center,
  including the nearest one with ore. If a marked rock is lost, another
  unscanned rock in the same field takes its place. Progress, scan count,
  deadline and reward stay fixed. The survey fails if the remaining scans
  can no longer be completed there.
- Clearances mark up to `maxAsteroids` on one stretch of a shipping lane.
  The assignment stores both endpoints and the original count. If another
  pilot clears a target, the nearest spare obstruction on that lane replaces
  it. The mission fails without payment if too few obstructions remain.

## Changes to content and saves

A missing or empty database gets the current tables and indexes.
The server rejects databases with a different schema version and leaves
them intact for backup or an explicit world reset.

Ship, module, and player cargo records reference catalog definition IDs. Add a
purchasable weapon to the station module catalog or a new hull to station ship
offers, and existing worlds can sell them using the same save format. Keep
existing definition IDs, hull layouts, and mount compatibility stable. Ship
restore fails on unknown definitions or invalid equipment. Saved stations use
current offers and restore their finite stock from SQLite. Starting stock
applies when a station is created.

The server checks the saved seed against `WORLD_SEED` and compares a digest of
sector generation settings, sector names and shuffle count, region generation
settings, region size, and ordered item IDs. A mismatch requires a fresh world.
The region settings include station weights, Rock Haven placement and asteroid
clearance. Worlds created before the station clearance change need a fresh
database. Corral and Meridian stations keep asteroid centers at least 820 m
away, covering the 600 m local movement radius and the largest possible
asteroid radius of 220 m. Rock Haven allows asteroids inside that circle
while keeping their edges at least 350 m from the station center.

A new item fits the existing tables. Appending its ID changes the digest and
requires a fresh world unless a migration explicitly supports the previous
digest. The server and mission viewer accept worlds from before the addition
of chart cases, parts crates and supply crates when all other generation
settings match. These items leave existing resource IDs and asteroid loot
unchanged. To bury a new item in asteroids, also update the loot generator.
Saved asteroids restore their contents from numeric resource IDs. Reset after
generator changes that alter what the same seed produces, even if the hashed
settings are unchanged.

## Save timing and recovery

Gameplay changes mark records dirty and appear in snapshots before commit.
Account creation, initial naming, and moderation request immediate commits
with snapshot barriers. Ordinary saves become eligible after 30 seconds, or
earlier with 256 pending world records. The scheduler checks after each full
simulation tick and prefers ticks that used less than half their time budget.
It attempts a save by 60 seconds even when ticks remain busy.

Every three minutes the server starts a movement and damage checkpoint, copying
up to eight world entities per tick. A region unload also saves its objects.
Untouched regions generate from the seed. Deleted generated entities leave
tombstones so they stay deleted. Projectiles and entities actively decaying
are temporary. Detached asteroid segments and item-bearing debris remain
durable.

The bounded writer queue coalesces pending batches using the latest record for
each player and entity. Failed writes retry. A storage failure pauses world
updates, rejects new gameplay commands, and makes `/healthz` return 503.

An unexpected exit can lose changes since the last successful commit. The
checkpoint interval, save deadline, and writer delay can put movement or
damage roughly four minutes behind, and a backlog can extend that interval.
A normal disconnect marks the ship for saving. Graceful shutdown flushes
permanent active mechanics within the server's eight-second deadline
(Fly allows ten seconds).

NPC ships use world entity records, while controller state and deadlines use
per-sector metadata. They save atomically with the related player, station,
and cargo changes. Offline time counts toward neither simulation deadlines nor
player playtime.

## Local development and Fly deployment

`npm run dev:server` and `npm run start:server` default to
`.data/world.sqlite`. Set `DATABASE_PATH` to use another file. Production
requires an explicit path. Each database has an exclusive game server lock.

Keep one game Machine in `lhr` and preserve the attached volume when replacing
it. Volumes are local to individual Machines. Check `fly status` and
`fly volumes list` before deploying. If `game_data` does not exist, create it
with `fly volumes create game_data --region lhr --size 1`.

`fly.toml` mounts `game_data` at `/data` and sets
`DATABASE_PATH=/data/world.sqlite` and `BACKUP_DIRECTORY=/data/backups`.
The scratch image sets the volume ownership and runs the game as uid/gid 65532. See the [Fly deployment skill](../.agents/skills/fly-deployment/SKILL.md).

## Reset a world

**A reset clears world changes and player progress.** Both reset commands move
the database and its `-wal` and `-shm` sidecars together into a
`world.sqlite.reset-*` archive beside the database. Periodic backups remain
available.

Stop the local game server, then run the local reset. It honors
`DATABASE_PATH` and takes the database lock. Start the server normally to
generate a fresh world.

```sh
npm run reset-world:local
```

For Fly, use the installed Fly CLI with your existing login or `FLY_API_TOKEN`.
The command selects one running Machine with the `/data` mount. The app name
is optional.

```sh
npm run reset-world:live
npm run reset-world:live -- my-app
```

Live reset disconnects players, stops gameplay, flushes saves, archives the
old database, and starts a fresh world on the same Machine and volume. It
waits for the command response and configured health checks. Old browser
tokens can reconnect and receive new identities. The mode-0600
`DATABASE_PATH.control.sock` stays available to the server user during reset
and serializes maintenance commands. Do not deploy during a reset.

### Recover a failed reset or startup

If the database cannot load, the server logs the error, preserves the database,
and keeps the maintenance socket available. An explicit reset can archive an
incompatible save. A failed flush blocks archiving. If archiving or startup
fails during a reset, correct the underlying error and resume:

```sh
npm run reset-world:live -- --resume
```

Resume reopens the original database if archiving failed. If the archive
succeeded, resume starts the fresh world. A timeout can occur after the server
accepts a reset. Check health and logs before taking further action.

### Edit saved player data

Stop the game server cleanly and back up the database before editing it with
SQLite tools. The server lock only coordinates game processes. Credits and
playtime can be edited with stock SQLite. Writes that affect the display name
index require the game's `player_name` collation on the SQLite connection.

On Fly, use a maintenance image with SQLite tools and preserve the existing
volume. Keep the game process stopped during edits. Fly SSH needs a running
Machine.

## Backups and restore

A separate reader takes a consistent SQLite backup every six hours and keeps
the newest twelve completed backups in `BACKUP_DIRECTORY`. Keep copies away
from the game volume or use Fly volume snapshots to recover from volume loss.
Keep database files and backups out of source control.

List completed periodic backups, reset archives, and disk usage on Fly:

```sh
npm run backups:live
```

Delete a full path from the listing, or delete all completed backups and reset
archives with `--all`. Both scripts accept `--app my-app` and run while the
game is live.

```sh
npm run backups:delete:live -- /data/backups/world-<timestamp>.sqlite
npm run backups:delete:live -- --all
```

Test restoration separately before replacing production data. Stop the game
server and move the current database and its sidecars aside together. Place a
completed backup at `DATABASE_PATH`. To restore a reset archive, move its
database and sidecars back together. On Fly, restore uid/gid 65532 ownership.
Restart with the backup's seed and compatible generation settings. Use the
online backup for a running database, since its WAL can contain committed
transactions.
