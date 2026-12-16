import * as Vec from '../utilities/vector';
import { simulationStep } from '../../specs/simulation';
import { packPlayerInput, unpackPlayerInput } from './input';
import type { ClientMessage, MissionOffer, ServerMessage } from './network';
import {
  controlMessageIds,
  dockActionIds,
  missionKinds,
} from '../../specs/protocol';
import { decodeBinarySnapshot } from './binary-snapshot';
import { type ShipId } from '../../specs/ships';

const missionDescriptionLimit = 2048;

type ServerControl = Extract<
  ServerMessage,
  {
    type:
      | 'leave'
      | 'welcome'
      | 'respawn'
      | 'progress'
      | 'profile'
      | 'sounds'
      | 'chat'
      | 'hangar'
      | 'missions'
      | 'sectorMap'
      | 'galacticMap';
  }
>;

const {
  hello,
  input,
  dock,
  respawn,
  snapshotAck,
  welcome,
  progress,
  activity,
  prepare,
  play,
  leave,
  profile,
  sounds,
  gateAccess,
  chat,
  hangar,
  missions,
  sectorMap,
  galacticMap,
} = controlMessageIds;
const uuidPattern =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const hex = '0123456789abcdef';
const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

export const isPlayerId = (value: string | null): value is string =>
  value !== null && uuidPattern.test(value);

class ControlWriter {
  private bytes: number[];
  private numberBuffer = new ArrayBuffer(8);
  private numberBytes = new Uint8Array(this.numberBuffer);
  private numberView = new DataView(this.numberBuffer);

  byte(value: number) {
    this.bytes.push(value);
  }

  constructor(type: number) {
    this.bytes = [0x55, 0x43, 1, type];
  }

  finish(): Uint8Array<ArrayBuffer> {
    return Uint8Array.from(this.bytes);
  }

  number(value: number) {
    if (!Number.isFinite(value)) {
      throw new RangeError('Invalid binary control number');
    }

    this.numberView.setFloat64(0, value || 0, true);
    this.bytes.push(...this.numberBytes);
  }

  signed(value: number) {
    if (!Number.isSafeInteger(value)) {
      throw new RangeError('Invalid binary control integer');
    }

    let encoded = value < 0 ? -BigInt(value) * 2n - 1n : BigInt(value) * 2n;

    do {
      const digit = Number(encoded % 128n);

      encoded /= 128n;
      this.byte(digit | (encoded ? 128 : 0));
    } while (encoded);
  }

  unsigned(value: number) {
    if (!Number.isSafeInteger(value) || value < 0) {
      throw new RangeError('Invalid binary control integer');
    }

    do {
      const digit = value % 128;

      value = Math.floor(value / 128);
      this.byte(digit | (value ? 128 : 0));
    } while (value);
  }

  uuid(value: string) {
    if (!isPlayerId(value)) {
      throw new RangeError('Invalid binary control player ID');
    }

    const digits = value.replaceAll('-', '');

    for (let index = 0; index < 32; index += 2) {
      this.byte(Number.parseInt(digits.slice(index, index + 2), 16));
    }
  }

  text(value: string, limit = 240) {
    const bytes = new TextEncoder().encode(value);

    if (Array.from(value).length > limit) {
      throw new RangeError('Message is too long');
    }

    this.unsigned(bytes.length);
    this.bytes.push(...bytes);
  }

  string(value: string) {
    if (Array.from(value).length > 16) throw new RangeError('Name is too long');
    const bytes = new TextEncoder().encode(value);

    this.byte(bytes.length);
    this.bytes.push(...bytes);
  }
}

class ControlReader {
  private bytes: Uint8Array;
  private offset = 0;
  readonly type: number;
  get remaining() {
    return this.bytes.length - this.offset;
  }
  rest() {
    const bytes = this.bytes.subarray(this.offset);

    this.offset = this.bytes.length;
    return bytes;
  }
  private view: DataView;

  byte() {
    if (this.offset >= this.bytes.length) {
      throw new Error('Invalid binary control');
    }

    return this.bytes[this.offset++];
  }

