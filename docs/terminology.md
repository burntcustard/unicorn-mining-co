# Terminology

**asteroid** - A rock made of destructible segments. It may contain resources that become items.

**asteroid segment** - One destructible piece of an asteroid, with its own shape, health, and contents.

**asteroid debris** - Small triangular fragments created when a detached asteroid segment is destroyed. They decay unless holding an item and do not subdivide further.

**benchmark case** - One measured configuration in a benchmark suite, such as a rendering scenario in one browser or a server workload with one player count.

**benchmark suite** - A group of benchmark cases run together with common measurement settings.

**benchmarking** - Measuring game performance by running defined workloads and recording their results. A benchmark measures performance; a correctness test checks behavior.

**bounciness** - A physical material’s bounce contribution. A contact mixes the two surfaces by averaging their values and clamping the result at zero. A negative contribution can damp a bounce; a value above 1 can exaggerate it. Slow contacts use no bounce.

**burst balance** - Accumulated CPU time available for temporary usage above a shared server's sustained quota. Benchmark settings restarts can discard this balance.

**buy** - A docked action that pays credits for a ship, module, or item. Hangar adds a fully fueled ship with its standard loadout and immediately pilots it. Trade puts purchases in cargo contents; Outfitting buys and equips a module on a compatible empty mount in one action. It is the opposite of selling.

Use **Buy** for the action label. In player-facing copy about completed transactions, replace **bought** with **purchased**. Format trade notification headings as `Purchased: Beam Laser` or `Sold: Beam Laser`.

**cadence** - The timing of recurring snapshots or frames, including their rate and the gaps between them.

**cargo** - Things carried inside a craft. Always clarify with an additional term, for example to refer to a craft's contents, capacity, or entry point.

**cargo contents** - The collection of game objects carried inside a craft, including items and spare modules.

**cargo hatch** - A door or scoop module through which objects are collected into cargo.

**cargo space** - The maximum number of game objects a craft can carry in its cargo.

**client** - A program that connects to the server using the game protocol. The browser client also predicts and renders the game world.

**collider** - A shape used to detect when game objects touch. One object can have several colliders.

**collision detection** - Finding where colliders touch or cross during a step and reporting their contacts. Detection alone does not push objects apart or change their velocity.

**continuous collision detection** - Using collider sweeps and time of impact to find contacts between sampled positions, including fast crossings of thin shapes and nonphysical triggers.

**contact** - A recorded touch or overlap between two colliders. It can trigger a collision, docking, drilling, or collecting an item.

**convoy** - A transport and any guards traveling with it along a mission route. In an Escort mission the player protects the transport. In an Ambush mission the player tries to destroy it.

**CPU quota** - The server's sustained CPU allowance, expressed as a fraction or number of cores. A shared vCPU does not provide a whole core continuously.

**CPU usage** - CPU time consumed per elapsed time. State whether a percentage uses one core or the whole machine as its denominator and whether it covers the game process or the operating system too.

**craft** - An object built from hull and module segments, such as a ship or station. Broken-off craft fragments use the same structure.

**credits** - The game's currency, also called **unicredits**. Players have credits, stored in their player accounts and retained when their ships are replaced. The `$` character selects the custom credits symbol in the game's text renderer. Always place the symbol immediately after the value in balances and prices, and store and display them as whole integers for example `1,000$`.

**docking** - A ship entering a station's docking bay and becoming attached to that station.

**drill tip** - A small nonphysical collider at the horn drill's point. Only its contacts can cause drilling damage.

**drilling** - What happens when damage is dealt by an active horn drill through contact at its drill tip.

**entity** - A game object currently present in the world. Objects stored inside cargo need not be world entities.

**equip** - A docked action that puts a module the ship owns on a compatible mount, moving it out of cargo contents. It is the opposite of remove.

**fixture** - A controlled setup of game state, data, or environment used to reproduce a test or benchmark scenario.

**frame** - One client drawing cycle that renders the game world and UI. A rendered frame is separate from a simulation tick or input frame.

**frame rate** - The number of game frames completed per second, abbreviated FPS. The display's refresh rate is measured separately.

