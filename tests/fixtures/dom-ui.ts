import { moduleCategoryIds } from '../../src/specs/modules/categories';
import { createHud } from '../../src/client/ui/dom/hud';
import { createPlayerShip } from '../../src/client/objects/create-ship';
import {
  defaultKeybindings,
  moduleBinding,
} from '../../src/client/input/keybindings';
import { player, readSlate } from '../../src/client/player.ts';
import { init } from '../../src/client/core.ts';
import { game } from '../../src/client/game.ts';
import { ui } from '../../src/client/ui/dom/ui.ts';
import { saveHideUi } from '../../src/client/ui/dom/graphics';
import {
  clearNotifications,
  showNotification,
} from '../../src/client/ui/dom/notifications';
import { syncDockedUi } from '../../src/client/ui/dom/docked-loader.ts';
import { setCraftActionDispatcher } from '../../src/client/network/craft-actions.ts';
import {
  hangarState,
  setHangarActionDispatcher,
} from '../../src/client/network/hangar-actions';
import {
  missionState,
  setMissionActionDispatcher,
} from '../../src/client/network/mission-actions';
import type { MissionOffer } from '../../src/client/protocol/network';
import { shipSpecsById, type ShipId } from '../../src/specs/ships';
import { corralShipOffers } from '../../src/specs/stations/market';
import { Station } from '../../src/client/objects/station.ts';
import { Item } from '../../src/client/objects/item.ts';
import {
  amethyst,
  autogunAmmo,
  diamond,
  gold,
  opal,
  supplies,
} from '../../src/specs/items';
import { pirateDialog } from '../../src/specs/dialog/pirate';
import { cloneEntity } from '../../src/client/simulation/world-state';
import {
  Autogun,
  AutogunTurret,
  Laser,
  PlasmaAccelerator,
  SearchLight,
} from '../../src/client/objects/modules/index.ts';
import {
  moduleMaximumHealth,
  type Module,
} from '../../src/client/objects/modules/module.ts';
import { colors, paintColors } from '../../src/specs/colors.ts';
import { type ShipPreview } from '../../src/client/ui/dom/identity.ts';
import {
  addEntity,
  createWorld,
  entityId,
} from '../../src/client/simulation/world.ts';
import {
  initKeys,
  setMenuInput,
  playerInput,
} from '../../src/client/input/input.ts';
import { packPlayerInput } from '../../src/client/protocol/input.ts';
import { createChat } from '../../src/client/ui/dom/chat';
import { JumpGate } from '../../src/client/objects/jump-gate';
import { Wormhole } from '../../src/client/objects/wormhole';
import { jumpGateSpec } from '../../src/specs/jump-gate';
import { jumpGateDialog } from '../../src/specs/dialog/jump-gate';
import * as Vec from '../../src/client/utilities/vector';

const checkGateBeams = () => {
  const canvas = document.createElement('canvas');

  canvas.width = canvas.height = 800;
  const ctx = canvas.getContext('2d', { willReadFrequently: true })!;

  const gate = new JumpGate({
    position: Vec.create(400, 400),
    opening: 0.75,
    openingTarget: 1,
    blockedBeams: 2,
  });

  const pixels = () => {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    gate.render({ ctx });
    return jumpGateSpec.beamOffsets.map((y) =>
      [...ctx.getImageData(400, Math.floor(400 + y), 1, 1).data].join(),
    );
  };

  const interrupted = pixels();

  gate.update(jumpGateSpec.openingDuration / 1000);
  const reopened = pixels();

  return {
    onlyInterruptedBeamChanges: interrupted.every((pixel, index) =>
      index === 1 ? pixel !== reopened[index] : pixel === reopened[index],
    ),
    beamsResetWhenFullyOpen: gate.opening === 1 && gate.blockedBeams === 0,
  };
};

const dockHud = createHud();

