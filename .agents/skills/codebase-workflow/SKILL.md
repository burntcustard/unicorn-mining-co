---
name: codebase-workflow
description: Apply Unicorn Mining Co.'s project-specific rules and checks when changing the codebase.
---

# Codebase workflow

## Build checks

- For functional source or configuration changes, run `npm run build` before
  and after. Run relevant tests and `npm run lint` afterward. Report changes
  in production resource sizes.
- Skip builds for comments and whitespace. Documentation and workflow edits
  need no browser services. For changes limited to existing values in
  `src/specs`, skip builds, tests, and lint unless requested.
- Prefer named options over multiple positional helper arguments. Let
  TypeScript infer types unless an annotation clarifies an exported API.

## Loading and production transforms

- Read [chunk loading](../../../docs/chunk-loading.md) before changing imports,
  chunks, or loading triggers. Document trigger changes there. Use static
  imports for first-frame code and `import()` for a concrete later trigger.
- Expose a typed `default` API for lazy modules as in `sound-loader`. Verify API
  names across separately emitted production chunks and exercise the real
  loader, as in `tests/ui/docking.spec.ts`.
- Review `plugins/property-names.ts` before adding or renaming serialized fields
  or app-owned properties. Add names Terser leaves long, one per line. Exclude
  native APIs. The rewrite protects quoted import paths.
- Check `plugins/protocol-tags.ts` before changing gameplay tags. Keep wire IDs
  stable in `src/specs/protocol.ts`. Run `npm test -- snapshot server-integration`
  for wire changes to check both source and production codecs.
- Verify PurgeCSS keeps classes used by lazy screens and dynamic rows in the
  production stylesheet.

## Content authoring

- Cargo builds the Rust catalog from `src/specs`. Keep shared defaults there.
  Import only types from runtime modules. Spec builders can use pure geometry
  helpers. Inline tuning values in concrete specs even when repeated.
- Read [save compatibility](../../../docs/persistence.md#changes-to-content-and-saves)
  before changing content IDs, hulls, mounts, or procedural generation.
  Append sector names and preserve `sectorNameShuffleCount`. Canonical names
  determine IDs and seeds even when display names are shuffled.
- The GameObject Viewer discovers specs independently of game exports. Check
  catalog inclusion separately. For portal changes, inspect departure and
  arrival sites in the World Viewer.

## Testing

- `npm test` runs Node tests. Pass a name or path after `--`. Use `--skip-build`
  with current artifacts and `TEST_CONCURRENCY=1` for serial runs.
- `npm run test:server-unit` runs Rust library tests. `npm run test:server-integration`
  builds the game and runs server integration and parity tests.
  Set `MOVEMENT_DISABLED=1` for WebSocket-only testing.
- Check that playable constructors consume their specs. Test mechanics and
  visual effect properties with `example-*.ts` specs so balance and art edits
  don't break tests. Keep examples out of production exports.
  `tests/support/example-modules.ts` installs them in existing wire slots.
- Keep [parity inputs](../../../tests/fixtures/README.md) fixed across client
  and server runs. Pass large packet histories to production fixtures as
  runtime JSON with property names from the shared mangling cache.

### Browser tests

- `npm run test:client-unit` runs colocated Vitest tests without a build or server.
  Finish `npm run build` before `npm run test:client-integration` (Playwright).
  See [browser setup](../../../README.md#browser-tests)
  for Chromium and filters. Set `UI_CAPTURE_DIR` for production screenshots.
- Check processes and ports. Reuse this checkout's Rust server (3001) and Vite
  dev server or preview (3000). Start missing services with `npm run dev:server`
  and `npm run dev -- --strictPort`. Keep the normal proxy. Report port conflicts
  instead of overriding ports or URLs.
- Wait for rebuilds and reloads. Explain any necessary restart first and
  restart only the affected service. Stop only temporary services and browser
  automation you started. Leave replacements for user-owned services running.

### Movement telemetry

Toggle with **V**. Hidden panels retain stale text. **Hide UI** persists across
reloads and makes the HUD transparent. Read visible values under
`.telemetry-simulation` for fixed-tick motion or `.telemetry-rendered` for CSS
pixel coordinates. Native motion excludes movement from the carrier. Render
time excludes telemetry refresh and GPU completion.
