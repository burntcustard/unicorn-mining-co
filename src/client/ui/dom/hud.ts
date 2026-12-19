import { HudPanels } from '../components/hud/hud-panels';
import { ModuleButton } from '../components/hud/module-button';
import { elementFromHtml } from '../components/element';
import { targetKinds } from '../target-kinds';
import './hud.css';

import { ui } from './ui';
import { Item } from '../../objects/item';
import { Ship } from '../../objects/ship';
import { GameObject } from '../../objects/game-object';
import { type Module } from '../../objects/modules/module';
import { type Pose } from '../../types';
import { moduleRowsOf } from '../controls';
import { bindingLabel, defaultKeybindings } from '../../input/keybindings';
import { comparePowerEntries, PowerParts } from '../components/power-parts';
import { renderMinimap } from '../minimap';
import { formatIndicatorDistance } from '../indicators';
import { isShipMarker, mapRange, renderSectorMap } from '../sector-map';
import { deliveryFor, missionState } from '../../network/mission-actions';
import { createMapFields } from '../map-fields';
import { type MapMarker } from '../../protocol/network';
import { JumpGate } from '../../objects/jump-gate';
import * as Vec from '../../utilities/vector';
import { reconcileRows } from '../../utilities/reconcile-rows';
import { colors } from '../../../specs/colors';
import { jumpGateSpec } from '../../../specs/jump-gate';
import { shipSpecsById } from '../../../specs/ships';
import { stationSpecsById, type StationId } from '../../../specs/stations';
import { autogunAmmo } from '../../../specs/items/autogun-ammo';
import { renderTargetPreview } from '../target-preview';
import { showNotification } from './notifications';

const hudInterval = 1000 / 30;

