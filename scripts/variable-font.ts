import { Buffer } from 'node:buffer';

const weightName = 256;
const regular = { weight: 400, name: 2 };

type Variation = {
  weight: number;
  name: number;
  peak: number;
  range?: readonly [number, number];
};

const extraLight: Variation = {
  weight: 200,
  name: 258,
  peak: -0x4000,
  range: [-0x4000, -0x2000],
};

const light: Variation = {
  weight: 300,
  name: 257,
  peak: -0x2000,
  range: [-0x4000, 0],
};

const medium: Variation = { weight: 500, name: 259, peak: 0x4000 };
const previewVariations = [extraLight, light, medium];

const gameVariations: readonly Variation[] = [
  { weight: light.weight, name: light.name, peak: -0x4000 },
];

type PointDelta = { x: number; y: number };

export type WeightDeltas =
  | readonly [light: readonly PointDelta[]]
  | readonly [
      extraLight: readonly PointDelta[],
      light: readonly PointDelta[],
      medium: readonly PointDelta[],
    ];

/**
 * One 'wght' axis with Regular as the default.
 */
function fontVariations(variations: readonly Variation[]) {
  const headerLength = 16;
  const axisLength = 20;
  const instanceLength = 8;
  const table = Buffer.alloc(
    headerLength + axisLength + variations.length * instanceLength,
  );

  table.writeUInt16BE(1, 0); // Version 1.0.
  table.writeUInt16BE(headerLength, 4); // Axis records offset.
  table.writeUInt16BE(2, 6); // Required reserved value.
  table.writeUInt16BE(1, 8); // Axis count.
  table.writeUInt16BE(axisLength, 10);
  table.writeUInt16BE(variations.length, 12); // Named instance count.
  table.writeUInt16BE(instanceLength, 14);

  const axis = table.subarray(headerLength);

  axis.write('wght', 0, 'ascii');
  axis.writeInt32BE(variations[0].weight * 0x10000, 4);
  axis.writeInt32BE(regular.weight * 0x10000, 8);
  axis.writeInt32BE(
    Math.max(regular.weight, variations.at(-1)!.weight) * 0x10000,
    12,
  );
  axis.writeUInt16BE(weightName, 18);

  const instances = axis.subarray(axisLength);

  variations.forEach(({ weight, name }, index) => {
    const instance = instances.subarray(index * instanceLength);

    instance.writeUInt16BE(name, 0);
    instance.writeInt32BE(weight * 0x10000, 4);
  });

  return table;
}

/**
 * Name the weight masters in the STAT table.
 */
function styleAttributes(variations: readonly Variation[]) {
  const weights = [...variations, regular].sort((a, b) => a.weight - b.weight);
  const headerLength = 20;
  const axisLength = 8;
  const valuesOffset = headerLength + axisLength;
  const offsetsLength = weights.length * 2;
  const valueLength = 12;
  const table = Buffer.alloc(
    valuesOffset + offsetsLength + weights.length * valueLength,
  );

  table.writeUInt16BE(1, 0); // Version 1.2.
  table.writeUInt16BE(2, 2);
  table.writeUInt16BE(axisLength, 4);
  table.writeUInt16BE(1, 6); // Axis count.
  table.writeUInt32BE(headerLength, 8); // Axis records offset.
  table.writeUInt16BE(weights.length, 12); // Axis value count.
  table.writeUInt32BE(valuesOffset, 14);
  table.writeUInt16BE(regular.name, 18); // Fallback when Regular is elided.

  table.write('wght', headerLength, 'ascii');
  table.writeUInt16BE(weightName, headerLength + 4);

  const values = table.subarray(valuesOffset);

  weights.forEach(({ weight, name }, index) => {
    const offset = offsetsLength + index * valueLength;
    const value = values.subarray(offset);

    values.writeUInt16BE(offset, index * 2);
    value.writeUInt16BE(1, 0); // Axis value format 1.
    value.writeUInt16BE(weight === regular.weight ? 2 : 0, 4); // Regular may be elided.
    value.writeUInt16BE(name, 6);
    value.writeInt32BE(weight * 0x10000, 8);
  });

  return table;
}

const needsWord = (delta: number) => delta < -128 || delta > 127;

