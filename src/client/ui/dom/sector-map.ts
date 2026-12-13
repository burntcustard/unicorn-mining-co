import { SectorMapScreen } from '../components/sector-map-screen';
import './sector-map.css';
import { bindingLabel, defaultKeybindings } from '../../input/keybindings';
import { type GalacticMap, type MapMarker } from '../../protocol/network';
import {
  createPlotPainter,
  preparePlot,
  plotWidth,
  plotHeight,
  ringRadius,
  type MapPlot,
} from '../sector-map-plot';
import type { SectorMapResult } from '../sector-map-worker';
import { portalForRoute, sectorRoutes, type Route } from '../sector-map-route';

// oxlint-disable-next-line import/default -- Vite supplies the worker constructor.
import SectorMapWorker from '../sector-map-worker?worker';
import { createScreen, ui, type Screen } from './ui';

const labelHitPadding = 8;
const jumpDuration = 100;

const sameLinks = (left: GalacticMap['links'], right: GalacticMap['links']) =>
  left.length === right.length &&
  left.every(([from, to], i) => from === right[i][0] && to === right[i][1]);

const sameSectors = (left: GalacticMap, right: GalacticMap) =>
  left.enabledCount === right.enabledCount &&
  left.sectors.length === right.sectors.length &&
  left.sectors.every(({ id, name, cell }, i) => {
    const sector = right.sectors[i];

    return (
      id === sector.id &&
      name === sector.name &&
      cell[0] === sector.cell[0] &&
      cell[1] === sector.cell[1]
    );
  });

const sameGeometry = (left: GalacticMap, right: GalacticMap) =>
  sameLinks(left.links, right.links) && sameSectors(left, right);

