import './sector-map.css';
import { colors } from '../../../specs/colors';
import { bindingLabel, defaultKeybindings } from '../../input/keybindings';
import { type GalacticMap } from '../../protocol/network';
import { withAlpha } from '../../utilities/color';
import { sinCos } from '../../utilities/sin-cos';
import * as Vec from '../../utilities/vector';
import { rotateInto } from '../../utilities/vector-math';
import { cornerHexagonPath } from '../path-outline';
import { findSectorRoute } from '../sector-map-route';
import {
  type SectorLabelMetrics,
  type SectorMapRequest,
  type SectorMapResult,
} from '../sector-map-worker';

// oxlint-disable-next-line import/default -- Vite supplies the worker constructor.
import SectorMapWorker from '../sector-map-worker?worker';
import { projectSectorPositions } from '../sector-positions';
import { createScreen, query, ui, type Screen } from './ui';

const labelFont = '600 20px system-ui, sans-serif';
const radius = 7;
const ringRadius = radius + 3.5;
const ringWidth = 2;
const linkWidth = 3;
const labelHitPadding = 8;
const jumpDuration = 100;
const plotWidth = 1784;
const plotHeight = 848;
const glowColor = (color: string) => withAlpha({ color, alpha: 0.2 });
const labelOutline = withAlpha({ color: colors.black[0], alpha: 0.5 });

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

const sameLayout = (left: GalacticMap, right: GalacticMap) =>
  sameLinks(left.links, right.links) &&
  sameLinks(left.wormholeLinks, right.wormholeLinks) &&
  sameSectors(left, right);

type MapPlot = {
  map: GalacticMap;
  measurements: SectorLabelMetrics[];
  result: SectorMapResult;
  request: SectorMapRequest;
};

type Route = ReturnType<typeof findSectorRoute>;

type NavigationPaint = {
  currentSector: number;
  hoveredSector: number;
  waypoint: number;
  waypointLinks: Set<number>;
  waypointSectors: Set<number>;
  route: Route;
  progress: number;
};

const fitPointsToPlot = (
  coordinates: Vec.Value[],
  padding: number,
  stretch = false,
) => {
  const xs = coordinates.map(({ x }) => x);
  const ys = coordinates.map(({ y }) => y);
  const left = Math.min(...xs);
  const top = Math.min(...ys);
  const spanX = Math.max(...xs) - left;
  const spanY = Math.max(...ys) - top;
  const fitX = (plotWidth - padding * 2) / Math.max(spanX, 1);
  const fitY = (plotHeight - padding * 2) / Math.max(spanY, 1);
  const scale = Math.min(fitX, fitY);
  const scaleX = stretch ? fitX : Math.min(fitX, scale * 1.15);
  const scaleY = stretch ? fitY : scale;

  return coordinates.map(({ x, y }): [number, number] => [
    plotWidth / 2 + (x - left - spanX / 2) * scaleX,
    plotHeight / 2 + (y - top - spanY / 2) * scaleY,
  ]);
};

const preparePlot = ({
  ctx,
  map,
  worldSeed,
}: {
  ctx: CanvasRenderingContext2D;
  map: GalacticMap;
  worldSeed: number;
}): MapPlot => {
  const { sectors, links, enabledCount, wormholeLinks } = map;
  const cells = sectors.map(({ id, cell }): [string, [number, number]] => [
    id,
    cell,
  ]);

  const positions = projectSectorPositions({
    worldSeed,
    cells,
    links: links.map(([from, to]) => [sectors[from].id, sectors[to].id]),
  });

  const rotate = (degrees: number) => {
    const rotation = sinCos({ sin: 0, cos: 1 }, (degrees * Math.PI) / 180);

    return sectors.map(({ id }) =>
      rotateInto(Vec.create(), rotation, positions.get(id)!),
    );
  };

  const selectionExtent = ringRadius + ringWidth / 2;
  // Rotate the full lattice together to keep links off the screen axes.
  const points = fitPointsToPlot(rotate(3), Math.ceil(selectionExtent));
  // A second projection uses both axes of the plot when the diagonal band is crowded.
  const expandedPoints = fitPointsToPlot(
    rotate(-6).map(({ x, y }) => Vec.create(x, y + x * 0.16)),
    32,
    true,
  );

  ctx.font = labelFont;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';

  const measurements = sectors.map(({ name }): SectorLabelMetrics => {
    const text = ctx.measureText(name);

    return [
      text.width,
      [
        -text.actualBoundingBoxLeft,
        -text.actualBoundingBoxAscent,
        text.actualBoundingBoxRight,
        text.actualBoundingBoxDescent,
      ],
    ];
  });

  return {
    map,
    measurements,
    result: [points, []],
    request: [
      JSON.stringify([worldSeed, enabledCount, sectors, links]),
      points,
      cells.map(([, cell]) => cell),
      links,
      wormholeLinks,
      enabledCount,
      [plotWidth, plotHeight],
      [radius, selectionExtent, linkWidth],
      measurements,
      expandedPoints,
    ],
  };
};