export const checkChat = () => {
  const restoreDialog = Object.entries(jumpGateDialog).map(([name, lines]) => {
    const length = lines.length;

    lines.push(`Test ${name}: {player} {destination}`);
    return () => lines.splice(length);
  });

  const sent: (string | number)[][] = [];
  const typing: boolean[] = [];

  const network: Parameters<typeof createChat>[0]['network'] = {
    displayName: 'Pilot',
    world: createWorld(),
    shipId: 1,
    sectorName: 'Patroclus',
    chatMessages: [
      {
        type: 'chat' as const,
        channel: 0,
        senderRole: 'user',
        sender: '<b>Pilot</b>',
        text: '<img src=x>',
      },
      {
        type: 'chat' as const,
        channel: 1,
        senderRole: 'user',
        sender: 'Global',
        text: 'Hello',
      },
    ],
    sendChat: (channel: number, text: string) => sent.push([channel, text]),
    requestGateAccess: (id: number) => sent.push([id]),
  };

  const ship = createPlayerShip(network.world, { id: network.shipId });

  network.world.entities.set(ship.id, ship);

  let releases = 0;
  const controls = { cargoRelease: false };

  const chat = createChat({
    element: dockHud.element,
    network,
    onTyping: (value) => typing.push(value),
    input: controls,
    onCargoRelease: (active) => {
      controls.cargoRelease = active;

      if (active) releases++;
    },
  });

  const panel = document.querySelector<HTMLElement>('.chat-panel')!;
  const log = panel.querySelector<HTMLElement>('.chat-log')!;
  const input = panel.querySelector<HTMLInputElement>('.chat-panel input')!;
  const tabs = panel.querySelectorAll<HTMLButtonElement>('.chat-tabs button');

  chat.update(undefined, true);

  const observer = new MutationObserver(() => {});

  observer.observe(panel, {
    attributes: true,
    characterData: true,
    childList: true,
    subtree: true,
  });

  let layoutReads = 0;

  for (const property of ['scrollTop', 'scrollHeight', 'clientHeight']) {
    const descriptor = Object.getOwnPropertyDescriptor(
      Element.prototype,
      property,
    )!;

    Object.defineProperty(log, property, {
      configurable: true,
      get() {
        layoutReads++;
        return descriptor.get!.call(log);
      },
      set: descriptor.set
        ? (value) => descriptor.set!.call(log, value)
        : undefined,
    });
  }

  chat.update(undefined, true);
  const idleWithoutLayoutOrMutations =
    layoutReads === 0 && !observer.takeRecords().length;

  observer.disconnect();

  for (const property of ['scrollTop', 'scrollHeight', 'clientHeight']) {
    delete (log as unknown as Record<string, unknown>)[property];
  }

  const gridPlacement =
    panel.parentElement === dockHud.element &&
    getComputedStyle(dockHud.element).display === 'grid' &&
    getComputedStyle(panel).getPropertyValue(' position '.trim()) === 'static';
  const release = panel.querySelector<HTMLButtonElement>('.cargo-release')!;
  const releaseRequiresCargo = release.disabled;

  const assigned = new Item(diamond);
  const previousMissions = missionState.active;

  missionState.active = [
    {
      ...missions.find(({ id }) => id === 'courier-1')!,
      targets: [assigned.id],
    },
  ];

  ship.cargoContents.push(assigned);
  chat.update(undefined, true);
  release.click();
  const releaseRequiresDemand =
    release.disabled && releases === 0 && !release.getClientRects().length;

  const pirate = createPlayerShip(network.world, {
    id: 988,
    shipType: 'courser',
  });

  pirate.hostile = true;
  network.world.entities.set(pirate.id, pirate);

  network.chatMessages.push({
    type: 'chat',
    channel: 0,
    sender: 'Pirate',
    senderRole: 'hostile',
    text: pirateDialog.cargoDemand[0],
  });

  chat.update(undefined, true);
  const publicDemandIsNotPersonal = !release.getClientRects().length;

  network.chatMessages.push({
    type: 'chat',
    channel: 0,
    sender: 'Pirate',
    senderRole: 'hostile',
    text: '',
    cargoDemand: pirate.id,
  });

  chat.update(undefined, true);
  release.click();
  const releaseLabel = release.querySelector('kbd')!;
  const [releaseKey, releaseMode] = releaseLabel.children;
  const divider = getComputedStyle(releaseMode);
  const releaseAction =
    !release.disabled &&
    releases === 1 &&
    !!release.getClientRects().length &&
    releaseLabel.children.length === 2 &&
    releaseKey.textContent ===
      defaultKeybindings.cargoRelease.keys.join(' / ') &&
    releaseMode.textContent === 'Hold' &&
    divider.borderLeftWidth === '2px' &&
    divider.borderLeftColor ===
      getComputedStyle(releaseLabel).borderLeftColor &&
    release.querySelector(':scope > span')!.textContent === 'Release Cargo';

  chat.update(undefined, true);
  const releaseStaysActive =
    controls.cargoRelease && release.ariaPressed === 'true';

  release.click();
  const secondClickStops = !controls.cargoRelease;

  release.click();

  missionState.active = previousMissions;
  ship.cargoContents = [new SearchLight()];
  chat.update(undefined, true);
  const releaseAllowsModules = !release.disabled && controls.cargoRelease;

  ship.cargoContents = [new Item(autogunAmmo, { rounds: 117 })];
  chat.update(undefined, true);
  const releaseAllowsOpenedAmmo = !release.disabled && controls.cargoRelease;

  ship.cargoContents = [];
  chat.update(undefined, true);
  const releaseStopsWhenEmpty =
    release.disabled &&
    !controls.cargoRelease &&
    release.ariaPressed === 'false';

  ship.cargoContents.push(new Item(autogunAmmo));
  chat.update(undefined, true);
  const releaseAllowsUnopenedAmmo = !release.disabled && !controls.cargoRelease;

  const originalReleaseKeys = defaultKeybindings.cargoRelease.keys;

  defaultKeybindings.cargoRelease.keys = ['v'];
  chat.update(undefined, true);
  const reboundReleaseKey = releaseKey.textContent === 'v';

  const originalReleaseMode = defaultKeybindings.cargoRelease.mode;

  defaultKeybindings.cargoRelease.mode = 'toggle';
  chat.update(undefined, true);
  const toggleModeHidden = releaseMode.hasAttribute('hidden');

  defaultKeybindings.cargoRelease.mode = originalReleaseMode;
  defaultKeybindings.cargoRelease.keys = originalReleaseKeys;
  chat.update(undefined, true);
  const onlyHoldModeVisible =
    toggleModeHidden && !releaseMode.hasAttribute('hidden');

  network.chatMessages.push({
    type: 'chat',
    channel: 0,
    sender: 'Pirate',
    senderRole: 'hostile',
    text: '',
    cargoDemand: 0,
  });

  chat.update(undefined, true);
  controls.cargoRelease = true;
  ship.cargoContents = [];
  chat.update(undefined, true);
  const releaseStopsWithoutDemand = !controls.cargoRelease;
  const releaseEndsWithDemand =
    !release.getClientRects().length && !log.querySelectorAll('p:empty').length;

  network.chatMessages = network.chatMessages.slice(0, 2);
  chat.update(undefined, true);
  ship.cargoContents = [];

  const gate = new JumpGate({
    id: 987,
    name: 'PP-87',
    targetLabel: 'JUMP GATE\nPatroclus\u2009→\u2009Priamus',
    destinationName: 'Priamus',
  });

  network.world.entities.set(gate.id, gate);
  ship.position.x = jumpGateSpec.approachRadius + 1;
  chat.update(gate, true);
  chat.requestGateAccess();
  const distantGateSilent =
    !panel.querySelector('.chat-contact') && sent.length === 0;

  ship.position.x = 0;
  chat.update(gate, true);
  const gateName =
    panel.querySelector('.chat-contact strong')!.textContent === 'PP-87: ';
  const greeting = panel.querySelector('.chat-contact p > span')!.textContent!;
  const greetingPersonalized =
    greeting.includes(network.displayName) &&
    greeting.includes(gate.destinationName);
  const escaped =
    log.querySelector(':scope > p')?.textContent ===
      '<b>Pilot</b>: <img src=x>' && !log.querySelector('b, img');
  const messageFormat =
    !log.querySelector('time') &&
    panel.querySelector<HTMLElement>('.chat-contact p')!.innerText.trim() ===
      `PP-87: ${greeting}`;
  const line = log.firstElementChild;

  chat.update(gate, true);
  const unchanged = line === log.firstElementChild;

  const originalContact = panel.querySelector('.chat-contact')!;

  network.chatMessages = [
    ...network.chatMessages,
    {
      type: 'chat',
      channel: 0,
      senderRole: 'user',
      sender: 'Later',
      text: 'After the greeting',
    },
  ];

  chat.update(gate, true);
  const chronological =
    originalContact.nextElementSibling?.textContent?.endsWith(
      'Later: After the greeting',
    );

  tabs[1].click();
  chat.update(gate, true);
  const sectorGreeting = !log.querySelector('.chat-contact');
  const global = log
    .querySelector(':scope > p')
    ?.textContent?.endsWith('Global: Hello');

  network.chatMessages = [
    ...network.chatMessages,
    {
      type: 'chat',
      channel: 1,
      senderRole: 'user',
      sender: 'New',
      text: 'Message',
    },
  ];

  chat.update(gate, true);
  const updated = log.querySelectorAll(':scope > p').length === 2;

  network.chatMessages = ['user', 'owner', 'friendly', 'admin', 'hostile'].map(
    (senderRole) => ({
      type: 'chat' as const,
      channel: 1,
      senderRole,
      sender: senderRole,
      text: 'Hello',
    }),
  );

  chat.update(gate, true);
  const roleColors =
    [...log.querySelectorAll<HTMLElement>(':scope > p > strong')]
      .map((sender) => sender.style.getPropertyValue('--sender-color'))
      .join() === '#fff,#ff0,#3f7,#4df,#f44';

  network.chatMessages = network.chatMessages.map((message) => ({
    ...message,
    sender: network.displayName,
  }));

  chat.update(gate, true);
  const selfColors =
    [...log.querySelectorAll<HTMLElement>(':scope > p > strong')]
      .map((sender) => sender.style.getPropertyValue('--sender-color'))
      .join() === '#e6f,#ff0,#e6f,#4df,#e6f';

  tabs[0].click();

  network.chatMessages = network.chatMessages.map((message) => ({
    ...message,
    channel: 0,
  }));

  chat.update(gate, true);
  const contact = panel.querySelector<HTMLElement>('.chat-contact')!;
  const sharedScroll = contact.parentElement === log;
  const messageHistory = network.chatMessages;

  network.chatMessages = Array.from({ length: 20 }, (_, index) => ({
    ...messageHistory[0],
    text: `Message ${index}`,
  }));

  chat.update(gate, true);
  const contactKeepsPosition =
    log.firstElementChild === contact && log.lastElementChild !== contact;

  log.scrollTop = log.scrollHeight;
  const greetingScrolls =
    log.scrollHeight > log.clientHeight &&
    contact.getBoundingClientRect().bottom <= log.getBoundingClientRect().top;

  log.scrollTop = 40;
  const readingOffset = log.scrollTop;

  network.chatMessages = [
    ...network.chatMessages,
    {
      ...messageHistory[0],
      text: 'New while reading',
    },
  ];

  chat.update(gate, true);
  const preservesScroll = readingOffset > 0 && log.scrollTop === readingOffset;

  network.chatMessages = messageHistory;
  chat.update(gate, true);

  chat.focus();
  input.value = '  Send this  ';
  input.dispatchEvent(
    new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
  );
  panel.querySelector<HTMLButtonElement>('.chat-contact button')!.click();
  const actions =
    JSON.stringify(sent) === JSON.stringify([[0, 'Send this'], [987]]);

  const access = panel.querySelector<HTMLButtonElement>(
    '.chat-contact button',
  )!;
  const immediatelyPending =
    access.disabled &&
    access.querySelector(':scope > span')!.textContent === 'Access pending';

  chat.requestGateAccess();

  network.chatMessages = [
    ...network.chatMessages,
    {
      type: 'chat',
      channel: 0,
      sender: gate.name,
      senderRole: 'friendly',
      text: jumpGateDialog.accessPending.at(-1)!,
    },
  ];

  chat.update(gate, true);
  const accessPending =
    immediatelyPending &&
    access.disabled &&
    access.querySelector(':scope > span')!.textContent === 'Access pending' &&
    sent.length === 2;

  ship.position.x = 10000;
  chat.update(gate, true);
  const accessRejected =
    access.disabled &&
    access.querySelector(':scope > span')!.textContent ===
      'Access unavailable' &&
    log.querySelectorAll('.chat-contact').length === 1;

  ship.position.x = 0;
  chat.update(gate, true);
  const retryContact = log.lastElementChild!;
  const retryAccess = retryContact.querySelector<HTMLButtonElement>('button')!;
  const freshRequestAfterRejection =
    retryContact !== contact &&
    retryContact.classList.contains('chat-contact') &&
    !retryContact.querySelector('p') &&
    !retryAccess.disabled &&
    access.disabled &&
    contact.parentElement === log &&
    retryAccess.querySelector(':scope > span')!.textContent ===
      'Request access';

  chat.update(gate, true);
  const noDuplicateGreeting =
    log.querySelectorAll('.chat-contact').length === 2;
  const originalAccessKeys = defaultKeybindings.requestGateAccess.keys;
  const moduleStyle =
    getComputedStyle(retryAccess).display === 'flex' &&
    retryAccess.classList.contains('ui-control') &&
    retryAccess.querySelector('kbd')!.textContent ===
      originalAccessKeys.join(' / ');

  defaultKeybindings.requestGateAccess.keys = ['g'];
  chat.update(gate, true);
  const reboundAccessKey =
    retryAccess.querySelector('kbd')!.textContent === 'g';

  access.click();
  chat.requestGateAccess();
  const accessAction = sent.length === 3 && sent.at(-1)![0] === 987;

  gate.openingTarget = 1;
  chat.update(gate, true);
  chat.requestGateAccess();
  const accessDisabled =
    sent.length === 3 &&
    retryAccess.disabled &&
    retryAccess.querySelector(':scope > span')!.textContent ===
      'Access granted' &&
    access.querySelector(':scope > span')!.textContent ===
      'Access unavailable' &&
    Boolean(retryAccess.querySelector('kbd'));

  network.chatMessages = [
    ...network.chatMessages,
    {
      type: 'chat',
      channel: 0,
      sender: gate.name,
      senderRole: 'friendly',
      text: jumpGateDialog.closing.at(-1)!,
    },
  ];

  gate.openingTarget = 0;
  chat.update(gate, true);
  const closedContact = log.lastElementChild!;
  const closedAccess =
    closedContact.querySelector<HTMLButtonElement>('button')!;
  const freshRequestAfterClosing =
    closedContact !== retryContact &&
    closedContact.previousElementSibling?.textContent ===
      `${gate.name}: ${jumpGateDialog.closing.at(-1)!}` &&
    !closedContact.querySelector('p') &&
    !closedAccess.disabled &&
    retryAccess.disabled &&
    retryAccess.querySelector(':scope > span')!.textContent ===
      'Access granted' &&
    log.querySelectorAll('.chat-contact').length === 3;

  chat.update(gate, true);
  const noRepeatedClosingPrompt =
    log.lastElementChild === closedContact &&
    log.querySelectorAll('.chat-contact').length === 3;

  chat.update(undefined, true);
  chat.requestGateAccess();
  const noTargetAccess =
    sent.length === 3 && closedAccess.disabled && contact.parentElement === log;

  const otherGate = new JumpGate({
    id: 988,
    name: 'PA-00',
    destinationName: 'Acamas',
  });

  network.world.entities.set(otherGate.id, otherGate);
  chat.update(otherGate, true);
  const separateGreetings =
    log.querySelectorAll('.chat-contact').length === 4 &&
    log.lastElementChild?.querySelector('strong')!.textContent === 'PA-00: ' &&
    contact.querySelector('strong')!.textContent === 'PP-87: ' &&
    access.disabled;

  chat.update(gate, true);
  const returnedContact = log.lastElementChild!;
  const returnedAccess =
    returnedContact.querySelector<HTMLButtonElement>('button')!;
  const freshRequestOnReturn =
    log.querySelectorAll('.chat-contact').length === 5 &&
    returnedContact !== closedContact &&
    !returnedAccess.disabled &&
    closedAccess.disabled &&
    log.querySelectorAll('.chat-contact button:enabled').length === 1;

  closedAccess.click();
  retryAccess.click();
  access.click();
  const historicalRequestsStayDisabled = sent.length === 3;

  chat.requestGateAccess();
  ship.position.x = 10000;
  chat.update(gate, false);
  ship.position.x = 0;
  chat.update(gate, false);
  const noHiddenGreeting = log.querySelectorAll('.chat-contact').length === 5;

  chat.update(gate, true);
  const freshRequestAfterCancellation =
    noHiddenGreeting &&
    sent.length === 4 &&
    returnedAccess.disabled &&
    returnedAccess.querySelector(':scope > span')!.textContent ===
      'Access unavailable' &&
    log.querySelectorAll('.chat-contact').length === 6 &&
    log.querySelectorAll('.chat-contact button:enabled').length === 1;

  const observerChat = createChat({
    element: dockHud.element,
    network,
    onTyping: () => {},
  });

  const observerPanel = [...document.querySelectorAll('.chat-panel')].at(-1)!;

  observerChat.update(undefined, true);
  let targetOnlyAccess = !observerPanel.querySelector('.chat-contact button');

  chat.requestGateAccess();

  network.chatMessages = [
    ...network.chatMessages,
    ...[
      jumpGateDialog.closing.at(-1)!,
      jumpGateDialog.closingInterrupted.at(-1)!,
    ].map((text) => ({
      type: 'chat' as const,
      channel: 0,
      sender: gate.name,
      senderRole: 'friendly',
      text,
    })),
  ];

  observerChat.update(undefined, true);
  chat.update(gate, true);
  const warningsKeepAccessPending =
    log.querySelectorAll('.chat-contact').length === 6 &&
    log.querySelectorAll('.chat-contact button:enabled').length === 0 &&
    log.querySelector('.chat-contact:last-of-type button > span')
      ?.textContent === 'Access pending';

  targetOnlyAccess &&=
    !observerPanel.querySelector('.chat-contact button') &&
    observerPanel.textContent!.includes(jumpGateDialog.closing.at(-1)!) &&
    observerPanel.textContent!.includes(
      jumpGateDialog.closingInterrupted.at(-1)!,
    );
  observerChat.update(gate, true);
  const sharedGreeting =
    observerPanel.querySelector('.chat-contact p > span')!.textContent ===
    greeting;

  targetOnlyAccess &&=
    observerPanel.querySelectorAll('.chat-contact button:enabled').length === 1;

  network.chatMessages.push({
    type: 'chat',
    channel: 0,
    sender: gate.name,
    senderRole: 'friendly',
    text: jumpGateDialog.accessGranted.at(-1)!,
  });

  chat.update(gate, true);
  const accessGrantedVariant =
    log.querySelector('.chat-contact:last-of-type button > span')
      ?.textContent === 'Access granted';

  observerChat.update(undefined, true);
  observerChat.update(undefined, true);
  targetOnlyAccess &&=
    observerPanel.querySelectorAll('.chat-contact button:enabled').length === 0;
  observerPanel.parentNode!.removeChild(observerPanel);

  network.sectorName = 'Acamas';
  network.world.entities.clear();

  network.chatMessages = [
    {
      type: 'chat',
      channel: 0,
      sender: 'AP-24',
      senderRole: 'friendly',
      text: 'Welcome to Acamas, Pilot',
    },
  ];

  chat.update(gate, true);
  const sectorHistoryCleared =
    log.childElementCount === 1 &&
    log.textContent === 'AP-24: Welcome to Acamas, Pilot';

  chat.update(gate, true);
  chat.requestGateAccess();
  const staleGateIgnored =
    log.childElementCount === 1 &&
    !log.querySelector('.chat-contact') &&
    sent.length === 5;

  chat.focus();
  chat.update(gate, false);
  chat.requestGateAccess();
  const hiddenAccess = sent.length === 5;

  defaultKeybindings.requestGateAccess.keys = originalAccessKeys;
  const hidden =
    !chat.focus() &&
    !panel.getClientRects().length &&
    document.activeElement !== input;

  dockHud.destroy();
  restoreDialog.forEach((restore) => restore());

  return Object.fromEntries([
    ...Object.entries(checkGateBeams()),
    ['gridPlacement', gridPlacement],
    ['idleWithoutLayoutOrMutations', idleWithoutLayoutOrMutations],
    ['releaseRequiresCargo', releaseRequiresCargo],
    ['releaseRequiresDemand', releaseRequiresDemand],
    ['publicDemandIsNotPersonal', publicDemandIsNotPersonal],
    ['releaseEndsWithDemand', releaseEndsWithDemand],
    ['releaseStopsWithoutDemand', releaseStopsWithoutDemand],
    ['releaseAction', releaseAction],
    ['releaseAllowsModules', releaseAllowsModules],
    ['releaseAllowsOpenedAmmo', releaseAllowsOpenedAmmo],
    ['releaseStopsWhenEmpty', releaseStopsWhenEmpty],
    ['releaseAllowsUnopenedAmmo', releaseAllowsUnopenedAmmo],
    ['reboundReleaseKey', reboundReleaseKey],
    ['onlyHoldModeVisible', onlyHoldModeVisible],
    ['releaseStaysActive', releaseStaysActive],
    ['secondClickStops', secondClickStops],
    ['gateName', gateName],
    ['distantGateSilent', distantGateSilent],
    ['greetingPersonalized', greetingPersonalized],
    ['sharedScroll', sharedScroll],
    ['chronological', chronological],
    ['sectorGreeting', sectorGreeting],
    ['contactKeepsPosition', contactKeepsPosition],
    ['preservesScroll', preservesScroll],
    ['separateGreetings', separateGreetings],
    ['sharedGreeting', sharedGreeting],
    ['accessGrantedVariant', accessGrantedVariant],
    ['noDuplicateGreeting', noDuplicateGreeting],
    ['freshRequestAfterRejection', freshRequestAfterRejection],
    ['freshRequestAfterClosing', freshRequestAfterClosing],
    ['noRepeatedClosingPrompt', noRepeatedClosingPrompt],
    ['freshRequestOnReturn', freshRequestOnReturn],
    ['historicalRequestsStayDisabled', historicalRequestsStayDisabled],
    ['freshRequestAfterCancellation', freshRequestAfterCancellation],
    ['targetOnlyAccess', targetOnlyAccess],
    ['warningsKeepAccessPending', warningsKeepAccessPending],
    ['sectorHistoryCleared', sectorHistoryCleared],
    ['staleGateIgnored', staleGateIgnored],
    ['greetingScrolls', greetingScrolls],
    ['moduleStyle', moduleStyle],
    ['reboundAccessKey', reboundAccessKey],
    ['accessAction', accessAction],
    ['accessPending', accessPending],
    ['accessRejected', accessRejected],
    ['accessDisabled', accessDisabled],
    ['noTargetAccess', noTargetAccess],
    ['hiddenAccess', hiddenAccess],
    ['messageFormat', messageFormat],
    ['roleColors', roleColors],
    ['selfColors', selfColors],
    ['escaped', escaped],
    ['unchanged', unchanged],
    ['global', global],
    ['updated', updated],
    ['actions', actions],
    ['hidden', hidden],
    ['typing', typing.join() === 'true,false,true,false'],
  ]);
};

