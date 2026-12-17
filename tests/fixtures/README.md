# Regression fixtures

`node --import=@oxc-node/core/register --localstorage-file=:memory: tests/parity/generate-fixtures.ts`
regenerates six JSON fixtures from the client implementations. Each module in
`tests/parity/scenarios` exports its computed results; the runner handles file
writing in one process. Rust tests compare those results with the server.

| Scenario        | Comparison                                                                |
| --------------- | ------------------------------------------------------------------------- |
| `asteroids`     | Seeded geometry, contacts, fracture resources, and debris/drop motion     |
| `broad-phase`   | Proxy lifecycle, pair/query ordering, and nested queries                  |
| `controls`      | Exact binary client controls and server welcome/respawn bytes             |
| `movement`      | Update tiers, local movement, and timed input edges                       |
| `physics-world` | Solver motion, contact manifolds, and fixture/body removal                |
| `rotation`      | Exact wrapped-polynomial results, from subnormal to maximum finite angles |

The parity cases use fixed inputs to exercise the client and server implementations.
Item construction and HTTP handling have direct tests.

`npm test -- projectile-prediction` runs one production-transformed replay
against three Rust scenarios: a delayed plasma impact, an autogun fracture
with fragment ID reuse, and a reload partway through mining.

Rotation calculations wrap their local input modulo float64 `2*pi` before using
the matching client/server polynomials. The fixture covers both signs, turn and
quadrant boundaries, and large exponents. Direct polynomial tests check accuracy
against native trig at the wrapped angle, unit length, signed zero and nonfinite
inputs. Huge angles intentionally use the float64 remainder as their direction.

`rendering.json` captures representative replicated ship, station, mixed cargo,
and drilling stages. The rendering test hydrates it with the production transforms and checks
rendering, reconciliation, and object identity.

`dom-ui.ts` sets up a local station for Vitest. The
[production docking check](../ui/docking.spec.ts) replays packets from the
Rust trade fixture through the built client.

`snapshots.json` contains fixed wire packets for byte-for-byte Rust comparisons.
The release server integration test runs the production client decoder against
real load and delta packets.