/**
 * Pack one axis into runs of up to 64 signed bytes or words. Keeping zeros
 * inside the runs lets WOFF2's Brotli compression reuse more delta patterns.
 */
function packDeltas(deltas: number[]) {
  const bytes = Buffer.alloc(deltas.length * 3);
  let offset = 0;

  for (let start = 0; start < deltas.length;) {
    const words = needsWord(deltas[start]);
    let end = start + 1;

    while (
      end < deltas.length &&
      end - start < 64 &&
      needsWord(deltas[end]) === words
    ) {
      end++;
    }

    bytes[offset++] = (words ? 0x40 : 0) | (end - start - 1);

    for (let index = start; index < end; index++) {
      offset = words
        ? bytes.writeInt16BE(deltas[index], offset)
        : bytes.writeInt8(deltas[index], offset);
    }

    start = end;
  }

  return bytes.subarray(0, offset);
}

function glyphVariationData(
  deltas: WeightDeltas,
  variations: readonly Variation[],
) {
  const tuples = deltas.flatMap((points, index) => {
    if (!points.some(({ x, y }) => x || y)) return [];

    // The four phantom points preserve the advance widths and vertical metrics.
    const x = packDeltas([...points.map((point) => point.x), 0, 0, 0, 0]);
    const y = packDeltas([...points.map((point) => point.y), 0, 0, 0, 0]);
    const range = variations[index].range;
    const header = Buffer.alloc(range ? 8 : 4);

    header.writeUInt16BE(x.length + y.length, 0);
    header.writeUInt16BE(index | (range ? 0x4000 : 0), 2); // Shared peak index.

    if (range) {
      // Explicit ranges make each lighter master independent at its peak.
      header.writeInt16BE(range[0], 4);
      header.writeInt16BE(range[1], 6);
    }

    return [{ header, x, y }];
  });

  if (!tuples.length) return Buffer.alloc(0);

  const headerLength =
    4 + tuples.reduce((size, { header }) => size + header.length, 0);
  const dataLength =
    1 + tuples.reduce((size, { x, y }) => size + x.length + y.length, 0);
  const table = Buffer.alloc((headerLength + dataLength + 1) & ~1);

  table.writeUInt16BE(0x8000 | tuples.length, 0); // Shared point numbers.
  table.writeUInt16BE(headerLength, 2);

  let headerOffset = 4;
  // A zero point count means every point is covered by the X and Y deltas.
  let dataOffset = headerLength + 1;

  for (const { header, x, y } of tuples) {
    headerOffset += header.copy(table, headerOffset);
    dataOffset += x.copy(table, dataOffset);
    dataOffset += y.copy(table, dataOffset);
  }

  return table;
}

/**
 * Share the master positions across glyphs.
 */
function glyphVariations(
  deltas: readonly WeightDeltas[],
  variations: readonly Variation[],
) {
  const blocks = deltas.map((glyph) => glyphVariationData(glyph, variations));
  const headerLength = 20;
  const tuplesOffset = headerLength + (blocks.length + 1) * 2;
  const header = Buffer.alloc(tuplesOffset + variations.length * 2);

  header.writeUInt16BE(1, 0); // Version 1.0.
  header.writeUInt16BE(1, 4); // Axis count.
  header.writeUInt16BE(variations.length, 6); // Shared tuple count.
  header.writeUInt32BE(tuplesOffset, 8);
  header.writeUInt16BE(blocks.length, 12);
  header.writeUInt32BE(header.length, 16); // Glyph data array offset.

  variations.forEach(({ peak }, index) =>
    header.writeInt16BE(peak, tuplesOffset + index * 2),
  );

  let offset = 0;

  blocks.forEach((block, index) => {
    // Each block is padded to a two-byte boundary for short offsets.
    offset += block.length;
    header.writeUInt16BE(offset / 2, headerLength + (index + 1) * 2);
  });

  return Buffer.concat([header, ...blocks]);
}

export function weightVariationTables(
  deltas: readonly WeightDeltas[],
  preview = false,
): Record<string, Buffer> {
  const variations = preview ? previewVariations : gameVariations;

  return {
    fvar: fontVariations(variations),
    gvar: glyphVariations(deltas, variations),
    STAT: styleAttributes(variations),
  };
}
