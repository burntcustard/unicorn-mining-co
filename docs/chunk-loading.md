# JavaScript chunk loading

The production build targets at most 14,000 gzip-level-1 bytes per JavaScript
chunk and warns when a chunk exceeds that budget. See
[`plugins/build-plugins.ts`](../plugins/build-plugins.ts) for the size check and
chunk transforms.

## Loading triggers

| Resource                          | Trigger                                                                                                                                                                                                                         |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Inline background renderer        | HTML parsing. Built separately from `src/client/background/background-boot.ts`.                                                                                                                                                 |
| `index` and shared CSS            | HTML parsing. Mounts the main menu without gameplay or ship rendering.                                                                                                                                                          |
| `menu-screens`                    | First navigation to Settings, Saves, or Credits, or Play when the authenticated account needs a profile name.                                                                                                                   |
| `ship-preview`                    | After the main menu's first paint. Play cancels a pending preview.                                                                                                                                                              |
| `gameplay`                        | After the ship preview paints, or immediately on Play. Authenticates the connection; Play enters the world and starts the game loop.                                                                                            |
| `sound`                           | Loads after the first main menu paint, on an earlier menu press or arrow-key move, or during gameplay preparation. Loading begins idle buffer preparation. A menu press, a successful arrow-key move, or Play can enable audio. |
| `docked`, its CSS, and SVG assets | Gameplay preparation loads the assets. The screen opens when the connected player's predicted ship is docked and no other HTML screen is open. It stays open through the station's launch queue until departure is confirmed.   |
| Sector Map and its CSS            | Gameplay preparation loads the screen module. The Sector Map binding opens the canvas with the latest prepared layout.                                                                                                          |
| Sector Map layout worker          | Starts when the first map data arrives after the first playable snapshot. It fits the labels in the background and prepares updates when the map changes.                                                                       |

Shared dependency chunks, including the ship and autogun-audio updater,
`shield`, and `keybindings`, load with their importers. They have no independent
loading trigger. The preview uses the lightweight autogun updater, while sound
synthesis remains in the separately loaded `sound` chunk. Keep the runtime
object hierarchy together to avoid class-initialization cycles.

Preparation follows the preview's first paint, including a default or cached
preview while saved identity verification is pending. Native module caching lets
Play reuse background loading. Gameplay prepares docking, the Sector Map,
audio, and the font in parallel with authentication. Only Play sends the
world-entry request. Prepared connections receive no world snapshots, activate
no nearby physics, and accumulate no playtime. Returning ships remain hidden
until Play too.
Loading gameplay does not start the game loop or change Play to Resume.
The font remains preloaded by HTML.

Each production build marks its HTML and `version.json` with the same ID.
The client checks the uncached ID in parallel with each game socket connection,
including reconnects, and on Vite preload errors. A different ID triggers a
page reload before the client sends a greeting. The tab remembers the target
ID to prevent a reload loop if it receives stale HTML.

Sound preparation works through navigation, loop, and combat buffers before
opening the audio context. Small idle slices share one queue, and a cue needed
for playback takes priority over background preparation.

## Changing a boundary

- Statically import first-frame code; use `import()` for a concrete later trigger.
- Keep lazy APIs as typed `default` objects, following
  [`sound-loader.ts`](../src/client/audio/sound-loader.ts).
- Update the trigger table when a loading boundary changes. Ordinary feature,
  styling, protocol, or spec changes do not belong in this document.
- Verify the production importer and imported chunk together. The build reserves
  exported names and uses one property-mangling cache across modules; API names
  and shared state must agree across separately emitted chunks.

`npm run test property-mangling` checks shared property names across chunks.
The browser tests verify menu loading triggers and exercise the real docking
loader with separately emitted production-transformed chunks. Bundling both
sides into one test file cannot validate that boundary. See the
[browser test instructions](../.agents/skills/codebase-workflow/references/testing.md#browser-tests) for setup and commands.