**friction** - A physical material’s resistance to sliding along a contact. The solver mixes two surfaces using the geometric mean, so either surface with zero friction makes the contact frictionless. A nonphysical trigger has no friction impulse.

**fuel** - The propellant remaining in a ship, measured in liters (L). It belongs to the ship and persists through reconnects and server restarts. New and respawned ships start full.

**fuel capacity** - The maximum liters (L) of fuel a ship can hold, defined by its ship spec.

**fuel usage** - A thruster module's full forward-thrust consumption in liters per second (L/s). A ship consumes the combined fuel usage of its working thrusters. Turning alone uses half this rate; forward thrust with turning uses the forward rate. Coasting and docking use no fuel. Below 5% capacity, speed and turn rate are halved and fuel usage is one quarter of normal.

**refuel** - A station overview action that fills the ship's fuel tank when more than half a liter is missing, charging for the missing liters at the shared fuel price, rounded up to whole unicredits.

**game object** - Anything in the game with its own identity and state, such as a craft, asteroid, portal, item, or module.

**guard** - A ship flown by a computer-controlled pilot to defend a transport. Use **guard** for the defending ship and **Escort** for the mission type.

**health** - The remaining strength or 'hitpoints' of a game object or one of its pieces. Damage reduces a game object's health.

**headroom** - Available host capacity beyond that used by a benchmark. Server benchmarks record load-generator headroom to establish that clients can consume the server's traffic promptly.

**hitbox** - One or more colliders used to detect collisions for a game object.

**horn drill** - A pointed drill module fitted to a craft.

**hull** - The structural body of a craft or jump gate, made from hull segments rather than fitted modules.

**hangar** - The station tab for managing owned ships and buying ships. Owned ships are accessible at every station, including multiple instances of the same model. Each station instance has its own `shipsForSale` array of ship IDs and complete purchase prices, initialized from its spec and sent by the server when using the Hangar. A ship spec's `price` is the bare hull value; standard fitted modules are added to the station's purchase price. Selling returns the full hull, current fitted module, and cargo values, without depreciation for damage. Custom ship names contain 1 to 16 characters and belong to the individual ship.

**hull segment** - One structural piece of a craft's or jump gate's hull. It has its own shape and health and may carry a mount.

**input acknowledgment** - Server confirmation that it consumed a particular player input sequence, carried in a snapshot. Its arrival does not identify the exact wall-clock time when the server applied the input.

**input frame** - The controls held at the start of a simulation tick, together with any changes during that tick. It is separate from a rendered frame.

**interior light** - Light visible inside an asteroid where a search light beam passes through it. It illuminates that slice of rock and reveals buried items there.

**issuer** - The station that offered a mission. A delivery can have a different destination station.

**item** - A collectible game object, such as a gem or message.

**label** - A UI caption for a control, field, or view. A label is not a game object’s name.

**latency** - Elapsed time between two specified events. Input latency may end at a server acknowledgment or a completed local or remote game draw, so name both endpoints.

**latency trial** - One actor input event and its measured responses. The three observers remain paired within that trial rather than counting as three independent input events.

**launch queue** - A list of docked ships waiting to leave a station. Players and computer-controlled pilots share one queue per station. Ships launch automatically in the order they joined.

**light beam** - The visible cone projected by an active search light, from its lens to the first physical object it meets or the end of its reach.

**lightweight protocol client** - A benchmark client that uses the normal binary game protocol without running a browser or renderer.

**local position** - A location measured from a craft's center, used for its mounts and segments.

**mass** - The amount of matter in an object, used to determine its movement.

**measurement window** - The interval whose observations contribute to a benchmark result, excluding preparation, warmup, and cleanup.

**memory budget** - The machine or cgroup memory available during a server benchmark. Account for the executable, OS, and file mappings.

**mini map** - The local navigation view of objects and landmarks within the current sector. It appears in the HUD and can expand for panning and zooming. Use **Mini Map** in interface labels. Tab toggles the expanded view by default.

**mission assignment** - A mission a player has accepted. It keeps its own objectives, progress and deadline when the station refreshes its offers.

**mission offer** - A job available on a station's mission board. When one player accepts it, the station removes it from the board for everyone.