const paintPlot = (
  ctx: CanvasRenderingContext2D,
  { map, result: [points, labels] }: MapPlot,
  linkColor: string,
  ratio: number,
  {
    currentSector,
    hoveredSector,
    waypoint,
    waypointLinks,
    waypointSectors,
    route,
    progress,
  }: NavigationPaint,
) => {
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.clearRect(0, 0, plotWidth, plotHeight);

  const mutedColor = colors.gray[2];
  const brightColor = colors.white[2];
  const waypointColor = colors.green[2];
  const reached = route.slice(0, Math.floor(progress));
  const brightLinks = new Set(reached.map(([link]) => link));
  const brightSectors = new Set(reached.map(([, sector]) => sector));
  const wholeJumps = reached.length;
  const [activeLink, nextSector] = route[wholeJumps] ?? [];
  const fraction = progress - wholeJumps;
  const isGlowing = (index: number) =>
    brightSectors.has(index) || (!route.length && index === hoveredSector);

  ctx.lineWidth = linkWidth;
  ctx.lineCap = 'round';
  ctx.shadowBlur = 8 * ratio;

  const strokeLink = (
    start: [number, number],
    end: [number, number],
    color: string,
    glowing: boolean,
  ) => {
    ctx.strokeStyle = color;
    ctx.shadowColor = glowing ? glowColor(color) : 'transparent';
    ctx.beginPath();
    ctx.moveTo(...start);
    ctx.lineTo(...end);
    ctx.stroke();
  };

  [...map.links, ...map.wormholeLinks].forEach(([from, to], index) => {
    const highlighted = brightLinks.has(index);
    const isWaypoint = waypointLinks.has(index);
    const dashed = index >= map.links.length;
    const color = isWaypoint
      ? waypointColor
      : highlighted
        ? brightColor
        : linkColor;

    ctx.setLineDash(dashed ? [linkWidth * 1.6, linkWidth * 1.7] : []);
    strokeLink(points[from], points[to], color, highlighted);

    if (index !== activeLink || fraction <= 0) return;

    const reverse = nextSector === from;
    const start = points[reverse ? to : from];
    const end = points[reverse ? from : to];
    const head: [number, number] = [
      start[0] + (end[0] - start[0]) * fraction,
      start[1] + (end[1] - start[1]) * fraction,
    ];

    // Keep a reversed wormhole's dashes aligned with the underlying stroke.
    if (reverse && dashed) {
      ctx.lineDashOffset = Math.hypot(head[0] - end[0], head[1] - end[1]);
    }

    strokeLink(
      reverse ? head : start,
      reverse ? start : head,
      isWaypoint ? waypointColor : brightColor,
      true,
    );
    ctx.lineDashOffset = 0;
  });

  ctx.setLineDash([]);

  points.forEach(([x, y], i) => {
    const current = i === currentSector;
    const glowing = isGlowing(i);
    const color = current
      ? colors.violet[glowing ? 2 : 1]
      : waypointSectors.has(i)
        ? waypointColor
        : glowing
          ? brightColor
          : mutedColor;

    ctx.fillStyle = color;
    ctx.shadowColor = glowing ? glowColor(color) : 'transparent';
    ctx.beginPath();
    ctx.arc(x, y, radius, 0, 2 * Math.PI);
    ctx.fill();

    if (current) {
      ctx.beginPath();
      ctx.arc(x, y, ringRadius, 0, 2 * Math.PI);
      ctx.lineWidth = ringWidth;
      ctx.strokeStyle = ctx.fillStyle;
      ctx.stroke();
    }
  });

  if (points[waypoint]) {
    const [x, y] = points[waypoint];

    const path = cornerHexagonPath({
      center: Vec.create(x, y),
      reach: ringRadius,
      cornerLength: Math.sqrt(radius),
    });

    ctx.shadowColor = isGlowing(waypoint)
      ? glowColor(waypointColor)
      : 'transparent';
    ctx.strokeStyle = waypointColor;
    ctx.lineWidth = ringWidth;
    ctx.lineJoin = 'bevel';
    ctx.stroke(path);
  }

  ctx.shadowColor = 'transparent';
  ctx.font = labelFont;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  ctx.lineWidth = 2;
  ctx.strokeStyle = labelOutline;

  labels.forEach(([index, x, y]) => {
    const { name } = map.sectors[index];
    const glowing = isGlowing(index);

    ctx.shadowColor = 'transparent';
    ctx.strokeText(name, x, y);
    ctx.fillStyle =
      index === currentSector || glowing || waypointSectors.has(index)
        ? brightColor
        : mutedColor;
    ctx.shadowColor = glowing ? glowColor(brightColor) : 'transparent';
    ctx.fillText(name, x, y);
  });
};