const { canvas, context } = init();

Object.assign(game, { canvas, ctx: context });

// The standalone docking fixture does not load main.ts, which owns Escape.
window.addEventListener('keydown', (event) => {
  if (
    event.key === 'Escape' &&
    !event.repeat &&
    !document.querySelector('dialog[open]')
  ) {
    event.preventDefault();
    ui.current?.escape();
  }
});

const dockedWorld = createWorld();

addEntity(dockedWorld, player.ship);
const station = new Station({ id: 100, world: dockedWorld });

addEntity(dockedWorld, station);
station.cargoContents = Array.from(
  { length: 300 },
  () =>
    new Item(autogunAmmo, { world: dockedWorld, id: entityId(dockedWorld) }),
);
player.ship.dockedTo = station.id;

setCraftActionDispatcher((ship, action) =>
  ship.applyDockAction(action, player),
);

const baseMission = {
  faction: 'Unicorn Mining Co.',
  minutesLeft: 60,
  progress: '',
  canComplete: false,
  item: '',
};

const missions: MissionOffer[] = [
  {
    ...baseMission,
    id: 'fetch-1',
    kind: 'fetch',
    item: 'gold',
    title: 'Gold requisition',
    shortDescription: 'Mine 8 gold and return to Corral-5.',
    description:
      'Mine 8 gold in Axius and return to Corral-5 in Axius. Use Complete mission or sell the ore in Trade. The reward is in addition to the sale price.',
    sector: 'Axius',
    jumps: 0,
    difficulty: 'Easy',
    reward: 300,
  },
  {
    ...baseMission,
    id: 'bounty-1',
    kind: 'bounty',
    title: 'Bounty: Silas Rook',
    shortDescription: 'Hunt the pirate in the asteroid field.',
    description:
      'The pirate Silas Rook patrols the marked asteroid field in Mentor. Destroy their ship to claim the bounty.',
    sector: 'Mentor',
    jumps: 1,
    difficulty: 'Medium',
    reward: 850,
  },
  {
    ...baseMission,
    id: 'deliver-1',
    kind: 'delivery',
    item: 'supplies',
    title: 'Mining supplies',
    shortDescription: 'Deliver to Corral-6. 8 cargo slots.',
    description: [
      'The mining crew at Corral-6 in Mentor needs fresh drill heads before its next shift.',
      'Deliver the supplies to Corral-6 at 11736 / -6591. Accepting uses 8 cargo slots. Keep the full shipment together.',
      'Sell the shipment through Missions or Trade. The mining crew pays the reward on receipt of the full shipment.',
    ].join('\n\n'),
    cargoSlots: 8,
    sector: 'Mentor',
    jumps: 1,
    difficulty: 'Medium',
    reward: 430,
  },
  {
    ...baseMission,
    id: 'survey-1',
    kind: 'survey',
    title: 'Field survey',
    shortDescription: 'Scan 8 asteroids in the marked field.',
    description:
      'Fly within 100m of the field center at −7,190 / −4,060 in Dolon. Scan the 8 marked asteroids with your searchlight, then return to Corral-5.',
    sector: 'Dolon',
    jumps: 2,
    difficulty: 'Hard',
    reward: 650,
  },
  {
    ...baseMission,
    id: 'clear-1',
    kind: 'clear',
    title: 'Clear shipping lane',
    shortDescription: 'Destroy 8 whole asteroids.',
    description:
      'Clear 8 whole asteroids from the marked field between Corral-5 and the jump gate in Axius. Each asteroid counts once, when its last piece is destroyed.',
    sector: 'Axius',
    jumps: 0,
    difficulty: 'Easy',
    reward: 200,
  },
  {
    ...baseMission,
    id: 'courier-1',
    kind: 'delivery',
    item: 'diamond',
    title: 'Courier diamond',
    shortDescription: 'Take a diamond to Corral-6.',
    description: 'The assay office needs the exact diamond issued here.',
    cargoSlots: 1,
    sector: 'Mentor',
    jumps: 1,
    difficulty: 'Medium',
    reward: 230,
  },
];

let availableMissions = missions.slice(0, 5);

export const missionBatch = (...ids: string[]) => {
  availableMissions = missions.filter(({ id }) => ids.includes(id));
  missionState.offers = availableMissions;
  ui.current.update();
};

setMissionActionDispatcher(({ command, missionId }) => {
  const active = missionState.active;
  const index = active.findIndex((mission) => mission.id === missionId);

  if (command === 'ACCEPT') {
    const offer = availableMissions.find(
      (mission) => mission.id === missionId,
    )!;

    availableMissions = availableMissions.filter((entry) => entry !== offer);
    const cargo = Array.from(
      { length: offer.cargoSlots ?? 0 },
      () => new Item(offer.item === 'diamond' ? diamond : supplies),
    );

    active.unshift({
      ...offer,
      minutesLeft: 46,
      targets: cargo.map(({ id }) => id),
      progress: cargo.length
        ? 'Deliver to Corral-6 in Mentor - 1 jump'
        : offer.shortDescription,
    });

    player.ship.cargoContents.push(...cargo);
  } else if (command === 'TRACK') {
    active.unshift(...active.splice(index, 1));
  } else if (command === 'ABANDON' || command === 'COMPLETE') {
    const [removed] = active.splice(index, 1);

    if (removed.kind === 'delivery') {
      player.ship.cargoContents = player.ship.cargoContents.filter(
        (object) => !removed.targets?.includes(object.id),
      );
    }
  }

  missionState.offers = availableMissions;
  missionState.busy = false;
});

export const setMissionTick = (tick: number) => {
  player.ship.world!.tick = tick;
  ui.current.update();
};

export const readyMission = (missionId: string) => {
  const mission = missionState.active.find(({ id }) => id === missionId)!;

  mission.canComplete = true;
  mission.progress = 'Ready to complete at this station';
  ui.current.update();
};

export const missionStatus = (busy: boolean, error = '') => {
  missionState.busy = busy;
  missionState.error = error;
  ui.current.update();
};

setHangarActionDispatcher(({ command, shipId, value }) => {
  const ship = player.ships.find((ship) => ship.id === shipId);

  if (command === 'LIST') {
    hangarState.shipsForSale = corralShipOffers;
  } else if (command === 'BUY' || command === 'SPECIAL') {
    const offer = corralShipOffers.find((offer) => offer.ship === value)!;

    const ship = createPlayerShip(player.ship.world!, {
      shipType: value as ShipId,
    });

    const previous = player.ship;

    ship.dockedTo = station.id;

    if (command === 'SPECIAL') {
      player.credits = 0;
      player.ships.splice(0, player.ships.length, ship);
    } else {
      player.credits -= offer.price;
      player.ships.unshift(ship);
    }

    player.berth = undefined;

    if (!player.ships.includes(previous)) previous.remove();
  } else if (ship) {
    if (command === 'RENAME') ship.name = value;

    if (command === 'PILOT') {
      player.ships = [ship, ...player.ships.filter((owned) => owned !== ship)];
    }

    if (command === 'SELL') {
      player.credits +=
        shipSpecsById.get((ship.definitionId || 'mustang') as ShipId)!.price +
        ship.mounts.reduce(
          (sum, mount) => sum + (mount.module ? mount.module.price : 0),
          0,
        ) +
        ship.cargoContents.reduce(
          (sum, object) => sum + (object.price || 0),
          0,
        ) -
        ship.repairCost() -
        ship.mounts.reduce((sum, mount) => sum + ship.repairCost(mount), 0) -
        ship.refuelCost;
      player.ships = player.ships.filter((owned) => owned !== ship);

      if (!player.ships.length) {
        ship.mounts.forEach((mount) => {
          if (mount.module) ship.fit(0, mount);
        });

        ship.cargoContents = [];
        player.berth = ship;
      }
    }

    if (command === 'REFUEL') {
      ship.applyDockAction({ action: 'refuel' }, player);
    }

    if (command === 'PAINT') {
      ship.applyDockAction({ action: 'paint', paint: Number(value) }, player);
    }

    if (command === 'REPAIR') {
      ship.applyDockAction({ action: 'repair' }, player);

      ship.mounts.forEach((mount, index) => {
        if (mount.module) {
          ship.applyDockAction(
            { action: 'repair', mount: index, moduleId: mount.module.id },
            player,
          );
        }
      });
    }
  }

  hangarState.busy = false;
});

export const hangarTestState = () => [
  player.ships.map((ship) => [ship.id, ship.name]),
  player.ships.length ? player.ship.id : 0,
  player.credits,
];

export const fundHangar = () => {
  player.credits = 100000;
  ui.current.update();
};

export const impoverishHangar = () => {
  player.credits = 123;
  player.ship.fuel = 0;
  ui.current.update();
};

export const hangarStatus = (busy: boolean, error = '') => {
  hangarState.busy = busy;
  hangarState.error = error;
  ui.current.update();
};

export const damageHangarShip = () => {
  const ship = player.ship;

  ship.fuel = 1;
  const health = ship.hullHealth;

  health[0] = 2;
  ship.hullHealth = health;
  ship.mounts.find((mount) => mount.module)!.health = 1;
  ui.current.update();
  return (
    ship.repairCost() +
    ship.mounts.reduce((sum, mount) => sum + ship.repairCost(mount), 0) +
    ship.refuelCost
  );
};

export const dock = () => syncDockedUi({ ship: player.ship, available: true });

export const reopenDock = () => {
  ui.clear();
  syncDockedUi({ ship: player.ship, available: true });
};

export const ammoShip = () => {
  const ship = createPlayerShip(player.ship.world!, { shipType: 'courser' });

  addEntity(ship.world!, ship);
  ship.dockedTo = station.id;
  player.ships.unshift(ship);
  player.credits = 10000;
  station.cargoContents.push(new Item(autogunAmmo));
  reopenDock();
};

export const alternateAmmo = () => {
  const ammo = { ...autogunAmmo, resource: 999, price: 7 };
  const cannon = player.ship.mounts[0].module;

  if (!cannon) throw new Error('Cannon not fitted');

  cannon.ammo = ammo;
  station.cargoContents.push(new Item(ammo));
  ui.current.update();
};

export const ammoState = () => [
  player.credits,
  player.ship.cargoContents.map((object) => object.resource),
];

export const inspect = () => [
  player.credits,
  player.ship.cargoContents.length,
  player.ship.mounts[0].module instanceof Autogun,
  Boolean(player.ship.launchRequested),
];

export const beamLaser = () => {
  const module = new Laser();

  player.ship.cargoContents.push(module);
  ui.current.update();
  return module.price;
};

export const replaceTradeCargo = () => {
  for (const craft of [player.ship, station]) {
    craft.cargoContents = craft.cargoContents.map((entity) =>
      cloneEntity({ entity }),
    );
  }

  ui.current.update();
};

export const tradeCargo = () => {
  player.ship.cargoContents.push(new Item(diamond));
  ui.current.update();
};

export const tradeNavigationLayout = () => {
  const cargo = player.ship.cargoContents;
  const stock = station.cargoContents;

  player.ship.cargoContents = [
    new Item(gold),
    new Item(opal),
    new Laser(),
    new Item(autogunAmmo),
  ];
  station.cargoContents = [amethyst, diamond, gold, opal, autogunAmmo].map(
    (spec) => new Item(spec),
  );
  ui.current.update();

  return () => {
    player.ship.cargoContents = cargo;
    station.cargoContents = stock;
    ui.current.update();
  };
};

export const damage = () => {
  player.ship.mounts[0].health = 1;
  ui.current.update();
};

export const refresh = () => ui.current?.update();

