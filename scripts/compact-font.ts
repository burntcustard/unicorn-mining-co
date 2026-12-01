import { Buffer } from 'node:buffer';

/**
 * Windows Unicode names with shared strings for repeated labels.
 */
function nameTable(family: string, names: Record<number, string>) {
  const entries = Object.entries({
    1: family,
    2: 'Regular',
    4: family,
    6: family,
    ...names,
  });

  const strings = new Map<string, { bytes: Buffer; offset: number }>();

  const header = Buffer.alloc(6 + entries.length * 12);
  let stringOffset = 0;

  header.writeUInt16BE(entries.length, 2);
  header.writeUInt16BE(header.length, 4);

  entries.forEach(([id, text], index) => {
    const offset = 6 + index * 12;
    let string = strings.get(text);

    if (!string) {
      const bytes = Buffer.from(text, 'utf16le').swap16();

      string = { bytes, offset: stringOffset };
      strings.set(text, string);
      stringOffset += bytes.length;
    }

    header.writeUInt16BE(3, offset); // Windows
    header.writeUInt16BE(1, offset + 2); // Unicode BMP
    header.writeUInt16BE(0x409, offset + 4); // English
    header.writeUInt16BE(Number(id), offset + 6);
    header.writeUInt16BE(string.bytes.length, offset + 8);
    header.writeUInt16BE(string.offset, offset + 10);
  });

  return Buffer.concat([
    header,
    ...Array.from(strings.values(), ({ bytes }) => bytes),
  ]);
}

/**
 * Keep the writer's Windows Unicode mappings (BMP and, when present, full
 * Unicode). Its Macintosh map and duplicate platform-0 map are unnecessary.
 */
function characterMap(bytes: Buffer) {
  const records = [];

  for (let i = 0; i < bytes.readUInt16BE(2); i++) {
    const header = bytes.subarray(4 + i * 8, 12 + i * 8);

    if (header.readUInt16BE() !== 3) continue;
    const start = header.readUInt32BE(4);
    const length =
      bytes.readUInt16BE(start) === 12
        ? bytes.readUInt32BE(start + 4)
        : bytes.readUInt16BE(start + 2);

    records.push({ header, table: bytes.subarray(start, start + length) });
  }

  const header = Buffer.alloc(4 + records.length * 8);
  let offset = header.length;

  header.writeUInt16BE(records.length, 2);

  records.forEach((record, i) => {
    record.header.copy(header, 4 + i * 8);
    header.writeUInt32BE(offset, 8 + i * 8);
    offset += record.table.length;
  });

  return Buffer.concat([header, ...records.map(({ table }) => table)]);
}

/**
 * Compact fonteditor-core's output, then rebuild its directory and checksums.
 * This handles our generated, unhinted TrueType fonts, not arbitrary fonts.
 */
export function compactTrueType({
  buffer,
  family,
  names,
  overlappingGlyphs,
  additionalTables,
}: {
  buffer: Buffer;
  family: string;
  names: Record<number, string>;
  overlappingGlyphs: readonly number[];
  additionalTables: Record<string, Buffer>;
}) {
  const tables = Array.from({ length: buffer.readUInt16BE(4) }, (_, i) => {
    const record = 12 + i * 16;
    const tag = buffer.toString('ascii', record, record + 4);
    const start = buffer.readUInt32BE(record + 8);
    let bytes: Buffer = Buffer.from(
      buffer.subarray(start, start + buffer.readUInt32BE(record + 12)),
    );

    if (tag === 'name') bytes = nameTable(family, names);

    if (tag === 'cmap') bytes = characterMap(bytes);

    if (tag === 'OS/2') {
      bytes = bytes.subarray(0, 78); // Version 0 has all the metrics we use.
      bytes.writeUInt16BE(0);
      bytes.writeUInt32BE(0, 46); // Undo the writer's private-use range flag.
    }

    if (tag === 'head') {
      bytes.fill(0, 8, 12); // Reset checksum before recalculating.
      bytes.fill(0, 20, 36); // Omit timestamps.
    }

    if (tag === 'post') bytes.fill(0, 16); // Unused printer memory estimates.
    return { tag, bytes, paddedLength: (bytes.length + 3) & ~3 };
  });

  // TrueType stores OVERLAP_SIMPLE on the first point flag of each glyph.
  const glyf = tables.find(({ tag }) => tag === 'glyf')!.bytes;
  const loca = tables.find(({ tag }) => tag === 'loca')!.bytes;
  const longLoca =
    tables.find(({ tag }) => tag === 'head')!.bytes.readInt16BE(50) === 1;

  for (const index of overlappingGlyphs) {
    const offset = longLoca
      ? loca.readUInt32BE(4 * index)
      : 2 * loca.readUInt16BE(2 * index);
    const instructions = offset + 10 + 2 * glyf.readUInt16BE(offset);
    const firstFlag = instructions + 2 + glyf.readUInt16BE(instructions);

    glyf[firstFlag] |= 0x40;
  }

  for (const [tag, bytes] of Object.entries(additionalTables)) {
    tables.push({
      tag,
      bytes,
      paddedLength: (bytes.length + 3) & ~3,
    });
  }

  tables.sort((a, b) => (a.tag < b.tag ? -1 : a.tag > b.tag ? 1 : 0));

  let offset = 12 + tables.length * 16;
  const result = Buffer.alloc(
    offset + tables.reduce((sum, table) => sum + table.paddedLength, 0),
  );
  let headOffset = 0;

  const checksum = (bytes: Buffer) => {
    let sum = 0;

    for (let i = 0; i < bytes.length; i += 4) sum += bytes.readUInt32BE(i);
    return sum >>> 0;
  };

  buffer.copy(result, 0, 0, 12);
  const entrySelector = Math.floor(Math.log2(tables.length));
  const searchRange = 16 * 2 ** entrySelector;

  result.writeUInt16BE(tables.length, 4);
  result.writeUInt16BE(searchRange, 6);
  result.writeUInt16BE(entrySelector, 8);
  result.writeUInt16BE(tables.length * 16 - searchRange, 10);

  tables.forEach(({ tag, bytes, paddedLength }, i) => {
    const record = 12 + i * 16;

    bytes.copy(result, offset);
    result.write(tag, record, 4, 'ascii');
    result.writeUInt32BE(
      checksum(result.subarray(offset, offset + paddedLength)),
      record + 4,
    );
    result.writeUInt32BE(offset, record + 8);
    result.writeUInt32BE(bytes.length, record + 12);

    if (tag === 'head') headOffset = offset;
    offset += paddedLength;
  });

  result.writeUInt32BE((0xb1b0afba - checksum(result)) >>> 0, headOffset + 8);
  return result;
}
