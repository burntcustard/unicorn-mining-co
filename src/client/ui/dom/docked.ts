import { DockedScreen } from '../components/dock/docked-screen';
import { LaunchDialog } from '../components/dialogs/launch-dialog';
import { ShipSaleDialog } from '../components/dialogs/ship-sale-dialog';
import { RenameDialog } from '../components/dialogs/rename-dialog';
import { PaintSwatch } from '../components/dock/paint-swatch';
import { PowerLegend } from '../components/dock/power-legend';
import { elementFromHtml } from '../components/element';
import { PowerBar } from '../components/dock/power-bar';
import { TradeList } from '../components/dock/trade-list';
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
import pentagon from '../icons/corral-5.svg?raw';
import hexagon from '../icons/corral-6.svg?raw';
import {
  createScreen,
  focusMenuTarget,
  menuRowFilter,
  nextMenuButton,
  query,
  ui,
} from './ui';
import { showNotification } from './notifications';
import { player, paintUnlocked, unlockPaint } from '../../player';
import { paintColors } from '../../../specs/colors';
import { type Craft } from '../../objects/craft';
import { Module, moduleMaximumHealth } from '../../objects/modules/module';
import { moduleTypes, SearchLight } from '../../objects/modules';
import { fitsOf, cargoMenuEntriesOf } from '../docked-model';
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
import { Ship } from '../../objects/ship';
import { Item } from '../../objects/item';
import { shipSpecsById, type ShipId } from '../../../specs/ships';
import { moduleTypesById } from '../../objects/modules';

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
        'Sell cargo or buy station stock. Click a row to trade one item.',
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