export const instrumentPowerRemoval = () => {
  const ship = player.ship;
  const mount = ship.mounts.find(
    ({ module }) => module && module.behavior === 'powerPlant',
  );

  if (!mount?.module) throw new Error('Power plant not fitted');

  const powerPlant = mount.module;
  const values = () =>
    [
      '[data-instrument-mass]',
      '[data-instrument-speed]',
      '[data-instrument-acceleration]',
      '[data-instrument-turn]',
      '[data-instrument-storage]',
    ].map((selector) => document.querySelector(selector)!.textContent!.trim());
  const before = values();

  ship.fit(0, mount);
  ui.current.update();
  const removed = values();

  ship.fit(powerPlant, mount);
  ui.current.update();
  return [before, removed, values()];
};

let restoreInstrumentPower = () => {};

export const beginInstrumentPreview = () => {
  const ship = player.ship;
  const index = ship.mounts.findIndex(
    ({ module }) => module && module.behavior === 'powerPlant',
  );
  const mount = ship.mounts[index];

  if (!mount?.module) throw new Error('Power plant not fitted');

  const original = mount.module;

  ship.fit(0, mount);
  restoreInstrumentPower = () => ship.fit(original, mount);
  ui.current.update();
  return index;
};

export const endInstrumentPreview = () => {
  restoreInstrumentPower();
  ui.current.update();
};

let activityCount = 0;
let stopActivity: () => void;

export const watchDockActivity = () => {
  stopActivity = initKeys({ onActivity: () => activityCount++ });
  setMenuInput(true);
};

export const dockActivityState = () => [
  activityCount,
  packPlayerInput(playerInput),
];

export const stopDockActivity = () => {
  stopActivity();
  setMenuInput(false);
};

const observedPreview = { ship: player.ship };

export const watchDockPreview = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  // oxlint-disable-next-line typescript/unbound-method
  const updateModules = Ship.prototype.updateModules;

  Ship.prototype.updateModules = function (dt) {
    observedPreview.ship = this;
    updateModules.call(this, dt);
  };

  ui.current.update();
  await new Promise(requestAnimationFrame);
};

export const fittingPreviewState = () => {
  const ship = observedPreview.ship;
  const mount = ship.mounts[0];
  const segments = ship.segmentsAtMount(mount);

  return [
    mount.module ? mount.module.definitionId : null,
    segments.some((segment) => segment.active),
    Math.max(0, ...segments.map((segment) => segment.activationProgress)),
  ];
};

export const transactionState = () => [
  player.credits,
  player.ship.mounts.map((mount) => (mount.module ? mount.module.id : null)),
  player.ship.cargoContents.map((object) => object.id),
  station.cargoContents.map((object) => object.id),
];

export const navigationState = () => [
  transactionState(),
  player.ship.fuel,
  player.ship.shades,
  player.ship.hullHealth,
  player.ship.moduleStates,
  player.ship.cargoContents.map((object) => [
    object.id,
    object.health,
    object.shades,
  ]),
  player.unlockedPaints,
  Boolean(player.ship.launchRequested),
];

export const fillCargo = () => {
  while (player.ship.cargoContents.length < player.ship.cargoSpace) {
    player.ship.cargoContents.push(new Item(diamond));
  }

  ui.current.update();
};

export const moduleStock = () => {
  const modules = [new Laser(), new Laser()];

  station.cargoContents.push(...modules);
  ui.current.update();
  return modules.map((module) => module.id);
};

export const withdrawStock = (id: number) => {
  station.cargoContents = station.cargoContents.filter(
    (object) => object.id !== id,
  );
  ui.current.update();
};

export const rejectPurchase = (id: number) => {
  const object = player.ship.modules.find((object) => object.id === id);

  if (!object) throw new Error('Purchased module not found');

  if (object.mount) player.ship.fit(0, object.mount);

  player.ship.cargoContents = player.ship.cargoContents.filter(
    (entry) => entry !== object,
  );
  player.credits += object.price;
  ui.current.update();
};

export const previewState = () =>
  player.ship.moduleStates.map((module) => module.segments);

export const damageHull = () => {
  const health = player.ship.hullHealth;

  health[0] = Math.min(2, player.ship.hullSegments[0].health / 2);
  player.ship.hullHealth = health;
  ui.current.update();
};

export const hullState = () => [
  player.ship.hullHealth[0],
  player.ship.hullSegments[0].health,
];

export const weaponDetailData = () => {
  const plasma: typeof Module = PlasmaAccelerator;

  return [
    moduleMaximumHealth(Laser),
    moduleMaximumHealth(plasma),
    plasma.projectile?.explosion?.radius || 0,
  ];
};

export const showroomActivation = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  // oxlint-disable-next-line typescript/unbound-method
  const activate = Ship.prototype.setSegmentActive;
  const states: [boolean, boolean, number][] = [];
  const before = JSON.stringify(player.ship.moduleStates);

  Ship.prototype.setSegmentActive = function (segment, active) {
    states.push([
      Boolean(segment.hull),
      segment.module.definitionId === 'searchLight',
      active,
    ]);
    activate.call(this, segment, active);
  };

  try {
    document
      .querySelector<HTMLButtonElement>('.dock-row[value="offer:arrow"]')
      .click();

    return [
      states.some(([hull, light, active]) => !hull && !light && active === 1),
      states.every(
        ([hull, light, active]) => active === (hull || light ? 0 : 1),
      ),
      states.some(([, light]) => light),
      before === JSON.stringify(player.ship.moduleStates),
    ];
  } finally {
    Ship.prototype.setSegmentActive = activate;
  }
};

export const shipThumbnailRendering = async () => {
  const { renderingLayers } = await import('../../src/specs/rendering-layers');
  const { Ship } = await import('../../src/client/objects/ship');
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const target = document.createElement('canvas');
  const source = player.ship;
  const before = JSON.stringify([source.rotation, source.moduleStates]);
  const context = game.ctx;
  const scale = game.scale;
  // oxlint-disable-next-line typescript/unbound-method
  const render = Ship.prototype.render;
  const rotations: number[] = [];
  const flares: number[] = [];
  const inactive: number[] = [];
  let glow = false;

  target.style.width = target.style.height = '48px';
  document.body.append(target);

  Ship.prototype.render = function (options) {
    rotations.push(this.rotation);
    glow ||=
      options?.zIndex === renderingLayers.glowBelowShips ||
      options?.zIndex === renderingLayers.glowAboveShips;

    this.segments.forEach((segment) => {
      (segment.flareSize ? flares : inactive).push(segment.activationProgress);
    });

    render.call(this, options);
  };

  try {
    shipPreview.shipThumbnail(target, source);
    const calls = rotations.length;
    const image = target.toDataURL();

    shipPreview.shipThumbnail(target, source);
    const cached = calls === rotations.length;

    target.style.width = target.style.height = '64px';
    shipPreview.shipThumbnail(target, source);
    return [
      calls > 0 && rotations.every((rotation) => rotation === -Math.PI / 4),
      cached,
      image !== target.toDataURL(),
      before === JSON.stringify([source.rotation, source.moduleStates]),
      game.ctx === context && game.scale === scale,
      flares.length > 0 && flares.every((progress) => progress === 1),
      inactive.every((progress) => progress === 0),
      !glow,
    ];
  } finally {
    Ship.prototype.render = render;
    target.parentElement.removeChild(target);
  }
};

export const previewEquivalence = async () => {
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const target = document.createElement('canvas');
  const request = window.requestAnimationFrame;
  const cancel = window.cancelAnimationFrame;
  const frames = new Map<number, FrameRequestCallback>();
  let nextFrame = 0;

  target.style.width = target.style.height = '512px';
  document.body.append(target);

  window.requestAnimationFrame = (callback) => {
    frames.set(++nextFrame, callback);
    return nextFrame;
  };

  window.cancelAnimationFrame = (id) => {
    frames.delete(id);
  };

  const preview = shipPreview.createShipPreview(target);
  const ship = player.ship;
  const snapshot: ShipPreview = [
    ship.definitionId,
    paintColors.findIndex((shades) => shades === ship.shades),
    ship.hullHealth,
    ship.moduleStates
      .filter((module) => module.mount >= 0)
      .map((module) => [
        module.type,
        module.mount,
        paintColors.findIndex((shades) => shades === module.shades),
        module.health ?? null,
      ]),
  ];

  const draw = () => {
    const pending = [...frames.values()];

    frames.clear();
    pending.forEach((callback) => callback(16));
    return target.toDataURL();
  };

  try {
    preview.update(ship);
    const live = draw();

    preview.update(snapshot);
    const saved = draw();
    const idle = !frames.size;

    preview.update(ship, { mount: 0 });
    draw();
    const animated = !!frames.size;

    preview.destroy();
    return [live === saved, idle, animated, !frames.size];
  } finally {
    preview.destroy();
    window.requestAnimationFrame = request;
    window.cancelAnimationFrame = cancel;
    document.body.removeChild(target);
  }
};

export const itemPreviewFraming = async () => {
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const target = document.createElement('canvas');

  target.style.width = target.style.height = '160px';
  document.body.append(target);

  const bodyBounds = () => {
    const pixels = target
      .getContext('2d')!
      .getImageData(0, 0, target.width, target.height).data;
    const xs: number[] = [],
      ys: number[] = [];

    for (let index = 0; index < pixels.length; index += 4) {
      if (
        pixels[index] > 200 &&
        pixels[index + 1] < 100 &&
        pixels[index + 2] < 100 &&
        pixels[index + 3] > 200
      ) {
        const pixel = index / 4;

        xs.push(pixel % target.width);
        ys.push(Math.floor(pixel / target.width));
      }
    }

    return [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  };

  try {
    const spec = {
      resource: 999,
      name: 'Preview fixture',
      points: [
        [-5, -3],
        [5, -3],
        [5, 3],
        [-5, 3],
      ],
      shades: ['#f00', '#f00', '#00f'],
    };

    shipPreview.itemThumbnail(target, spec);
    const plain = bodyBounds();

    shipPreview.itemThumbnail(target, { ...spec, resource: 1000, glint: true });
    const sparkle = bodyBounds();
    const pixels = target
      .getContext('2d')!
      .getImageData(0, 0, target.width, target.height).data;
    const clipped = Array.from(
      { length: target.width },
      (_, index) => index,
    ).some((index) =>
      [
        index,
        index * target.width,
        index * target.width + target.width - 1,
        (target.height - 1) * target.width + index,
      ].some((pixel) => pixels[pixel * 4 + 3] > 0),
    );

    shipPreview.itemThumbnail(target, {
      ...spec,
      resource: 1001,
      lines: [
        [
          [-2, -10],
          [2, -10],
        ],
      ],
    });

    const strokes = bodyBounds();
    const topEdge = target
      .getContext('2d')!
      .getImageData(0, 0, target.width, 1).data;

    return [
      [plain, sparkle, strokes].every(
        ([left, right, top, bottom]) =>
          Math.abs((left + right + 1) / 2 - target.width / 2) < 1 &&
          Math.abs((top + bottom + 1) / 2 - target.height / 2) < 1,
      ),
      sparkle[1] - sparkle[0] < plain[1] - plain[0],
      !clipped,
      strokes[1] - strokes[0] < plain[1] - plain[0] &&
        !topEdge.some((value, index) => index % 4 === 3 && value > 0),
    ];
  } finally {
    document.body.removeChild(target);
  }
};

export const previewOcclusion = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  const { renderingLayers } = await import('../../src/specs/rendering-layers');
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const target = document.createElement('canvas');
  const descriptors = Object.getOwnPropertyDescriptors(Ship.prototype);
  const request = window.requestAnimationFrame;
  let draw: FrameRequestCallback;

  target.style.width = target.style.height = '64px';
  document.body.append(target);

  window.requestAnimationFrame = (callback) => {
    draw = callback;
    return 0;
  };

  Ship.prototype.render = function ({ zIndex } = {}) {
    const ctx = game.ctx;
    const hull = (index: number) =>
      this.segments.some(
        (segment) =>
          segment.hull && segment.module === this.hullSegments[index],
      );
    const selectedModule = this.segments.some(
      (segment) => segment.mount === this.mounts[0],
    );

    ctx.resetTransform();

    if (zIndex === renderingLayers.modulesBelowShipHull && selectedModule) {
      ctx.fillStyle = '#f0f';
      ctx.fillRect(8, 8, 32, 32);
    }

    if (zIndex === renderingLayers.shipHull) {
      if (hull(0)) {
        ctx.fillStyle = '#0f0';
        ctx.fillRect(20, 8, 12, 32);
      }

      if (hull(2)) {
        ctx.fillStyle = '#00f';
        ctx.fillRect(20, 20, 12, 12);
      }

      if (hull(1)) {
        ctx.fillStyle = '#fff';
        ctx.fillRect(40, 8, 12, 12);
      }
    }

    if (zIndex === renderingLayers.modulesAboveShipHull && selectedModule) {
      ctx.fillStyle = '#0ff';
      ctx.fillRect(20, 34, 12, 6);
    }
  };

  const preview = shipPreview.createShipPreview(target);

  try {
    preview.update(player.ship, { hull: 1 });
    draw(16);
    return [
      [10, 10],
      [24, 12],
      [24, 24],
      [44, 12],
      [24, 36],
      [56, 56],
    ].map(([x, y]) =>
      Array.from(target.getContext('2d').getImageData(x, y, 1, 1).data),
    );
  } finally {
    preview.destroy();

    Object.defineProperties(Ship.prototype, descriptors);
    window.requestAnimationFrame = request;
    document.body.removeChild(target);
  }
};

