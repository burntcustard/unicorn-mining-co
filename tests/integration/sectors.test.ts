import assert from 'node:assert/strict';
import { sectorGeometry } from '../../src/client/simulation/sector-generation';
import {
  generateFields,
  generateRegion,
  generateStations,
} from '../../src/client/simulation/region-generation';
import { regionGeneration } from '../../src/specs/region-generation';
import {
  sectorNames,
  sectorNameShuffleCount,
  sectorGeneration,
  startingSectorId,
} from '../../src/specs/sectors';
import { regionSize } from '../../src/specs/region-manager';
import * as Vec from '../../src/client/utilities/vector';
import { exportSectorMap } from '../../src/tools/world-viewer/export-sector-map';
import {
  projectSectorMap,
  type SectorMap,
} from '../../src/tools/world-viewer/sector-map';

const connected = (ids: string[], links: SectorMap['links']) => {
  const visited = new Set([ids[0]]);

  for (let previous = 0; previous !== visited.size;) {
    previous = visited.size;

    for (const {
      sectors: [a, b],
    } of links) {
      if (!ids.includes(a) || !ids.includes(b)) continue;

      if (visited.has(a)) visited.add(b);

      if (visited.has(b)) visited.add(a);
    }
  }

  assert.equal(visited.size, ids.length, 'all selected sectors are reachable');
};

