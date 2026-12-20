# TODO

## Ongoing

[-] Server CPU performance improvements
[-] Client render performance improvements
[-] More ships
[-] More modules
[-] New full test suite
[-] Better benchmarking FPS test suite

## High Priority

[x] Fix drilling particles coming from center of drill not contact point
[x] Fix things being slipperier than they should be, like the horn drill
[x] Combine Plank.js code with ours better, e.g. remove duplicate vector
[x] Fix internal light or other players not revealing items
[x] Improve server CPU performance
[x] Make cargo hatches use the brightest color rather than darkest
[x] Fix asteroids gaining spin when splitting(?)
[x] Fix not being able to paint equipped modules (cargo hatch, thrusters)
[x] Fix shield bounce not working player-on-player(?)
[x] Figure out 1 player freezing completely on the server
[x] Make ships 2x tougher so teamkilling is harder but 2x collision damage too
[x] Make sure FIX updates on client without needing module removal & equipping
[?] Fix mini horn visual bug (incorrect position on respawn?)
[x] Fix getting all your credits back (500) on respawn. Should have old credits.
[x] Fix sparks not being the color of the outline of object being damaged
[x] Fix horizontal menu selecting BACK instead of colors when down pressed
[x] Further improve server CPU performance, limits still hit with 2 players
[x] Fix crash sound not playing
[x] Move repair and refuel to same side
[x] Fix orange not unlocking?
[ ] Make it more clear that cargo hatch slots accept guns
[x] Multiplayer dying/respawning very broken sometimes?
[x] Laser beam not seen by other players? Ensure effects are always seen
[ ] Gun comes with ammo? Or make more clear
[x] New world gen with jump gates and wormholes
[-] New sounds
[x] Fix unnecessary scroll on right card thing
[?] Can't buy search light
[x] Map UI (tab or M?)
[x] Move currency to somewhere on the right
[x] Make FPS not on by default
[x] Make laser use significantly more power while firing
[x] Move "FITTING PREVIEW" to top center to avoid resizing container
[x] "Painting unsupported on this module" for search light & power plant
[x] "Move closer to request access" for jump gate targeted description
[x] Add " Full" to "Cargo" when full & make " Full" flash like before
[-] Improve Create Profile styles, & add description of where name is used
[x] Fix big ships not having all mounts like weapon mounts
[ ] Fix big ships having odd thruster left/right flares when turning
[ ] Custom cursors
[x] Bigger power generators for bigger ships
[x] Fix hull smash sound when shield & asteroid collide
[x] New icon for wormholes
[-] Add more ship stats to hangar tab
[x] Fix thrusters not going to 0 in outfitting
[x] Lg thruster should have more fuel and power usage as downside to speed
[x] Mustang maybe shouldn't have lg thruster
[ ] Wreck pieces explode in weird way sometimes
[ ] Wreck should break if rear large piece of ship destroyed
[x] Make cursor not highlight if the thing went under and un-moving cursor
[x] Asteroid chunks with Items in should have mass of the item plus the asteroid
[ ] Sell animations
[x] Projectile ammo should be slightly more expensive
[x] Fuzzy items inside asteroids
[x] 'Connecting to game' shown when you disconnect
[x] Prevent ESC from turning ship modules off
[ ] Improve player-name already taken message
[x] Test increasing the post-stall limit from 2 toward the normal cap of 9[...]
[x] New turret models & consider making turret shells draw above not under ship
[x] Split check-ui.ts into independent browser test suites

## MVP