const createSectorMap = () => {
  const view = createScreen(SectorMapScreen());
  const { element, signal } = view;
  const header = element.querySelector('.sector-map-header');
  const plotArea = element.querySelector('.sector-map-plot');
  const layout = element.querySelector<HTMLElement>('.sector-map-layout');
  const canvas = element.querySelector('canvas');
  const dots = element.querySelector<HTMLElement>('.sector-map-dots');
  const ctx = canvas.getContext('2d');
  const status = element.querySelector<HTMLElement>('[role="status"]');
  const current = element.querySelector<HTMLElement>('[data-current-sector]');
  const close = element.querySelector<HTMLButtonElement>('[command="--back"]');
  const sectorName = current.querySelector('strong');
  const closeKey = close.querySelector('kbd');
  const measure = document.createElement('div');
  const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');

  measure.className = 'sector-map-measurement';
  measure.inert = true;
  layout.style.width = `${plotWidth}px`;
  layout.style.height = `${plotHeight}px`;
  dots.style.setProperty('--sector-dot-size', `${ringRadius * 2}px`);

  let map: GalacticMap | undefined;
  let worldSeed = 0;
  let plot: MapPlot | undefined;
  let hovered: string | undefined;
  let waypoint: string | undefined;
  let buttons: HTMLButtonElement[] = [];

  let painted: MapPlot | undefined;
  let ratio = 0;
  let linkColor = '';

  let routes: Map<number, Route> | undefined;
  let matchesPortal: ReturnType<typeof portalForRoute>;
  let preview: Route | undefined;
  let startedAt = 0;
  let animationFrame = 0;

  let worker: Worker | undefined;
  let fitting = false;

  let restoreFocus: (() => void) | undefined;

  const showPlot = (plot: MapPlot) => {
    const {
      map: { sectors },
      result: [points, labels],
    } = plot;

    if (painted !== plot) routes = undefined;
    painted = plot;
    buttons.slice(sectors.length).forEach((button) => button.remove());

    buttons = sectors.map(({ id }, index) => {
      const [x, y] = points[index];
      // Keep the same focusable button when the plot geometry changes.
      const button =
        buttons[index] || dots.appendChild(document.createElement('button'));

      button.commandForElement = dots;
      button.command = '--waypoint';
      button.value = id;
      button.style.left = `${x}px`;
      button.style.top = `${y}px`;
      button.style.removeProperty('--sector-label-inset');
      return button;
    });

    // The label is a second pointer region on the same focusable button.
    for (const [index, x, y] of labels) {
      const [dotX, dotY] = points[index];
      const [, [left, top, right, bottom]] = plot.measurements[index];
      const inset = [
        top + y - dotY,
        dotX - x - right,
        dotY - y - bottom,
        left + x - dotX,
      ];

      buttons[index].style.setProperty(
        '--sector-label-inset',
        inset
          .map(
            (edge) =>
              `calc(${ringRadius + edge}px - var(--sector-label-padding))`,
          )
          .join(' '),
      );
    }

    repaint();
  };

  const repaint = () => {
    if (!ctx || !map || !painted || signal.aborted) return;

    const plot = painted;
    const { sectors } = plot.map;
    const hoveredId =
      ui.current === screen
        ? (hovered ??
          dots.querySelector<HTMLButtonElement>(':focus-visible')?.value)
        : undefined;
    const currentSector = map.currentSector;
    const destination = sectors.findIndex(({ id }) => id === hoveredId);
    const waypointIndex = sectors.findIndex(({ id }) => id === waypoint);

    // While a discovery is being fitted, route over the links still on screen.
    routes ??= sectorRoutes({ map: plot.map, currentSector });
    const route = routes.get(destination) ?? [];

    if (route !== preview) {
      preview = route;
      startedAt = performance.now();
    }

    const waypointRoute = routes.get(waypointIndex) ?? [];

    matchesPortal = portalForRoute({ map: plot.map, route: waypointRoute });

    const paint = createPlotPainter(ctx, plot, linkColor, ratio, {
      currentSector,
      hoveredSector: destination,
      waypoint: waypointIndex,
      route,
      waypointRoute,
    });

    const draw = (now: number) => {
      animationFrame = 0;
      const progress = reducedMotion.matches
        ? route.length
        : Math.min(route.length, Math.max(0, now - startedAt) / jumpDuration);

      paint(progress);

      if (progress < route.length && ui.current === screen) {
        animationFrame = requestAnimationFrame(draw);
      }
    };

    cancelAnimationFrame(animationFrame);
    draw(performance.now());
  };

  const sectorOf = (target: EventTarget | null) =>
    target instanceof HTMLButtonElement && target.parentElement === dots
      ? target.value
      : undefined;

  const hover = (sector: string | undefined) => {
    if (hovered === sector) return;

    hovered = sector;
    repaint();
  };

  dots.oncommand = (event) => {
    const { source } = event as CommandEvent;

    const sector = sectorOf(source);

    if (
      !sector ||
      !map ||
      sector === waypoint ||
      sector === map.sectors[map.currentSector]?.id
    ) {
      return;
    }

    waypoint = sector;
    repaint();
  };

  const stopWorker = () => {
    worker?.terminate();
    worker = undefined;
    fitting = false;
  };

  const fitLatest = () => {
    if (!plot || fitting || signal.aborted || !ctx) return;

    const input = plot;

    try {
      worker ||= new SectorMapWorker();

      worker.onmessage = ({ data }: MessageEvent<SectorMapResult>) => {
        fitting = false;

        if (signal.aborted) return;

        if (input === plot) {
          if (
            !painted ||
            data[1].length >= painted.result[1].length ||
            !sameGeometry(painted.map, input.map) ||
            !sameLinks(painted.map.wormholeLinks, input.map.wormholeLinks)
          ) {
            input.result = data;
            showPlot(input);
          }
        } else {
          fitLatest();
        }
      };

      worker.onerror = stopWorker;
      worker.postMessage(input.request(input.map.wormholeLinks));
      fitting = true;
    } catch {
      stopWorker();
    }
  };

  const resize = () => {
    const scale = Math.min(
      plotArea.clientWidth / plotWidth,
      plotArea.clientHeight / plotHeight,
    );

    if (scale > 0) {
      layout.style.scale = String(scale);
      layout.style.setProperty(
        '--sector-label-padding',
        `${labelHitPadding / scale}px`,
      );
    }

    const nextRatio = Math.min(devicePixelRatio, 2);

    if (ratio === nextRatio) return;

    ratio = nextRatio;
    canvas.width = Math.round(plotWidth * ratio);
    canvas.height = Math.round(plotHeight * ratio);
    repaint();
  };

  const prepare = (next: {
    map: GalacticMap | undefined;
    worldSeed: number;
  }) => {
    if (next.map === map && next.worldSeed === worldSeed) return;

    const previous = map;
    const sameWorld = next.worldSeed === worldSeed;

    map = next.map;
    worldSeed = next.worldSeed;

    if (!sameWorld) waypoint = undefined;

    if (!sameWorld || !map?.sectors.length) {
      matchesPortal = undefined;
      plot = painted = preview = routes = undefined;
      hovered = undefined;
      cancelAnimationFrame(animationFrame);
      dots.replaceChildren();
      buttons = [];
      ctx?.clearRect(0, 0, plotWidth, plotHeight);
    }

    const sector = map?.sectors[map.currentSector];

    if (sector?.id === waypoint) waypoint = undefined;

    status.hidden = Boolean(map?.sectors.length);
    status.textContent = map
      ? 'No sectors are available.'
      : 'Loading sector map…';
    current.hidden = !sector;
    sectorName.textContent = sector?.name || '';

    if (!ctx || !map?.sectors.length) return;

    const moved = previous?.currentSector !== map.currentSector;

    if (moved) routes = undefined;

    if (!plot || !sameGeometry(plot.map, map)) {
      // Canvas returns empty text bounds when the prepared screen is detached.
      const detached = !element.isConnected;

      if (detached) {
        measure.append(element);
        ui.element.append(measure);
      }

      linkColor = getComputedStyle(header).getPropertyValue(
        'border-bottom-color',
      );
      plot = preparePlot({ ctx, map, worldSeed });

      if (detached) measure.remove();

      fitLatest();

      if (!painted || !sameSectors(painted.map, map)) return showPlot(plot);
    } else if (!sameLinks(plot.map.wormholeLinks, map.wormholeLinks)) {
      // Keep the painted graph intact and give the worker a new request identity.
      plot = { ...plot, map };
      fitLatest();
    }

    if (moved) repaint();
  };

  const screen: Screen = {
    ...view,
    destroy() {
      restoreFocus?.();
      restoreFocus = undefined;
      hovered = undefined;
      repaint();
    },
  };

  const open = () => {
    const previous = ui.current;
    const focus = document.activeElement;

    restoreFocus = () => {
      if (focus instanceof HTMLElement) {
        queueMicrotask(() => {
          if (ui.current === previous && focus.isConnected) {
            focus.focus({ preventScroll: true });
          }
        });
      }
    };

    closeKey.textContent = bindingLabel(defaultKeybindings.sectorMap) || '—';
    ui.push(screen);
    resize();
    close.focus({ preventScroll: true });
  };

  const closeMap = () => {
    if (ui.current === screen) ui.back();
  };

  dots.addEventListener(
    'pointerover',
    (event) => {
      if (event.pointerType !== 'touch') {
        hover(sectorOf(event.composedPath()[0]));
      }
    },
    { signal },
  );

  dots.addEventListener(
    'pointerout',
    ({ relatedTarget }) => hover(sectorOf(relatedTarget)),
    { signal },
  );
  dots.addEventListener('focusin', repaint, { signal });

  dots.addEventListener(
    'focusout',
    ({ relatedTarget }) => {
      if (!sectorOf(relatedTarget)) queueMicrotask(repaint);
    },
    { signal },
  );

  window.addEventListener('resize', resize, { signal });
  resize();

  const dispose = () => {
    closeMap();
    cancelAnimationFrame(animationFrame);
    view.destroy();
    stopWorker();
    measure.remove();
  };

  const nextPortal = (markers: MapMarker[]) =>
    matchesPortal && markers.find(matchesPortal);

  return { prepare, open, screen, dispose, nextPortal };
};

export default { createSectorMap };