export const moduleLineWidths = async () => {
  const { Module } = await import('../../src/client/objects/modules/module');
  const { examplePowerPlant } =
    await import('../../src/specs/modules/core/power-plants/example-power-plant');

  const shades = ['#111', '#222', '#fff'];

  const part = {
    outline: true,
    points: [
      [0, 0],
      [10, 0],
      [0, 10],
    ],
    lines: [
      [
        [1, 1],
        [5, 1],
      ],
    ],
  };

  const spec = { ...examplePowerPlant, shades, model: [part] };
  const module = new Module({ shades });
  const normal = Module.createModel(spec);

  const custom = Module.createModel({
    ...spec,
    model: [{ ...part, lineWidth: 1.25 }],
  });

  const context = document.createElement('canvas').getContext('2d')!;
  const previous = game.ctx;
  const widths: number[] = [];

  context.lineWidth = 4;

  context.stroke = () => {
    widths.push(context.lineWidth);
  };

  game.ctx = context;

  try {
    module.render({ segment: normal[0], markingsRotation: 0 });
    const inherited = widths.splice(0);

    module.render({ segment: custom[0], markingsRotation: 0 });
    return [inherited, widths, context.lineWidth];
  } finally {
    game.ctx = previous;
  }
};

export const previewInsideHull = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  const { renderingLayers } = await import('../../src/specs/rendering-layers');
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const { moduleTypesById } = await import('../../src/client/objects/modules');
  const source = createPlayerShip(createWorld());
  const mount = source.mounts.findIndex(
    ({ module }) => module && module.definitionId === 'powerPlant2E',
  );
  const hull = source.hullSegments.indexOf(source.mounts[mount].hull.module);
  const target = document.createElement('canvas');
  const descriptors = Object.getOwnPropertyDescriptors(Ship.prototype);
  const request = window.requestAnimationFrame;
  let draw: FrameRequestCallback;

  target.style.width = target.style.height = '64px';
  document.body.append(target);

  window.requestAnimationFrame = (callback) => {
    draw = callback;
    return 0;
  };

  Ship.prototype.render = function ({ zIndex } = {}) {
    const ctx = game.ctx;
    const sameHullModule = this.segments.some(
      (segment) =>
        segment.mount &&
        segment.mount.hull.module === this.hullSegments[hull] &&
        segment.module.definitionId !== 'powerPlant2E',
    );
    const otherHullModule = this.segments.some(
      (segment) =>
        segment.mount && segment.mount.hull.module !== this.hullSegments[hull],
    );

    ctx.resetTransform();

    if (
      zIndex === renderingLayers.modulesInsideShipHull &&
      this.segments.some(
        (segment) =>
          segment.mount && segment.module.definitionId === 'powerPlant2E',
      )
    ) {
      ctx.fillStyle = '#f00';
      ctx.fillRect(8, 8, 24, 32);
    }

    if (
      zIndex === renderingLayers.shipHull &&
      this.segments.some(
        (segment) => segment.hull && segment.module !== this.hullSegments[hull],
      )
    ) {
      ctx.fillStyle = '#00f';
      ctx.fillRect(28, 16, 8, 8);
    }

    if (
      zIndex === renderingLayers.shipHull &&
      this.segments.some(
        (segment) => segment.hull && segment.module === this.hullSegments[hull],
      )
    ) {
      ctx.fillStyle = '#0f0';
      ctx.fillRect(20, 8, 20, 32);
    }

    if (zIndex === renderingLayers.modulesBelowShipHull && sameHullModule) {
      ctx.fillStyle = '#0ff';
      ctx.fillRect(44, 24, 8, 8);
    }

    if (zIndex === renderingLayers.modulesAboveShipHull) {
      if (sameHullModule) {
        ctx.fillStyle = '#00f';
        ctx.fillRect(44, 44, 8, 8);
      }

      if (otherHullModule) {
        ctx.fillStyle = '#f0f';
        ctx.fillRect(52, 8, 8, 8);
      }
    }
  };

  const preview = shipPreview.createShipPreview(target);
  const pixels = () =>
    [
      [12, 12],
      [24, 12],
      [38, 12],
      [46, 26],
      [46, 46],
      [54, 12],
      [30, 18],
    ].map(([x, y]) =>
      Array.from(target.getContext('2d').getImageData(x, y, 1, 1).data),
    );

  try {
    preview.update(source, { hull, mount });
    draw(16);
    const selected = pixels();

    source.fit(0, source.mounts[mount]);

    preview.update(source, {
      hull,
      mount,
      candidate: moduleTypesById.get('powerPlant2E'),
    });

    draw(32);
    const candidate = pixels();

    preview.update(source, { hull });
    draw(48);
    return [selected, candidate, pixels()];
  } finally {
    preview.destroy();
    Object.defineProperties(Ship.prototype, descriptors);
    window.requestAnimationFrame = request;
    document.body.removeChild(target);
  }
};

export const setFuel = (fuel: number | 'full', credits: number) => {
  player.ship.fuel = fuel === 'full' ? player.ship.fuelCapacity : fuel;
  player.credits = credits;
  ui.current.update();
};

export const fuelState = () => [
  player.ship.fuel,
  player.credits,
  player.ship.fuelCapacity,
  player.ship.refuelCost,
];

export { clearNotifications, saveHideUi };

export const showSaleAfterWarning = () => {
  showNotification({ heading: 'Warning', type: 'warning' });

  showNotification({
    heading: 'Cargo Hatch',
    surtitle: 'Sold:',
    creditChange: 120,
    type: 'success',
  });
};

export const showNotificationSamples = (countdown = false) => {
  showNotification({ heading: 'Warning', type: 'warning' });
  showNotification({ heading: 'Alert', type: 'alert' });

  showNotification({
    heading: 'AWAY TOO LONG',
    description: 'Reload to reconnect',
    type: 'alert',
    centered: true,
    countdown,
  });
};

export const collectMessageNotification = () => {
  const paints = player.unlockedPaints.slice();

  player.unlockedPaints.splice(
    0,
    paints.length,
    ...paints.filter((paint) => paint !== colors.cyan),
  );

  try {
    readSlate({ message: 'X 1,200 - Y 400', unlock: 'CYAN' });
  } finally {
    player.unlockedPaints.splice(0, player.unlockedPaints.length, ...paints);
  }
};

export const previewAutogunAudio = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  const audioContext = await import('../../src/client/audio/audio-context');
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const { preloadSound, unlockAudio } =
    await import('../../src/client/audio/sound-loader');

  await preloadSound();
  await unlockAudio();

  const target = document.createElement('canvas');
  const request = window.requestAnimationFrame;
  const cancel = window.cancelAnimationFrame;
  // oxlint-disable-next-line typescript/unbound-method
  const start = AudioBufferSourceNode.prototype.start;
  // oxlint-disable-next-line typescript/unbound-method
  const stop = AudioBufferSourceNode.prototype.stop;
  const frames = new Map<number, FrameRequestCallback>();
  const started: AudioBufferSourceNode[] = [];
  const stopped: AudioBufferSourceNode[] = [];
  let nextFrame = 0;
  let time = 0;

  target.style.width = target.style.height = '128px';
  document.body.append(target);

  window.requestAnimationFrame = (callback) => {
    frames.set(++nextFrame, callback);
    return nextFrame;
  };

  window.cancelAnimationFrame = (id) => {
    frames.delete(id);
  };

  AudioBufferSourceNode.prototype.start = function (...args) {
    started.push(this);
    return start.apply(this, args);
  };

  AudioBufferSourceNode.prototype.stop = function (...args) {
    stopped.push(this);
    return stop.apply(this, args);
  };

  const draw = (count: number) => {
    for (let index = 0; index < count; index++) {
      const pending = [...frames.values()];

      frames.clear();
      time += 16;
      pending.forEach((callback) => callback(time));
    }
  };

  const waitForSound = async (played: () => boolean) => {
    const deadline = performance.now() + 4000;

    // The preview uses simulated frames, but audio prepares buffers in real idle tasks.
    while (!played() && performance.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 16));
      draw(1);
    }
  };

  const source = new Ship();
  const gunMount = source.mounts.findIndex(({ fits }) =>
    fits.includes(Autogun),
  );
  const turretMount = source.mounts.findIndex(({ fits }) =>
    fits.includes(AutogunTurret),
  );
  let preview = shipPreview.createShipPreview(target);

  try {
    source.fit(new Autogun(), source.mounts[gunMount]);
    preview.update(source, { mount: gunMount });
    draw(110);
    await waitForSound(() => started.some((node) => node.loop));
    const fittedMotor = started.find((node) => node.loop);

    // Headless browsers can report a running audio context without advancing
    // its clock. Advance it explicitly to exercise the click scheduler.
    const context = audioContext.audio;

    if (!context) throw new Error('Audio context was not created');
    const audioTime = context.currentTime;

    Object.defineProperty(context, 'currentTime', {
      configurable: true,
      get: () => audioTime + 0.25,
    });

    draw(1);
    await waitForSound(() => started.some((node) => !node.loop));
    const fittedClick = started.some((node) => !node.loop);

    delete (context as unknown as { currentTime?: number }).currentTime;

    source.fit(0, source.mounts[gunMount]);
    preview.update(source, { mount: turretMount, candidate: AutogunTurret });
    draw(110);
    const candidateMotor = started.filter((node) => node.loop).at(-1);
    const fittedStopped = !!fittedMotor && stopped.includes(fittedMotor);

    target.style.display = 'none';
    draw(1);
    const hiddenStopped = !!candidateMotor && stopped.includes(candidateMotor);

    target.style.display = '';
    preview.update(source, { mount: turretMount, candidate: AutogunTurret });
    draw(2);
    const resumedMotor = started.filter((node) => node.loop).at(-1);

    preview.update(source, { mount: -1 });
    const unselectedStopped = !!resumedMotor && stopped.includes(resumedMotor);

    preview.update(source, { mount: turretMount, candidate: AutogunTurret });
    draw(2);
    const reselectedMotor = started.filter((node) => node.loop).at(-1);

    preview.destroy();
    const destroyed = !!reselectedMotor && stopped.includes(reselectedMotor);
    const beforePlasma = started.filter((node) => !node.loop).length;

    preview = shipPreview.createShipPreview(target);
    preview.update(source, { mount: gunMount, candidate: PlasmaAccelerator });
    draw(220);
    await waitForSound(
      () => started.filter((node) => !node.loop).length > beforePlasma,
    );
    const plasmaBeeps = started.filter((node) => !node.loop).length;

    return [
      !!fittedMotor,
      fittedClick,
      fittedStopped,
      !!candidateMotor && candidateMotor !== fittedMotor,
      hiddenStopped,
      !!resumedMotor && resumedMotor !== candidateMotor,
      unselectedStopped,
      !!reselectedMotor && reselectedMotor !== resumedMotor,
      destroyed,
      plasmaBeeps > beforePlasma,
    ];
  } finally {
    preview.destroy();

    if (audioContext.audio) {
      delete (audioContext.audio as unknown as { currentTime?: number })
        .currentTime;
    }

    AudioBufferSourceNode.prototype.start = start;
    AudioBufferSourceNode.prototype.stop = stop;
    window.requestAnimationFrame = request;
    window.cancelAnimationFrame = cancel;
    document.body.removeChild(target);
  }
};