**model** - The plan for a module's shape, made from one or more segments. A segment in the model may use points to describe its shape.

**module** - A functional or decorative part of a craft. It can be fitted to a mount or carried in cargo.

**module segment** - One piece of a fitted module's shape. A module can have several segments attached through one mount.

**module state** - A description of a module's current condition, including whether it is fitted and how its parts are behaving.

**mount** - A location on a craft where a module can be fitted. The mount is the fitting location rather than the module itself.

**name** - Human-readable display text for a game object or spec. Objects start with their spec name or object-kind name. A player can give an owned ship a custom name in the Hangar. Use `definitionId` or `DefinitionID` for the internal spec key.

**navigation destination** - A position a controller intends to reach. Prefer destination or waypoint for new navigation APIs, reserving target for gameplay object targeting.

**paint** - A choice of color scheme for a craft or module.

**percentile** - A value at or below which a given proportion of observations falls; p95 is the 95th percentile. Keep the measured quantity and unit with the value.

**physical response** - The solver’s position correction and impulses at a contact between physical colliders. Nonphysical contacts still produce gameplay events without this response.

**physics substep** - A shorter interval that the continuous collision solver advances after a time-of-impact contact within a simulation tick. It is separate from the game’s movement subdivision.

**player** - A participant in the game who can pilot one active ship at a time. A player can also stay at a station without owning a ship. Players fly and dock their ships, operate modules, collect cargo, buy and sell items or modules, repair and equip their ships, apply unlocked paints, and earn rewards. The client tracks whether play has started.

**player account** - A player's saved profile and progress, including their display name, role, ban status, credits, unlocked paints, docking history, and owned ships. Fitted modules and cargo contents belong to each ship.

**player display name** - The public name a player claims once during profile creation. Names are unique under Unicode case-insensitive matching and remain reserved while the account is offline or banned. Chat, moderation commands, and the active ship's target label use this name.

**player ID** - The private UUID for a saved player account. The browser uses it to reconnect to the account across server restarts.

**player input** - The controls a player uses to fly a ship or operate its modules.

**player number** - An incrementing number used in the simulation and game messages. Players and NPCs draw from the same counter, and a player's number can change after a server restart.

**player role** - A saved account's permission level. The default is `user`. The `admin` and `owner` roles can moderate and teleport. Chat commands protect owners from demotion and bans.

**point count** - The number of points used to form a shape, such as an asteroid's shape outline.

**points** - The places marking the corners of a shape, usually in order around its shape outline. In a model, points can give a segment its shape.

**pose** - Where a game object is and which way it faces: its position and rotation angle, typed as `Pose`. An entity is its own pose; rendering may be given a smoothed one instead. Unlike a transform, it stores the angle rather than its sine and cosine.

**position** - A game object's location in the world.

**power plant** - A module that supplies power to a craft. Sizes are 1 (small), 2 (medium), 3 (large), and 4 (extra-large), each available in advanced (a), lightweight (l), heavy (h), and economy (e) ratings.

**power UI** - The ship's power instruments. At standard UI scale, 0.1 MW corresponds to 2 CSS pixels in the HUD power usage bar.

**prediction** - The client's estimate of what happens after player input, before the matching server update arrives.

**presentation** - Drawing game state into a completed client frame. The latency benchmark observes completed game draws, which do not establish when pixels reach the physical display.

**raid** - A single attempt by one or more pirates to intercept a transport during an Escort mission.

**raider** - A pirate taking part in a raid. One raid can involve several raiders.

**refresh rate** - The display's refresh opportunities per second, measured in hertz (Hz), separately from the game's frame rate.

**region** - A square part of the world used to generate and load nearby asteroids, stations, and wrecks.

**sector** - A named area with its own procedural seed and unbounded gameplay coordinates, centered on the remains of a Trojan asteroid. Its world-map position is separate from its gameplay coordinates. A sector simulation uses the existing world and region machinery.

**sector map** - The overview of all sectors and the connections between them. It uses solid lines for jump gates and dashed lines for wormholes the player has traversed. Use **Sector Map** in interface labels. M opens it by default.

