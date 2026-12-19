import { DockedScreen } from '../components/dock/docked-screen';
import { ShipSaleConfirmation } from '../components/dialogs/ship-sale-dialog';
import { PowerBar } from '../components/dock/power-bar';
import { TradeList } from '../components/dock/trade-list';
import { simulationStep } from '../../../specs/simulation';
import { MissionList, difficultyColors } from '../components/dock/mission-list';
import { MissionPanel } from '../components/dock/mission-panel';
import { MissionIcon } from '../components/dock/mission-icon';
import { drawMissionIcon, showroomShip } from './showroom';
import { ShipStats } from '../components/dock/ship-stats';
import { ShipRow } from '../components/dock/ship-row';
import { OwnedShips } from '../components/dock/owned-ships';
import { CandidateRow } from '../components/dock/candidate-row';
import { HullGroup } from '../components/dock/hull-group';
import {
  buyLabel,
  money,
  formatHealth,
  hullNumber,
  itemKey,
  missionKey,
  tradeKey,
} from '../components/dock/format';
import {
  comparePowerEntries,
  type PowerEntry,
} from '../components/power-parts';
import { shipStats } from './ship-stats';
import { PowerStats } from '../components/dock/power-stats';
import { ThrusterStats } from '../components/dock/thruster-stats';
import { WeaponStats } from '../components/dock/weapon-stats';
import { moduleWeaponDps } from '../module-stats';
import './docked.css';
import { renderLandmarkIcon } from '../landmark-icon';
import { createScreen, focusMenuTarget, nextMenuTarget, ui } from './ui';
import { showNotification } from './notifications';
import { player, paintUnlocked, unlockPaint } from '../../player';
import { paintColors } from '../../../specs/colors';
import { type Craft } from '../../objects/craft';
import { Module, moduleMaximumHealth } from '../../objects/modules/module';
import { moduleTypes, SearchLight } from '../../objects/modules';
import {
  fitsOf,
  cargoMenuEntriesOf,
  readyDelivery,
  tradeName,
  tradePrice,
  type TradeEntry,
} from '../docked-model';
import {
  applyCraftAction,
  refuelShip,
  removeModule,
  repairHullSegment,
} from '../../network/craft-actions';
import shipPreview from './ship-preview';
import {
  moduleCategories,
  moduleCategoryIds,
  type ModuleCategory,
} from '../../../specs/modules/categories';
import type { ItemSpec } from '../../../specs/items/types';
import { type Shades } from '../../types';
import { reconcileRows } from '../../utilities/reconcile-rows';
import { playNavigationSound } from '../../audio/sound-loader';
import { applyHangarAction, hangarState } from '../../network/hangar-actions';
import {
  applyMissionAction,
  deliveryFor,
  missionState,
} from '../../network/mission-actions';
import type { MissionAction } from '../../protocol/network';
import { Ship } from '../../objects/ship';
import { Item } from '../../objects/item';
import { shipSpecsById, type ShipId } from '../../../specs/ships';

const tabContent = new Map([
  [
    'overview',
    {
      title: 'Station overview',
      description: 'Inspect your ship, trade cargo, or prepare for launch.',
    },
  ],
  [
    'outfitting',
    {
      title: 'Outfitting',
      description: 'Repair your hull and modules, or buy and sell modules.',
    },
  ],
  [
    'trade',
    {
      title: 'Trade',
      description:
        'Click a row to buy or sell one item. Selling mission cargo at the wrong station fails the mission.',
    },
  ],
  [
    'hangar',
    {
      title: 'Hangar',
      description:
        'Select an owned ship to manage it, or choose a ship to buy.',
    },
  ],
]);

const notifyTrade = (trade: {
  heading: string;
  surtitle: string;
  creditChange: number;
}) => showNotification({ ...trade, type: 'success' });

const totalRepairCost = (ship: Ship) =>
  ship.mounts.reduce(
    (sum, mount) => sum + ship.repairCost(mount),
    ship.repairCost(),
  );