export const previewStability = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const target = document.createElement('canvas');
  const request = window.requestAnimationFrame;
  const cancel = window.cancelAnimationFrame;
  // oxlint-disable-next-line typescript/unbound-method
  const updateModules = Ship.prototype.updateModules;
  const frames = new Map<number, FrameRequestCallback>();
  let nextFrame = 0;
  const observed = { ship: undefined as InstanceType<typeof Ship> };

  target.style.width = target.style.height = '512px';
  document.body.append(target);

  window.requestAnimationFrame = (callback) => {
    frames.set(++nextFrame, callback);
    return nextFrame;
  };

  window.cancelAnimationFrame = (id) => {
    frames.delete(id);
  };

  Ship.prototype.updateModules = function (dt) {
    observed.ship = this;
    updateModules.call(this, dt);
  };

  const preview = shipPreview.createShipPreview(target);
  const source = new Ship();
  const fitted = new Autogun();

  source.fit(fitted, source.mounts[0]);

  const draw = (time: number) => {
    const pending = [...frames.values()];

    frames.clear();
    pending.forEach((callback) => callback(time));
  };

  try {
    preview.update(source, { mount: 0 });

    for (let time = 16; time <= 128; time += 16) draw(time);
    const clone = observed.ship;
    const segment = clone.segmentsAtMount(clone.mounts[0])[0];
    const progress = segment.activationProgress;

    fitted.chargeCooldown = 1;
    source.segmentsAtMount(source.mounts[0])[0].activationProgress = 0.8;
    source.cargoContents.push(new Laser());
    preview.update(source, { mount: 0 });
    draw(144);
    const transientStable =
      observed.ship === clone && segment.activationProgress >= progress;

    source.shades = paintColors[0];
    fitted.shades = paintColors[3];
    source.mounts[0].health = 1;
    const hull = source.hullHealth;

    hull[0] = 2;
    source.hullHealth = hull;
    const before = segment.activationProgress;

    preview.update(source, { mount: 0 });
    draw(160);
    const visualStable =
      observed.ship === clone &&
      segment.activationProgress >= before &&
      clone.shades === source.shades &&
      clone.mounts[0].health === 1 &&
      clone.hullHealth[0] === 2;

    source.fit(new Laser(), source.mounts[0]);
    preview.update(source, { mount: 0 });
    draw(176);
    const changedLoadout =
      observed.ship !== clone &&
      observed.ship.mounts[0].module instanceof Laser;

    let time = 192;

    const committedFittings = [false, true].flatMap((owned) =>
      [false, true].map((deployed) => {
        const source = new Ship();
        const ownedCandidate = owned
          ? new Laser({ shades: paintColors[2] })
          : undefined;
        const candidate = ownedCandidate || Laser;

        preview.update(source, { mount: 0, candidate });

        for (let frame = 0; frame < (deployed ? 50 : 8); frame++) {
          draw((time += 16));
        }

        const clone = observed.ship;
        const module = clone.mounts[0].module;
        const segments = clone.segmentsAtMount(clone.mounts[0]);
        const progress = segments.map((segment) => segment.activationProgress);

        source.fit(ownedCandidate || new Laser(), source.mounts[0]);
        preview.update(source, { mount: 0 });
        draw((time += 16));
        preview.update(source, { mount: 0 });
        draw((time += 16));

        return (
          progress.some((value) => value > 0) &&
          (!deployed || progress.every((value) => value === 1)) &&
          observed.ship === clone &&
          clone.mounts[0].module === module &&
          segments.every(
            (segment, index) =>
              clone.segmentsAtMount(clone.mounts[0])[index] === segment &&
              segment.active === 1 &&
              segment.activationProgress >= progress[index],
          )
        );
      }),
    );

    return [
      progress > 0,
      transientStable,
      visualStable,
      changedLoadout,
      ...committedFittings,
    ];
  } finally {
    preview.destroy();
    Ship.prototype.updateModules = updateModules;
    window.requestAnimationFrame = request;
    window.cancelAnimationFrame = cancel;
    document.body.removeChild(target);
  }
};

export const previewEmptyCanvas = async () => {
  const { Ship } = await import('../../src/client/objects/ship');
  const { default: shipPreview } =
    await import('../../src/client/ui/dom/ship-preview');
  const target = document.createElement('canvas');
  const request = window.requestAnimationFrame;
  const cancel = window.cancelAnimationFrame;
  const Observer = window.ResizeObserver;
  // oxlint-disable-next-line typescript/unbound-method
  const drawImage = CanvasRenderingContext2D.prototype.drawImage;
  const frames = new Map<number, FrameRequestCallback>();
  let nextFrame = 0;

  let notifyResize = () => {};

  target.style.width = target.style.height = '512px';
  document.body.append(target);

  window.requestAnimationFrame = (callback) => {
    frames.set(++nextFrame, callback);
    return nextFrame;
  };

  window.cancelAnimationFrame = (id) => {
    frames.delete(id);
  };

  window.ResizeObserver = class extends Observer {
    constructor(callback: ResizeObserverCallback) {
      super(callback);
      notifyResize = () => callback([], this);
    }

    observe() {}
  };

  CanvasRenderingContext2D.prototype.drawImage = function (
    image: CanvasImageSource,
    ...args: number[]
  ) {
    if (
      image instanceof HTMLCanvasElement &&
      (image.width === 0 || image.height === 0)
    ) {
      throw new DOMException('Passed-in canvas is empty', 'InvalidStateError');
    }

    Reflect.apply(drawImage, this, [image, ...args]);
  };

  const preview = shipPreview.createShipPreview(target);
  const source = new Ship();

  source.fit(new Autogun(), source.mounts[0]);

  const draw = (time: number) => {
    const pending = [...frames.values()];

    frames.clear();
    pending.forEach((callback) => callback(time));
  };

  try {
    preview.update(source, { hull: 0, mount: 0 });
    draw(16);

    const initiallyAnimating = !!frames.size;

    const cases = (['width', 'height'] as const).map((dimension, index) => {
      target.style[dimension] = '0px';
      let noException = true;

      try {
        draw(32 + index * 32);
      } catch {
        noException = false;
      }

      const stopped = !frames.size;

      target.style[dimension] = '512px';
      notifyResize();
      const requested = !!frames.size;

      draw(48 + index * 32);
      const pixels = target
        .getContext('2d')!
        .getImageData(0, 0, target.width, target.height).data;
      const rendered = pixels.some(
        (value, offset) => offset % 4 === 3 && value,
      );

      return noException && stopped && requested && rendered && !!frames.size;
    });

    return [initiallyAnimating, ...cases];
  } finally {
    preview.destroy();
    window.requestAnimationFrame = request;
    window.cancelAnimationFrame = cancel;
    window.ResizeObserver = Observer;
    CanvasRenderingContext2D.prototype.drawImage = drawImage;
    document.body.removeChild(target);
  }
};