[x] Native websockets front-end
[x] Native Node.js back-end
[x] Swap to full TypeScript
[x] Remove roadroller and ZIP compression
[x] Code-splitting to load different JS files first
[ ] PWA-ish stuff like webmanifest
[x] Remove unecessary docs like build-size-breakdown.md
[x] Remove active roadroller/zip build tooling
[x] Rethink update area ratios and timings
[x] Rethink sound, perhaps more ZzFX-ey
[x] Remove auto-approve things in .vscode/settings.json
[ ] Figure out if there's anything else we can remove
[x] Re-split ship and stations
[ ] New items, unique values and health
[x] Collisions with rotation physics
[ ] Figure out new hull/mounting-points relationship
[x] New UI v1
[x] Rewrite keyboard handler with full key strings
[x] Better text demo
[x] Create lower case versions of A-Z
[ ] Create more symbols
[x] Add characters for lowercase and special chars
[ ] Neaten up files, especially player.ts & vector.ts
[ ] Better non-debug-only FPS counter with memory usage etc.
[-] Refine module (mount?) categories like thrusters
[?] Fix floodlight not revealing along its edge pixels
[?] Smoothly move camera to center of station again
[-] Ensure tests aren't overlapping with each other
[x] Swap 'FIX' with 'REPAIR' or 'Repair'
[x] Fix colors unlocked not saving on reconnect
[ ] Remove or refactor updateHornDrillSounds because its weird
[ ] Adjust sound volumes depending on distance to camera
[ ] Adjust sound location (left/right) depending on position
[ ] Adjust sounds v1 (less bassy, less annoying?)
[ ] Adjust sounds v2 (custom with more levers & layers)
[x] Convert font to WOFF2
[x] Rewrite tests to not run off our actual specs, but examples
[ ] Figure out new unlocks
[ ] Add missions to stations
[ ] Add wormhole-scanning sensor
[ ] Add missile/torpedo module
[x] Add turret modules
[x] Add holding cargo hatch key to drop all cargo
[x] In outfitting, have current ammo listed somewhere
[ ] Figure out dual/split thrusters
[ ] Courser MKII ship
[x] Fix stations having gone back to wireframe icon in info panels
[x] Fix not being able to sell Autocannon with inventory full
[x] Fix "Heard reports of mining" on losing track of player
[x] Make map icons for other ships just simple triangles with no rotation
[-] Map
[ ] "Random" NPC spaceship name generator
[ ] Shield generator should have health and UI so can be disrupted
[-] Add nav beacons and scanning using the search light
[x] New mining triangles thing
[x] Add sound: Autogun fire + ammo explode
[-] Add sound: Plasma Accelerator ready, fire + ammo explode
[-] Add sound: Laser Beam (initial sound event, continuous, hit)
[ ] Add sound: Docking/undocking
[x] Add sound: Main menu open/close
[-] Use sound: Use UI Nav Neutral for docked UI tab hover/focus
[-] Add sound: Docked UI change (select) tab
[ ] Add sound: Ship explosion
[-] Add sound: Lose/deselect target
[x] Add sound: Chat message
[-] Add sound: Wormhole in and wormhole out
[-] Add sound: Jump Gate open/close
[ ] New sound: Asteroid split
[ ] New sound: Asteroid segment destroyed (empty)
[ ] New sound: Asteroid segment destroyed (with item)
[ ] Add sound: Repair
[ ] Add sound: Refuel
[ ] Add sound: Turret (and other weapons?) deploy/retract
[ ] Sound volume slider in settings
[x] Fix ships in stations rendering on map
[x] Zoom in and zoom out buttons in big map
[ ] World map with sectors and lines between them (+ players?)
[-] Small asteroid chunk pop animation
[-] Make big ships turn slow
[x] Make Items and other Game Objects block light
[x] Consolidate/refine/reduce number of grey text color variants
[-] Review beam laser stat panel it makes no sense
[x] Add sound: notification dismiss
[x] Start in station instead of next to it
[x] New station: asteroid
[x] New station: Interstellar Endurance like with 6,8,10,12 segment versions
[x] Add tooltips, including for abbr elements
[x] Make miner say upset-sounding message when you steal their items
[x] Give miner AI NPC real names (x30 to randomly choose from)
[x] Pirate should say players name as part of initial engagement message
[x] Fix bug: 'You got away this time' spammed once per second or so x100s
[x] Launch queued time is too long and not obvious enough
[x] Change minmap diamond mission indicator to orange arrow like waypoints
[x] Fix bug: flash on docked UI opening
[x] Shield bonk noise too loud when hitting it slowly
[x] Things in market you cannot afford should have red not grey text
[x] Add ability to target on expanded minimap
[x] Fix turrets accidentally aiming slightly off of enemy
[x] Add more NPC chatter e.g. "You're blocking the exit player_name!"
[ ] Make NPCs slow down significantly as they enter the docking bay

## Big future things

[ ] New UI v2
[ ] Roads
[ ] New ships, some with reverse thrusters
[x] New space stations, with more than 1 docking bay
[ ] Flashy dots near docking bays
[ ] Explosives
[ ] New particle engine with batches
[ ] New achievement system
[ ] Ship decals
[ ] New graphics like concept art
[ ] Redo path-outline.ts with different colors and stuff
[ ] Make stars consistent with world location
[ ] Module upgrades like autogun interval 150-160
[ ] Module/gun that sets up traps like laser-wire or mines
[ ] Modify existing and/or add weapons that push and pull on hit

## Js13kGames

[-] Minifiy under 13312 B.
[x] Remove unused characters?
[x] Remove PWR?
[x] Remove asteroid maxSpeed if it saves space.
[x] Remove OPAL-only asteroid fields.
[ ] Maybe have OPAL-only asteroids in regular fields?
[x] Add 2-4 gems per wreck.
[ ] Make gold asteroid fields stand out somehow.
[ ] Put something at 0,0.
[ ] Try out space station price fluctuations based on distance from asteroids?
[ ] Add wreck notes for station prices if they have them.
[x] Remove the shield generator from the player at the start.
[-] Balance prices (divide by 10 maybe?).
[x] Add 'CARGO 0/12' UI.
[x] Add sound: thruster.
[x] Add sound: Cargo hatch clunk open.
[x] Add sound: Cargo hatch clunk close.
[x] Add sound: Cargo hatch clunk pickup item.
[x] Add sound: metal+stone 'crash' into asteroid for damage taken.
[x] Add sound: shield generator bounce.
[x] Add sound: shield generator activate.
[x] Add sound: shield generator deactivate.
[x] Add sound: UI bleep.
[x] Add sound: torch toggle click.
[x] More asteroids fewer gaps.
[x] Slightly increase number of wrecks and vary loot more.
[x] Change unlocking yellow from destroying a horn drill to reaching the map edge.
[ ] Add slightly more gems per wreck maybe?
[x] Remove controls from bottom right when docked?
[x] Turn modules off while docked again.
[-] Match hit sound to when damage is actually taken? (Was complicated)
[ ] Write 'ESC: LAUNCH' or 'ARROWS TO FLY' or similar at game start.
[x] Add sound: Asteroid crack.
[x] Change sound: Cargo hatch open and close (too similar to hit sound right now).
[x] Make gold asteroid fields have fewer, larger asteroids in, and fewer items.
[ ] Show money spent or gained in top left.
[x] Color unlock explanation messages.