**jump gate** - A permanent human-made structure connecting two sectors through a portal. Each endpoint has a reserved arrival position.

**wormhole** - A natural, bidirectional connection between sectors, discovered through exploration. Each endpoint contains a portal. Wormholes have stable endpoints and reserved arrival positions, and can occur farther from a sector's center than jump gates.

**portal** - The colorful, rotating opening inside a jump gate or wormhole. A ship enters the portal to travel between connected sectors. The portal is separate from a jump gate's moving hull.

**region description** - A plan for the asteroids, stations, and wrecks in a region before they appear as objects in the world.

**remove** - A docked action that takes an equipped module off its mount and puts it in cargo contents. It is the opposite of equip.

**rendering** - Drawing the game world and UI from their current state.

**replication** - Sending relevant game object state from the server to a client.

**resource** - A numbered kind of item or asteroid material. Resources inside an asteroid determine which items it can release.

**route** - The ordered sequence of stops a craft plans to visit. A route can cross sectors or loop back to its first stop.

**route section** - The part of a route from the starting position to the first stop, or from one stop to the next. A craft can follow several waypoints within one section.

**scenario** - The scene, setup, and actions chosen for a benchmark. A benchmark case also specifies its browser, player count, or other run configuration.

**search light** - A module that projects a light beam ahead of a craft.

**segment** - One piece of a larger object. Kinds of segments include: asteroid segment, hull segment, module segment.

**sell** - A docked action that exchanges cargo contents or an equipped module for credits. Selling a module or item is the opposite of buying it. Selling an equipped module frees its mount without requiring cargo space.

**server** - The authoritative Rust program that advances the game simulation and replicates relevant state to clients.

**shades** - The colors used to draw a craft or module, including its fill, edge stroke, shadow, and highlight.

**shape outline** - An ordered sequence of points tracing a game shape, used for geometry, collision, and replication.

**shield generator** - A module that projects a protective shield around a craft.

**shipment** - The specific items carried together for a delivery or by a transport. A delivery requires the original items, even if the pilot releases and recovers them.

**ship** - A craft that can fly when intact and dock at a station. A ship may belong to a player.

**simulation** - The shared rules that advance the game world through fixed ticks. The server runs the authoritative simulation; the client uses the same rules for prediction.

**simulation state** - An in-memory checkpoint of world and entity mechanics used to restore or replay the simulation. It keeps object identities and is separate from a network snapshot.

**snapshot** - A server update describing which objects are in a player's view and the current state of some of them.

**snapshot receipt** - A client application message confirming reception of a snapshot for which the server requested confirmation, encoded as `snapshotAck`. It supports snapshot flow control and is separate from an input acknowledgment.

**spectrum** - The rainbow of colored light projected from the far side of an asteroid when a search light beam passes through it.

**spec** - Authored game data or tuning in `src/specs`, such as a ship, module, item or visual effect. A spec describes an instance; it is not the instance’s mutable state. Shared data schemas may live beside their specs. Runtime types and interfaces belong beside the implementation that owns them. The Rust catalog schemas live in `src/server/specs`. Existing serialized `definitionId`/`DefinitionID` names continue to identify specs.

Module and effect specs author durations and delays in milliseconds. Module construction and server catalog generation convert mechanics timing to seconds; effect timing stays in milliseconds. Simulation steps, time tolerances, per-second rates, network packets, and saved data keep their existing units.

**station** - A craft with docking bays that can receive ships.

**stop** - A place a craft must reach along its route, such as a station or a jump gate. Reaching a stop can mean passing through a gate, flying past a station or docking there.

**sweep** - A collider’s movement and rotation from its starting pose to its intended ending pose during a physics step. The solver tests this path for contacts.

**target** - A game object deliberately targeted by a player or another controller of a craft. Each controller can have at most one target at a time and can change or clear that target at any time. Craft (including ships and stations), jump gates, wormholes, asteroids, and items can be targets. Projectiles, loose modules, and other game objects cannot.

**targeted** - The state of a game object that is a controller's current target. Hovering previews an object without making it targeted or changing the current target.

**targeting** - Setting, changing, or clearing a controller's current target. Use “target” and “targeted” for this gameplay behavior; “selection” and “selected” remain appropriate for menu choices, cargo, and loadouts.