const createDocked = () => {
  const screen = createScreen(DockedScreen());
  const root = screen.element;
  const query = <T extends HTMLElement = HTMLElement>(selector: string) =>
    root.querySelector<T>(selector);

  const preview = shipPreview.createShipPreview(
    query<HTMLCanvasElement>('.dock-preview'),
  );

  const selection = {
    tab: player.ships.length ? 'overview' : 'hangar',
    key: '',
    inspected: '',
    candidate: '',
  };

  let inspectedCandidate = '';
  let inDetails = false;
  let footerOrigin: HTMLElement;
  let previousView = '';
  let structure = '';
  let currentItem: Module | typeof Module | ItemSpec;
  let tradeEntry: TradeEntry | undefined;
  let currentKey = '';
  let hangarPaint = false;
  let selectedOffer = '';
  let capturingMission = false;
  let launchRequestedAt = 0;

  let pendingPurchase: { ids: number[]; price: number } | undefined;

  let hangarConfirmation:
    | (() =>
        | {
            heading: string;
            surtitle?: string;
            shades?: Shades;
            creditChange?: number;
          }
        | undefined)
    | undefined;

  const saleDialog = query<HTMLDialogElement>('#ship-sale-dialog');
  const renameDialog = query<HTMLDialogElement>('#rename-dialog');
  const renameInput = query<HTMLInputElement>('#ship-name');

  const selectedHangarShip = () =>
    player.ships.find((ship) => selection.key === `owned:${ship.id}`);

  const selectedMission = () =>
    [...missionState.active, ...missionState.offers].find(
      (mission) => selection.key === missionKey(mission),
    );

  const saleQuote = (ship: Ship) => {
    const values: [string, number][] = [
      [
        'Ship',
        shipSpecsById.get((ship.definitionId || 'mustang') as ShipId).price,
      ],
      [
        'Cargo',
        ship.cargoContents.reduce(
          (sum, object) => sum + (object.price || 0),
          0,
        ),
      ],
      [
        'Modules',
        ship.mounts.reduce(
          (sum, mount) => sum + (mount.module ? mount.module.price : 0),
          0,
        ),
      ],
      ['Repairs', -totalRepairCost(ship)],
      ['Refueling', -ship.refuelCost],
    ];

    return { values, total: values.reduce((sum, [, value]) => sum + value, 0) };
  };

  const setKeyboard = (keyboard: boolean) => {
    root.classList.toggle('dock-keyboard', keyboard);
    root.classList.toggle('dock-pointer', !keyboard);
  };

  const text = (selector: string, value: string) => {
    query(selector).textContent = value;
  };

  const markup = new WeakMap<HTMLElement, string>();

  const setHtml = (element: HTMLElement, value: string) => {
    if (markup.get(element) !== value) {
      // Replacing focused rows can synchronously trigger another update.
      markup.set(element, value);
      element.innerHTML = value;
    }
  };

  const setRows = (element: HTMLElement, value: string) => {
    if (markup.get(element) === value) return;
    markup.set(element, value);
    reconcileRows(element, value);
  };

  const detail = query('.dock-detail');
  const inspector = query('.dock-inspector');
  const missionList = query('[data-missions]');
  const missionMotion =
    document.startViewTransition &&
    'types' in ViewTransition.prototype &&
    matchMedia('(prefers-reduced-motion: no-preference)');
  const missionPanel = query('[data-mission-panel]');
  const missionPreview = query('[data-mission-preview]');
  const candidateList = query('[data-candidates]');
  const energy = query('.dock-energy');
  const loadout = query('[data-loadout]');
  const detailPreview = query<HTMLCanvasElement>('[data-detail-preview]');
  const launchButton = query<HTMLButtonElement>('[command="--launch"]');
  const hullPaint = query<HTMLButtonElement>('[command="--hull-paint"]');
  const launchIcon = query<HTMLCanvasElement>('.dock-launch-icon');
  const buttons = (element: ParentNode = root) =>
    [
      ...element.querySelectorAll<HTMLButtonElement>(
        'button:not(:disabled, [aria-disabled="true"])',
      ),
    ].filter((button) => button.getClientRects().length);
  const firstButton = (selector: string) => buttons(query(selector))[0];
  const activeTab = () =>
    query<HTMLButtonElement>('[command="--tab"][aria-current="page"]');
  let detailOrigin: (() => HTMLButtonElement) | undefined;

  const rememberOrigin = (element: HTMLButtonElement) => {
    const group =
      element.closest('[data-trade-items], [data-stock-items], nav') || root;
    const index = buttons(group).indexOf(element);
    const key = element.value;

    detailOrigin = () => {
      const available = buttons(group);

      return (
        available.find((button) =>
          key ? button.value === key : button === element,
        ) ||
        available[Math.min(index, available.length - 1)] ||
        activeTab()
      );
    };
  };

  const drawThumbnails = () => {
    shipPreview.shipThumbnail(launchIcon, player.ship);

    if (selection.tab === 'missions') {
      root
        .querySelectorAll<HTMLCanvasElement>('[data-mission-icon]')
        .forEach(drawMissionIcon);
    }

    root
      .querySelectorAll<HTMLCanvasElement>('[data-ship-thumbnail]')
      .forEach((element) => {
        const key = element.closest('button').value;
        const ship = key.startsWith('owned:')
          ? player.ships.find((ship) => key === `owned:${ship.id}`)
          : showroomShip(key.slice('offer:'.length) as ShipId);

        if (ship) shipPreview.shipThumbnail(element, ship);
      });

    loadout
      .querySelectorAll<HTMLCanvasElement>('[data-hull]')
      .forEach((element) =>
        preview.thumbnail(element, Number(element.getAttribute('data-hull')), {
          outline: true,
        }),
      );

    const [kind, index] = selection.key.split(':');

    if (selection.tab === 'trade' && currentItem && !detailPreview.hidden) {
      preview.clearThumbnail(detailPreview);
      shipPreview.itemThumbnail(
        detailPreview,
        currentItem as Module | ItemSpec,
        { animate: true },
      );
      return;
    }

    shipPreview.clearItemThumbnail(detailPreview);

    if (kind === 'hull') preview.thumbnail(detailPreview, Number(index));
  };

  const thumbnailObserver = new ResizeObserver(drawThumbnails);

  thumbnailObserver.observe(loadout);
  thumbnailObserver.observe(missionList);
  thumbnailObserver.observe(missionPreview);
  thumbnailObserver.observe(detailPreview);
  thumbnailObserver.observe(launchIcon);
  thumbnailObserver.observe(query('[data-hangar]'));

  const shipActions = root.querySelectorAll<HTMLButtonElement>(
    '[data-hangar-actions] button',
  );
  const tabs = root.querySelectorAll<HTMLButtonElement>('.ui-tabs button');
  const actionGroup = query('[data-actions]');
  const actions = new Map(
    Array.from(actionGroup.querySelectorAll('button'), (button) => [
      button.value,
      button,
    ]),
  );
  const legendPanel = query('.dock-energy-legend');
  const paints = query('[data-paints]');
  const swatches = paints.querySelectorAll('button');

  const updateHangar = (station: Craft) => {
    const offers = hangarState.shipsForSale || [];
    const owned = selectedHangarShip();
    const delivering = player.ship.cargoContents.some(({ id }) =>
      deliveryFor(id),
    );
    const mustangOffer = offers.find((entry) => entry.ship === 'mustang');
    const special =
      mustangOffer &&
      player.credits < mustangOffer.price &&
      player.ships.reduce(
        (sum, ship) => sum + saleQuote(ship).total,
        player.credits,
      ) < mustangOffer.price;
    const offer = offers.find(
      (entry) => selection.key === `offer:${entry.ship}`,
    );
    let ship = owned;

    if (offer) ship = showroomShip(offer.ship);

    setRows(
      query('[data-owned-ships]'),
      OwnedShips({ selected: selection.key }),
    );

    setRows(
      query('[data-ships-for-sale]'),
      offers
        .map((offer) => {
          const name = shipSpecsById.get(offer.ship).name;

          return ShipRow({
            id: `offer:${offer.ship}`,
            name,
            selected: selection.key,
            label: money(offer.price),
            special: special && offer.ship === 'mustang',
          });
        })
        .join(''),
    );

    detail.hidden = false;
    detail.style.setProperty('--ui-color', '#eef');
    let location = '';
    let description = '';

    if (!ship) {
      description = tabContent.get('hangar').description;
    } else if (owned) {
      location = 'Your ships';
      description =
        ship.id === player.ship.id
          ? 'Currently piloting this ship.'
          : 'Available to pilot at any station.';
    } else {
      location = station.name;
    }

    text('[data-location]', location);
    query('[data-location]').parentElement.hidden = !ship;
    text(
      '[data-category]',
      ship
        ? shipSpecsById.get((ship.definitionId || 'mustang') as ShipId).name
        : '',
    );
    text('[data-title]', ship?.name || 'Hangar');
    query('[data-title]').hidden = false;
    text('[data-description]', description);
    query('[data-description]').hidden = Boolean(offer);
    const status =
      hangarState.error ||
      (delivering &&
        'Deliver the mission cargo or cancel the mission before switching ships or selling your current ship.') ||
      (hangarState.busy && !hangarState.shipsForSale ? 'Loading hangar…' : '');

    text('[data-hangar-status]', status);
    query('[data-hangar-status]').hidden = !status;
    query('[data-hangar-stats]').hidden = !ship;
    setHtml(query('[data-hangar-stats]'), ship ? ShipStats({ ship }) : '');

    [
      '[data-detail-preview]',
      '[data-health-panel]',
      '[data-mass-panel]',
      '[data-candidate-panel]',
      '[data-weapon-stats]',
      '[data-weapon-dps]',
      '[data-module-power]',
      '[data-thruster-stats]',
      '[data-trade-price-panel]',
      '[data-actions]',
    ].forEach((selector) => {
      query(selector).hidden = true;
    });

    const total = owned ? totalRepairCost(owned) : 0;

    query('[data-hangar-actions]').hidden = !ship;

    shipActions.forEach((button) => {
      const command = button.value;

      if (command === 'SPECIAL') {
        button.hidden = !special || offer?.ship !== 'mustang';
      } else if (command === 'BUY') {
        button.hidden = !offer;
      } else {
        button.hidden =
          !owned || (command === 'PILOT' && owned.id === player.ship.id);
      }

      button.disabled =
        hangarState.busy ||
        (delivering &&
          (['PILOT', 'BUY', 'SPECIAL'].includes(command) ||
            (command === 'SELL' && owned?.id === player.ship.id))) ||
        (command === 'BUY' && player.credits < offer?.price) ||
        (command === 'REPAIR' && (!total || player.credits < total)) ||
        (command === 'REFUEL' &&
          (!owned?.refuelCost || player.credits < owned.refuelCost));
    });

    text('[data-ship-buy-label]', buyLabel(offer?.price));
    query('[data-special-offer]').hidden =
      !special || offer?.ship !== 'mustang';
    text(
      '[data-special-offer]',
      `This offer allows you to rebuy a mustang with new modules, however it costs your remaining unicredits (${player.credits.toLocaleString('en-US')}) and will automatically sell any items and ships you currently own.`,
    );
    text('[data-ship-price]', money(offer?.price || 0));
    text('[data-ship-repair]', money(total));
    text('[data-ship-refuel]', money(owned?.refuelCost || 0));
    text('[data-ship-sale]', `+${money(owned ? saleQuote(owned).total : 0)}`);
    query('[data-paint-panel]').hidden = !owned || !hangarPaint;
    query('[data-paint-heading]').hidden = false;
    text('[data-paint-heading]', 'Hull paint');
    query('[data-paint-unsupported]').hidden = true;
    paints.hidden = false;

    swatches.forEach((button, index) => {
      button.disabled = hangarState.busy || !paintUnlocked(paintColors[index]);
      button.ariaPressed = String(owned?.shades === paintColors[index]);
    });

    query('.dock-center').hidden = !ship;
    energy.hidden = true;
    query('[data-fitting-preview]').hidden = true;

    if (ship) {
      preview.update(ship, {
        hull: -1,
        mount: -1,
        active: offer ? 'all' : false,
      });
    }

    drawThumbnails();
  };

  const updateMissionList = (accepted: boolean) => {
    if (capturingMission) return;
    const sidebar = missionList.parentElement;

    const render = () => {
      capturingMission = false;

      if (missionList.hidden) return;
      setRows(missionList, MissionList({ selected: selection.key }));

      if (accepted) sidebar.scrollTop = 0;
    };

    if (!accepted || !missionMotion?.matches) return render();

    // Document transitions lift rows out of the scrolling sidebar.
    const { x, y, width, height } = sidebar.getBoundingClientRect();
    const style = document.documentElement.style;

    style.setProperty(
      '--dock-board-rect',
      `${x}px ${y}px ${width}px ${height}px`,
    );
    capturingMission = true;
    const transition = document.startViewTransition(render);

    transition.types.add('dock-accept');
    transition.finished.then(() => style.removeProperty('--dock-board-rect'));
  };

  const update = () => {
    const ship = player.ship;
    const mounts = ship.mounts;
    const hullHealth = ship.hullHealth;
    const station = ship.world?.entities.get(ship.dockedTo) as
      | Craft
      | undefined;

    if (!station) return;

    const purchase = pendingPurchase;
    const purchased = purchase
      ? player.ships.find((owned) => !purchase.ids.includes(owned.id))
      : undefined;

    if (purchased || hangarState.error) pendingPurchase = undefined;

    if (purchased && purchase) {
      notifyTrade({
        heading: purchased.name,
        surtitle: 'Purchased:',
        creditChange: -purchase.price,
      });
    }

    if (hangarState.error) hangarConfirmation = undefined;
    const confirmation = hangarConfirmation?.();

    if (confirmation) {
      hangarConfirmation = undefined;
      showNotification({ ...confirmation, type: 'success' });
    }

    if (purchased && selection.tab === 'hangar') {
      selection.key = selection.inspected = `owned:${purchased.id}`;
      hangarPaint = false;
      inDetails = true;
      detailOrigin = () =>
        query<HTMLButtonElement>(`.dock-row[value="owned:${purchased.id}"]`);
    }

    if (
      selection.tab === 'hangar' &&
      selection.key.startsWith('owned:') &&
      !selectedHangarShip()
    ) {
      selection.key = selection.inspected = '';
      inDetails = false;
      hangarPaint = false;
    }

    const trading = selection.tab === 'trade';
    const missions = selection.tab === 'missions';
    const launching = Boolean(player.launchRequested);
    const queued = launching && performance.now() - launchRequestedAt >= 300;

    // A reconnect or round change can invalidate the board while it is open.
    if (missions && !missionState.listed) applyMissionAction('LIST');
    const mission = missions && selection.key ? selectedMission() : undefined;

    if (missions && selection.key && !mission) {
      selection.key = selection.inspected = '';
      inDetails = false;
    }

    // Station offers rotate every ten minutes of simulation time.
    const resetMinutes =
      missions && !mission
        ? 10 - (Math.floor((ship.world.tick * simulationStep) / 60) % 10)
        : 0;
    const view = JSON.stringify([
      resetMinutes,
      launching,
      queued,
      selection,
      ship.definitionId,
      ship.name,
      inspectedCandidate,
      inDetails,
      hullHealth,
      ship.fuel,
      ship.moduleStates,
      ship.cargoContents.map((object) => [object.id, object.health]),
      player.credits,
      player.unlockedPaints,
      ship.shades,
      station.definitionId,
      station.name,
      station.moduleStates,
      station.cargoContents.map((object) => [object.id, object.health]),
      player.ships.map((owned) => [
        owned.id,
        owned.name,
        owned.hullHealth,
        owned.fuel,
        owned.shades,
        owned.moduleStates,
        owned.cargoContents.map((object) => [object.id, object.price]),
      ]),
      hangarState,
      hangarPaint,
      (missions || trading) && missionState,
      selection.tab === 'hangar' && missionState.active,
    ]);

    if (previousView === view) return;

    const focused = query<HTMLButtonElement>('button:focus');
    const focusGroup =
      focused?.closest(
        '[data-trade-items], [data-stock-items], nav, [data-action-group]',
      ) || inspector;
    const focusIndex = focused ? buttons(focusGroup).indexOf(focused) : -1;
    const focusKey = focused?.value;

    const hasShip = player.ships.length > 0;

    previousView = view;

    tradeEntry = undefined;

    if (trading) {
      const rows = new Map<string, TradeEntry>();

      for (const [kind, owner, selector] of [
        ['cargo', ship, '[data-trade-items]'],
        ['shop', station, '[data-stock-items]'],
      ] as const) {
        const entries = cargoMenuEntriesOf(owner);

        for (const entry of entries) {
          rows.set(`${kind}:${tradeKey(entry)}`, entry);
        }

        setRows(query(selector), TradeList({ entries, kind }));
      }

      const keepRow = (key: string) => {
        if (!key || rows.has(key)) return key;
        inDetails = false;
        return '';
      };

      selection.key = keepRow(selection.key);
      selection.inspected = keepRow(selection.inspected);
      tradeEntry = rows.get(selection.inspected || selection.key);
    }

    const backLabel = inDetails || selection.key ? 'Back' : 'Launch';
    const launchLabel = queued ? 'Launch queued' : 'Requesting launch';

    text('[data-back-label]', launching ? launchLabel : backLabel);
    query('[data-queue-notice]').hidden = !queued;
    query('nav').inert = query('.dock-workspace').inert = launching;
    launchButton.disabled =
      launching || (!hasShip && !inDetails && !selection.key);
    launchIcon.hidden =
      launching || !hasShip || Boolean(inDetails || selection.key);
    query('[data-launch-unavailable]').hidden =
      launching || !launchButton.disabled;

    const hullIndexOf = (mountIndex: number) =>
      ship.hullSegments.indexOf(mounts[mountIndex].hull.module);

    currentKey = trading ? selection.inspected || selection.key : selection.key;
    const [kind, indexText] = currentKey.split(':');
    const index = Number(indexText);
    const mount = kind === 'mount' ? mounts[index] : undefined;

    const selectedHull = (kind: string, index: number) => {
      if (kind === 'hull') return index;
      return kind === 'mount' && mounts[index] ? hullIndexOf(index) : -1;
    };

    const hullIndex = selectedHull(kind, index);
    const candidates = mount && !mount.module ? fitsOf(ship, mount) : [];

    const selectedCandidate = candidates.find(
      (item) => itemKey(item) === selection.candidate,
    );

    if (mount && !mount.module && selection.candidate && !selectedCandidate) {
      back();
      return;
    }

    const item: any = trading
      ? tradeEntry?.[0]
      : mount?.module || selectedCandidate;

    detail.hidden = Boolean(mount && !mount.module && !selectedCandidate);
    currentItem = item;
    const module =
      item && (item instanceof Module || typeof item === 'function')
        ? item
        : undefined;
    const category = module && moduleCategories.get(module.category);

    detail.style.setProperty('--ui-color', category?.color ?? '#eef');

    const stationName = station.name;

    text('[data-station]', stationName);
    const icon =
      query<HTMLCanvasElement>('.dock-station-icon').getContext('2d');

    icon.setTransform(1, 0, 0, 1, 48, 48);
    icon.clearRect(-48, -48, 96, 96);
    icon.lineWidth = 6;
    renderLandmarkIcon({ ctx: icon, object: station, radius: 42 });
    text('[data-fuel]', `${Math.round(ship.fuel)}/${ship.fuelCapacity} L`);
    text('[data-fuel-price]', money(ship.refuelCost));
    query<HTMLButtonElement>('[command="--refuel"]').disabled =
      !hasShip || !ship.refuelCost || player.credits < ship.refuelCost;
    text('[data-balance]', money(player.credits));
    text('[data-ship-name]', ship.name);
    const repairTotal = totalRepairCost(ship);

    text('[data-repair-total]', money(repairTotal));
    query<HTMLButtonElement>('[command="--repair-all"]').disabled =
      !hasShip || !repairTotal || player.credits < repairTotal;
    hullPaint.disabled = !hasShip;

    query('[data-ship-required]').hidden =
      hasShip || selection.tab !== 'overview';

    query('[data-market-disabled]').hidden = !trading || hasShip;
    inspector.querySelector<HTMLElement>('[command="--tab"]').hidden =
      selection.tab !== 'outfitting' || hasShip;
    text(
      '[data-cargo-total]',
      `${ship.cargoContents.length}/${ship.cargoSpace}`,
    );
    text(
      '[data-hull-total]',
      formatHealth(ship.hullHealthTotal, ship.hullMaxHealth),
    );
    text('[data-ship-mass]', `${ship.mass.toLocaleString('en-US')} kg`);
    text(
      '[data-power-storage]',
      `${ship.powerCapacity.toLocaleString('en-US')} MJ`,
    );
    text(
      '[data-module-count]',
      `${mounts.filter((entry) => entry.module).length}/${mounts.length}`,
    );

    tabs.forEach((tab) => {
      const selected = tab.value === selection.tab;
      const needsShip = tab.value === 'overview' || tab.value === 'outfitting';

      tab.ariaCurrent = selected ? 'page' : null;
      query(`[data-${tab.value}]`).hidden =
        !selected || (needsShip && !hasShip);
    });

    query('.dock-summary').hidden =
      !hasShip || trading || missions || selection.tab === 'hangar';
    query('.dock-center').hidden = !hasShip || trading || missions;
    query('[data-trade-stock]').hidden = !trading;
    missionPanel.hidden = !missions;
    missionPreview.hidden = !mission;
    query('[data-category]').className =
      difficultyColors.get(mission?.difficulty) || 'text-color';

    if (missions) {
      const { active, offers } = missionState;
      const accepted =
        mission && mission.id === selectedOffer && mission === active[0];

      selectedOffer = offers.includes(mission) ? mission.id : '';
      updateMissionList(accepted);
      setRows(missionPanel, MissionPanel({ mission }));
      setHtml(missionPreview, mission ? MissionIcon({ mission }) : '');
    }

    query('[data-hangar-actions]').hidden = true;
    query('[data-hangar-stats]').hidden = true;
    query('[data-hangar-status]').hidden = true;
    energy.hidden = false;
    text('[data-paint-heading]', 'Module paint');
    root.classList.toggle('dock-hangar', selection.tab === 'hangar');

    if (selection.tab === 'hangar') {
      updateHangar(station);

      if (purchased) {
        (buttons(detail)[0] || detail).focus();
      } else if (
        focused &&
        (!focused.isConnected ||
          focused.disabled ||
          !focused.getClientRects().length)
      ) {
        const available = buttons(focusGroup);

        (
          available[Math.min(Math.max(focusIndex, 0), available.length - 1)] ||
          detailOrigin?.() ||
          activeTab()
        ).focus();
      }

      return;
    }

    const nextStructure = JSON.stringify([
      hullHealth,
      mounts.map((entry) => [entry.module && entry.module.id, entry.health]),
    ]);

    if (structure !== nextStructure) {
      structure = nextStructure;

      setRows(
        loadout,
        ship.hullSegments
          .map((plan, hull) =>
            HullGroup({
              index: hull,
              current: hullHealth[hull],
              maximum: plan.health,
              mounts,
              hullIndexOf,
            }),
          )
          .join(''),
      );
    }

    loadout.querySelectorAll('button').forEach((button) => {
      button.ariaPressed = String(button.value === selection.key);
    });

    setRows(
      candidateList,
      candidates.map((entry) => CandidateRow({ entry })).join(''),
    );

    candidateList.querySelectorAll('button').forEach((button) => {
      button.ariaPressed = String(button.value === selection.candidate);
    });

    const paintHull = selection.key === 'paint';

    hullPaint.ariaPressed = String(paintHull);
    const overview = !currentKey || (trading && !item);

    let location = mission?.faction || '';

    if (item && (trading || selectedCandidate)) {
      location =
        kind === 'cargo' || selectedCandidate instanceof Module
          ? 'Cargo'
          : stationName;
    } else if (hullIndex >= 0) {
      location = `Hull ${hullNumber(hullIndex)}`;
    }

    text('[data-location]', location);
    text(
      '[data-category]',
      mission?.difficulty ?? category?.name ?? (item ? 'Item' : ''),
    );
    const heading = query('[data-location]').parentElement;

    heading.hidden = !heading.textContent.trim();
    let title = '';
    let description = '';

    const contract = tradeEntry?.[2];
    const delivery = tradeEntry && readyDelivery(tradeEntry);

    if (missions) {
      const count = missionState.offers.length;
      const availability = count
        ? `There ${count === 1 ? 'is 1 mission' : `are ${count} missions`} available at this time.\n\n`
        : '';

      title = mission?.title || 'Mission Board';
      description =
        mission?.description ||
        (missionState.busy
          ? 'Loading missions…'
          : `${availability}Available missions reset in ${resetMinutes} minute${resetMinutes === 1 ? '' : 's'}.`);
    } else if (paintHull) {
      title = 'Hull paint';
      description = 'Choose a color for the entire hull.';
    } else if (item) {
      title = item.name;
      description = item.description || '';

      if (contract) {
        title = tradeName(tradeEntry);
        description = delivery
          ? `Sell the shipment and collect a ${money(delivery.reward)} mission reward.`
          : `${contract.progress}\n\nSelling at the wrong station fails this mission.`;
      }

      if (selection.tab === 'outfitting' && module?.ammo) {
        const rounds = ship.cargoContents.reduce((sum, entry) => {
          if (
            entry instanceof Item &&
            entry.resource === module.ammo.resource
          ) {
            return sum + (entry.rounds || 0);
          }

          return sum;
        }, 0);

        title += ` (AMMO:${rounds})`;
      }
    } else if (kind !== 'hull') {
      if (overview) {
        ({ title, description } = tabContent.get(selection.tab));
      } else {
        title = 'Empty slot';
        description =
          'Fit a compatible module from cargo or buy one from the station.';
      }
    }

    if (!hasShip && selection.tab === 'outfitting') {
      description = 'No ship to outfit.';
    }

    text('[data-title]', title);
    query('[data-title]').hidden = !title;
    text('[data-description]', description);
    query('[data-description]').hidden = !description;
    detailPreview.hidden =
      kind !== 'hull' && (!trading || !item || module?.behavior === 'thruster');
    query('[data-candidate-panel]').hidden = !candidates.length;
    let maximum: number;
    let currentHealth: number;
    let repairCost = 0;

    if (kind === 'hull') {
      maximum = ship.hullSegments[index].health;
      currentHealth = hullHealth[index];
      repairCost = maximum - Math.floor(currentHealth);
    } else {
      maximum = module ? moduleMaximumHealth(module) : 0;
      currentHealth = maximum;

      if (mount?.module) {
        currentHealth = mount.health;
        repairCost = ship.repairCost(mount);
      } else if (item instanceof Module) {
        const activated = (item.constructor as typeof Module).health === 0;

        currentHealth = item.health || (activated ? item.healthActivated : 0);
      }
    }

    query('[data-health-panel]').hidden = trading || !maximum;
    text('[data-health]', formatHealth(currentHealth || 0, maximum));

    const weaponMarkup = module ? WeaponStats({ module }) : '';

    setHtml(query('[data-weapon-stats]'), weaponMarkup);
    query('[data-weapon-stats]').hidden = !weaponMarkup;
    setHtml(
      query('[data-module-power]'),
      module && !trading ? PowerStats({ module }) : '',
    );

    query('[data-module-power]').hidden =
      !module || trading || Boolean(module.forwardThrust);
    const dps =
      module && module.behavior !== 'beam' ? moduleWeaponDps(module) : '';

    const projectedMass = module?.forwardThrust
      ? ship.mounts.reduce((mass, mount) => {
          if (!mount.fits.some((Type: typeof Module) => Type.forwardThrust)) {
            return mass;
          }

          const currentMass = mount.module ? mount.module.mass : 0;

          return mass + module.mass - currentMass;
        }, ship.mass)
      : ship.mass;

    query('[data-weapon-dps]').hidden = !dps;
    text('[data-dps]', dps);

    setHtml(
      query('[data-thruster-stats]'),
      module
        ? ThrusterStats({
            module,
            turnRate: (ship.turnRate * ship.angularThrust) / projectedMass,
          })
        : '',
    );

    query('[data-thruster-stats]').hidden = !module?.forwardThrust;
    query('[data-mass-panel]').hidden = !module || trading;
    text('[data-mass]', module ? `${module.mass} KG` : '');
    const owned = item instanceof Module;
    const ammo = module?.ammo;
    const equipped = Boolean(mount?.module);
    const hasSpace = ship.cargoContents.length < ship.cargoSpace;

    actions.get('FIX').hidden = trading || (kind !== 'hull' && !equipped);
    actions.get('FIX').disabled = !repairCost || player.credits < repairCost;
    actions.get('REMOVE').hidden = trading || !equipped;
    actions.get('REMOVE').disabled = !hasSpace;
    actions.get('SELL').hidden = trading || (!owned && kind !== 'cargo');
    actions.get('BUY_AMMO').hidden = trading || !ammo;
    actions.get('BUY_AMMO').disabled =
      !hasSpace ||
      !station.cargoContents.some((item) => item.resource === ammo?.resource) ||
      player.credits < ammo?.price;
    actions.get('BUY').hidden = trading || !item || owned || kind === 'cargo';
    actions.get('BUY').disabled =
      (!hasSpace && (!mount || equipped)) || player.credits < item?.price;
    actions.get('EQUIP').hidden = trading || !owned || !mount || equipped;
    actionGroup.hidden = !actionGroup.querySelector('button:not([hidden])');

    text('[data-repair]', money(repairCost));
    text('[data-buy-label]', buyLabel(item?.price));
    text('[data-buy-ammo-label]', buyLabel(ammo?.price, 'Buy ammo'));
    text('[data-price]', money(item?.price || 0));
    text('[data-ammo-price]', money(ammo?.price || 0));
    text('[data-sale]', `+${money(item?.price || 0)}`);
    query('[data-trade-price-panel]').hidden = !trading || !item;
    const tradePriceLabel = kind === 'cargo' ? 'Sell price' : 'Buy price';

    text(
      '[data-trade-price-label]',
      delivery ? 'Sale + reward' : tradePriceLabel,
    );
    text('[data-trade-value]', money(tradeEntry ? tradePrice(tradeEntry) : 0));
    query('[data-trade-value]').classList.toggle(
      'text-red',
      kind === 'shop' && player.credits < item?.price,
    );
    query('[data-paint-panel]').hidden = trading || (!paintHull && !owned);
    query('[data-paint-heading]').hidden = paintHull;
    const paintUnsupported = module instanceof SearchLight;

    query('[data-paint-unsupported]').hidden = !paintUnsupported;
    paints.hidden = paintUnsupported;
    paints.className = `dock-paints${paintHull ? '' : ' mt-4'}`;

    swatches.forEach((element, at) => {
      element.disabled = !paintUnlocked(paintColors[at]);
      element.ariaPressed = String(
        (paintHull ? ship : item)?.shades?.[2] === paintColors[at][2],
      );
    });

    const [previewKind, previewIndexText] = selection.inspected.split(':');
    const previewIndex = Number(previewIndexText);
    const previewMount =
      previewKind === 'mount' ? mounts[previewIndex] : undefined;
    const previewHull = selectedHull(previewKind, previewIndex);
    const previewCandidate =
      selection.inspected === selection.key
        ? candidates.find((item) => itemKey(item) === inspectedCandidate) ||
          selectedCandidate
        : undefined;
    const stats = shipStats(ship, previewCandidate);

    text('[data-instrument-mass]', `${stats.mass.toLocaleString('en-US')} kg`);
    text(
      '[data-instrument-acceleration]',
      `${stats.acceleration.toFixed(0)} m/s²`,
    );
    text('[data-instrument-speed]', `${stats.maxSpeed.toFixed(0)} m/s`);
    text('[data-instrument-turn]', `${stats.turnRate.toFixed(0)} °/s`);
    text(
      '[data-instrument-storage]',
      `${stats.powerCapacity.toLocaleString('en-US')} MJ`,
    );

    const consumers = mounts.flatMap<{
      module: Module | typeof Module;
      at: number;
    }>(({ module }, at) => (module ? [{ module, at }] : []));

    if (previewCandidate) {
      consumers.push({ module: previewCandidate, at: index });
    }

    const highlightedCategories = new Set<ModuleCategory>();
    const idle: PowerEntry[] = [];
    const active: PowerEntry[] = [];
    let output = 0;

    for (const { module, at } of consumers.sort(comparePowerEntries)) {
      const selected = previewMount
        ? at === previewIndex
        : hullIndexOf(at) === previewHull;
      const highlighted = previewHull < 0 || selected;

      if (selected) highlightedCategories.add(module.category);
      output += module.powerGenerated ?? 0;
      idle.push({ module, highlighted, value: module.power ?? 0 });

      active.push({
        module,
        highlighted,
        value: Math.max(module.powerActivated ?? 0, module.powerFiring ?? 0),
      });
    }

    const total = (entries: PowerEntry[]) =>
      entries.reduce((sum, { value }) => sum + value, 0);
    const activeTotal = total(active);
    const scale = Math.max(activeTotal, output, 1);

    query('[data-fitting-preview]').hidden = !previewCandidate;
    text('[data-generation]', `${output.toFixed(1)} MW`);
    text('[data-output]', `${output.toFixed(1)} MW`);

    energy.classList.toggle('dock-inspecting', previewHull >= 0);

    moduleCategoryIds.forEach((category, index) => {
      legendPanel.children[index].classList.toggle(
        'dock-energy-highlight',
        highlightedCategories.has(category),
      );
    });

    setRows(
      query('[data-power-bars]'),
      PowerBar({
        label: 'Idle',
        entries: idle,
        total: total(idle),
        output,
        scale,
      }) +
        PowerBar({
          label: 'Active',
          entries: active,
          total: activeTotal,
          output,
          scale,
        }),
    );

    preview.update(ship, {
      hull: previewHull,
      mount: previewMount ? previewIndex : -1,
      candidate: previewCandidate,
    });

    drawThumbnails();

    if (
      focused &&
      (!focused.isConnected ||
        focused.disabled ||
        !focused.getClientRects().length) &&
      (!focused.classList.contains('dock-trade-row') ||
        root.classList.contains('dock-keyboard'))
    ) {
      const available = buttons(focusGroup);
      let candidateFocus: HTMLElement | undefined;

      if (mount && !mount.module && !selectedCandidate) {
        candidateFocus = candidates.length
          ? buttons(candidateList)[0] || candidateList
          : detailOrigin?.();
      }

      const replacement =
        candidateFocus ||
        available.find((button) => focusKey && button.value === focusKey) ||
        available.find(
          (button) =>
            selection.candidate && button.value === selection.candidate,
        ) ||
        available[Math.min(Math.max(focusIndex, 0), available.length - 1)] ||
        detailOrigin?.() ||
        activeTab();

      replacement.focus();
    }

    if (trading && !inDetails && !selection.key) detailOrigin = undefined;
  };

  const open = (tab: string) => {
    hangarPaint = false;
    inDetails = false;
    footerOrigin = undefined;
    detailOrigin = undefined;
    selection.tab = tab;
    selection.key = selection.inspected = selection.candidate = '';
    inspectedCandidate = '';

    update();
  };

  const inspect = (element: HTMLButtonElement) => {
    const key = element.value;

    if (!key) return;

    if (selection.tab === 'hangar' || selection.tab === 'missions') return;

    if (element.closest('[data-candidates]')) {
      inspectedCandidate = key;
    } else {
      inDetails = false;
      selection.inspected = key;
      inspectedCandidate = '';
    }

    update();
  };

  const selectRow = (element: HTMLButtonElement) => {
    const keyboard = root.classList.contains('dock-keyboard');
    const key = element.value;

    playNavigationSound('select');

    if (selection.tab === 'hangar' && key !== selection.key) {
      hangarPaint = false;
    }

    const candidate = element.closest('[data-candidates]');

    if (candidate) {
      selection.candidate = key;
    } else {
      rememberOrigin(element);
      selection.key = key;
      selection.candidate = '';
    }

    inspect(element);
    inDetails = true;
    update();

    if (!candidate || keyboard) {
      if (!key.startsWith('mount:') || currentItem) {
        (buttons(detail)[0] || detail).focus();
      } else if (candidateList.getClientRects().length) {
        const first = keyboard && buttons(candidateList)[0];

        (first || candidateList).focus();
      } else {
        element.focus();
      }
    }

    if (candidate || (selection.tab === 'missions' && !keyboard)) {
      detail.scrollTop = 0;
    }
  };

  const back = () => {
    if (player.launchRequested) return;

    if (!inDetails && !selection.key) {
      if (!player.ships.length) {
        query<HTMLDialogElement>('#launch-dialog').showModal();
      } else if (player.ship.dockedTo) {
        launchRequestedAt = performance.now();

        player.launchRequested = {
          shipId: player.ship.id,
          stationId: player.ship.dockedTo,
          sent: false,
        };

        update();
      }

      return;
    }

    playNavigationSound('unselect');

    if (
      selection.tab === 'outfitting' &&
      selection.key.startsWith('mount:') &&
      selection.candidate
    ) {
      const candidate = buttons(candidateList).find(
        (button) => button.value === selection.candidate,
      );

      selection.candidate = '';
      selection.inspected = selection.key;
      inspectedCandidate = '';
      inDetails = true;
      (candidate || candidateList).focus();
      update();
      return;
    }

    inDetails = false;
    const row =
      detailOrigin?.() ||
      query<HTMLButtonElement>(
        `.dock-row[value="${selection.key || selection.inspected}"]`,
      );

    selection.key = selection.candidate = '';
    hangarPaint = false;
    inspectedCandidate = '';
    detailOrigin = undefined;
    selection.inspected = row?.value || '';
    (row || (selection.tab === 'overview' ? hullPaint : activeTab())).focus();
    update();
  };

  const repairAll = () => {
    const ship = player.ship;

    if (player.credits < totalRepairCost(ship)) return;
    const options = { repairAll: true };

    applyCraftAction(ship, { action: 'repair' }, options);

    ship.mounts.forEach((mount, index) => {
      if (mount.module) {
        applyCraftAction(
          ship,
          { action: 'repair', mount: index, moduleId: mount.module.id },
          options,
        );
      }
    });
  };

  renameDialog.oncommand = (event) => {
    const { command } = event as CommandEvent;

    if (command !== 'show-modal') return;
    const ship = selectedHangarShip();

    renameInput.value = ship.name;
    renameInput.select();

    renameInput.form.onsubmit = () => {
      applyHangarAction('RENAME', ship.id, renameInput.value.trim());
      update();
    };
  };

  saleDialog.oncommand = (event) => {
    const { command } = event as CommandEvent;

    if (command !== 'show-modal') return;
    const ship = selectedHangarShip();
    const { values, total } = saleQuote(ship);

    saleDialog.innerHTML = ShipSaleConfirmation({
      name: ship.name,
      values,
      total,
    });

    saleDialog.querySelector('form').onsubmit = () => {
      if (
        hangarState.busy ||
        !player.ships.some((owned) => owned.id === ship.id)
      ) {
        return;
      }

      hangarConfirmation = () =>
        player.ships.some((owned) => owned.id === ship.id)
          ? undefined
          : { heading: ship.name, surtitle: 'Sold:', creditChange: total };

      applyHangarAction('SELL', ship.id);
      update();
    };
  };

  window.addEventListener(
    'keydown',
    (event) => {
      const origin = event.composedPath()[0];

      if (
        ui.current !== screen ||
        event.defaultPrevented ||
        (origin instanceof Element && origin.closest('.toast-notifications')) ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        document.querySelector('dialog[open]')
      ) {
        return;
      }

      const focused = query(':focus');
      const horizontal =
        event.key === 'ArrowLeft' || event.key === 'ArrowRight';
      const vertical = event.key === 'ArrowUp' || event.key === 'ArrowDown';

      if (horizontal || vertical || ['Tab', 'Enter', ' '].includes(event.key)) {
        setKeyboard(true);
      }

      if (event.key === 'Tab') {
        ui.element.classList.remove('ui-arrow-navigation');

        if (focused?.matches('abbr')) return;

        const available = buttons();
        const index = available.indexOf(focused as HTMLButtonElement);

        if (
          index < 0 ||
          (event.shiftKey ? index === 0 : index === available.length - 1)
        ) {
          event.preventDefault();

          if (focused !== detail && focused !== candidateList) {
            available.at(event.shiftKey ? -1 : 0)?.focus();
          } else if (event.shiftKey) {
            (
              buttons(query('[data-trade-stock]')).at(-1) ||
              buttons(query('[data-sidebar]')).at(-1)
            )?.focus();
          } else {
            (buttons(inspector)[0] || firstButton('.dock-footer'))?.focus();
          }
        }

        return;
      }

      if ((event.key === 'Enter' || event.key === ' ') && event.repeat) {
        event.preventDefault();
        return;
      }

      if (!horizontal && !vertical) return;
      event.preventDefault();
      ui.element.classList.add('ui-arrow-navigation');

      if (!focused) {
        focusMenuTarget(activeTab(), event.key);
        return;
      }

      const direction =
        event.key === 'ArrowDown' || event.key === 'ArrowRight' ? 1 : -1;
      const inTabs = focused.closest('.ui-tabs');
      const inDetail = focused.closest('.dock-detail');
      const inPaints = focused.closest('[data-paints]');
      const inCandidates = focused.closest('[data-candidates]');
      const footer = firstButton('.dock-footer');
      let target: HTMLElement;

      if (inDetail) {
        if (horizontal) {
          target = inPaints
            ? nextMenuTarget({ group: inPaints, direction })
            : focused;
        } else {
          target =
            nextMenuTarget({
              group: inDetail,
              direction,
              rows: '[data-paints]',
            }) || focused;
        }
      } else if (vertical && inCandidates) {
        target = nextMenuTarget({ group: inCandidates, direction }) || focused;
      } else if (horizontal) {
        if (inTabs) {
          target = nextMenuTarget({ group: inTabs, direction });
        } else if (
          selection.tab === 'trade' &&
          focused.closest('[data-trade-items], [data-stock-items]')
        ) {
          const columns = ['[data-trade-items]', '[data-stock-items]'].map(
            (selector) =>
              [...query(selector).querySelectorAll('.dock-trade-table')]
                // Each heading and its preceding gap occupy two row positions.
                .flatMap((table) => [null, null, ...buttons(table)]),
          );
          const to = direction < 0 ? 0 : 1;
          const index = columns[1 - to].indexOf(focused as HTMLButtonElement);

          if (index >= 0) {
            const rows = columns[to];
            const at = Math.min(index, rows.length - 1);

            target = rows[at] || rows[at - 1] || rows[at + 1];
          }
        }
      } else if (inTabs) {
        if (direction > 0) {
          target =
            firstButton('[data-sidebar]') ||
            firstButton('[data-trade-stock]') ||
            footer;
        }
      } else if (focused === footer) {
        if (direction < 0) {
          target =
            (footerOrigin?.isConnected &&
            buttons().includes(footerOrigin as HTMLButtonElement)
              ? footerOrigin
              : undefined) ||
            buttons(inspector).at(-1) ||
            buttons(query('[data-trade-stock]')).at(-1) ||
            buttons(query('[data-sidebar]')).at(-1) ||
            activeTab();
        }
      } else {
        const group =
          focused.closest('[data-hangar]') ||
          focused.closest('[data-trade-items], [data-stock-items], nav');
        const column = group ? buttons(group) : [];
        const index = column.indexOf(focused as HTMLButtonElement);

        target =
          column[index + direction] || (direction > 0 ? footer : activeTab());
      }

      if (target === footer) footerOrigin = focused;
      focusMenuTarget(target, event.key);
    },
    { capture: true, signal: screen.signal },
  );

  ['focusin', 'pointermove', 'pointerdown'].forEach((type) => {
    root.addEventListener(
      type,
      (event) => {
        const target = event.composedPath()[0] as HTMLElement;
        const element = target.closest<HTMLButtonElement>('.dock-row');

        if (type !== 'focusin') {
          setKeyboard(false);
        } else if (target.matches(':focus-visible')) {
          setKeyboard(true);
        }

        if (
          type === 'focusin' &&
          target.closest('.dock-inspector') &&
          currentKey
        ) {
          if (!detailOrigin) {
            const row = query<HTMLButtonElement>(
              `.dock-row[value="${currentKey}"]`,
            );

            if (row) rememberOrigin(row);
          }

          inDetails = true;
          selection.inspected = currentKey;
        }

        if (element) {
          inspect(element);
        } else {
          if (type === 'focusin') inspectedCandidate = '';
          update();
        }
      },
      { signal: screen.signal },
    );
  });

  ['pointerout', 'focusout'].forEach((type) => {
    root.addEventListener(
      type,
      (event) => {
        const target = event.composedPath()[0] as HTMLElement;
        const related = (event as FocusEvent)
          .relatedTarget as HTMLElement | null;

        const candidateSelector = '[data-candidates] .dock-row';
        const fromCandidate = target.closest(candidateSelector);
        const toCandidate = related?.closest?.<HTMLElement>(candidateSelector);

        if (fromCandidate && type === 'focusout' && toCandidate) return;

        if (fromCandidate && fromCandidate !== toCandidate) {
          const active =
            (type === 'pointerout' &&
              candidateList.querySelector<HTMLButtonElement>(
                '.dock-row:focus-visible',
              )) ||
            (ui.element.classList.contains('ui-arrow-navigation')
              ? null
              : candidateList.querySelector<HTMLButtonElement>(
                  '.dock-row:hover',
                ));
          const key = active?.value || '';

          if (inspectedCandidate !== key) {
            inspectedCandidate = key;
            update();
          }
        }

        const rowSelector =
          '[data-loadout] .dock-row, [data-trade-items] .dock-row, [data-stock-items] .dock-row';
        const from = target.closest(rowSelector);
        const to = related?.closest?.(rowSelector);

        // The destination row's focusin will inspect and render it directly.
        if (!from || from === to || (type === 'focusout' && to)) return;

        if (selection.tab === 'trade' && related?.closest?.('.dock-detail')) {
          return;
        }

        const active = query<HTMLButtonElement>(
          `:is(${rowSelector}):hover, :is(${rowSelector}):focus`,
        );
        const key = active?.value || selection.key;

        if (selection.inspected === key) return;
        selection.inspected = key;
        update();
      },
      { signal: screen.signal },
    );
  });

  root.addEventListener(
    'pointerdown',
    (event) => {
      const target = event.composedPath()[0] as HTMLElement;

      if (
        !event.isPrimary ||
        event.button !== 0 ||
        target.closest('button, .dock-detail, dialog')
      ) {
        return;
      }

      query(':focus')?.blur();
      open(selection.tab);
    },
    { signal: screen.signal },
  );

  root.oncommand = (event) => {
    const { command: action, source } = event as CommandEvent;
    const element = source as HTMLButtonElement;

    if (element.matches(':disabled, [aria-disabled="true"]')) return;
    const ship = player.ship;

    if (action === '--tab') {
      element.closest('dialog')?.close();

      if (element.value === 'missions') missionState.listed = false;
      open(element.value);
      activeTab().focus();
      return;
    }

    if (action === '--select') {
      selectRow(element);
      return;
    }

    if (action === '--refuel') {
      refuelShip(ship);
      update();

      if (element.disabled) firstButton('[data-overview]')?.focus();
      return;
    }

    if (action === '--launch') return back();

    if (element.closest('[data-mission-panel]')) {
      const mission = selectedMission();
      const command = element.value as MissionAction['command'];

      if (mission) applyMissionAction(command, mission.id);
      update();
      return;
    }

    if (selection.tab === 'hangar') {
      const owned = selectedHangarShip();
      const command = element.value;

      if (action === '--paint' && owned) {
        const paint = element.value;
        const shades = paintColors[Number(paint)];

        if (!hangarState.busy && shades && owned.shades !== shades) {
          hangarConfirmation = () =>
            player.ships.find((ship) => ship.id === owned.id)?.shades === shades
              ? { heading: 'PAINT APPLIED', shades }
              : undefined;
        }

        applyHangarAction('PAINT', owned.id, paint);
      } else if (command === 'BUY' || command === 'SPECIAL') {
        const definition = selection.key.slice('offer:'.length);
        const price =
          command === 'SPECIAL'
            ? player.credits
            : hangarState.shipsForSale?.find(
                (offer) => offer.ship === definition,
              )?.price;

        if (price !== undefined && !hangarState.busy) {
          pendingPurchase = { ids: player.ships.map(({ id }) => id), price };
          applyHangarAction(command, 0, definition);
        }
      } else if (owned) {
        if (command === 'PAINT') {
          hangarPaint = !hangarPaint;
        } else if (
          command === 'PILOT' ||
          command === 'REPAIR' ||
          command === 'REFUEL'
        ) {
          applyHangarAction(command, owned.id);
        }
      }

      update();

      if (command === 'PAINT' && hangarPaint) {
        firstButton('[data-paints]')?.focus();
      }

      return;
    }

    if (action === '--hull-paint') {
      rememberOrigin(element);
      inDetails = true;
      selection.key = selection.inspected = 'paint';
      selection.candidate = '';
      inspectedCandidate = '';
      update();
      firstButton('[data-paints]')?.focus();
      return;
    } else if (action === '--repair-all') {
      repairAll();
    } else {
      const trade = action === '--trade';

      if (trade) inspect(element);
      const [kind, value] = currentKey.split(':');
      const index = Number(value),
        mount = kind === 'mount' ? ship.mounts[index] : undefined;
      const item: any = currentItem;
      let command = element.value;

      const delivery = tradeEntry && readyDelivery(tradeEntry);

      if (trade && delivery) {
        applyMissionAction('COMPLETE', delivery.id);
        update();
        return;
      }

      if (trade) command = kind === 'shop' ? 'BUY' : 'SELL';
      const creditsBefore = player.credits;

      if (action === '--paint') {
        const changed = element.ariaPressed !== 'true';
        const paint = Number(element.value);

        const painted = applyCraftAction(ship, {
          action: 'paint',
          paint,
          ...(selection.key !== 'paint' && {
            moduleId: item.id,
            ...(mount?.module && { mount: index }),
          }),
        });

        if (painted && changed) {
          showNotification({
            heading: 'PAINT APPLIED',
            type: 'success',
            shades: paintColors[paint],
          });
        }
      }

      if (command === 'FIX') {
        if (kind === 'hull') {
          repairHullSegment({ ship, hullIndex: index });
        } else {
          applyCraftAction(ship, {
            action: 'repair',
            moduleId: item.id,
            mount: index,
          });
        }
      }

      if (command === 'BUY') {
        const stockObject =
          kind === 'shop' &&
          (
            ship.world?.entities.get(ship.dockedTo) as Craft | undefined
          )?.cargoContents.find((object) =>
            item instanceof Module
              ? object.id === item.id
              : object.item === item,
          );

        let applied: ReturnType<typeof applyCraftAction>;

        if (stockObject) {
          applied = applyCraftAction(ship, {
            action: 'buyStock',
            objectIds: [stockObject.id],
          });
        } else if (typeof item === 'function') {
          applied = applyCraftAction(ship, {
            action: 'buy',
            module: moduleTypes.indexOf(item),
            ...(mount && { mount: index }),
          });
        }

        if (applied) {
          notifyTrade({
            heading: item.name,
            surtitle:
              applied.action === 'buy' && applied.mount !== undefined
                ? 'Purchased & Equipped:'
                : 'Purchased:',
            creditChange: player.credits - creditsBefore,
          });
        }

        if (applied?.action === 'buyStock') {
          inDetails = false;
          selection.key = '';
        }

        if (applied?.action === 'buy') {
          selection.candidate = `owned-${applied.moduleId}`;
          inspectedCandidate = '';

          if (mount?.module) {
            selection.candidate = '';
            update();
            (buttons(detail)[0] || detail).focus();
            return;
          }
        }
      }

      if (command === 'BUY_AMMO') {
        const stock = (
          ship.world?.entities.get(ship.dockedTo) as Craft
        )?.cargoContents.find(
          (object) =>
            object instanceof Item && object.resource === item.ammo?.resource,
        );

        if (
          stock &&
          applyCraftAction(ship, {
            action: 'buyStock',
            objectIds: [stock.id],
          })
        ) {
          notifyTrade({
            heading: stock.name,
            surtitle: 'Purchased:',
            creditChange: player.credits - creditsBefore,
          });
        }
      }

      if (command === 'EQUIP') {
        const applied = applyCraftAction(ship, {
          action: 'equip',
          moduleId: item.id,
          mount: index,
        });

        if (applied) {
          showNotification({
            heading: item.name,
            surtitle: 'Equipped:',
            type: 'success',
          });

          selection.candidate = '';
          inspectedCandidate = '';
          update();
          (buttons(detail)[0] || detail).focus();
          return;
        }
      }

      if (command === 'REMOVE') {
        const removed = mount?.module;

        if (removed && removeModule({ ship, mount: index })) {
          showNotification({
            heading: removed.name,
            surtitle: 'Removed:',
            type: 'success',
          });
        }

        selection.candidate = '';
        inspectedCandidate = '';
      }

      if (command === 'SELL') {
        const object =
          item instanceof Module
            ? item
            : ship.cargoContents.find(
                (object) =>
                  object.item === item &&
                  deliveryFor(object.id)?.id === tradeEntry?.[2]?.id,
              );

        const sold = applyCraftAction(ship, {
          action: 'sell',
          objectIds: object ? [object.id] : [],
        });

        if (sold) {
          const sale = {
            heading: item.name,
            surtitle: 'Sold:',
            creditChange: player.credits - creditsBefore,
          };

          if (item.resource !== 0 || !unlockPaint('CYAN', sale.heading, sale)) {
            notifyTrade(sale);
          }

          if (selection.tab === 'outfitting') {
            selection.candidate = '';
            inspectedCandidate = '';
          }
        }

        if (kind === 'cargo') {
          inDetails = false;
          selection.key = '';
        }
      }
    }

    update();

    if (!inDetails && !selection.key) detailOrigin = undefined;
  };

  screen.signal.addEventListener('abort', preview.destroy);

  screen.signal.addEventListener('abort', () => {
    if (!player.launchRequested?.sent) player.launchRequested = undefined;
    thumbnailObserver.disconnect();
    shipPreview.clearItemThumbnail(detailPreview);
  });

  screen.update = update;
  screen.escape = back;
  applyHangarAction('LIST');
  return screen;
};

export default { createDocked };
