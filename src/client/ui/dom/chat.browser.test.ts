import { expect, onTestFinished, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { jumpGateDialog } from '../../../specs/dialog/jump-gate';
import { diamond } from '../../../specs/items';
import { jumpGateSpec } from '../../../specs/jump-gate';
import { createPlayerShip } from '../../objects/create-ship';
import { Item } from '../../objects/item';
import { JumpGate } from '../../objects/jump-gate';
import { addEntity, createWorld } from '../../simulation/world';
import { createChat } from './chat';
import { createHud } from './hud';

function setup() {
  const hud = createHud();
  const world = createWorld();
  const ship = addEntity(world, createPlayerShip(world));

  const network: Parameters<typeof createChat>[0]['network'] = {
    displayName: 'Pilot',
    sectorName: 'Patroclus',
    world,
    shipId: ship.id,
    chatMessages: [],
    requestGateAccess: vi.fn(),
    sendChat: vi.fn(),
  };

  const input = { cargoRelease: false };
  const onTyping = vi.fn();

  const chat = createChat({
    element: hud.element,
    network,
    onTyping,
    input,
    onCargoRelease: (active) => (input.cargoRelease = active),
  });

  onTestFinished(() => hud.destroy());
  const log = hud.element.querySelector('.chat-log');

  return { chat, network, ship, log, input, onTyping };
}

const message = {
  type: 'chat',
  channel: 0,
  sender: 'Miner',
  senderRole: 'user',
  text: 'Hello',
} as const;

test('shows literal chat text and sends trimmed messages to the selected channel', async () => {
  const { chat, network, log, onTyping } = setup();

  network.chatMessages.push(
    { ...message, sender: '<b>Pilot</b>', text: '<img src=x>' },
    { ...message, channel: 1 },
  );
  chat.update(undefined, true);
  expect(log.textContent).toBe('<b>Pilot</b>: <img src=x>');
  expect(log.querySelector('img, b')).toBeNull();

  await userEvent.click(document.querySelector('[command="--global"]'));
  chat.update(undefined, true);
  expect(log.textContent).toBe('Miner: Hello');
  chat.focus();
  await userEvent.keyboard('  Ready  {Enter}');
  expect(network.sendChat).toHaveBeenCalledWith(1, 'Ready');
  chat.focus();
  await userEvent.keyboard('Draft{Escape}');
  expect(network.sendChat).toHaveBeenCalledTimes(1);
  expect(onTyping.mock.calls.flat()).toEqual([true, false, true, false]);
  chat.update(undefined, false);
  expect(chat.focus()).toBe(false);
});

test('preserves scrollback when more messages arrive and reuses unchanged lines', () => {
  const { network, chat, log } = setup();

  network.chatMessages = Array.from({ length: 30 }, (_, i) => ({
    ...message,
    text: String(i),
  }));

  chat.update(undefined, true);
  expect(log.scrollTop).toBeGreaterThan(40);
  log.scrollTop = 40;
  const first = log.firstElementChild;

  network.chatMessages.push(message);
  chat.update(undefined, true);
  expect(log.scrollTop).toBe(40);
  expect(log.firstElementChild).toBe(first);
  expect(log.lastElementChild.textContent).toBe('Miner: Hello');
});

test('keeps old gate requests disabled and offers a fresh one after returning to range', () => {
  const { network, ship, chat, log } = setup();
  const gate = addEntity(
    network.world,
    new JumpGate({ name: 'PP-87', destinationName: 'Priamus' }),
  );

  ship.position.x = jumpGateSpec.approachRadius + 1;
  chat.update(gate, true);
  expect(log.childElementCount).toBe(0);
  ship.position.x = 0;
  chat.update(gate, true);
  expect(log.textContent).toContain(gate.name);
  expect(log.textContent).toContain(network.displayName);
  expect(log.textContent).toContain(gate.destinationName);
  const first = log.querySelector('button');

  first.click();
  chat.requestGateAccess();
  expect(network.requestGateAccess).toHaveBeenCalledExactlyOnceWith(gate.id);

  for (const text of [
    jumpGateDialog.accessPending[0],
    jumpGateDialog.closing[0],
  ]) {
    network.chatMessages.push({
      ...message,
      sender: gate.name,
      senderRole: 'friendly',
      text,
    });

    chat.update(gate, true);
    expect(first.textContent).toContain('Access pending');
  }

  ship.position.x = jumpGateSpec.approachRadius + 1;
  chat.update(gate, true);
  expect(first.textContent).toContain('Access unavailable');
  ship.position.x = 0;
  chat.update(gate, true);
  expect(log.querySelectorAll('.chat-contact p')).toHaveLength(1);
  expect(first.disabled).toBe(true);
  const retry = log.querySelector('button:enabled');

  chat.requestGateAccess();
  gate.openingTarget = 1;
  chat.update(gate, true);
  expect(retry.textContent).toContain('Access granted');
  network.sectorName = 'Acamas';
  network.world.entities.delete(gate.id);
  network.chatMessages = [message];
  chat.update(gate, true);
  chat.requestGateAccess();
  expect(network.requestGateAccess).toHaveBeenCalledTimes(2);
  expect(log.textContent).toBe('Miner: Hello');
});

test('offers cargo release only for a personal demand and stops when cargo runs out', () => {
  const { network, ship, chat, input } = setup();
  const pirate = addEntity(network.world, createPlayerShip(network.world));
  const demand = { ...message, sender: 'Pirate', senderRole: 'hostile' };
  const button = document.querySelector<HTMLButtonElement>('.cargo-release');

  ship.cargoContents.push(new Item(diamond));
  network.chatMessages.push(demand);
  chat.update(undefined, true);
  expect(button.getClientRects()).toHaveLength(0);
  network.chatMessages.push({ ...demand, text: '', cargoDemand: pirate.id });
  chat.update(undefined, true);
  button.click();
  chat.update(undefined, true);
  expect(input.cargoRelease).toBe(true);
  expect(button.ariaPressed).toBe('true');
  button.click();
  expect(input.cargoRelease).toBe(false);
  button.click();
  ship.cargoContents = [];
  chat.update(undefined, true);
  expect(input.cargoRelease).toBe(false);
  expect(button.disabled).toBe(true);
  network.chatMessages.push({ ...demand, text: '', cargoDemand: 0 });
  chat.update(undefined, true);
  expect(button.getClientRects()).toHaveLength(0);
});