  constructor(data: ArrayBuffer | Uint8Array) {
    this.bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
    this.view = new DataView(
      this.bytes.buffer,
      this.bytes.byteOffset,
      this.bytes.byteLength,
    );

    if (this.byte() !== 0x55 || this.byte() !== 0x43 || this.byte() !== 1) {
      throw new Error('Invalid binary control');
    }

    this.type = this.byte();
  }

  finish() {
    if (this.offset !== this.bytes.length) {
      throw new Error('Invalid binary control');
    }
  }

  number() {
    if (this.bytes.length - this.offset < 8) {
      throw new Error('Invalid binary control');
    }

    const value = this.view.getFloat64(this.offset, true);

    this.offset += 8;

    if (!Number.isFinite(value)) throw new Error('Invalid binary control');
    return value || 0;
  }

  signed() {
    let value = 0n;
    let place = 1n;

    for (let index = 0; index < 8; index++) {
      const part = this.byte();
      const digit = part & 127;

      value += BigInt(digit) * place;

      if (!(part & 128)) {
        if (index && !digit) throw new Error('Invalid binary control');
        const decoded = value % 2n ? -(value + 1n) / 2n : value / 2n;

        if (
          decoded < -BigInt(Number.MAX_SAFE_INTEGER) ||
          decoded > BigInt(Number.MAX_SAFE_INTEGER)
        ) {
          throw new Error('Invalid binary control');
        }

        return Number(decoded);
      }

      place *= 128n;
    }

    throw new Error('Invalid binary control');
  }

  unsigned() {
    let value = 0;
    let place = 1;

    for (let index = 0; index < 8; index++) {
      const part = this.byte();
      const digit = part & 127;

      if (digit > Math.floor((Number.MAX_SAFE_INTEGER - value) / place)) {
        throw new Error('Invalid binary control');
      }

      value += digit * place;

      if (!(part & 128)) {
        if (index && !digit) throw new Error('Invalid binary control');
        return value;
      }

      place *= 128;
    }

    throw new Error('Invalid binary control');
  }

  uuid() {
    if (this.bytes.length - this.offset < 16) {
      throw new Error('Invalid binary control');
    }

    let digits = '';

    for (let index = 0; index < 16; index++) {
      const value = this.byte();

      digits += hex[value >> 4] + hex[value & 15];
    }

    return `${digits.slice(0, 8)}-${digits.slice(8, 12)}-${digits.slice(12, 16)}-${digits.slice(16, 20)}-${digits.slice(20)}`;
  }

  text(limit = 240) {
    const length = this.unsigned();

    if (length > limit * 4 || length > this.remaining) {
      throw new Error('Invalid message');
    }

    const value = decoder.decode(
      this.bytes.subarray(this.offset, this.offset + length),
    );

    this.offset += length;

    if (Array.from(value).length > limit) {
      throw new Error('Message is too long');
    }

    return value;
  }

  string() {
    const length = this.byte();

    if (length > 64 || length > this.remaining) throw new Error('Invalid name');

    const value = decoder.decode(
      this.bytes.subarray(this.offset, this.offset + length),
    );

    this.offset += length;

    if (Array.from(value).length > 16) throw new Error('Name is too long');
    return value;
  }
}

/**
 * Encode browser controls without JSON or protocol string tags.
 */