export const checkHud = () => {
  let toggled: unknown;
  let now = 0;

  const hud = createHud({
    now: () => now,
    onToggle: (Type) => {
      toggled = Type;
    },
  });

  const { element } = hud;
  const panels = Array.from(
    element.querySelectorAll<HTMLElement>(
      ':scope > :is(.hud-modules, .hud-stores, .hud-sector, .hud-credits, .hud-target, .hud-map)',
    ),
  );
  const ship = createPlayerShip(createWorld());
  const target = new Item(diamond, { position: { x: 300, y: 400 } });

  const options = {
    ship,
    target,
    credits: 1998,
    displayName: 'Pilot',
    sectorName: 'Patroclus',
    objects: [ship, target],
    poses: new Map(),
    shown: true,
  };

  const text = (selector: string) =>
    element.querySelector(selector)?.textContent;

  const update = (value: Parameters<typeof hud.update>[0]) => {
    now += 50;
    hud.update(value);
  };

  update(options);
  const readouts =
    text('[data-credits]') === '1,998$' &&
    text('[data-pilot]') === 'Pilot' &&
    text('[data-sector]') === 'Patroclus' &&
    text('[data-coordinates]') === '     0\u2009/\u20090     ';

  hud.update({ ...options, credits: 1 });
  const coalescedStart = text('[data-credits]') === '1,998$';

  now += 33;
  hud.update({ ...options, credits: 2 });
  const coalescedBeforeDeadline = text('[data-credits]') === '1,998$';

  now++;
  hud.update({ ...options, credits: 42 });
  const coalescedInstruments =
    coalescedStart &&
    coalescedBeforeDeadline &&
    text('[data-credits]') === '42$';

  now += 32;
  hud.update({ ...options, credits: 46 });
  const phaseBeforeDeadline = text('[data-credits]') === '42$';

  now++;
  hud.update({ ...options, credits: 47 });
  const phasePreserved =
    phaseBeforeDeadline && text('[data-credits]') === '47$';

  const mutations = new MutationObserver(() => {});

  mutations.observe(element, {
    attributes: true,
    childList: true,
    subtree: true,
    characterData: true,
  });

  now += 100;
  hud.update({ ...options, credits: 47 });
  const unchangedDom = mutations.takeRecords().length === 0;

  mutations.disconnect();

  hud.update({ ...options, shown: false });
  hud.update({ ...options, credits: 43 });
  const refreshedOnShow = text('[data-credits]') === '43$';

  hud.update({ ...options, credits: 44, sectorName: 'Acamas' });
  const refreshedOnSectorChange =
    text('[data-credits]') === '44$' && text('[data-sector]') === 'Acamas';

  const replacementShip = createPlayerShip(createWorld(), { id: ship.id + 1 });

  hud.update({
    ...options,
    ship: replacementShip,
    credits: 45,
    sectorName: 'Acamas',
  });

  const refreshedOnShipChange = text('[data-credits]') === '45$';

  hud.update({
    ...options,
    ship: replacementShip,
    target: undefined,
    sectorName: 'Acamas',
  });

  const immediateTargetClear =
    element.querySelector<HTMLElement>('.hud-target')!.hidden;

  update(options);

  const alignedHudHeadings = [
    ['.hud-sector', '.hud-credits'],
    ['.hud-sector > .text-sm', '.hud-credits > .text-sm'],
    ['[data-coordinates]', '.hud-credits > .text-lg'],
  ].every(([sector, credits]) => {
    const left = element.querySelector(sector)!.getBoundingClientRect();
    const right = element.querySelector(credits)!.getBoundingClientRect();

    return (
      Math.abs(left.top - right.top) < 0.1 &&
      Math.abs(left.height - right.height) < 0.1
    );
  });

  const coordinates = element.querySelector('[data-coordinates]')!;
  const previousPosition = Vec.clone(ship.position);

  const coordinateBounds = [
    [0, 0],
    [-1, 9],
    [1161, -45760],
    [-99999, 999999],
    [-100000, 0],
    [0, 1000000],
    [-12345678, 123],
  ].map(([x, y]) => {
    Vec.setXY(ship.position, x, y);
    update(options);
    const node = coordinates.firstChild!;
    const slash = node.textContent!.indexOf('/');
    const range = document.createRange();

    range.setStart(node, slash);
    range.setEnd(node, slash + 1);
    const bounds = coordinates.getBoundingClientRect();
    const separator = range.getBoundingClientRect();

    return {
      width: bounds.width,
      centered:
        Math.abs(
          separator.x + separator.width / 2 - bounds.x - bounds.width / 2,
        ) < 0.1,
    };
  });

  const stableCoordinates = coordinateBounds
    .slice(0, 4)
    .every(({ width }) => Math.abs(width - coordinateBounds[0].width) < 0.1);
  const expandingCoordinates =
    coordinateBounds[4].width > coordinateBounds[0].width &&
    coordinateBounds[5].width === coordinateBounds[4].width &&
    coordinateBounds[6].width > coordinateBounds[5].width;
  const centeredCoordinates = coordinateBounds.every(
    ({ centered }) => centered,
  );

  Vec.set(ship.position, previousPosition);
  update(options);

  const details = {
    ['target name: ' + text('[data-name]')]: text('[data-name]') === 'Diamond',
    ['target distance: ' + text('[data-distance]')]:
      text('[data-distance]') === '500\u2009m',
    ['target value: ' + text('[data-value]')]: text('[data-value]') === '80$',
    ['target kind: ' + text('[data-kind]')]: text('[data-kind]') === 'Resource',
    'target icon': Boolean(element.querySelector('.hud-target-icon canvas')),
  };

  const keys = element.querySelectorAll('kbd').length > 0;

  element.querySelector<HTMLButtonElement>('.hud-modules > button')!.click();
  const clickable = Boolean(toggled);
  const compactModuleControls = Array.from(
    element.querySelectorAll('.hud-modules > button'),
  ).every(
    (button) =>
      button.children.length === 2 &&
      button.firstElementChild!.tagName === 'KBD',
  );

  const storeTooltips =
    element.querySelector('[data-store="power"] .ui-tooltip > span')
      ?.textContent === '🗲' &&
    Array.from(element.querySelectorAll('.hud-stores .ui-tooltip')).every(
      (button) => {
        const tooltip = button.querySelector('.ui-tooltip-content');

        return Boolean(
          tooltip?.textContent && tooltip.classList.contains('ui-card'),
        );
      },
    );

  const card = document.createElement('div');

  card.className = 'ui-card';
  element.append(card);
  const cardStyle = getComputedStyle(card);

  const sharedPanels =
    [...element.querySelectorAll('.ui-card')].every((panel) => {
      const style = getComputedStyle(panel);
      const padding = panel.classList.contains('hud-map')
        ? [0, 0, 0, 0]
        : panel.matches('.hud-credits, .hud-sector')
          ? [8, 18, 6, 18]
          : [16, 16, 16, 16];

      if (panel.classList.contains('hud-stores-panel')) {
        return (
          style.backgroundColor === cardStyle.backgroundColor &&
          style.backdropFilter === cardStyle.backdropFilter
        );
      }

      return (
        style.backgroundColor === cardStyle.backgroundColor &&
        style.backdropFilter === cardStyle.backdropFilter &&
        style.borderTopWidth === cardStyle.borderTopWidth &&
        style.borderTopColor === cardStyle.borderTopColor &&
        [
          'padding-top',
          'padding-right',
          'padding-bottom',
          'padding-left',
        ].every(
          (side, index) =>
            style.getPropertyValue(side) === `${padding[index]}px`,
        )
      );
    }) && cardStyle.borderTopColor === cardStyle.borderLeftColor;

  element.removeChild(card);

  const meter = element.querySelector('[data-power-usage-bar]')!;
  const storage = element.querySelector<HTMLElement>('[data-power-storage]')!;
  const storageFill = storage.querySelector<HTMLElement>('.ui-power-part')!;
  const storedPower = ship.storedPower;
  const solidStorage = getComputedStyle(storageFill).boxShadow === 'none';

  ship.storedPower = ship.powerCapacity / 2;
  update(options);
  const streamingPower =
    storageFill.style.width === '50%' &&
    text('[data-power-label]') ===
      `${Math.round(ship.storedPower)}/${Math.round(ship.powerCapacity)}` &&
    storage.getBoundingClientRect().height === 12 &&
    meter.getBoundingClientRect().height === 4 &&
    meter.getBoundingClientRect().top >
      storage.getBoundingClientRect().bottom &&
    text('[data-power-usage]') === ship.powerUsage.toFixed(1) &&
    text('[data-power-generation]') === ship.powerGeneration.toFixed(1);
  const generationReadout = element.querySelector<HTMLElement>(
    '[data-power-generation]',
  )!;
  const usageReadout =
    element.querySelector<HTMLElement>('[data-power-usage]')!;
  const netReadout = element.querySelector<HTMLElement>('[data-power-net]')!;
  const barCenter =
    (storage.getBoundingClientRect().top +
      meter.getBoundingClientRect().bottom) /
    2;

  const powerReadouts =
    [generationReadout.parentElement!, netReadout.parentElement!].every(
      (readout) => {
        const { top, bottom } = readout.getBoundingClientRect();

        return Math.abs((top + bottom) / 2 - barCenter) < 1;
      },
    ) &&
    generationReadout.getBoundingClientRect().bottom <=
      usageReadout.getBoundingClientRect().top &&
    netReadout.getBoundingClientRect().left >
      generationReadout.getBoundingClientRect().right &&
    getComputedStyle(generationReadout).fontSize === '12px' &&
    parseFloat(getComputedStyle(netReadout).fontSize) > 12 &&
    netReadout.textContent ===
      `+${(ship.powerGeneration - ship.powerUsage).toFixed(1)}` &&
    getComputedStyle(netReadout).getPropertyValue('--ui-color') ===
      getComputedStyle(storageFill).getPropertyValue('--ui-color');

  const chargedColor =
    getComputedStyle(netReadout).getPropertyValue('--ui-color');

  ship.storedPower = 0;
  update(options);
  const emptyStorage =
    storageFill.style.width === '0%' &&
    text('[data-power-label]') === `0/${Math.round(ship.powerCapacity)}` &&
    getComputedStyle(netReadout).getPropertyValue('--ui-color') !==
      chargedColor &&
    getComputedStyle(storageFill).getPropertyValue('--ui-color') ===
      chargedColor &&
    getComputedStyle(netReadout).getPropertyValue('--ui-color') ===
      getComputedStyle(usageReadout).getPropertyValue('--ui-color');

  ship.storedPower = storedPower;
  update(options);
  const consumption = Number(usageReadout.textContent);
  const generated = ship.mounts.reduce(
    (sum, { module, health }) =>
      sum + (health >= 1 && module ? module.powerGenerated || 0 : 0),
    0,
  );

  const powerScale = generated * 1.5;

  const matchesPowerScale = () => {
    const entries = ship.powerEntries.sort(
      (a, b) =>
        moduleCategoryIds.indexOf(a.module.category) -
        moduleCategoryIds.indexOf(b.module.category),
    );

    return (
      meter.children.length === entries.length &&
      entries.every(({ value }, index) => {
        const part = meter.children[index] as HTMLElement;

        return (
          !part.hasAttribute('title') &&
          Math.abs(parseFloat(part.style.width) - (value / powerScale) * 100) <
            0.1
        );
      })
    );
  };

  const proportionalPower = matchesPowerScale();

  const fuelBar = element.querySelector<HTMLElement>(
    '[data-store="fuel"] .ui-power-track',
  )!;
  const filledFuelSegments = () => fuelBar.querySelectorAll('.filled').length;
  const noCargoBar = !element.querySelector(
    '[data-store="cargo"] .ui-power-track, .ui-segmented-bar',
  );
  const storeDisplay =
    fuelBar.children.length === 8 && filledFuelSegments() === 8 && noCargoBar;
  const fuelLabels = Array.from(
    element.querySelectorAll<HTMLElement>('.hud-fuel > span'),
  );
  const labeledFuel =
    fuelLabels.map((label) => label.textContent).join('') === 'EF' &&
    fuelLabels.every((label) =>
      getComputedStyle(label).fontFamily.startsWith('Gemetric'),
    ) &&
    fuelLabels[0].getBoundingClientRect().right <
      fuelBar.getBoundingClientRect().left &&
    fuelLabels[1].getBoundingClientRect().left >
      fuelBar.getBoundingClientRect().right;
  const cargoReadout =
    getComputedStyle(element.querySelector('[data-store="cargo"] output')!)
      .alignItems === 'baseline' &&
    text('[data-cargo-current]') === '0' &&
    text('[data-cargo-capacity]') === String(ship.cargoSpace) &&
    parseFloat(
      getComputedStyle(element.querySelector('[data-cargo-current]')!).fontSize,
    ) >
      parseFloat(
        getComputedStyle(element.querySelector('[data-cargo-capacity]')!)
          .fontSize,
      );
  const cargoStyles = [
    '[data-cargo-current]',
    '[data-store="cargo"] output > span:last-child',
    '[data-cargo-capacity]',
  ].map((selector) => getComputedStyle(element.querySelector(selector)!));
  const sharedTextStyle = cargoStyles.every(
    (style) =>
      style.color ===
        getComputedStyle(element.querySelector('.hud-credits')!).color &&
      parseFloat(style.getPropertyValue('-webkit-text-stroke-width')) > 0 &&
      style.getPropertyValue('paint-order').startsWith('stroke'),
  );
  const storeOrder =
    Array.from(element.querySelectorAll('.hud-stores > [data-store]'))
      .map((store) => store.getAttribute('data-store'))
      .join(' / ') === 'cargo / fuel / power';
  const fuelCapacity = ship.fuelCapacity;
  const cargoCapacity = ship.cargoSpace;
  const fuelWidth = fuelBar.getBoundingClientRect().width;

  ship.fuelCapacity += 100;
  ship.cargoSpace += 4;
  update(options);
  const capacityGrowth =
    fuelBar.getBoundingClientRect().width > fuelWidth &&
    text('[data-cargo-capacity]') === String(cargoCapacity + 4) &&
    filledFuelSegments() === Math.ceil((ship.fuel / ship.fuelCapacity) * 8);
  const storesPanel = element.querySelector<HTMLElement>('.hud-stores')!;

  ship.fuelCapacity = fuelCapacity * 10;
  ship.cargoSpace = cargoCapacity * 10;
  update(options);
  const largeCapacityReadout =
    text('[data-cargo-capacity]') === String(cargoCapacity * 10) &&
    fuelBar.children.length === 8 &&
    fuelBar.getBoundingClientRect().width > fuelWidth;

  const containedPower =
    meter.getBoundingClientRect().right <
    storesPanel.getBoundingClientRect().right;

  ship.fuelCapacity = fuelCapacity;
  ship.cargoSpace = 0;
  update(options);
  const emptyCargoCapacity =
    text('[data-cargo-current]') === '0' &&
    text('[data-cargo-capacity]') === '0';

  ship.cargoSpace = cargoCapacity;
  update(options);
  const fullLabel = element.querySelector<HTMLElement>('[data-cargo-full]')!;
  const initiallyNotFull = fullLabel.hidden;

  ship.cargoContents = Array.from({ length: cargoCapacity }, () => target);
  update(options);
  const cargoFull =
    initiallyNotFull &&
    !fullLabel.hidden &&
    fullLabel.textContent === '\u00a0Full' &&
    getComputedStyle(fullLabel).animationName !== 'none';

  ship.cargoContents = [];
  update(options);
  const cargoFullCleared = fullLabel.hidden;
  const tooltips =
    text('#hud-fuel-tooltip') ===
      `Fuel: ${Math.round(ship.fuel)} / ${fuelCapacity} L` &&
    text('#hud-cargo-tooltip') === `Cargo: 0 / ${cargoCapacity} slots` &&
    Boolean(text('#hud-power-tooltip')?.includes(generated.toFixed(1)));
  const meters = [...element.querySelectorAll('.ui-power-track')];
  const groupedMeters =
    meters.length === 3 && meters.every((bar) => bar.closest('.hud-stores'));

  const originalFuel = ship.fuel;

  ship.fuel = ship.fuelCapacity / 2;
  ship.cargoContents.push(target);
  update(options);
  const storeUpdates =
    filledFuelSegments() === 4 && text('[data-cargo-current]') === '1';

  ship.fuel = ship.fuelCapacity / 8 + 0.01;
  update(options);
  const aboveReserve =
    filledFuelSegments() === 2 && !fuelBar.classList.contains('hud-fuel-low');

  ship.fuel = ship.fuelCapacity / 8;
  update(options);
  const reserveWarning =
    aboveReserve &&
    filledFuelSegments() === 1 &&
    fuelBar.classList.contains('hud-fuel-low') &&
    getComputedStyle(fuelBar.firstElementChild!).animationName !== 'none';

  ship.fuel = 0;
  update(options);
  const emptyFuel =
    filledFuelSegments() === 0 && fuelBar.classList.contains('hud-fuel-low');

  ship.fuel = originalFuel;
  ship.cargoContents.pop();
  update(options);
  const fuelRecovered = !fuelBar.classList.contains('hud-fuel-low');
  const sharedRoot =
    panels.length === 6 &&
    panels.every((panel) => panel.parentElement === element) &&
    document.querySelectorAll('.hud').length === 1 &&
    !document.querySelector(
      '#ui-root, .hud-instruments, .hud-left, .hud-right',
    );
  const uniformHudContainers =
    panels.every((panel) => panel.tagName === 'DIV') &&
    panels.every((panel) => !panel.querySelector('section, aside'));
  const naturalCase = getComputedStyle(element).textTransform === 'none';

  ship.fly(1, 0);
  update(options);
  const constantThrusterPower =
    Number(usageReadout.textContent) === consumption;

  ship.fly(0, 0);

  meter
    .getAnimations({ subtree: true })
    .forEach((animation) => animation.finish());
  const usageParts = Array.from(meter.children) as HTMLElement[];
  const previousWidths = usageParts.map(
    (part) => part.getBoundingClientRect().width,
  );

  const binding = moduleBinding('searchLight');
  const original = [...binding.keys];

  binding.keys = ['ArrowUp'];

  ship.segments.forEach((segment) => {
    if (segment.module instanceof SearchLight) segment.active = 1;
  });

  update({ ...options, sectorName: 'Hippokoon' });
  const animations = meter.getAnimations({ subtree: true });

  animations.forEach((animation) => {
    animation.pause();
    animation.currentTime = 100;
  });

  const retainedSegments = usageParts.every(
    (part, index) => meter.children[index] === part,
  );

  const animatedUsage =
    retainedSegments &&
    animations.length > 0 &&
    usageParts.some((part, index) => {
      const width = part.getBoundingClientRect().width;
      const targetWidth =
        (parseFloat(part.style.width) * meter.getBoundingClientRect().width) /
        100;

      return (
        targetWidth > previousWidths[index] + 1 &&
        width > previousWidths[index] &&
        width < targetWidth &&
        getComputedStyle(part).getPropertyValue('transition-property') ===
          'width' &&
        getComputedStyle(part).getPropertyValue('transition-duration') ===
          '0.2s'
      );
    });

  animations.forEach((animation) => animation.finish());
  const settledUsage = usageParts.every(
    (part) =>
      Math.abs(
        part.getBoundingClientRect().width -
          (parseFloat(part.style.width) * meter.getBoundingClientRect().width) /
            100,
      ) < 0.1,
  );

  const stores = meter.closest<HTMLElement>('.hud-stores')!;
  const storesWidth = stores.getBoundingClientRect().width;
  const fullMeterWidth = meter.getBoundingClientRect().width;
  const originalWidth = stores.style.width;

  stores.style.width = `${storesWidth - 40}px`;
  const responsivePower =
    Math.abs(meter.getBoundingClientRect().width - fullMeterWidth + 40) < 0.1;

  stores.style.width = originalWidth;

  const matchingDividers = usageParts.every(
    (part) =>
      getComputedStyle(part).boxShadow !== 'none' &&
      getComputedStyle(part).boxShadow ===
        getComputedStyle(usageParts[0]).boxShadow,
  );

  const rebinding = [...element.querySelectorAll('kbd')].some(
    (key) => key.textContent === '↑',
  );
  const activation = Boolean(
    element.querySelector('.hud-modules > button[aria-pressed="true"]'),
  );
  const powerChanges = Number(usageReadout.textContent) > consumption;
  const powerScaleStable = matchesPowerScale();
  const meterWidth = meter.getBoundingClientRect().width;
  const enginePower = ship.engine.powerActivated;

  ship.engine.powerActivated = powerScale * 3;
  update(options);
  meter
    .getAnimations({ subtree: true })
    .forEach((animation) => animation.finish());

  const meterBox = meter.getBoundingClientRect();
  const marker = getComputedStyle(meter, '::after');
  const markerX = meterBox.left + parseFloat(marker.left) - 1;
  const clippedPower =
    Number(usageReadout.textContent) > powerScale &&
    matchesPowerScale() &&
    meterBox.width > 0 &&
    meterBox.width <= meterWidth &&
    stores.getBoundingClientRect().width === storesWidth &&
    getComputedStyle(meter).overflowX === 'clip' &&
    getComputedStyle(meter).overflowY === ' visible '.trim() &&
    usageParts.some(
      (part) => part.getBoundingClientRect().right > meterBox.right,
    ) &&
    !document
      .elementsFromPoint(meterBox.right + 1, meterBox.top + 2)
      .some((element) => element.classList.contains('ui-power-part'));
  const visiblePowerMarker =
    marker.backgroundColor === 'rgb(255, 255, 255)' &&
    marker.boxShadow !== 'none' &&
    document.elementFromPoint(markerX, meterBox.top - 2) === meter &&
    document.elementFromPoint(markerX, meterBox.bottom + 2) === meter;

  ship.engine.powerActivated = enginePower;
  update({ ...options, sectorName: 'Hippokoon' });
  const activeKey = element.querySelector(
    '.hud-modules > button[aria-pressed="true"] > kbd',
  )!;
  const keyStyle = getComputedStyle(activeKey);
  const insetFill =
    keyStyle.backgroundImage.startsWith('linear-gradient(') &&
    keyStyle.backgroundSize === 'calc(100% - 6px) calc(100% - 6px)' &&
    keyStyle.getPropertyValue(' color '.trim()) === 'rgb(0, 0, 0)';
  const travel = text('[data-sector]') === 'Hippokoon';

  binding.keys = original;

  const gate = new JumpGate({
    name: 'PA-87',
    targetLabel: 'JUMP GATE\nPatroclus\u2009→\u2009Acamas',
  });

  update({ ...options, target: gate });
  const gateRoute =
    text('[data-name]') === gate.name &&
    text('[data-description]') === gate.targetLabel!.split('\n').at(-1) &&
    !element.querySelector<HTMLElement>('[data-description]')!.hidden;

  gate.position.x = 1000;
  update({ ...options, target: gate });
  const gateApproach =
    text('[data-description]') === 'Move closer to request access';

  gate.position.x = 0;
  update({ ...options, target: gate });
  const gateApproachCleared =
    text('[data-description]') === gate.targetLabel!.split('\n').at(-1);

  const namedPilot = createPlayerShip(createWorld());

  namedPilot.name = 'Named ship';
  namedPilot.targetLabel = 'Pilot name';
  update({ ...options, target: namedPilot });
  const playerShipDescription =
    text('[data-name]') === 'Named ship' &&
    text('[data-description]') !== 'Pilot name';

  const targetArtwork = [
    new Station({ stationType: 'corral-5' }),
    new Station({ stationType: 'corral-6' }),
    gate,
    new Wormhole(),
    ship,
  ].every((target) => {
    update({ ...options, target });
    const canvas = element.querySelector<HTMLCanvasElement>(
      '.hud-target-icon canvas',
    );

    if (!canvas || element.querySelector('.hud-target-icon svg')) return false;
    const pixels = canvas
      .getContext('2d')!
      .getImageData(0, 0, canvas.width, canvas.height).data;

    return pixels.some((value, index) => index % 4 === 3 && value > 0);
  });

  update({ ...options, target: undefined, shown: false });
  const hidden =
    panels.every((panel) => !panel.getClientRects().length) &&
    element.getClientRects().length > 0;

  const noHiddenOpacity = panels.every((panel) => !panel.style.opacity);

  update({ ...options, target: undefined });
  const cleared = element.querySelector<HTMLElement>('.hud-target')!.hidden;

  update(options);
  const visibleWithoutOverrides = panels.every(
    (panel) =>
      !panel.hidden &&
      panel.getClientRects().length > 0 &&
      !panel.style.opacity &&
      getComputedStyle(panel).opacity === '1',
  );

  const missionPanel = element.querySelector<HTMLElement>('.hud-mission')!;
  const hiddenWithoutMission = missionPanel.hidden;
  const targetMission = element.querySelector<HTMLElement>(
    '[data-target-mission]',
  )!;
  const courier = missions.find(({ id }) => id === 'courier-1')!;

  missionState.active = [
    {
      ...missions[2],
      progress: 'Deliver the sealed cargo to Corral-6 in Mentor',
      waypoint: Vec.add(ship.position, Vec.create(3000, 4000)),
    },
    { ...courier, targets: [target.id] },
  ];

  update(options);
  const activeMission =
    !missionPanel.hidden &&
    text('[data-mission-title]') === 'Mining supplies (5km)' &&
    text('[data-mission-progress]') === missionState.active[0].progress;
  const assignedDiamond =
    targetMission.getClientRects().length > 0 &&
    targetMission.textContent.includes('Mission critical') &&
    text('[data-delivery-title]') === courier.title &&
    text('[data-value]') === '80$';

  update({ ...options, target: new Item(diamond) });
  const ordinaryDiamond = targetMission.hidden;

  update(options);
  const reselectedDiamond = !targetMission.hidden;

  missionState.active = [];
  update(options);
  const deliveryCleared = reselectedDiamond && targetMission.hidden;
  const missionHud =
    hiddenWithoutMission && activeMission && missionPanel.hidden;

  const transport = createPlayerShip(createWorld(), {
    id: 985,
    shipType: 'finch',
  });

  const valueRow = element.querySelector<HTMLElement>('[data-value-row]')!;

  const escort: MissionOffer = {
    ...missions[2],
    kind: 'escort',
    title: 'Escort',
    escortPilot: 'Rae Quinn',
    escortRadius: 500,
    progress: 'Escort Rae Quinn to Corral-5 in Patroclus',
    targets: [transport.id],
  };

  missionState.active = [escort];

  update({
    ...options,
    convoyPosition: Vec.add(ship.position, Vec.create(5000, 0)),
  });

  const returnToPilot =
    text('[data-mission-progress]') === 'Return to Rae Quinn to continue.';

  update({
    ...options,
    target: transport,
    convoyPosition: Vec.add(ship.position, Vec.create(500, 0)),
  });

  const escortAtBoundary =
    text('[data-mission-progress]') === escort.progress && valueRow.hidden;

  missionState.active = [
    courier,
    { ...missions[2], kind: 'ambush', targets: [transport.id] },
  ];
  update({ ...options, target: transport });
  const untrackedTransport = valueRow.hidden;

  missionState.active = [];
  update({ ...options, target: transport });
  const ordinaryShipValue = !valueRow.hidden;

  hud.destroy();

  const mapRequests: number[] = [];

  const mapHud = createHud({
    now: () => now,
    onMapView: () => mapRequests.push(now),
  });

  const updateMap = (
    time: number,
    mapReady: boolean,
    sectorName = 'Patroclus',
  ) => {
    now = time;
    mapHud.update({ ...options, sectorName, mapReady });
  };

  updateMap(0, false);
  updateMap(999, false);
  const initialMapRequest = mapRequests.length === 1;

  updateMap(1000, false);
  const retryMapRequest = mapRequests.length === 2;

  updateMap(1001, true);
  updateMap(5000, true);
  const settledMapStopsPolling = mapRequests.length === 2;

  mapHud.toggleMap();
  updateMap(5000, true);
  const expandedMapRequestsImmediately = mapRequests.length === 3;
  const mapCanvas =
    mapHud.element.querySelector<HTMLCanvasElement>('.hud-map canvas')!;
  const originalMap = mapCanvas.toDataURL();

  mapHud.zoomMap(1);
  const zoomedMap = mapCanvas.toDataURL();

  mapHud.element
    .querySelector<HTMLButtonElement>('[command="--zoom-out"]')!
    .click();
  const mapZoomWorks =
    zoomedMap !== originalMap && mapCanvas.toDataURL() === originalMap;

  updateMap(5066, true);
  const expandedMapWaits = mapRequests.length === 3;

  updateMap(5067, true);
  const expandedMapPolls = mapRequests.length === 4;

  mapHud.toggleMap();
  updateMap(8000, true);
  const collapsedMapStopsPolling = mapRequests.length === 4;

  mapHud.toggleMap();
  updateMap(8000, true);
  const reopenedMapRequestsImmediately = mapRequests.length === 5;

  mapHud.toggleMap();
  updateMap(8001, false);
  updateMap(9000, false);
  const resetMapRetries = mapRequests.length === 6;

  updateMap(9001, false);
  const resetMapRetryInterval = mapRequests.length === 7;

  updateMap(9002, true);
  updateMap(9003, false, 'Acamas');
  const changedSectorRequestsImmediately = mapRequests.length === 8;

  mapHud.destroy();

  return Object.fromEntries([
    ['readouts', readouts],
    ['coalescedInstruments', coalescedInstruments],
    ['phasePreserved', phasePreserved],
    ['unchangedDom', unchangedDom],
    ['refreshedOnShow', refreshedOnShow],
    ['refreshedOnSectorChange', refreshedOnSectorChange],
    ['refreshedOnShipChange', refreshedOnShipChange],
    ['immediateTargetClear', immediateTargetClear],
    ['alignedHudHeadings', alignedHudHeadings],
    ['stableCoordinates', stableCoordinates],
    ['expandingCoordinates', expandingCoordinates],
    ['centeredCoordinates', centeredCoordinates],
    ['sharedRoot', sharedRoot],
    ['uniformHudContainers', uniformHudContainers],
    ['naturalCase', naturalCase],
    ['storeDisplay', storeDisplay],
    ['labeledFuel', labeledFuel],
    ['cargoReadout', cargoReadout],
    ['cargoFull', cargoFull],
    ['cargoFullCleared', cargoFullCleared],
    ['gateApproach', gateApproach],
    ['gateApproachCleared', gateApproachCleared],
    ['playerShipDescription', playerShipDescription],
    ['storeOrder', storeOrder],
    ['noCargoBar', noCargoBar],
    ['sharedTextStyle', sharedTextStyle],
    ['capacityGrowth', capacityGrowth],
    ['largeCapacityReadout', largeCapacityReadout],
    ['containedPower', containedPower],
    ['emptyCargoCapacity', emptyCargoCapacity],
    ['tooltips', tooltips],
    ['groupedMeters', groupedMeters],
    ['storeUpdates', storeUpdates],
    ['emptyFuel', emptyFuel],
    ['reserveWarning', reserveWarning],
    ['fuelRecovered', fuelRecovered],
    ['proportionalPower', proportionalPower],
    ['streamingPower', streamingPower],
    ['solidStorage', solidStorage],
    ['powerReadouts', powerReadouts],
    ['emptyStorage', emptyStorage],
    ['powerScaleStable', powerScaleStable],
    ['clippedPower', clippedPower],
    ['visiblePowerMarker', visiblePowerMarker],
    ['insetFill', insetFill],
    ['keys', keys],
    ['clickable', clickable],
    ['compactModuleControls', compactModuleControls],
    ['storeTooltips', storeTooltips],
    ['sharedPanels', sharedPanels],
    ['missionHud', missionHud],
    ['returnToPilot', returnToPilot],
    ['escortAtBoundary', escortAtBoundary],
    ['untrackedTransport', untrackedTransport],
    ['ordinaryShipValue', ordinaryShipValue],
    ['assignedDiamond', assignedDiamond],
    ['ordinaryDiamond', ordinaryDiamond],
    ['deliveryCleared', deliveryCleared],
    ['rebinding', rebinding],
    ['activation', activation],
    ['powerChanges', powerChanges],
    ['constantThrusterPower', constantThrusterPower],
    ['animatedUsage', animatedUsage],
    ['settledUsage', settledUsage],
    ['responsivePower', responsivePower],
    ['matchingDividers', matchingDividers],
    ['travel', travel],
    ['gateRoute', gateRoute],
    ['targetArtwork', targetArtwork],
    ['hidden', hidden],
    ['noHiddenOpacity', noHiddenOpacity],
    ['visibleWithoutOverrides', visibleWithoutOverrides],
    ['cleared', cleared],
    ['initialMapRequest', initialMapRequest],
    ['retryMapRequest', retryMapRequest],
    ['settledMapStopsPolling', settledMapStopsPolling],
    ['expandedMapRequestsImmediately', expandedMapRequestsImmediately],
    ['mapZoomWorks', mapZoomWorks],
    ['expandedMapWaits', expandedMapWaits],
    ['expandedMapPolls', expandedMapPolls],
    ['collapsedMapStopsPolling', collapsedMapStopsPolling],
    ['reopenedMapRequestsImmediately', reopenedMapRequestsImmediately],
    ['resetMapRetries', resetMapRetries],
    ['resetMapRetryInterval', resetMapRetryInterval],
    ['changedSectorRequestsImmediately', changedSectorRequestsImmediately],
    ...Object.entries(details),
  ]);
};