{
  const worldSeed = 25;

  const world = projectSectorMap({
    worldSeed,
    map: await exportSectorMap({ worldSeed }),
  });

  const allLinks = [...world.links, ...world.wormholeLinks];

  connected(
    world.sectors.map(({ id }) => id),
    allLinks,
  );
  connected(world.enabled, allLinks);
  const gateSectors = new Set([
    world.enabled[0],
    ...world.links.flatMap(({ sectors }) => sectors),
  ]);

  connected([...gateSectors], world.links);
  const enabled = new Set(world.enabled);
  const enabledGates = world.links.filter(({ sectors }) =>
    sectors.every((id) => enabled.has(id)),
  );

  connected(
    [
      ...new Set([
        world.enabled[0],
        ...enabledGates.flatMap(({ sectors }) => sectors),
      ]),
    ],
    enabledGates,
  );
  assert(
    world.wormholeLinks.length > 36,
    'Seed 25 has the denser wormhole network',
  );
  assert(
    world.wormholeLinks.some(
      ({ sectors }) =>
        sectors.every((id) => world.enabled.includes(id)) &&
        sectors.some(
          (id) =>
            world.sectors.find((sector) => sector.id === id)?.gateSites
              .length === 1,
        ),
    ),
    'an enabled jump-gate dead end has a wormhole shortcut',
  );
  assert(
    world.sectors.some(({ id }) => !gateSectors.has(id)),
    'wormhole-only sectors can exist',
  );

  const counts = new Map<string, number>();

  for (const sector of world.sectors) {
    const extent = sector.radiusX + 1;

    const stations = generateStations({
      worldSeed,
      sector,
      from: Vec.create(-extent, -extent),
      to: Vec.create(extent, extent),
    });

    for (const { definitionId, position } of stations) {
      counts.set(definitionId, (counts.get(definitionId) ?? 0) + 1);

      if (definitionId !== 'rock-haven') continue;

      const margin = regionGeneration.fieldSearchMargin;
      const reach = Vec.create(margin, margin);

      const fields = generateFields({
        worldSeed,
        sector,
        from: Vec.subtract(position, reach),
        to: Vec.add(position, reach),
      });

      assert(
        fields.some(
          (field) =>
            Vec.distance(position, field.position) +
              regionGeneration.rockHavenRadius <=
            field.radius,
        ),
        'Rock Haven fits inside an accepted field',
      );
    }
  }

  const havens = counts.get('rock-haven') ?? 0;

  assert(
    havens >= world.sectors.length / 5 && havens <= world.sectors.length / 2,
  );
  const slot = ([...counts.values()].reduce((a, b) => a + b, 0) - havens) / 8;

  for (const id of [
    'corral-5',
    'corral-6',
    'meridian-6',
    'meridian-8',
    'meridian-10',
    'meridian-12',
  ]) {
    const count = counts.get(id) ?? 0;
    const expected = id.startsWith('corral') ? 2 * slot : slot;

    assert(Math.abs(count - expected) < expected * 0.3, id);
  }

  for (const { gateSites, wormholeSites } of world.sectors) {
    for (const { position, arrival } of [...gateSites, ...wormholeSites]) {
      assert(
        [position.x, position.y, arrival.x, arrival.y].every(Number.isFinite),
        'every reserved portal has finite coordinates',
      );
    }
  }

  const positions = new Map(
    world.sectors.map(({ id, mapPosition }) => [id, mapPosition]),
  );
  const minimumAngleCosine = Math.cos((20 * Math.PI) / 180);

  const branch = ['memnon', 'imbrius', 'laocoon', 'lykaon'].map((id) =>
    positions.get(id)!,
  );
  const [first, middle, last] = branch
    .slice(1)
    .map((point, index) => Vec.subtract(point, branch[index]));

  assert(
    [first, last].some(
      (segment) =>
        Vec.dot(segment, middle) / (Vec.length(segment) * Vec.length(middle)) <
        Math.cos((14 * Math.PI) / 180),
    ),
    'the northwestern branch has a visible turn',
  );

  for (const [index, { id, mapPosition }] of world.sectors.entries()) {
    for (const other of world.sectors.slice(index + 1)) {
      assert(Vec.distance(mapPosition, other.mapPosition) >= 96);
    }

    const rays = allLinks.flatMap(({ sectors: [a, b] }) => {
      const other = a === id ? b : b === id ? a : undefined;

      return other ? [Vec.subtract(positions.get(other)!, mapPosition)] : [];
    });

    for (const [rayIndex, a] of rays.entries()) {
      for (const b of rays.slice(rayIndex + 1)) {
        const cosine =
          (a.x * b.x + a.y * b.y) / (Vec.length(a) * Vec.length(b));

        assert(
          cosine <= minimumAngleCosine,
          `${id} has junction lines under 20 degrees apart`,
        );
      }
    }
  }

  const sites = new Set<string>();

  for (const [links, kind] of [
    [world.links, 'gateSites'],
    [world.wormholeLinks, 'wormholeSites'],
  ] as const) {
    for (const link of links) {
      assert.notEqual(link.sectors[0], link.sectors[1]);

      link.sectors.forEach((id, index) => {
        const site = world.sectors.find((sector) => sector.id === id)![kind][
          link.sites[index]
        ];

        assert(site, 'each endpoint has a generated location');
        assert(
          !sites.has(site.id),
          'a site serves exactly one bidirectional connection',
        );
        sites.add(site.id);
      });
    }
  }

  const sector = world.sectors.find(({ id }) => id === startingSectorId)!;
  const displayNames = world.sectors.map(({ name }) => name);
  const originalPool = sectorNames.slice(0, sectorNameShuffleCount);
  const shuffledPool = displayNames.slice(0, sectorNameShuffleCount);
  const catalogIndex = originalPool.findIndex(
    (name) => name === shuffledPool[0],
  );

  assert.equal(sector.name, 'Axius');
  assert.deepEqual([...displayNames].sort(), [...sectorNames].sort());
  assert(
    shuffledPool.some(
      (name, index) =>
        name !== originalPool[(catalogIndex + index) % originalPool.length],
    ),
    'the shuffle breaks the original alphabetical order',
  );
  assert(shuffledPool.every((name, index) => name !== originalPool[index]));
  assert.equal(
    (await exportSectorMap({ worldSeed: 26 })).sectors.find(
      ({ id }) => id === startingSectorId,
    )?.name,
    'Mydon',
  );

  const station = generateStations({
    worldSeed,
    sector,
    from: Vec.create(-sector.radiusX, -sector.radiusX),
    to: Vec.create(sector.radiusX, sector.radiusX),
  })[0];

  assert(station, 'sample an ordinary station for the region-copy checks');

  const stationCell = Vec.create(
    Math.floor(station.position.x / regionSize),
    Math.floor(station.position.y / regionSize),
  );

  const stationRegion = generateRegion({
    worldSeed,
    sector,
    region: stationCell,
  });

  stationRegion.stations[0].position.x = 999;
  assert.equal(
    generateRegion({ worldSeed, sector, region: stationCell }).stations[0]
      .position.x,
    station.position.x,
  );

  for (const site of [...sector.gateSites, ...sector.wormholeSites]) {
    const at = Vec.create(
      Math.floor(site.position.x / regionSize),
      Math.floor(site.position.y / regionSize),
    );

    for (let x = at.x - 1; x <= at.x + 1; x++) {
      for (let y = at.y - 1; y <= at.y + 1; y++) {
        const description = generateRegion({
          worldSeed,
          sector,
          region: Vec.create(x, y),
        });

        for (const object of [
          ...description.asteroids,
          ...description.stations,
          ...description.wrecks,
        ]) {
          assert(
            Vec.distance(object.position, site.position) >=
              sectorGeneration.gateArrivalDistance +
                sectorGeneration.gateClearance +
                object.radius,
          );
        }
      }
    }
  }
}

const worldSeed = 25;

const withoutGates = sectorGeometry({ worldSeed, name: 'Patroclus' });

assert.deepEqual(
  generateStations({
    worldSeed,
    sector: withoutGates,
    from: Vec.create(-withoutGates.radiusX, -withoutGates.radiusY),
    to: Vec.create(withoutGates.radiusX, withoutGates.radiusY),
  }),
  [],
  'sectors without jump gates do not generate stations',
);