export function encodeClientMessage(
  message: ClientMessage,
): Uint8Array<ArrayBuffer> {
  switch (message.type) {
    case 'galacticMap':
      return new ControlWriter(galacticMap).finish();

    case 'sectorMap': {
      const writer = new ControlWriter(sectorMap);

      writer.number(message.position.x);
      writer.number(message.position.y);
      return writer.finish();
    }

    case 'missions': {
      const writer = new ControlWriter(missions);

      writer.string(message.command);
      writer.text(message.missionId);
      return writer.finish();
    }

    case 'hangar': {
      const writer = new ControlWriter(hangar);

      writer.string(message.command);
      writer.signed(message.shipId);
      writer.string(message.value);
      return writer.finish();
    }

    case 'profile': {
      if (!message.displayName) throw new Error('Enter a name');
      const writer = new ControlWriter(profile);

      writer.string(message.displayName);
      return writer.finish();
    }
    case 'hello':

    case 'prepare': {
      const writer = new ControlWriter(
        message.type === 'hello' ? hello : prepare,
      );

      writer.byte(+(message.playerId !== null));

      if (message.playerId !== null) writer.uuid(message.playerId);
      return writer.finish();
    }

    case 'input': {
      const writer = new ControlWriter(input);
      const code = packPlayerInput(message.input);

      writer.unsigned(message.tick);
      writer.unsigned(message.sequence);
      writer.byte(code & 255);
      writer.byte(
        +(message.offset !== undefined) |
          ((code >> 7) & 62) |
          ((code >> 6) & 128) |
          (message.input.targetId === undefined ? 0 : 64),
      );
      writer.byte((code >> 14) & 1);

      if (message.offset !== undefined) {
        if (message.offset < 0 || message.offset >= simulationStep) {
          throw new RangeError('Invalid binary input offset');
        }

        writer.number(message.offset);
      }

      if (message.input.targetId !== undefined) {
        writer.signed(message.input.targetId);
      }

      return writer.finish();
    }

    case 'dock': {
      const writer = new ControlWriter(dock);

      switch (message.action) {
        case 'refuel':
          writer.byte(dockActionIds.refuel);
          break;

        case 'buyAmmo':
          writer.byte(dockActionIds.buyAmmo);
          break;

        case 'buy':
          writer.byte(
            message.mount === undefined
              ? dockActionIds.buy
              : dockActionIds.buyEquipped,
          );
          writer.unsigned(message.module);
          writer.signed(message.moduleId);

          if (message.mount !== undefined) writer.unsigned(message.mount);
          break;

        case 'buyStock':
        case 'sell':
          if (message.objectIds.length < 1 || message.objectIds.length > 100) {
            throw new RangeError('Invalid binary sell count');
          }

          writer.byte(
            message.action === 'sell'
              ? dockActionIds.sell
              : dockActionIds.buyStock,
          );
          writer.byte(message.objectIds.length);
          message.objectIds.forEach((id) => writer.signed(id));
          break;

        case 'equip':
          writer.byte(dockActionIds.equip);
          writer.signed(message.moduleId);
          writer.unsigned(message.mount);
          break;

        case 'remove':
          writer.byte(dockActionIds.remove);
          writer.unsigned(message.mount);
          break;

        case 'repairHull':
          writer.byte(dockActionIds.repairHull);
          writer.unsigned(message.hullIndex);
          break;
        case 'paint':

        case 'repair': {
          writer.byte(
            message.action === 'paint'
              ? dockActionIds.paint
              : dockActionIds.repair,
          );

          if (message.action === 'paint') writer.unsigned(message.paint);
          const mask =
            +(message.moduleId !== undefined) |
            (+(message.mount !== undefined) << 1);

          writer.byte(mask);

          if (message.moduleId !== undefined) writer.signed(message.moduleId);

          if (message.mount !== undefined) writer.signed(message.mount);
          break;
        }
      }

      if (message.sequence !== undefined) writer.unsigned(message.sequence);
      return writer.finish();
    }

    case 'respawn':
      return new ControlWriter(respawn).finish();

    case 'gateAccess': {
      const writer = new ControlWriter(gateAccess);

      writer.unsigned(message.gateId);
      return writer.finish();
    }

    case 'chat': {
      const writer = new ControlWriter(chat);

      if (message.channel !== 0 && message.channel !== 1) {
        throw new Error('Invalid channel');
      }

      writer.byte(message.channel);
      writer.text(message.text);
      return writer.finish();
    }

    case 'activity':
      return new ControlWriter(activity).finish();

    case 'play':
      return new ControlWriter(play).finish();

    case 'leave':
      return new ControlWriter(leave).finish();

    case 'snapshotAck': {
      const writer = new ControlWriter(snapshotAck);

      writer.unsigned(message.sequence);
      return writer.finish();
    }
  }
}

/**
 * Decode a client control frame; malformed or non-client frames throw.
 */
