import { Buffer } from 'node:buffer';
import { compactTrueType } from './compact-font.ts';
import { ligatureTable } from './font-ligatures.ts';
import { weightVariationTables, type WeightDeltas } from './variable-font.ts';
import { createHash, randomUUID } from 'node:crypto';
import {
  mkdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import ClipperLib from 'clipper-lib';
import { Font, woff2, type TTF } from 'fonteditor-core';
import { glyphPaths } from '../font/glyph-paths.ts';

// Eight font units per path unit: 16px em, 13px baseline.
// Letters and digits advance 13px; decimal and grouping separators use 6px.
// A 1/8-unit grid keeps the approved appearance while reducing coordinate bytes.
const precision = 8;

// Object iteration puts digit keys first; retain Unicode order in the font.
const paths = Object.entries(glyphPaths)
  .filter(([character, path]) => Array.from(character).length === 1 && !!path)
  .sort(([a], [b]) => a.codePointAt(0)! - b.codePointAt(0)!);

const ligaturePaths = Object.entries(glyphPaths).filter(
  ([sequence, path]) => Array.from(sequence).length > 1 && !!path,
);

export function glyphContours(
  path: string,
  {
    filled = false,
    miter = false,
    strokeWidth = miter ? 1 : 2,
    merge = true,
  }: {
    filled?: boolean;
    miter?: boolean;
    strokeWidth?: number;
    merge?: boolean;
  } = {},
): TTF.Contour[] {
  const polygons: ClipperLib.Paths = [];
  const halfStroke = strokeWidth / 2;

  const polygon = (points: number[][]) => {
    const contour = points.map(([x, y]) => ({
      X: Math.round(x * precision),
      Y: Math.round((13 - y) * precision),
    }));

    if (!ClipperLib.Clipper.Orientation(contour)) contour.reverse();
    polygons.push(contour);
  };

  // The initial M is implicit; paths only contain coordinates, M and Z.
  // Fail on new commands rather than silently producing the wrong glyph.
  if (!/^[\d .-]+Z?(M[\d .-]+Z?)*$/.test(path)) {
    throw new Error(`Invalid glyph: ${path}`);
  }

  for (const subpath of path.split('M')) {
    const closed = subpath.endsWith('Z');
    const numbers = subpath.replace('Z', '').trim().split(/\s+/).map(Number);

    if (numbers.length % 2) throw new Error(`Unpaired coordinate: ${path}`);

    const points = Array.from({ length: numbers.length / 2 }, (_, i) =>
      numbers.slice(i * 2, i * 2 + 2),
    );

    if (!closed && points.length === 1) {
      const [x, y] = points[0];

      polygon([
        [x - halfStroke, y - halfStroke],
        [x + halfStroke, y - halfStroke],
        [x + halfStroke, y + halfStroke],
        [x - halfStroke, y + halfStroke],
      ]);
      continue;
    }

    if (closed && filled) polygon(points);

    if (closed && miter) {
      // A one-unit outline leaves room for sharp star tips and a visible hole.
      const outline = new ClipperLib.ClipperOffset(4);
      const contours: ClipperLib.Paths = [];

      outline.AddPath(
        points.map(([x, y]) => ({
          X: Math.round(x * precision),
          Y: Math.round((13 - y) * precision),
        })),
        ClipperLib.JoinType.jtMiter,
        ClipperLib.EndType.etClosedLine,
      );

      outline.Execute(contours, halfStroke * precision);
      polygons.push(...contours);
      continue;
    }

    const count = points.length - (closed ? 0 : 1);

    const normals = Array.from({ length: count }, (_, i) => {
      const [x, y] = points[i];
      const [nextX, nextY] = points[(i + 1) % points.length];
      const length = Math.hypot(nextX - x, nextY - y);

      if (!length) throw new Error(`Zero-length segment: ${path}`);
      return [
        ((y - nextY) / length) * halfStroke,
        ((nextX - x) / length) * halfStroke,
      ];
    });

    normals.forEach(([nx, ny], i) => {
      const [x, y] = points[i];
      const [nextX, nextY] = points[(i + 1) % points.length];

      polygon([
        [x + nx, y + ny],
        [nextX + nx, nextY + ny],
        [nextX - nx, nextY - ny],
        [x - nx, y - ny],
      ]);

      if (i || closed) {
        const [px, py] = normals[(i + normals.length - 1) % normals.length];

        if (Math.abs(px * ny - py * nx) < Number.EPSILON) return;

        // Triangles bridge the outside of each join, exactly as a bevel does.
        for (const side of [-1, 1]) {
          polygon([
            [x, y],
            [x + px * side, y + py * side],
            [x + nx * side, y + ny * side],
          ]);
        }
      }
    });
  }

  if (!merge) {
    return polygons.map((contour) =>
      contour.reverse().map(({ X, Y }) => ({ x: X, y: Y, onCurve: true })),
    );
  }

  // Keep touching contours intact; SimplifyPolygons splits them apart.
  const clipper = new ClipperLib.Clipper();
  const contours: ClipperLib.Paths = [];

  clipper.AddPaths(polygons, ClipperLib.PolyType.ptSubject, true);
  clipper.Execute(
    ClipperLib.ClipType.ctUnion,
    contours,
    ClipperLib.PolyFillType.pftNonZero,
    ClipperLib.PolyFillType.pftNonZero,
  );

  // TrueType uses clockwise outer contours and counterclockwise holes.
  return ClipperLib.Clipper.CleanPolygons(contours, 0).map((contour) => {
    contour.reverse();
    // Start at the leftmost, then lowest point. Consistent contour starts
    // compress better in WOFF2's coordinate streams without changing geometry.
    const start = contour.reduce(
      (best, point, i) =>
        point.X < contour[best].X ||
        (point.X === contour[best].X && point.Y < contour[best].Y)
          ? i
          : best,
      0,
    );

    return [...contour.slice(start), ...contour.slice(0, start)].map(
      ({ X, Y }) => ({ x: X, y: Y, onCurve: true }),
    );
  });
}

/**
 * Pair merged outlines if the same vertices survive clipping at both weights.
 * Contours can change order and starting point without changing their shape.
 */
function matchContours(regular: TTF.Contour[], variant: TTF.Contour[]) {
  if (regular.length !== variant.length) return;
  const remaining = [...variant];
  const matched: TTF.Contour[] = [];

  for (const contour of regular) {
    let bestDistance = Infinity;
    let bestIndex = -1;
    let bestStart = 0;

    for (const [index, candidate] of remaining.entries()) {
      if (candidate.length !== contour.length) continue;

      for (const start of candidate.keys()) {
        let distance = 0;

        for (const [i, point] of contour.entries()) {
          const other = candidate[(i + start) % candidate.length];
          const squared = (point.x - other.x) ** 2 + (point.y - other.y) ** 2;

          if (squared > (2 * precision) ** 2) {
            distance = Infinity;
            break;
          }

          distance += squared;
        }

        if (distance >= bestDistance) continue;
        bestDistance = distance;
        bestIndex = index;
        bestStart = start;
      }
    }

    if (bestIndex < 0) return;
    const [candidate] = remaining.splice(bestIndex, 1);

    matched.push([
      ...candidate.slice(bestStart),
      ...candidate.slice(0, bestStart),
    ]);
  }

  return matched;
}

export async function generateFont({ preview = false } = {}) {
  const font = Font.create();
  const data = font.get();
  const overlappingGlyphs: number[] = [];

  const deltas: WeightDeltas[] = [];

  data.glyf = [
    ['', ''],
    [' ', ''],
    ['\u2009', ''],
    ...paths,
    ...ligaturePaths,
  ].map(([character, path], glyphIndex) => {
    const filled = character === '★';
    const miter = filled || character === '☆';
    const regularWidth = miter ? 1 : 2;
    // Light strokes at 1.5rem match regular strokes at 1rem.
    const variantWidths = [
      regularWidth / 2,
      regularWidth / 1.5,
      regularWidth * 1.125,
    ];
    const outline = (strokeWidth: number, merge = true) =>
      path ? glyphContours(path, { filled, miter, strokeWidth, merge }) : [];

    let contours = outline(regularWidth);
    let variants = variantWidths.map((width) =>
      matchContours(contours, outline(width)),
    );

    if (variants.some((variant) => variant === undefined)) {
      // Where strokes merge or split, keep the contributing polygons so each
      // point has a counterpart throughout the weight range.
      contours = outline(regularWidth, false);
      variants = variantWidths.map((width) => outline(width, false));
      overlappingGlyphs.push(glyphIndex);
    }

    const points = contours.flat();

    const deltasFor = (variant: TTF.Contour[] | undefined) => {
      if (
        variant?.length !== contours.length ||
        variant.some(
          (contour, index) => contour.length !== contours[index].length,
        )
      ) {
        throw new Error(`Incompatible weight outlines for ${character}`);
      }

      return variant.flat().map(({ x, y }, index) => ({
        x: x - points[index].x,
        y: y - points[index].y,
      }));
    };

    const light = deltasFor(variants[1]);

    deltas.push(
      preview
        ? [deltasFor(variants[0]), light, deltasFor(variants[2])]
        : [light],
    );

    const punctuation = character === '.' || character === ',';
    const xOffset = punctuation ? 2 * precision : 0;
    const xs = points.map(({ x }) => x);
    const ys = points.map(({ y }) => y);
    const xMin = points.length ? Math.min(...xs) - xOffset : 0;
    const ligature = Array.from(character).length > 1;
    const unicode = character && !ligature ? [character.codePointAt(0)!] : [];

    if (character === ' ') unicode.push(0xa0); // Non-breaking space.

    return {
      name: character || '.notdef',
      unicode,
      // Variable TrueType requires the stored xMin to equal the left bearing.
      contours: contours.map((contour) =>
        contour.map((point) => ({ ...point, x: point.x - xOffset })),
      ),
      xMin,
      yMin: points.length ? Math.min(...ys) : 0,
      xMax: points.length ? Math.max(...xs) - xOffset : 0,
      yMax: points.length ? Math.max(...ys) : 0,
      advanceWidth:
        (ligature ? 26 : character === '\u2009' ? 6.5 : punctuation ? 6 : 13) *
        precision,
      leftSideBearing: xMin,
    };
  });

  const ligatures = ligaturePaths.map(([sequence], index) => ({
    glyph: data.glyf.length - ligaturePaths.length + index,
    components: Array.from(sequence, (character) => {
      const glyph = data.glyf.findIndex((entry) => entry.name === character);

      if (glyph < 0) {
        throw new Error(`Missing ligature character: ${character}`);
      }

      return glyph;
    }),
  }));

  Object.assign(data.head, {
    unitsPerEm: 16 * precision,
    flags: 3, // Baseline at y=0 and left side bearings equal xMin.
  });

  Object.assign(data.hhea, {
    ascent: 14 * precision,
    descent: -2 * precision,
    lineGap: 0,
  });

  // Unhinted TrueType fonts still require one zone; the writer defaults to zero.
  data.maxp.maxZones = 1;

  // The writer encodes omitted numeric fields as zero. Avoid its sample-font
  // defaults for subscripts, superscripts, vendor names and optional metadata.
  Object.assign(data, {
    'OS/2': {
      usWeightClass: 400,
      usWidthClass: 5,
      fsSelection: 64,
      bFamilyType: 2,
      bWeight: 5,
      bProportion: 0,
      ulUnicodeRange1: 1,
      achVendID: '    ',
      sTypoAscender: data.hhea.ascent,
      sTypoDescender: data.hhea.descent,
      usWinAscent: 14 * precision,
      usWinDescent: 4 * precision,
    },
    post: { format: 3, isFixedPitch: 0 },
  });

  await woff2.init();

  return Buffer.from(
    woff2.encode(
      compactTrueType({
        buffer: font.write({ type: 'ttf', toBuffer: true }),
        family: 'Gemetric',
        names: {
          256: 'Weight',
          257: 'Light',
          ...(preview ? { 258: 'Extra Light', 259: 'Medium' } : {}),
        },
        overlappingGlyphs,
        additionalTables: {
          GSUB: ligatureTable(ligatures),
          ...weightVariationTables(deltas, preview),
        },
      }),
    ),
  );
}

export async function writeFont({ cache = false } = {}) {
  const output = new URL('../font/gemetric.woff2', import.meta.url);
  const cacheDirectory = new URL('../.tmp/', import.meta.url);
  const cacheFile = new URL('gemetric-font.sha256', cacheDirectory);
  const inputs = cache
    ? createHash('sha256').update(process.version)
    : undefined;

  if (inputs) {
    for (const file of [
      'scripts/generate-font.ts',
      'scripts/compact-font.ts',
      'scripts/font-ligatures.ts',
      'scripts/variable-font.ts',
      'font/glyph-paths.ts',
      'package-lock.json',
    ]) {
      inputs
        .update(file)
        .update(readFileSync(new URL(`../${file}`, import.meta.url)));
    }

    try {
      const buffer = readFileSync(output);

      if (
        readFileSync(cacheFile, 'utf8') ===
        inputs.copy().update(buffer).digest('hex')
      ) {
        return buffer;
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    }
  }

  const buffer = await generateFont();
  const temporary = new URL(`./.gemetric-${randomUUID()}.tmp`, output);

  try {
    writeFileSync(temporary, buffer);
    renameSync(temporary, output);
  } finally {
    rmSync(temporary, { force: true });
  }

  if (inputs) {
    mkdirSync(cacheDirectory, { recursive: true });
    writeFileSync(cacheFile, inputs.update(buffer).digest('hex'));
  }

  return buffer;
}

if (import.meta.main) {
  const preview = process.argv.includes('--preview');
  const buffer = preview ? await generateFont({ preview }) : await writeFont();

  console.log(
    preview || process.argv.includes('--json')
      ? JSON.stringify({
          characters: paths.map(([character]) => character),
          bytes: buffer.length,
          ...(preview ? { font: buffer.toString('base64') } : {}),
        })
      : `Gemetric WOFF2: ${buffer.length} bytes (${(buffer.length / 1024).toFixed(2)} KiB)`,
  );
}