**text outline** - A stroke around text paths for legibility.

**time of impact** - The earliest fraction of a sweep at which two colliders touch. The continuous collision solver advances to it before resolving that contact and searching for later impacts.

**throttling** - The host scheduler withholding CPU time after a shared server exhausts its quota and burst balance. Memory pressure can cause separate stalls even without CPU throttling.

**thruster** - A module used to propel a craft. A ship's forward and rotational thrust are the sums from its working thrusters divided by the number of thruster-capable mounts in its original hull plan. Empty mounts and mounts on destroyed hull segments still count.

**flare** - A visual effect that expresses craft thrust. A thruster flare may appear larger, smaller, or not be visible at all, depending on its associated thruster's activation status.

**tick** - One fixed step of the game simulation.

**tracked mission** - The current mission the player has chosen for navigation guidance. The game tracks the most recently accepted mission by default.

**transform** - The physics solver's position and rotation, stored as `{ p, q }` with the rotation's sine and cosine so hot collision code avoids trig. Unlike a pose, it is internal to physics and usually written in place.

**transport** - A computer-controlled ship that carries a shipment along a convoy route.

**tunnelling** - When a moving object appears to phase through another because a collision between its sampled positions was missed. Continuous collision detection checks the intervening sweep. Also known as 'phasing' although we should avoid using that word.

**vector** - A plain two-dimensional `{ x, y }` value used for positions, velocities, directions, and solver geometry. `Vec.create()` creates one; `Vec` operations return new vectors or write into an explicitly supplied output. Use `Vec.Value` where a type annotation is needed.

**warmup** - The interval before measurement during which the prepared game and benchmark settle.

**waypoint** - An intermediate navigation position chosen along a route to a destination.

**workload** - The scripted game actions used to exercise a client or server, such as flight, mining, or firing weapons.

**world** - The running simulation and its current game objects, players, and tick.

**wreck** - An abandoned ship found in a region, potentially with cargo. The wreck is the whole ship.

**wreckage** - Loose pieces broken off a craft after damage, rather than a whole wreck.

**zIndex** - A global rendering layer, using nonnegative whole numbers starting at 0. Lower layers draw first; higher layers draw over them. Every craft completes a layer before any craft starts the next one. Use the named values in `src/specs/rendering-layers.ts`; 0 is a valid layer, so only an absent value inherits the module or craft layer. Hull segments default to `shipHull` (4). Glow layers above ships or stations draw after their hulls and both associated module layers; glow layers below them draw after their lower modules and before their hulls. Reserved layers are part of the rendering order even when unused. The station floor stays at 0 so ships draw over it.

| zIndex | Name                      | Draws                                                                                          |
| ------ | ------------------------- | ---------------------------------------------------------------------------------------------- |
| 0      | `stationFloor`            | Docking bay floor, station movement boundary, search light spectrum behind asteroids           |
| 1      | `scenery`                 | Asteroids, buried and loose items, search light beams                                          |
| 2      | `modulesBelowShipHull`    | Modules below ship hulls: thruster flares, cargo hatches, horn drills; asteroid interior light |
| 3      | `glowBelowShips`          | Thruster glows, above lower modules and below every ship hull                                  |
| 4      | `shipHull`                | Ship hulls and detached hull wreckage                                                          |
| 5      | `modulesAboveShipHull`    | Modules above ship hulls: shield generators and their shields                                  |
| 6      | `glowAboveShips`          | Reserved for glow above ship hulls and both ship module layers                                 |
| 7      | `modulesBelowStationHull` | Reserved for modules below station hulls                                                       |
| 8      | `glowBelowStations`       | Docking bay floor glow, above lower station modules and below station hulls                    |
| 9      | `stationHull`             | Station hulls                                                                                  |
| 10     | `modulesAboveStationHull` | Docking bay ceiling; available for modules above station hulls                                 |
| 11     | `glowAboveStations`       | Docking bay ceiling glow, above station hulls and both station module layers                   |

The sky draws before these layers. Sparks, debug overlays, and UI draw afterward, outside the `zIndex` passes.