export function decodeClientMessage(
  data: ArrayBuffer | Uint8Array,
): ClientMessage {
  const reader = new ControlReader(data);
  let message: ClientMessage;

  switch (reader.type) {
    case galacticMap:
      message = { type: 'galacticMap' };
      break;

    case sectorMap:
      message = {
        type: 'sectorMap',
        position: Vec.create(reader.number(), reader.number()),
      };

      break;

    case missions: {
      const command = reader.string();

      if (
        command !== 'LIST' &&
        command !== 'ACCEPT' &&
        command !== 'ABANDON' &&
        command !== 'COMPLETE' &&
        command !== 'TRACK'
      ) {
        throw new Error('Invalid mission command');
      }

      message = { type: 'missions', command, missionId: reader.text() };
      break;
    }

    case hangar: {
      const command = reader.string();

      if (
        ![
          'LIST',
          'BUY',
          'SPECIAL',
          'SELL',
          'PILOT',
          'RENAME',
          'REPAIR',
          'REFUEL',
          'PAINT',
        ].includes(command)
      ) {
        throw new Error('Invalid hangar command');
      }

      message = {
        type: 'hangar',
        command: command as import('./network').HangarAction['command'],
        shipId: reader.signed(),
        value: reader.string(),
      };

      break;
    }

    case profile:
      message = { type: 'profile', displayName: reader.string() };

      if (!message.displayName) throw new Error('Enter a name');
      break;
    case hello:

    case prepare: {
      const hasPlayerId = reader.byte();

      if (hasPlayerId > 1) throw new Error('Invalid binary control');

      message = {
        type: reader.type === hello ? 'hello' : 'prepare',
        playerId: hasPlayerId ? reader.uuid() : null,
      };

      break;
    }

    case input: {
      const tick = reader.unsigned();
      const sequence = reader.unsigned();
      const code = reader.byte();
      const hasOffset = reader.byte();
      const extraControls = reader.byte();

      if (code >= 192 || extraControls > 1) {
        throw new Error('Invalid binary control');
      }

      const offset = hasOffset & 1 ? reader.number() : undefined;

      if (offset !== undefined && (offset < 0 || offset >= simulationStep)) {
        throw new Error('Invalid binary control');
      }

      const targetId = hasOffset & 64 ? reader.signed() : undefined;

      message = {
        type: 'input',
        tick,
        sequence,
        input: {
          ...unpackPlayerInput(
            code |
              ((hasOffset & 62) << 7) |
              ((hasOffset & 128) << 6) |
              (extraControls << 14),
          ),
          ...(targetId !== undefined && { targetId }),
        },
        ...(offset !== undefined && { offset }),
      };

      break;
    }

    case dock: {
      const action = reader.byte();

      switch (action) {
        case dockActionIds.refuel:
          message = { type: 'dock', action: 'refuel' };
          break;

        case dockActionIds.buyAmmo:
          message = {
            type: 'dock',
            action: 'buyAmmo',
          };

          break;

        case dockActionIds.buy:
        case dockActionIds.buyEquipped:
          message = {
            type: 'dock',
            action: 'buy',
            module: reader.unsigned(),
            moduleId: reader.signed(),
            ...(action === dockActionIds.buyEquipped && {
              mount: reader.unsigned(),
            }),
          };

          break;

        case dockActionIds.buyStock:
        case dockActionIds.sell: {
          const count = reader.byte();

          if (count < 1 || count > 100) {
            throw new Error('Invalid binary control');
          }

          const objectIds: number[] = [];

          for (let index = 0; index < count; index++) {
            objectIds.push(reader.signed());
          }

          message = {
            type: 'dock',
            action: action === dockActionIds.sell ? 'sell' : 'buyStock',
            objectIds,
          };

          break;
        }

        case dockActionIds.equip:
          message = {
            type: 'dock',
            action: 'equip',
            moduleId: reader.signed(),
            mount: reader.unsigned(),
          };

          break;

        case dockActionIds.remove:
          message = {
            type: 'dock',
            action: 'remove',
            mount: reader.unsigned(),
          };

          break;

        case dockActionIds.repairHull:
          message = {
            type: 'dock',
            action: 'repairHull',
            hullIndex: reader.unsigned(),
          };

          break;
        case dockActionIds.paint:

        case dockActionIds.repair: {
          const paint =
            action === dockActionIds.paint ? reader.unsigned() : undefined;
          const mask = reader.byte();

          if (mask & ~3) throw new Error('Invalid binary control');
          const moduleId = mask & 1 ? reader.signed() : undefined;
          const mount = mask & 2 ? reader.signed() : undefined;

          message =
            action === dockActionIds.paint
              ? {
                  type: 'dock',
                  action: 'paint',
                  paint: paint!,
                  ...(moduleId !== undefined && { moduleId }),
                  ...(mount !== undefined && { mount }),
                }
              : {
                  type: 'dock',
                  action: 'repair',
                  ...(moduleId !== undefined && { moduleId }),
                  ...(mount !== undefined && { mount }),
                };

          break;
        }

        default:
          throw new Error('Invalid binary control');
      }

      if (reader.remaining) message.sequence = reader.unsigned();
      break;
    }

    case respawn:
      message = { type: 'respawn' };
      break;

    case gateAccess:
      message = { type: 'gateAccess', gateId: reader.unsigned() };
      break;

    case chat: {
      const channel = reader.byte();

      if (channel > 1) throw new Error('Invalid channel');
      message = { type: 'chat', channel, text: reader.text() };
      break;
    }

    case activity:
      message = { type: 'activity' };
      break;

    case play:
      message = { type: 'play' };
      break;

    case leave:
      message = { type: 'leave' };
      break;

    case snapshotAck:
      message = { type: 'snapshotAck', sequence: reader.unsigned() };
      break;

    default:
      throw new Error('Invalid binary control');
  }

  reader.finish();
  return message;
}