const createSectorMap = () => {
  const view = createScreen(`
    <section class="sector-map-screen ui-surface ui-backdrop h-full grid px-10 pt-7 pb-4" role="dialog" aria-modal="true" aria-labelledby="sector-map-title">
      <header class="sector-map-header flex items-center justify-between gap-6 uppercase">
        <h1 class="text-lg" id="sector-map-title">Sector Map</h1>
        <div class="ui-heading-pair grid text-right" data-current-sector hidden>
          <span class="text-muted text-sm">Current sector</span>
          <strong class="sector-map-current text-outline text-lg"></strong>
        </div>
      </header>
      <div class="sector-map-plot">
        <div class="sector-map-layout">
          <canvas role="img" aria-label="Sectors and their connections"></canvas>
          <div class="sector-map-dots" role="group" aria-label="Sector waypoints"></div>
        </div>
        <p role="status">Loading sector map…</p>
      </div>
      <footer class="sector-map-footer flex flex-wrap items-center justify-between gap-3 text-muted text-sm uppercase">
        <button type="button" class="ui-control uppercase" data-close-sector-map>
          <kbd></kbd>
          <span>Close</span>
        </button>
        <div class="flex flex-wrap items-center gap-6">
          <span class="flex items-center gap-2"><i class="sector-map-sample" aria-hidden="true"></i>Jump Gate</span>
          <span class="flex items-center gap-2"><i class="sector-map-sample sector-map-wormhole" aria-hidden="true"></i>Discovered Wormhole</span>
        </div>
      </footer>
    </section>
  `);
  const { element, signal } = view;
  const header = query(element, '.sector-map-header');
  const plotArea = query(element, '.sector-map-plot');
  const layout = query(element, '.sector-map-layout');
  const canvas = query<HTMLCanvasElement>(element, 'canvas');
  const dots = query(element, '.sector-map-dots');
  const ctx = canvas.getContext('2d');
  const status = query(element, '[role="status"]');
  const current = query(element, '[data-current-sector]');
  const close = query<HTMLButtonElement>(element, '[data-close-sector-map]');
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

  let preview:
    | {
        map: GalacticMap;
        currentSector: number;
        destination: number;
        route: Route;
        startedAt: number;
      }
    | undefined;

  let animationFrame = 0;

  let worker: Worker | undefined;
  let fitting = false;

  let restoreFocus: (() => void) | undefined;

  const syncDotStates = () => {
    const currentId = map?.sectors[map.currentSector]?.id;

    for (const button of buttons) {
      if (button.value === currentId) {
        button.setAttribute('aria-current', 'location');
        button.removeAttribute('aria-pressed');
      } else {
        button.removeAttribute('aria-current');
        button.setAttribute('aria-pressed', String(button.value === waypoint));
      }
    }
  };

  const showPlot = (plot: MapPlot) => {
    const {
      map: { sectors },
      result: [points, labels],
    } = plot;

    painted = plot;
    buttons.slice(sectors.length).forEach((button) => button.remove());

    buttons = sectors.map(({ id, name }, index) => {
      const button =
        buttons[index] || dots.appendChild(document.createElement('button'));
      const [x, y] = points[index];

      button.type = 'button';
      button.value = id;
      button.style.left = `${x}px`;
      button.style.top = `${y}px`;
      button.style.removeProperty('--sector-label-inset');
      button.setAttribute('aria-label', name);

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

    syncDotStates();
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

    if (
      preview?.map !== plot.map ||
      preview.currentSector !== currentSector ||
      preview.destination !== destination
    ) {
      preview = {
        map: plot.map,
        currentSector,
        destination,
        route: findSectorRoute({ map: plot.map, currentSector, destination }),
        startedAt: performance.now(),
      };
    }

    const { route, startedAt } = preview;

    const waypointRoute =
      waypointIndex === destination
        ? route
        : findSectorRoute({
            map: plot.map,
            currentSector,
            destination: waypointIndex,
          });

    const navigation: NavigationPaint = {
      currentSector,
      hoveredSector: destination,
      waypoint: waypointIndex,
      route,
      waypointLinks: new Set(waypointRoute.map(([link]) => link)),
      waypointSectors: new Set([
        waypointIndex,
        ...waypointRoute.map(([, sector]) => sector),
      ]),
      progress: 0,
    };

    const draw = (now: number) => {
      animationFrame = 0;
      navigation.progress = reducedMotion.matches
        ? route.length
        : Math.min(route.length, Math.max(0, now - startedAt) / jumpDuration);

      paintPlot(ctx, plot, linkColor, ratio, navigation);

      if (navigation.progress < route.length && ui.current === screen) {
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

  const setWaypoint = (event: Event) => {
    const sector = sectorOf(event.composedPath()[0]);

    if (
      !sector ||
      !map ||
      sector === waypoint ||
      sector === map.sectors[map.currentSector]?.id
    ) {
      return;
    }

    waypoint = sector;
    syncDotStates();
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
            !sameLayout(painted.map, input.map)
          ) {
            input.result = data;
            showPlot(input);
          }
        } else {
          fitLatest();
        }
      };

      worker.onerror = stopWorker;
      worker.postMessage(input.request);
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
      plot = painted = preview = undefined;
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
    query(current, 'strong').textContent = sector?.name || '';

    if (!ctx || !map?.sectors.length) return;

    if (plot && sameLayout(plot.map, map)) {
      plot.map = map;
    } else {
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

      if (!painted || !sameSectors(painted.map, map)) showPlot(plot);

      fitLatest();
    }

    if (previous?.currentSector !== map.currentSector) {
      syncDotStates();
      repaint();
    }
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

    query(close, 'kbd').textContent =
      bindingLabel(defaultKeybindings.sectorMap) || '—';
    ui.push(screen);
    resize();
    close.focus({ preventScroll: true });
  };

  const closeMap = () => {
    if (ui.current === screen) ui.back();
  };

  close.addEventListener('ui-press', closeMap, { signal });
  close.addEventListener('click', closeMap, { signal });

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
  dots.addEventListener('focusout', () => queueMicrotask(repaint), { signal });

  dots.addEventListener(
    'ui-press',
    (event) => {
      if (event.detail instanceof KeyboardEvent) setWaypoint(event);
    },
    { signal },
  );

  dots.addEventListener('click', setWaypoint, { signal });
  window.addEventListener('resize', resize, { signal });
  resize();

  const dispose = () => {
    closeMap();
    cancelAnimationFrame(animationFrame);
    view.destroy();
    stopWorker();
    measure.remove();
  };

  return { prepare, open, screen, dispose };
};

export default { createSectorMap };