export const createHud = ({
  onToggle = () => {},
  onMapView = () => {},
  onMapTarget = () => {},
  now = () => performance.now(),
}: {
  onToggle?: (Type: typeof Module) => void;
  onMapView?: (position: Vec.Value) => void;
  onMapTarget?: (marker?: MapMarker) => void;
  now?: () => number;
} = {}) => {
  const element = elementFromHtml(HudPanels());
  const panels = Array.from(element.children) as HTMLElement[];

  ui.element.prepend(element);
  const modulesPanel = element.querySelector<HTMLElement>('.hud-modules');
  const power = element.querySelector<HTMLElement>('[data-power-usage-bar]');
  const storage = element.querySelector<HTMLElement>('[data-power-storage]');
  const powerStore = element.querySelector<HTMLElement>('[data-store="power"]');
  const fuel = element.querySelector<HTMLElement>(
    '[data-store="fuel"] .ui-power-track',
  );
  const fuelSegments = Array.from(fuel.children);

  fuel.style.setProperty('--ui-color', colors.cyan[2]);
  storage.style.setProperty('--ui-color', colors.yellow[2]);
  element
    .querySelector<HTMLElement>('[data-power-generation]')
    .style.setProperty('--ui-color', colors.green[2]);
  element
    .querySelector<HTMLElement>('[data-power-usage]')
    .style.setProperty('--ui-color', colors.red[2]);
  const mapCanvas = element.querySelector<HTMLCanvasElement>('.hud-map canvas');
  const map = mapCanvas.getContext('2d', { willReadFrequently: true });
  const mapPanel = mapCanvas.parentElement;
  const mapButton = mapPanel.querySelector<HTMLButtonElement>(
    '[command="--toggle"]',
  );
  const mapKey = mapButton.querySelector<HTMLElement>('[data-map-key]');
  const mapZoom = mapPanel.querySelector<HTMLElement>('.hud-map-zoom');
  const controller = new AbortController();
  const { signal } = controller;
  let expanded = false;
  let mapExpanded = false;
  let mapCollapse: ReturnType<typeof setTimeout> | undefined;
  let mapReady = true;
  let pendingMap = false;
  let mapCenter = Vec.create();
  let range = mapRange;
  let mapMarkers: MapMarker[] = [];
  let fields: ReturnType<typeof createMapFields> | undefined;
  let mapSeed: number | undefined;
  let displayName = '';
  let sectorName = '';
  let mapRequestedAt = -Infinity;

  let drag: { id: number; position: Vec.Value; moved: boolean } | undefined;

  let mapWidth = 0;
  let mapOptions: Parameters<typeof renderMinimap>[0] | undefined;
  let nextMapDraw = -Infinity;

  const drawMap = ({
    scheduled = false,
    pointer,
  }: {
    scheduled?: boolean;
    pointer?: Vec.Value;
  } = {}) => {
    if (!mapOptions) return;
    const time = now();

    nextMapDraw =
      scheduled && Number.isFinite(nextMapDraw)
        ? nextMapDraw +
          (Math.floor((time - nextMapDraw) / hudInterval) + 1) * hudInterval
        : time + hudInterval;
    const displayScale = (mapExpanded ? 600 : 300) / (mapWidth || 300);

    if (mapExpanded) {
      return renderSectorMap({
        ...mapOptions,
        pointer,
        mapCenter,
        range,
        mapMarkers: fields
          ? [...fields(mapCenter, range), ...mapMarkers]
          : mapMarkers,
        displayName,
        displayScale,
      });
    } else {
      renderMinimap({ ...mapOptions, displayScale });
    }
  };

  const toggleMap = () => {
    if (!mapOptions || mapPanel.hidden) return;

    if (!expanded && !mapReady) {
      pendingMap = !pendingMap;
      return;
    }

    pendingMap = false;
    stopDrag();
    expanded = !expanded;

    if (expanded) {
      mapCenter = Vec.clone(
        (mapOptions.poses.get(mapOptions.ship.id) || mapOptions.ship).position,
      );
    }

    mapRequestedAt = -Infinity;
    mapPanel.classList.toggle('hud-map-expanded', expanded);
    mapZoom.inert = !expanded;
    mapButton.ariaPressed = String(expanded);
    clearTimeout(mapCollapse);

    const updateMap = () => {
      mapExpanded = expanded;
      mapCanvas.width = mapCanvas.height = mapExpanded ? 600 : 300;
      drawMap();
    };

    if (expanded) {
      updateMap();
    } else {
      mapCollapse = setTimeout(updateMap, 100);
    }
  };

  const zoomMap = (direction: number) => {
    if (!expanded || mapPanel.hidden) return;
    range = Math.max(
      mapRange / 4,
      Math.min(mapRange * 4, range * (direction > 0 ? 0.5 : 2)),
    );
    drawMap();
  };

  mapCanvas.addEventListener(
    'pointerdown',
    (event) => {
      if (!expanded || event.button !== 0) return;
      event.preventDefault();
      event.stopPropagation();
      mapCanvas.setPointerCapture(event.pointerId);

      drag = {
        id: event.pointerId,
        position: Vec.create(event.clientX, event.clientY),
        moved: false,
      };

      mapPanel.classList.add('hud-map-dragging');
    },
    { signal },
  );

  mapCanvas.addEventListener(
    'pointermove',
    (event) => {
      if (!drag || drag.id !== event.pointerId) return;
      const position = Vec.create(event.clientX, event.clientY);

      if (!drag.moved && Vec.distanceSquared(position, drag.position) < 16) {
        return;
      }

      drag.moved = true;
      const delta = Vec.scale(
        Vec.subtract(position, drag.position),
        (range * 600) / (296 * (mapWidth || 600)),
      );

      Vec.subtract(mapCenter, delta, mapCenter);
      mapCenter.x = Math.max(-1e9, Math.min(1e9, mapCenter.x));
      mapCenter.y = Math.max(-1e9, Math.min(1e9, mapCenter.y));
      drag.position = position;
      drawMap();
    },
    { signal },
  );

  const stopDrag = () => {
    const id = drag?.id;

    drag = undefined;

    if (id !== undefined && mapCanvas.hasPointerCapture(id)) {
      mapCanvas.releasePointerCapture(id);
    }

    mapPanel.classList.remove('hud-map-dragging');
  };

  mapCanvas.addEventListener('lostpointercapture', stopDrag, { signal });

  mapCanvas.addEventListener(
    'pointerup',
    (event) => {
      if (event.pointerId !== drag?.id) return;

      if (!drag.moved && !mapPanel.hidden) {
        const bounds = mapCanvas.getBoundingClientRect();
        const pointer = Vec.create(
          ((event.clientX - bounds.left) * 600) / bounds.width - 300,
          ((event.clientY - bounds.top) * 600) / bounds.height - 300,
        );

        if (Vec.lengthSquared(pointer) <= 298 ** 2) {
          onMapTarget(drawMap({ pointer }));
        }
      }

      stopDrag();
    },
    { signal },
  );

  mapCanvas.addEventListener('pointercancel', stopDrag, { signal });

  const mapResize = new ResizeObserver(([entry]) => {
    mapWidth = Math.round(entry.contentRect.width);

    if (mapWidth && mapOptions) {
      drawMap();
    }
  });

  mapResize.observe(mapCanvas);

  const targetPanel = element.querySelector<HTMLElement>('.hud-target');

  let moduleKey = '';
  let powerKey = '';
  let previousTarget: GameObject | number | undefined;

  let rows: { Type: typeof Module; element: HTMLElement }[] = [];

  element.oncommand = (event) => {
    const { command, source } = event as CommandEvent;
    const button = source as HTMLButtonElement;

    switch (command) {
      case '--toggle':
        toggleMap();
        break;
      case '--zoom-in':

      case '--zoom-out':
        zoomMap(command === '--zoom-in' ? 1 : -1);
        break;

      case '--module':
        onToggle(rows[Number(button.value)].Type);
        break;
    }

    button.blur();
  };

  const nodes = new Map<string, HTMLElement>();

  const node = (selector: string) => {
    let found = nodes.get(selector);

    if (!found) {
      found = element.querySelector<HTMLElement>(selector);
      nodes.set(selector, found);
    }

    return found;
  };

  const text = (selector: string, value: string) => {
    const target = node(selector);

    if (target.textContent !== value) target.textContent = value;
  };

  const attribute = (target: Element, name: string, value: string) => {
    if (target.getAttribute(name) !== value) target.setAttribute(name, value);
  };

  const hidden = (target: HTMLElement, value: boolean) => {
    if (target.hidden !== value) target.hidden = value;
  };

  const style = (target: HTMLElement, name: string, value: string) => {
    if (target.style.getPropertyValue(name) !== value) {
      target.style.setProperty(name, value);
    }
  };

  let isShown = false;
  let nextInstruments = -Infinity;
  let instrumentShipId: number | undefined;

  let ammoToast:
    | { type: 'alert' | 'warning'; text: Text; dismiss: () => void }
    | undefined;

  const updateAmmoToast = (rounds?: number) => {
    if (rounds === undefined || rounds > 50) {
      ammoToast?.dismiss();
      ammoToast = undefined;
      return;
    }

    const type = rounds === 0 ? 'alert' : 'warning';
    const message = rounds === 0 ? 'No ammo remaining' : `Low ammo [${rounds}]`;

    if (ammoToast?.type === type) {
      if (ammoToast.text.data !== message) ammoToast.text.data = message;
      return;
    }

    ammoToast?.dismiss();
    const content = document.createTextNode(message);

    ammoToast = {
      type,
      text: content,
      dismiss: showNotification({ heading: content, type }),
    };
  };

  const setShown = (shown: boolean) => {
    if (shown === isShown) return;
    isShown = shown;

    if (!shown) {
      nextInstruments = -Infinity;
      nextMapDraw = -Infinity;
      updateAmmoToast();
    }

    panels.forEach((panel) => {
      panel.hidden = !shown;
    });
  };

  return {
    element,
    setShown,
    toggleMap,
    zoomMap,
    destroy() {
      controller.abort();
      clearTimeout(mapCollapse);
      mapResize.disconnect();
      mapOptions = undefined;
      updateAmmoToast();
      element.remove();
    },
    update({
      ship,
      isPlayerShip = true,
      credits,
      displayName: nextDisplayName,
      sectorName: nextSectorName,
      worldSeed,
      mapReady: nextMapReady = true,
      mapMarkers: nextMapMarkers = [],
      traversedWormholeIds,
      target,
      objects,
      asteroidPositions,
      convoyPosition,
      nextPortal,
      stationMarkers,
      poses,
      shown,
    }: {
      ship: Ship;
      isPlayerShip?: boolean;
      credits: number;
      displayName: string;
      sectorName: string;
      worldSeed?: number;
      mapReady?: boolean;
      mapMarkers?: MapMarker[];
      traversedWormholeIds?: ReadonlySet<number>;
      target?: GameObject | MapMarker;
      objects: GameObject[];
      asteroidPositions?: Vec.Value[];
      convoyPosition?: Vec.Value;
      nextPortal?: MapMarker;
      stationMarkers?: Parameters<typeof renderMinimap>[0]['stationMarkers'];
      poses: Map<number, Pose>;
      shown: boolean;
    }) {
      setShown(shown);

      if (!shown) {
        pendingMap = false;
        nextMapDraw = -Infinity;
        stopDrag();
        return;
      }

      const mapBinding = bindingLabel(defaultKeybindings.miniMap) || '—';

      if (mapKey.textContent !== mapBinding) mapKey.textContent = mapBinding;
      displayName = nextDisplayName;
      mapMarkers = nextMapMarkers;
      mapReady = nextMapReady;
      hidden(mapPanel, expanded && !mapReady);

      const sectorChanged =
        sectorName !== nextSectorName || mapSeed !== worldSeed;

      if (sectorChanged) {
        sectorName = nextSectorName;
        mapSeed = worldSeed;
        fields =
          worldSeed === undefined
            ? undefined
            : createMapFields({ worldSeed, sectorName });
        mapCenter = Vec.clone((poses.get(ship.id) || ship).position);
        mapRequestedAt = -Infinity;
      }

      // The first visible frame measures once; later resizes arrive after layout.
      // Avoid flushing pending instrument or world styles on every frame.
      if (!mapWidth) mapWidth = mapCanvas.clientWidth;
      const displayScale = 300 / (mapWidth || 300);
      const mission = isPlayerShip ? missionState.active[0] : undefined;
      const waypoint = mission && (convoyPosition || mission.waypoint);

      mapOptions = {
        ctx: map,
        ship,
        objects,
        poses,
        target,
        asteroidPositions,
        nextPortal,
        waypoint,
        route: mission?.route,
        targets: mission?.targets,
        stationMarkers,
        traversedWormholeIds,
        displayScale,
      };

      if (pendingMap && mapReady) toggleMap();

      const mapTime = now();
      const remotePilot =
        target && !(target instanceof GameObject) && isShipMarker(target);

      if (
        (expanded || !mapReady || remotePilot) &&
        mapTime - mapRequestedAt >= (expanded ? 1000 / 15 : 1000)
      ) {
        mapRequestedAt = mapTime;
        onMapView(Vec.clone(mapCenter));
      }

      const instrumentTime = now();

      // Instrument values can update independently of map interactions and
      // target handling; keep the first frame after a context change current.
      if (
        instrumentTime >= nextInstruments ||
        sectorChanged ||
        instrumentShipId !== ship.id
      ) {
        if (instrumentShipId !== ship.id) updateAmmoToast();
        nextInstruments =
          !sectorChanged &&
          instrumentShipId === ship.id &&
          Number.isFinite(nextInstruments)
            ? nextInstruments +
              (Math.floor((instrumentTime - nextInstruments) / hudInterval) +
                1) *
                hudInterval
            : instrumentTime + hudInterval;
        instrumentShipId = ship.id;
        text('[data-pilot]', displayName);
        text('[data-credits]', `${credits.toLocaleString('en-US')}$`);
        text('[data-sector]', sectorName);

        hidden(node('.hud-mission'), !mission);

        if (mission) {
          const distance = waypoint && Vec.distance(ship.position, waypoint);
          const range =
            distance === undefined
              ? ''
              : ` (${formatIndicatorDistance(distance)})`;
          let progress = mission.progress;

          if (
            convoyPosition &&
            mission.escortRadius &&
            distance !== undefined
          ) {
            if (distance > mission.escortRadius) {
              progress = `Return to ${mission.escortPilot} to continue.`;
            } else if (mission.waypoint) {
              const remaining = Vec.distance(convoyPosition, mission.waypoint);

              progress += ` (${formatIndicatorDistance(remaining)} to go)`;
            }
          }

          text('[data-mission-title]', mission.title + range);
          text('[data-mission-progress]', progress);
        }

        const x = String(Math.round(ship.position.x));
        const y = String(Math.round(ship.position.y));
        const coordinateWidth = Math.max(6, x.length, y.length);

        text(
          '[data-coordinates]',
          `${x.padStart(coordinateWidth)}\u2009/\u2009${y.padEnd(coordinateWidth)}`,
        );

        const cargoCount = ship.cargoContents.length;

        hidden(node('[data-cargo-full]'), cargoCount < ship.cargoSpace);

        style(fuel, 'width', `${ship.fuelCapacity}px`);
        const fuelFraction =
          ship.fuelCapacity > 0
            ? Math.max(0, Math.min(1, ship.fuel / ship.fuelCapacity))
            : 0;

        fuelSegments.forEach((segment, index) => {
          segment.classList.toggle(
            'filled',
            index < Math.ceil(fuelFraction * 8),
          );
        });

        fuel.classList.toggle(
          'hud-fuel-low',
          ship.fuelCapacity > 0 && fuelFraction <= 1 / 8,
        );
        text('[data-cargo-current]', String(cargoCount));
        text('[data-cargo-capacity]', String(ship.cargoSpace));
        text(
          '#hud-fuel-tooltip',
          `Fuel: ${Math.round(ship.fuel)} / ${ship.fuelCapacity} L`,
        );
        text(
          '#hud-cargo-tooltip',
          `Cargo: ${cargoCount} / ${ship.cargoSpace} slots`,
        );

        const modules = moduleRowsOf(ship);
        const labels = modules.map(({ binding, name }) => [
          bindingLabel(binding) || '—',
          name,
        ]);

        const nextKey = JSON.stringify(labels);

        if (moduleKey !== nextKey) {
          moduleKey = nextKey;
          modulesPanel.replaceChildren();

          rows = modules.map(({ Type }, index) => {
            const row = elementFromHtml<HTMLButtonElement>(
              ModuleButton({
                binding: labels[index][0],
                name: labels[index][1],
              }),
            );

            row.value = String(index);
            modulesPanel.append(row);
            return { Type, element: row };
          });
        }

        hidden(modulesPanel, !rows.length);

        let projectileRounds: number | undefined;

        rows.forEach(({ Type, element: row }, index) => {
          const active = ship.moduleActive({ module: Type });

          if (
            active &&
            isPlayerShip &&
            !ship.dockedTo &&
            Type.ammo?.resource === autogunAmmo.resource
          ) {
            projectileRounds = modules[index].rounds;
          }

          attribute(
            row,
            Type.behavior === 'thrustBooster' ? 'data-active' : 'aria-pressed',
            String(active),
          );
        });

        updateAmmoToast(projectileRounds);

        const entries = ship.powerEntries.sort(comparePowerEntries);
        let output = 0;
        let total = 0;
        let capacity = 0;

        entries.forEach(({ module, value }) => {
          output += module.powerGenerated || 0;
          total += value;
          capacity += module.powerCapacity || 0;
        });

        const scale = Math.max(output * 1.5, 1);

        style(power, '--ui-power-generation', `${(output / scale) * 100}%`);

        text(
          '[data-power-label]',
          `${Math.round(ship.storedPower)}/${Math.round(capacity)}`,
        );
        style(
          storage.querySelector<HTMLElement>('.ui-power-part'),
          'width',
          `${capacity > 0 ? Math.max(0, Math.min(1, ship.storedPower / capacity)) * 100 : 0}%`,
        );
        const net = Number((output - total).toFixed(1));

        style(
          powerStore,
          '--ui-color',
          ship.storedPower > 0 ? colors.yellow[2] : colors.red[2],
        );
        text('[data-power-usage]', total.toFixed(1));
        text('[data-power-generation]', output.toFixed(1));
        text('[data-power-net]', `${net >= 0 ? '+' : ''}${net.toFixed(1)}`);

        const parts = PowerParts({ entries, scale });

        if (parts !== powerKey) {
          reconcileRows(power, parts);
          powerKey = parts;
        }

        text(
          '#hud-power-tooltip',
          `Stored: ${ship.storedPower.toFixed(1)} / ${capacity.toFixed(1)} MJ\nUsage: ${total.toFixed(1)} MW\nGeneration: ${output.toFixed(1)} MW`,
        );
      }

      hidden(targetPanel, !target);

      const object = target instanceof GameObject ? target : undefined;
      // Map updates replace lightweight markers even if their icon stays the same.
      const preview = object || target?.id;

      if (target) {
        const delivery =
          isPlayerShip && target instanceof Item
            ? deliveryFor(target.id)
            : undefined;

        hidden(node('[data-target-mission]'), !delivery);
        text('[data-delivery-title]', delivery?.title || '');

        const description =
          target instanceof JumpGate &&
          Vec.distanceSquared(ship.position, target.position) >
            jumpGateSpec.approachRadius ** 2
            ? 'Move closer to request access'
            : (!(target instanceof Ship) &&
                object?.targetLabel?.split('\n').at(-1)) ||
              object?.description;

        text('[data-description]', description || '');
        hidden(node('[data-description]'), !description);
        text(
          '[data-distance]',
          `${Math.round(Vec.distance(ship.position, (poses.get(target.id) || target).position)).toLocaleString('en-US')}\u2009m`,
        );
        const name =
          target.name ||
          stationSpecsById.get(target.definitionId as StationId)?.name ||
          targetKinds.get(target.kind) ||
          '';

        text('[data-name]', name.replaceAll('\n', ' '));
        const transport =
          target instanceof Ship &&
          missionState.active.some(
            (job) =>
              (job.kind === 'escort' || job.kind === 'ambush') &&
              job.targets?.includes(target.id),
          );

        hidden(
          node('[data-value-row]'),
          transport || object?.price === undefined,
        );

        if (preview !== previousTarget) {
          const model =
            target instanceof Ship &&
            shipSpecsById.get(target.definitionId || 'mustang')?.name;

          text('[data-kind]', model || targetKinds.get(target.kind) || '');
          const price = object?.price;

          text(
            '[data-value]',
            `${Number(price || 0).toLocaleString('en-US')}$`,
          );
          const canvas = document.createElement('canvas');

          renderTargetPreview(canvas, target);
          element.querySelector('.hud-target-icon').replaceChildren(canvas);
        }
      }

      previousTarget = preview;

      // Radar contacts need not be repainted at the display frame rate.
      // Direct map interactions and resizing still draw immediately.
      if (now() >= nextMapDraw) drawMap({ scheduled: true });
    },
  };
};