/**
 * Encode server controls; snapshots use the separate binary schema.
 */
export function encodeServerControl(
  message: Exclude<ServerControl, { type: 'hangar' }>,
): Uint8Array<ArrayBuffer> {
  if (message.type === 'leave') return new ControlWriter(leave).finish();

  if (message.type === 'missions') {
    const writer = new ControlWriter(missions);

    writer.text(message.error);
    writer.text(message.notice ?? '');
    writer.unsigned(message.offers.length);
    writer.unsigned(message.active.length);

    for (const offer of [...message.offers, ...message.active]) {
      writer.byte(missionKinds.indexOf(offer.kind));
      writer.text(offer.id);
      writer.text(offer.title);
      writer.text(offer.faction);
      writer.text(offer.shortDescription);
      writer.text(offer.description, missionDescriptionLimit);
      writer.text(offer.sector);
      writer.unsigned(offer.jumps);
      writer.text(offer.item);
      writer.text(offer.difficulty);
      writer.text(offer.progress);
      writer.unsigned(offer.reward);
      writer.byte(
        (offer.waypoint ? 1 : 0) |
          (offer.canComplete ? 2 : 0) |
          (offer.targets?.length ? 4 : 0) |
          (offer.cargoSlots ? 8 : 0) |
          (offer.minutesLeft ? 16 : 0) |
          (offer.route?.length ? 32 : 0) |
          (offer.escortRadius ? 64 : 0),
      );

      if (offer.waypoint) {
        writer.number(offer.waypoint.x);
        writer.number(offer.waypoint.y);
      }

      if (offer.targets?.length) {
        writer.unsigned(offer.targets.length);

        for (const id of offer.targets) writer.signed(id);
      }

      if (offer.cargoSlots) writer.unsigned(offer.cargoSlots);

      if (offer.minutesLeft) writer.unsigned(offer.minutesLeft);

      if (offer.route?.length) {
        writer.unsigned(offer.route.length);

        for (const point of offer.route) {
          writer.number(point.x);
          writer.number(point.y);
        }
      }

      if (offer.escortRadius) {
        writer.number(offer.escortRadius);
        writer.text(offer.escortPilot || '');
      }
    }

    return writer.finish();
  }

  if (message.type === 'galacticMap') {
    const writer = new ControlWriter(galacticMap);

    writer.unsigned(message.sectors.length);

    for (const {
      id,
      name,
      cell: [q, r],
    } of message.sectors) {
      writer.text(id);
      writer.text(name);
      writer.signed(q);
      writer.signed(r);
    }

    for (const links of [message.links, message.wormholeLinks]) {
      writer.unsigned(links.length);

      for (const [from, to] of links) {
        writer.unsigned(from);
        writer.unsigned(to);
      }
    }

    writer.unsigned(message.currentSector);
    writer.unsigned(message.enabledCount);
    return writer.finish();
  }

  if (message.type === 'sectorMap') {
    const writer = new ControlWriter(sectorMap);

    writer.unsigned(message.mapMarkers.length);

    message.mapMarkers.forEach((marker) => {
      writer.byte(
        ['field', 'station', 'ship', 'jumpGate', 'wormhole'].indexOf(
          marker.kind,
        ),
      );
      writer.signed(marker.id);
      writer.number(marker.position.x);
      writer.number(marker.position.y);
      writer.number(marker.radius);
      writer.text(marker.name);
      writer.text(marker.definitionId);
      writer.text(marker.color);

      if (marker.kind === 'ship') writer.text(marker.senderRole || '');
    });

    return writer.finish();
  }

  if (message.type === 'chat') {
    const writer = new ControlWriter(chat);

    if (message.channel !== 0 && message.channel !== 1) {
      throw new Error('Invalid channel');
    }

    writer.byte(message.channel);
    writer.text(message.sender);
    writer.text(message.senderRole);
    writer.text(message.text);

    if (message.cargoDemand !== undefined) writer.unsigned(message.cargoDemand);
    return writer.finish();
  }

  if (message.type === 'sounds') {
    const writer = new ControlWriter(sounds);

    writer.unsigned(message.sounds.length);

    message.sounds.forEach((sound) => {
      if (
        !Number.isInteger(sound.effect) ||
        sound.effect < 0 ||
        sound.effect > 9 ||
        sound.effect === 8
      ) {
        throw new Error('Invalid gameplay sound');
      }

      writer.byte(sound.effect);
      writer.signed(sound.id);
      writer.unsigned(sound.by);
      writer.number(sound.position.x);
      writer.number(sound.position.y);
    });

    return writer.finish();
  }

  if (message.type === 'profile') {
    const writer = new ControlWriter(profile);

    writer.string(message.displayName);
    return writer.finish();
  }

  if (
    message.type !== 'respawn' &&
    message.credits !== undefined &&
    message.credits < 0
  ) {
    throw new RangeError('Invalid player balance');
  }

  if (message.type === 'progress') {
    const writer = new ControlWriter(progress);

    writer.unsigned(message.unlockedPaints);

    if (message.credits !== undefined) writer.number(message.credits);
    return writer.finish();
  }

  if (message.type === 'respawn') {
    const writer = new ControlWriter(respawn);

    writer.unsigned(message.shipId);
    return writer.finish();
  }

  const writer = new ControlWriter(welcome);

  writer.unsigned(message.playerNumber);
  writer.unsigned(message.shipId);
  writer.unsigned(message.serverTick);
  writer.uuid(message.playerId);
  writer.number(message.worldSeed);
  writer.number(message.spawn.x);
  writer.number(message.spawn.y);

  if (message.unlockedPaints !== undefined) {
    writer.unsigned(message.unlockedPaints);
  }

  if (message.credits !== undefined) {
    if (message.unlockedPaints === undefined) {
      throw new Error('Player balance requires paint state');
    }

    writer.number(message.credits);
  }

  if (message.displayName !== undefined) {
    if (message.credits === undefined) throw new Error('Name requires balance');
    writer.string(message.displayName);
  }

  if (message.sectorName !== undefined) {
    if (message.displayName === undefined) {
      throw new Error('Sector requires profile name');
    }

    writer.string(message.sectorName);
  }

  if (message.traversedWormholeIds?.length) {
    if (message.sectorName === undefined) {
      throw new Error('Wormhole travel requires sector name');
    }

    writer.unsigned(message.traversedWormholeIds.length);
    message.traversedWormholeIds.forEach((id) => writer.signed(id));
  }

  return writer.finish();
}