const createDocked = () => {
  const screen = createScreen(DockedScreen());
  const root = screen.element;

  root.insertAdjacentHTML('beforeend', LaunchDialog() + RenameDialog());
  const preview = shipPreview.createShipPreview(
    query<HTMLCanvasElement>(root, '.dock-preview'),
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
  let currentKey = '';
  let hangarPaint = false;
  let dialogShipId = 0;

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

  const renameDialog = query<HTMLDialogElement>(
    root,
    '[data-ship-rename-dialog]',
  );
  const renameInput = query<HTMLInputElement>(root, '#ship-name');
  const showroom = new Map<ShipId, Ship>();

  const showroomShip = (id: ShipId) => {
    let ship = showroom.get(id);

    if (!ship) {
      ship = new Ship({ shipType: id });
      shipSpecsById
        .get(id)
        .initialLoadout.forEach(({ mount, module }) =>
          ship.fit(new (moduleTypesById.get(module))(), ship.mounts[mount]),
        );
      showroom.set(id, ship);
    }

    return ship;
  };

  const selectedHangarShip = () =>
    player.ships.find((ship) => selection.key === `owned:${ship.id}`);
  const saleValues = (ship: Ship): [string, number][] => [
    [
      'Ship',
      shipSpecsById.get((ship.definitionId || 'mustang') as ShipId).price,
    ],
    [
      'Cargo',
      ship.cargoContents.reduce((sum, object) => sum + (object.price || 0), 0),
    ],
    [
      'Modules',
      ship.mounts.reduce(
        (sum, mount) => sum + (mount.module ? mount.module.price : 0),
        0,
      ),
    ],
    [
      'Repairs',
      -ship.repairCost() -
        ship.mounts.reduce((sum, mount) => sum + ship.repairCost(mount), 0),
    ],
    ['Refueling', -ship.refuelCost],
  ];
  const salePrice = (ship: Ship) =>
    saleValues(ship).reduce((sum, [, value]) => sum + value, 0);

  const setKeyboard = (keyboard: boolean) => {
    root.classList.toggle('dock-keyboard', keyboard);
    root.classList.toggle('dock-pointer', !keyboard);
  };

  const text = (selector: string, value: string) => {
    query(root, selector).textContent = value;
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

  const detail = query(root, '.dock-detail');
  const inspector = query(root, '.dock-inspector');
  const candidateList = query(root, '[data-candidates]');
  const energy = query(root, '.dock-energy');
  const loadout = query(root, '[data-loadout]');
  const detailPreview = query<HTMLCanvasElement>(root, '[data-detail-preview]');
  const launchIcon = query<HTMLCanvasElement>(root, '.dock-launch-icon');
  const buttons = (element: ParentNode = root) =>
    [
      ...element.querySelectorAll<HTMLButtonElement>(
        'button:not(:disabled, [aria-disabled="true"])',
      ),
    ].filter((button) => button.getClientRects().length);
  const firstButton = (selector: string) => buttons(query(root, selector))[0];
  const activeTab = () =>
    query<HTMLButtonElement>(root, '[data-tab][aria-current="page"]');
  let detailOrigin: (() => HTMLElement) | undefined;

  const rememberOrigin = (element: HTMLElement) => {
    const group =
      element.closest('[data-trade-items], [data-stock-items], nav') || root;
    const index = buttons(group).indexOf(element as HTMLButtonElement);
    const key = element.getAttribute('data-key');

    detailOrigin = () => {
      const available = buttons(group);

      return (
        available.find((button) =>
          key ? button.getAttribute('data-key') === key : button === element,
        ) ||
        available[Math.min(index, available.length - 1)] ||
        activeTab()
      );
    };
  };

  const drawThumbnails = () => {
    shipPreview.shipThumbnail(launchIcon, player.ship);

    root
      .querySelectorAll<HTMLCanvasElement>('[data-ship-thumbnail]')
      .forEach((element) => {
        const key = element.closest('[data-key]').getAttribute('data-key');
        const ship = key.startsWith('owned:')
          ? player.ships.find((ship) => key === `owned:${ship.id}`)
          : showroom.get(key.slice('offer:'.length) as ShipId);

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
  thumbnailObserver.observe(detailPreview);
  thumbnailObserver.observe(launchIcon);
  thumbnailObserver.observe(query(root, '[data-hangar]'));

  const actions = [
    ...root.querySelectorAll<HTMLButtonElement>('[data-command]'),
  ];

  const legendPanel = query(root, '.dock-energy-legend');

  legendPanel.innerHTML = PowerLegend();
  const paints = query(root, '[data-paints]');

  paints.innerHTML = paintColors
    .map((shades, index) => PaintSwatch({ index, color: shades[2] }))
    .join('');
  const swatches = [...paints.querySelectorAll('button')];

  const updateHangar = (station: Craft) => {
    const offers = hangarState.shipsForSale || [];
    const owned = selectedHangarShip();
    const mustangOffer = offers.find((entry) => entry.ship === 'mustang');
    const special =
      mustangOffer &&
      player.credits < mustangOffer.price &&
      player.ships.reduce(
        (sum, ship) => sum + salePrice(ship),
        player.credits,
      ) < mustangOffer.price;
    const offer = offers.find(
      (entry) => selection.key === `offer:${entry.ship}`,
    );
    let ship = owned;

    if (offer) ship = showroomShip(offer.ship);

    setRows(
      query(root, '[data-owned-ships]'),
      OwnedShips({ selected: selection.key }),
    );

    setRows(
      query(root, '[data-ships-for-sale]'),
      offers
        .map((offer) => {
          const name = shipSpecsById.get(offer.ship).name;

          showroomShip(offer.ship);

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
    query(root, '[data-location]').parentElement.hidden = !ship;
    text(
      '[data-category]',
      ship
        ? shipSpecsById.get((ship.definitionId || 'mustang') as ShipId).name
        : '',
    );
    text('[data-title]', ship?.name || 'Hangar');
    query(root, '[data-title]').hidden = false;
    text('[data-description]', description);
    query(root, '[data-description]').hidden = Boolean(offer);
    const status =
      hangarState.error ||
      (hangarState.busy && !hangarState.shipsForSale ? 'Loading hangar…' : '');

    text('[data-hangar-status]', status);
    query(root, '[data-hangar-status]').hidden = !status;
    query(root, '[data-hangar-stats]').hidden = !ship;
    setHtml(
      query(root, '[data-hangar-stats]'),
      ship ? ShipStats({ ship }) : '',
    );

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
      query(root, selector).hidden = true;
    });

    const total = owned
      ? owned.repairCost() +
        owned.mounts.reduce((sum, mount) => sum + owned.repairCost(mount), 0)
      : 0;

    query(root, '[data-hangar-actions]').hidden = !ship;

    root
      .querySelectorAll<HTMLButtonElement>('[data-hangar-command]')
      .forEach((button) => {
        const command = button.getAttribute('data-hangar-command');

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
          (command === 'BUY' && player.credits < offer?.price) ||
          (command === 'REPAIR' && (!total || player.credits < total)) ||
          (command === 'REFUEL' &&
            (!owned?.refuelCost || player.credits < owned.refuelCost));
      });

    text('[data-ship-buy-label]', buyLabel(offer?.price));
    query(root, '[data-special-offer]').hidden =
      !special || offer?.ship !== 'mustang';
    text(
      '[data-special-offer]',
      `This offer allows you to rebuy a mustang with new modules, however it costs your remaining unicredits (${player.credits.toLocaleString('en-US')}) and will automatically sell any items and ships you currently own.`,
    );
    text('[data-ship-price]', money(offer?.price || 0));
    text('[data-ship-repair]', money(total));
    text('[data-ship-refuel]', money(owned?.refuelCost || 0));
    text('[data-ship-sale]', `+${money(owned ? salePrice(owned) : 0)}`);
    query(root, '[data-paint-panel]').hidden = !owned || !hangarPaint;
    query(root, '[data-paint-heading]').hidden = false;
    text('[data-paint-heading]', 'Hull paint');
    query(root, '[data-paint-unsupported]').hidden = true;
    query(root, '[data-paints]').hidden = false;

    swatches.forEach((button, index) => {
      button.disabled = hangarState.busy || !paintUnlocked(paintColors[index]);
      button.setAttribute(
        'aria-pressed',
        String(owned?.shades === paintColors[index]),
      );
    });

    query(root, '.dock-center').hidden = !ship;
    energy.hidden = true;
    query(root, '[data-fitting-preview]').hidden = true;

    if (ship) {
      preview.update(ship, {
        hull: -1,
        mount: -1,
        active: offer ? 'all' : false,
      });
    }

    drawThumbnails();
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
        root.querySelector<HTMLElement>(`[data-key="owned:${purchased.id}"]`);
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
    const cargo = cargoMenuEntriesOf(ship);
    const stock = cargoMenuEntriesOf(station);

    if (trading) {
      const keys = [
        ...cargo.map(([entry]) => `cargo:${tradeKey(entry)}`),
        ...stock.map(([entry]) => `shop:${tradeKey(entry)}`),
      ];

      if (selection.key && !keys.includes(selection.key)) {
        selection.key = '';
        inDetails = false;
      }

      if (selection.inspected && !keys.includes(selection.inspected)) {
        selection.inspected = '';
        inDetails = false;
      }
    }

    const view = JSON.stringify([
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
    ]);

    if (previousView === view) return;
    const focused = root.querySelector<HTMLButtonElement>('button:focus');
    const focusGroup =
      focused?.closest(
        '[data-trade-items], [data-stock-items], nav, [data-action-group]',
      ) || inspector;
    const focusIndex = focused ? buttons(focusGroup).indexOf(focused) : -1;
    const focusKey = focused?.getAttribute('data-key');

    previousView = view;
    text('[data-back-label]', inDetails || selection.key ? 'Back' : 'Launch');
    query<HTMLButtonElement>(root, '[data-launch]').disabled =
      !player.ships.length && !inDetails && !selection.key;
    launchIcon.hidden =
      !player.ships.length || Boolean(inDetails || selection.key);
    query(root, '[data-launch-unavailable]').hidden = !query<HTMLButtonElement>(
      root,
      '[data-launch]',
    ).disabled;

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

    let item: any = mount?.module || selectedCandidate;

    const tradeEntry = (kind === 'cargo' ? cargo : stock).find(
      ([entry]) => tradeKey(entry) === indexText,
    );

    detail.hidden = Boolean(mount && !mount.module && !selectedCandidate);

    if (trading) item = tradeEntry?.[0];
    currentItem = item;
    const module =
      item && (item instanceof Module || typeof item === 'function')
        ? item
        : undefined;
    const category = module && moduleCategories.get(module.category);

    detail.style.setProperty('--ui-color', category?.color ?? '#eef');

    const stationName = station.name;

    text('[data-station]', stationName);
    setHtml(
      query(root, '.dock-station-icon'),
      station.definitionId === 'corral-6' ? hexagon : pentagon,
    );
    text('[data-fuel]', `${Math.round(ship.fuel)}/${ship.fuelCapacity} L`);
    text('[data-fuel-price]', money(ship.refuelCost));
    query<HTMLButtonElement>(root, '[data-refuel]').disabled =
      !player.ships.length ||
      !ship.refuelCost ||
      player.credits < ship.refuelCost;
    text('[data-balance]', money(player.credits));
    text('[data-ship-name]', ship.name);
    const repairTotal =
      ship.repairCost() +
      mounts.reduce((sum, entry) => sum + ship.repairCost(entry), 0);

    text('[data-repair-total]', money(repairTotal));
    query<HTMLButtonElement>(root, '[data-repair-all]').disabled =
      !player.ships.length || !repairTotal || player.credits < repairTotal;
    query<HTMLButtonElement>(root, '[data-hull-paint]').disabled =
      !player.ships.length;

    for (const selector of ['[data-overview]', '[data-outfitting]']) {
      for (const element of query(root, selector).children) {
        (element as HTMLElement).hidden = element.hasAttribute(
          'data-ship-required',
        )
          ? Boolean(player.ships.length)
          : !player.ships.length;
      }
    }

    query(root, '[data-market-disabled]').hidden =
      !trading || Boolean(player.ships.length);
    query(root, '[data-purchase-ship]').hidden =
      selection.tab !== 'outfitting' || Boolean(player.ships.length);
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

    root
      .querySelectorAll<HTMLButtonElement>('[data-tab]')
      .forEach((element) => {
        if (element.getAttribute('data-tab') === selection.tab) {
          element.setAttribute('aria-current', 'page');
        } else {
          element.removeAttribute('aria-current');
        }
      });

    query(root, '.dock-summary').hidden =
      !player.ships.length || trading || selection.tab === 'hangar';
    query(root, '.dock-center').hidden = !player.ships.length || trading;
    query(root, '[data-trade-stock]').hidden = !trading;

    ['overview', 'outfitting', 'trade', 'hangar'].forEach((tab) => {
      query(root, `[data-${tab}]`).hidden = tab !== selection.tab;
    });

    query(root, '[data-hangar-actions]').hidden = true;
    query(root, '[data-hangar-stats]').hidden = true;
    query(root, '[data-hangar-status]').hidden = true;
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

    root
      .querySelectorAll('[data-loadout] [data-key]')
      .forEach((element) =>
        element.setAttribute(
          'aria-pressed',
          String(element.getAttribute('data-key') === selection.key),
        ),
      );
    setRows(
      candidateList,
      candidates.map((entry) => CandidateRow({ entry })).join(''),
    );
    candidateList
      .querySelectorAll('button')
      .forEach((element) =>
        element.setAttribute(
          'aria-pressed',
          String(element.getAttribute('data-key') === selection.candidate),
        ),
      );

    setRows(
      query(root, '[data-trade-items]'),
      TradeList({ entries: cargo, kind: 'cargo' }),
    );
    setRows(
      query(root, '[data-stock-items]'),
      TradeList({ entries: stock, kind: 'shop' }),
    );

    const paintHull = selection.key === 'paint';

    query(root, '[data-hull-paint]').setAttribute(
      'aria-pressed',
      String(paintHull),
    );
    const overview = !currentKey || (trading && !item);

    let location = '';

    if (item && (trading || selectedCandidate)) {
      location =
        kind === 'cargo' || selectedCandidate instanceof Module
          ? 'Cargo'
          : stationName;
    } else if (hullIndex >= 0) {
      location = `Hull ${hullNumber(hullIndex)}`;
    }

    text('[data-location]', location);
    text('[data-category]', category?.name ?? (item ? 'Item' : ''));
    const heading = query(root, '[data-location]').parentElement;

    heading.hidden = !heading.textContent.trim();
    let title = '';
    let description = '';

    if (paintHull) {
      title = 'Hull paint';
      description = 'Choose a color for the entire hull.';
    } else if (item) {
      title = item.name;
      description = item.description || '';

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

    if (!player.ships.length && selection.tab === 'outfitting') {
      description = 'No ship to outfit.';
    }

    text('[data-title]', title);
    query(root, '[data-title]').hidden = !title;
    text('[data-description]', description);
    query(root, '[data-description]').hidden = !description;
    detailPreview.hidden =
      kind !== 'hull' && (!trading || !item || module?.behavior === 'thruster');
    query(root, '[data-candidate-panel]').hidden = !candidates.length;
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

    query(root, '[data-health-panel]').hidden = trading || !maximum;
    text('[data-health]', formatHealth(currentHealth || 0, maximum));

    const weaponMarkup = module ? WeaponStats({ module }) : '';

    setHtml(query(root, '[data-weapon-stats]'), weaponMarkup);
    query(root, '[data-weapon-stats]').hidden = !weaponMarkup;
    setHtml(
      query(root, '[data-module-power]'),
      module && !trading ? PowerStats({ module }) : '',
    );

    query(root, '[data-module-power]').hidden =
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

    query(root, '[data-weapon-dps]').hidden = !dps;
    text('[data-dps]', dps);

    setHtml(
      query(root, '[data-thruster-stats]'),
      module
        ? ThrusterStats({
            module,
            turnRate: (ship.turnRate * ship.angularThrust) / projectedMass,
          })
        : '',
    );

    query(root, '[data-thruster-stats]').hidden = !module?.forwardThrust;
    query(root, '[data-mass-panel]').hidden = !module || trading;
    text('[data-mass]', module ? `${module.mass} KG` : '');
    const owned = item instanceof Module;
    const ammo = module?.ammo;
    const equipped = Boolean(mount?.module);
    const hasSpace = ship.cargoContents.length < ship.cargoSpace;
    let hasActions = false;

    actions.forEach((element) => {
      const action = element.getAttribute('data-command');
      let visible = false;
      let disabled = false;

      switch (action) {
        case 'FIX':
          visible = kind === 'hull' || equipped;
          disabled = !repairCost || player.credits < repairCost;
          break;

        case 'REMOVE':
          visible = equipped;
          disabled = !hasSpace;
          break;

        case 'SELL':
          visible = owned || kind === 'cargo';
          break;

        case 'BUY_AMMO':
          visible = Boolean(ammo);
          disabled =
            !hasSpace ||
            !stock.some(([entry]) => entry.resource === ammo?.resource) ||
            player.credits < ammo?.price;
          break;

        case 'BUY':
          visible = item && !owned && kind !== 'cargo';
          disabled =
            (!hasSpace && (!mount || equipped)) || player.credits < item?.price;
          break;

        case 'EQUIP':
          visible = owned && mount && !equipped;
          break;
      }

      element.hidden = trading || !visible;
      element.disabled = disabled;

      if (!element.hidden) hasActions = true;
    });

    query(root, '[data-actions]').hidden = !hasActions;
    text('[data-repair]', money(repairCost));
    text('[data-buy-label]', buyLabel(item?.price));
    text('[data-buy-ammo-label]', buyLabel(ammo?.price, 'Buy ammo'));
    text('[data-price]', money(item?.price || 0));
    text('[data-ammo-price]', money(ammo?.price || 0));
    text('[data-sale]', `+${money(item?.price || 0)}`);
    query(root, '[data-trade-price-panel]').hidden = !trading || !item;
    text(
      '[data-trade-price-label]',
      kind === 'cargo' ? 'Sell price' : 'Buy price',
    );
    text('[data-trade-value]', money(item?.price || 0));
    query(root, '[data-paint-panel]').hidden =
      trading || (!paintHull && !owned);
    query(root, '[data-paint-heading]').hidden = paintHull;
    const paintUnsupported = module instanceof SearchLight;

    query(root, '[data-paint-unsupported]').hidden = !paintUnsupported;
    query(root, '[data-paints]').hidden = paintUnsupported;
    query(root, '[data-paints]').className =
      `dock-paints${paintHull ? '' : ' mt-4'}`;

    swatches.forEach((element, at) => {
      element.disabled = !paintUnlocked(paintColors[at]);
      element.setAttribute(
        'aria-pressed',
        String((paintHull ? ship : item)?.shades?.[2] === paintColors[at][2]),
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

    query(root, '[data-fitting-preview]').hidden = !previewCandidate;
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
      query(root, '[data-power-bars]'),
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
        available.find(
          (button) => focusKey && button.getAttribute('data-key') === focusKey,
        ) ||
        available.find(
          (button) =>
            selection.candidate &&
            button.getAttribute('data-key') === selection.candidate,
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

  const inspect = (element: HTMLElement) => {
    const key = element.getAttribute('data-key');

    if (!key) return;

    if (selection.tab === 'hangar') return;

    if (element.closest('[data-candidates]')) {
      inspectedCandidate = key;
    } else {
      inDetails = false;
      selection.inspected = key;
      inspectedCandidate = '';
    }

    update();
  };

  const selectRow = ({
    element,
    event,
  }: {
    element: HTMLElement;
    event: PointerEvent | KeyboardEvent;
  }) => {
    if (event.isTrusted) playNavigationSound('select');

    const key = element.getAttribute('data-key');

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

    if (!candidate || event instanceof KeyboardEvent) {
      if (!key.startsWith('mount:') || currentItem) {
        (buttons(detail)[0] || detail).focus();
      } else if (candidateList.getClientRects().length) {
        const first =
          event instanceof KeyboardEvent && buttons(candidateList)[0];

        (first || candidateList).focus();
      } else {
        element.focus();
      }
    }

    if (candidate) detail.scrollTop = 0;
  };

  const launch = () => {
    if (!player.ships.length) {
      query<HTMLDialogElement>(
        root,
        '[data-launch-unavailable-dialog]',
      ).showModal();
      return;
    }

    player.ship.launchRequested = 1;
    ui.clear();
  };

  const back = () => {
    const dialog = root.querySelector<HTMLDialogElement>('dialog[open]');

    if (dialog) {
      dialog.close();
      return;
    }

    if (!inDetails && !selection.key) return launch();
    playNavigationSound('unselect');

    if (
      selection.tab === 'outfitting' &&
      selection.key.startsWith('mount:') &&
      selection.candidate
    ) {
      const candidate = buttons(candidateList).find(
        (button) => button.getAttribute('data-key') === selection.candidate,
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
      root.querySelector<HTMLElement>(
        `[data-key="${selection.key || selection.inspected}"]`,
      );

    selection.key = selection.candidate = '';
    hangarPaint = false;
    inspectedCandidate = '';
    detailOrigin = undefined;
    selection.inspected = row?.getAttribute('data-key') || '';
    (
      row ||
      (selection.tab === 'hangar'
        ? activeTab()
        : query<HTMLElement>(root, '[data-hull-paint]'))
    ).focus();
    update();
  };

  const repairAll = () => {
    const ship = player.ship;
    const total =
      ship.repairCost() +
      ship.mounts.reduce((sum, mount) => sum + ship.repairCost(mount), 0);

    if (player.credits < total) return;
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

  const renameForm = renameInput.form!;

  renameForm.addEventListener(
    'submit',
    (event) => {
      event.preventDefault();
      applyHangarAction('RENAME', dialogShipId, renameInput.value.trim());
      renameDialog.close();
      update();
    },
    { signal: screen.signal },
  );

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

      const focused = root.querySelector<HTMLElement>(':focus');
      const horizontal =
        event.key === 'ArrowLeft' || event.key === 'ArrowRight';
      const vertical = event.key === 'ArrowUp' || event.key === 'ArrowDown';

      if (horizontal || vertical || ['Tab', 'Enter', ' '].includes(event.key)) {
        setKeyboard(true);
      }

      if (event.key === 'Tab') {
        ui.element.classList.remove('ui-arrow-navigation');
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
              buttons(query(root, '[data-trade-stock]')).at(-1) ||
              buttons(loadout).at(-1)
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
      const inSummary = focused.closest('.dock-summary');
      const inDetail = focused.closest('.dock-detail');
      const inPaints = focused.closest('[data-paints]');
      const inCandidates = focused.closest('[data-candidates]');
      const footer = firstButton('.dock-footer');
      const firstContent = () =>
        firstButton('[data-sidebar]') ||
        firstButton('[data-trade-stock]') ||
        footer;
      let target: HTMLElement;

      if (inDetail) {
        if (horizontal) {
          target = inPaints
            ? nextMenuButton({ group: inPaints, direction })
            : focused;
        } else {
          target =
            nextMenuButton({
              group: inDetail,
              direction,
              filter: menuRowFilter('[data-paints]'),
            }) || focused;
        }
      } else if (vertical && inCandidates) {
        target = nextMenuButton({ group: inCandidates, direction }) || focused;
      } else if (horizontal) {
        const group = inTabs || inSummary;

        if (group) {
          target = nextMenuButton({ group, direction });
        } else if (
          selection.tab === 'trade' &&
          focused.closest('[data-trade-items], [data-stock-items]')
        ) {
          const columns = ['[data-trade-items]', '[data-stock-items]'].map(
            (selector) =>
              [...query(root, selector).querySelectorAll('.dock-trade-table')]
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
          target = firstButton('.dock-summary') || firstContent();
        }
      } else if (inSummary) {
        target = direction > 0 ? firstContent() : activeTab();
      } else if (focused === footer) {
        if (direction < 0) {
          target =
            (footerOrigin?.isConnected &&
            buttons().includes(footerOrigin as HTMLButtonElement)
              ? footerOrigin
              : undefined) ||
            buttons(inspector).at(-1) ||
            buttons(query(root, '[data-trade-stock]')).at(-1) ||
            buttons(query(root, '[data-sidebar]')).at(-1) ||
            firstButton('.dock-summary') ||
            activeTab();
        }
      } else {
        const group =
          focused.closest('[data-hangar]') ||
          focused.closest('[data-trade-items], [data-stock-items], nav');
        const column = group ? buttons(group) : [];
        const index = column.indexOf(focused as HTMLButtonElement);

        target =
          column[index + direction] ||
          (direction > 0
            ? footer
            : firstButton('.dock-summary') || activeTab());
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
        const element = target.closest<HTMLElement>('[data-key]');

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
            const row = root.querySelector<HTMLElement>(
              `[data-key="${currentKey}"]`,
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

        const candidateSelector = '[data-candidates] [data-key]';
        const fromCandidate = target.closest(candidateSelector);
        const toCandidate = related?.closest?.<HTMLElement>(candidateSelector);

        if (fromCandidate && type === 'focusout' && toCandidate) return;

        if (fromCandidate && fromCandidate !== toCandidate) {
          const active =
            (type === 'pointerout' &&
              candidateList.querySelector<HTMLElement>(
                '[data-key]:focus-visible',
              )) ||
            (ui.element.classList.contains('ui-arrow-navigation')
              ? null
              : candidateList.querySelector<HTMLElement>('[data-key]:hover'));
          const key = active?.getAttribute('data-key') || '';

          if (inspectedCandidate !== key) {
            inspectedCandidate = key;
            update();
          }
        }

        const rowSelector =
          '[data-loadout] [data-key], [data-trade-items] [data-key], [data-stock-items] [data-key]';
        const from = target.closest(rowSelector);
        const to = related?.closest?.(rowSelector);

        // The destination row's focusin will inspect and render it directly.
        if (!from || from === to || (type === 'focusout' && to)) return;

        if (selection.tab === 'trade' && related?.closest?.('.dock-detail')) {
          return;
        }

        const active = root.querySelector<HTMLElement>(
          `:is(${rowSelector}):hover, :is(${rowSelector}):focus`,
        );
        const key = active?.getAttribute('data-key') || selection.key;

        if (selection.inspected === key) return;
        selection.inspected = key;
        update();
      },
      { signal: screen.signal },
    );
  });

  root.addEventListener(
    'ui-press',
    (event) => {
      const target = event.composedPath()[0] as HTMLElement;
      const element = target.closest<HTMLButtonElement>('button');

      if (!element) {
        if (target.closest('.dock-detail')) return;
        root.querySelector<HTMLElement>(':focus')?.blur();
        return open(selection.tab);
      }

      if (
        element.disabled ||
        element.getAttribute('aria-disabled') === 'true'
      ) {
        return;
      }

      const ship = player.ship;

      if (element.hasAttribute('data-dialog-cancel')) {
        element.closest('dialog').close();
        return;
      }

      if (element.hasAttribute('data-visit-hangar')) {
        element.closest('dialog').close();
        open('hangar');
        activeTab().focus();
        return;
      }

      if (element.hasAttribute('data-confirm-ship-sale')) {
        const sold = player.ships.find((owned) => owned.id === dialogShipId);

        if (sold && !hangarState.busy) {
          const creditChange = salePrice(sold);

          hangarConfirmation = () =>
            player.ships.some((owned) => owned.id === sold.id)
              ? undefined
              : { heading: sold.name, surtitle: 'Sold:', creditChange };
        }

        applyHangarAction('SELL', dialogShipId);
        element.closest('dialog').close();
        update();
        return;
      }

      if (element.hasAttribute('data-confirm-ship-name')) {
        renameForm.requestSubmit();
        return;
      }

      if (
        element.getAttribute('data-tab') ||
        element.hasAttribute('data-purchase-ship')
      ) {
        open(element.getAttribute('data-tab') || 'hangar');
        activeTab().focus();
        return;
      }

      if (element.hasAttribute('data-key') && selection.tab !== 'trade') {
        selectRow({ element, event: event.detail });
        return;
      }

      if (element.hasAttribute('data-refuel')) {
        refuelShip(ship);
        update();

        if (element.disabled) firstButton('[data-overview]')?.focus();
        return;
      }

      if (element.hasAttribute('data-launch')) return back();

      if (selection.tab === 'hangar') {
        const owned = selectedHangarShip();
        const command = element.getAttribute('data-hangar-command');

        if (element.hasAttribute('data-paint') && owned) {
          const paint = element.getAttribute('data-paint');
          const shades = paintColors[Number(paint)];

          if (!hangarState.busy && shades && owned.shades !== shades) {
            hangarConfirmation = () =>
              player.ships.find((ship) => ship.id === owned.id)?.shades ===
              shades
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
          if (command === 'SELL') {
            dialogShipId = owned.id;

            const saleDialog = elementFromHtml<HTMLDialogElement>(
              ShipSaleDialog({
                name: owned.name,
                values: saleValues(owned),
                total: salePrice(owned),
              }),
            );

            saleDialog.onclose = () => saleDialog.remove();
            root.append(saleDialog);
            saleDialog.showModal();
          } else if (command === 'RENAME') {
            dialogShipId = owned.id;
            renameInput.value = owned.name;
            renameDialog.showModal();
            renameInput.select();
          } else if (command === 'PAINT') {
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

      if (element.hasAttribute('data-hull-paint')) {
        rememberOrigin(element);
        inDetails = true;
        selection.key = selection.inspected = 'paint';
        selection.candidate = '';
        inspectedCandidate = '';
        update();
        firstButton('[data-paints]')?.focus();
        return;
      } else if (element.hasAttribute('data-repair-all')) {
        repairAll();
      } else {
        if (element.hasAttribute('data-key')) inspect(element);
        const [kind, value] = currentKey.split(':');
        const index = Number(value),
          mount = kind === 'mount' ? ship.mounts[index] : undefined;
        const item: any = currentItem;
        let command = element.getAttribute('data-command');

        if (!command && element.closest('[data-trade-items]')) {
          command = 'SELL';
        } else if (!command && element.closest('[data-stock-items]')) {
          command = 'BUY';
        }

        const creditsBefore = player.credits;

        if (element.hasAttribute('data-paint')) {
          const changed = element.getAttribute('aria-pressed') !== 'true';
          const paint = Number(element.getAttribute('data-paint'));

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
              : ship.cargoContents.find((object) => object.item === item);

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

            if (
              item.resource !== 0 ||
              !unlockPaint('CYAN', sale.heading, sale)
            ) {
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
    },
    { signal: screen.signal },
  );

  screen.signal.addEventListener('abort', preview.destroy);

  screen.signal.addEventListener('abort', () => {
    thumbnailObserver.disconnect();
    shipPreview.clearItemThumbnail(detailPreview);
  });

  screen.update = update;
  screen.escape = back;
  applyHangarAction('LIST');
  return screen;
};

export default { createDocked };