/**
 * Decode a server control frame; snapshots use decodeBinarySnapshot.
 */
export function decodeServerControl(
  data: ArrayBuffer | Uint8Array,
): ServerControl {
  const reader = new ControlReader(data);
  let message: ServerControl;

  switch (reader.type) {
    case leave:
      message = { type: 'leave' };
      break;

    case missions: {
      const error = reader.text();
      const notice = reader.text();
      const count = reader.unsigned();
      const activeCount = reader.unsigned();

      // Nine text lengths, the kind, jumps, reward and flags take at least 13 bytes.
      if (count + activeCount > reader.remaining / 13) {
        throw new Error('Invalid mission board');
      }

      const readOffer = (): MissionOffer => {
        const offer: MissionOffer = {
          kind: missionKinds[reader.byte()],
          id: reader.text(),
          title: reader.text(),
          faction: reader.text(),
          shortDescription: reader.text(),
          description: reader.text(missionDescriptionLimit),
          sector: reader.text(),
          jumps: reader.unsigned(),
          item: reader.text(),
          difficulty: reader.text(),
          progress: reader.text(),
          reward: reader.unsigned(),
          canComplete: false,
        };

        const flags = reader.byte();

        if (!offer.kind || flags > 127 || offer.reward > 0xffffffff) {
          throw new Error('Invalid mission offer');
        }

        offer.canComplete = !!(flags & 2);

        if (flags & 1) {
          offer.waypoint = Vec.create(reader.number(), reader.number());
        }

        if (flags & 4) {
          const length = reader.unsigned();

          if (!length || length > reader.remaining) {
            throw new Error('Invalid mission targets');
          }

          offer.targets = Array.from({ length }, () => reader.signed());
        }

        if (flags & 8) {
          offer.cargoSlots = reader.unsigned();

          if (!offer.cargoSlots) throw new Error('Invalid mission cargo');
        }

        if (flags & 16) {
          offer.minutesLeft = reader.unsigned();

          if (!offer.minutesLeft || offer.minutesLeft > 0xffffffff) {
            throw new Error('Invalid mission duration');
          }
        }

        if (flags & 32) {
          const length = reader.unsigned();

          if (
            offer.kind !== 'ambush' ||
            length < 3 ||
            length > reader.remaining / 16
          ) {
            throw new Error('Invalid convoy route');
          }

          offer.route = Array.from({ length }, () =>
            Vec.create(reader.number(), reader.number()),
          );
        }

        if (flags & 64) {
          offer.escortRadius = reader.number();
          offer.escortPilot = reader.text();

          if (
            offer.kind !== 'escort' ||
            offer.escortRadius <= 0 ||
            !offer.escortPilot
          ) {
            throw new Error('Invalid escort guide');
          }
        }

        return offer;
      };

      message = {
        type: 'missions',
        offers: Array.from({ length: count }, readOffer),
        active: Array.from({ length: activeCount }, readOffer),
        error,
        ...(notice && { notice }),
      };

      break;
    }

    case galacticMap: {
      const count = reader.unsigned();

      if (count > reader.remaining / 4) throw new Error('Invalid galactic map');

      const sectors = Array.from({ length: count }, () => ({
        id: reader.text(),
        name: reader.text(),
        cell: [reader.signed(), reader.signed()] as [number, number],
      }));

      const readLinks = () => {
        const length = reader.unsigned();

        if (length > reader.remaining / 2) throw new Error('Invalid map links');

        return Array.from({ length }, (): [number, number] => {
          const from = reader.unsigned();
          const to = reader.unsigned();

          if (from >= count || to >= count || from === to) {
            throw new Error('Invalid map link');
          }

          return [from, to];
        });
      };

      const links = readLinks();
      const wormholeLinks = readLinks();
      const currentSector = reader.unsigned();
      const enabledCount = reader.unsigned();

      if (currentSector >= count || enabledCount > count) {
        throw new Error('Invalid map sector');
      }

      if (
        wormholeLinks.some(
          ([from, to]) => from >= enabledCount || to >= enabledCount,
        )
      ) {
        throw new Error('Invalid map link');
      }

      message = {
        type: 'galacticMap',
        sectors,
        links,
        wormholeLinks,
        currentSector,
        enabledCount,
      };

      break;
    }

    case sectorMap: {
      const count = reader.unsigned();

      if (count > reader.remaining / 29) throw new Error('Invalid map');

      message = {
        type: 'sectorMap',
        mapMarkers: Array.from({ length: count }, () => {
          const kind = (
            ['field', 'station', 'ship', 'jumpGate', 'wormhole'] as const
          )[reader.byte()];

          if (!kind) throw new Error('Invalid map marker');

          const marker = {
            kind,
            id: reader.signed(),
            position: Vec.create(reader.number(), reader.number()),
            radius: reader.number(),
            name: reader.text(),
            definitionId: reader.text(),
            color: reader.text(),
            ...(kind === 'ship' ? { senderRole: reader.text() } : {}),
          };

          if (marker.radius < 0) throw new Error('Invalid map radius');
          return marker;
        }),
      };

      break;
    }

    case hangar: {
      const shipId = reader.unsigned();
      const credits = reader.number();
      const error = reader.text();
      const count = reader.unsigned();

      if (count > reader.remaining / 10) {
        throw new Error('Invalid hangar inventory');
      }

      const shipsForSale = Array.from({ length: count }, () => {
        const ship = reader.string();
        const price = reader.number();

        if (!ship || !Number.isSafeInteger(price) || price < 0) {
          throw new Error('Invalid hangar offer');
        }

        return { ship: ship as ShipId, price };
      });

      const snapshot = decodeBinarySnapshot(reader.rest());

      message = {
        type: 'hangar',
        shipId,
        credits,
        error,
        ships: snapshot.fullEntities,
        shipsForSale,
      };

      break;
    }

    case chat: {
      const channel = reader.byte();

      if (channel > 1) throw new Error('Invalid channel');

      message = {
        type: 'chat',
        channel,
        sender: reader.text(),
        senderRole: reader.text(),
        text: reader.text(),
        ...(reader.remaining && { cargoDemand: reader.unsigned() }),
      };

      break;
    }

    case sounds: {
      const count = reader.unsigned();

      if (count > reader.remaining / 19) {
        throw new Error('Invalid binary control');
      }

      message = {
        type: 'sounds',
        sounds: Array.from({ length: count }, () => {
          const effect = reader.byte();

          if (effect > 9 || effect === 8) {
            throw new Error('Invalid gameplay sound');
          }

          return {
            effect,
            id: reader.signed(),
            by: reader.unsigned(),
            position: Vec.create(reader.number(), reader.number()),
          };
        }),
      };

      break;
    }

    case profile:
      message = { type: 'profile', displayName: reader.string() };
      break;

    case progress: {
      const unlockedPaints = reader.unsigned();

      // Saved profiles may retain bits for paints absent from this palette.
      if (unlockedPaints > 0xffff) {
        throw new Error('Invalid binary control');
      }

      message = { type: 'progress', unlockedPaints };

      if (reader.remaining) message.credits = reader.number();
      break;
    }

    case respawn:
      message = { type: 'respawn', shipId: reader.unsigned() };
      break;

    case welcome: {
      const playerNumber = reader.unsigned();
      const shipId = reader.unsigned();
      const serverTick = reader.unsigned();
      const playerId = reader.uuid();
      const worldSeed = reader.number();
      const spawn = Vec.create(reader.number(), reader.number());

      message = {
        type: 'welcome',
        playerNumber,
        shipId,
        serverTick,
        playerId,
        worldSeed,
        spawn,
      };

      if (reader.remaining) {
        const unlockedPaints = reader.unsigned();

        if (unlockedPaints > 0xffff) {
          throw new Error('Invalid binary control');
        }

        message.unlockedPaints = unlockedPaints;

        if (reader.remaining) message.credits = reader.number();

        if (reader.remaining) message.displayName = reader.string();

        if (reader.remaining) message.sectorName = reader.string();

        if (reader.remaining) {
          const count = reader.unsigned();

          if (count > reader.remaining) {
            throw new Error('Invalid binary control');
          }

          message.traversedWormholeIds = Array.from({ length: count }, () =>
            reader.signed(),
          );
        }
      }

      break;
    }

    default:
      throw new Error('Invalid binary control');
  }

  reader.finish();

  if (
    message.type !== 'leave' &&
    message.type !== 'sectorMap' &&
    message.type !== 'galacticMap' &&
    message.type !== 'missions' &&
    message.type !== 'chat' &&
    message.type !== 'respawn' &&
    message.type !== 'profile' &&
    message.type !== 'sounds' &&
    message.credits !== undefined &&
    message.credits < 0
  ) {
    throw new Error('Invalid player balance');
  }

  return message;
}
