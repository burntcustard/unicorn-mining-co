import { Item } from '../../objects/item';
import { type ItemSpec } from '../../../specs/items/types';
import { Ship } from '../../objects/ship';
import { Module } from '../../objects/modules/module';
import { SearchLight } from '../../objects/modules/search-light';
import { Weapon } from '../../objects/modules/weapon';
import { game } from '../../game';
import {
  renderingLayers,
  type RenderingLayer,
} from '../../../specs/rendering-layers';
import { type Segment } from '../../types';
import { moduleTypes, moduleTypesById } from '../../objects/modules';
import { mustang } from '../../../specs/ships/mustang';
import { type ShipId } from '../../../specs/ships';
import { paintColors, colors } from '../../../specs/colors';
import { type ShipPreview } from './identity';
import { rotatePoint, rotatePoints } from '../../utilities/geometry';
import { createAutogunSoundUpdater } from '../../audio/update-autogun-sounds';

const layers = Object.values(renderingLayers);

const renderShip = ({
  target,
  ship,
  segments = ship.segments,
  scale,
  x = target.width / 2,
  y = target.height / 2,
  zIndex,
  glow = true,
}: {
  target: HTMLCanvasElement;
  ship: Ship;
  segments?: Segment[];
  scale: number;
  x?: number;
  y?: number;
  zIndex?: RenderingLayer;
  glow?: boolean;
}) => {
  const ctx = target.getContext('2d')!;
  const previousContext = game.ctx,
    previousScale = game.scale;
  const all = ship.segments;

  ctx.clearRect(0, 0, target.width, target.height);
  ctx.save();

  try {
    game.ctx = ctx;
    game.scale = scale;
    ship.segments = segments;
    ctx.translate(x, y);
    ctx.scale(scale, scale);

    (zIndex === undefined ? layers : [zIndex]).forEach((zIndex) => {
      if (
        !glow &&
        (zIndex === renderingLayers.glowBelowShips ||
          zIndex === renderingLayers.glowAboveShips)
      ) {
        return;
      }

      ship.render({ zIndex });
    });
  } finally {
    ship.segments = all;
    game.ctx = previousContext;
    game.scale = previousScale;
    ctx.restore();
  }
};

const createShipPreview = (canvas: HTMLCanvasElement) => {
  const updateAutogunSounds = createAutogunSoundUpdater();
  let buffers: HTMLCanvasElement[];
  let ship: Ship;
  let liveSource: Ship | undefined;
  let hullIndex = -1;
  let loadout = '';
  let frame = 0;
  let previousTime = 0;
  let fitting: Module | undefined;
  let replacedModule: Module | 0 = 0;
  let fittingKey = '';

  let pendingFitting: {
    candidate?: Module | typeof Module;
    mount: number;
    active: boolean | 'all';
  } = { mount: -1, active: true };

  const thumbnails = new WeakMap<HTMLCanvasElement, string>();

  const updateActivation = () => {
    const { candidate, mount, active } = pendingFitting;
    const key = candidate
      ? JSON.stringify([candidate.definitionId, candidate.shades, mount])
      : '';

    // Finish retracting the old fitting before removing or replacing it.
    if (
      fittingKey !== key &&
      !ship.segments.some(
        (segment) =>
          segment.module === fitting &&
          (segment.activationProgress || segment.flare?.width),
      )
    ) {
      if (fitting) {
        ship.fit(replacedModule, fitting.mount);
        ship.cargoContents = ship.cargoContents.filter(
          (module) => module !== fitting,
        );
      }

      fitting = undefined;
      fittingKey = key;

      if (candidate && mount >= 0) {
        const Type = (
          typeof candidate === 'function' ? candidate : candidate.constructor
        ) as typeof Module;

        replacedModule = ship.mounts[mount].module || 0;
        fitting = new Type({ shades: candidate.shades });
        ship.fit(fitting, ship.mounts[mount]);
      }
    }

    const activeMount = ship.mounts[mount];

    ship.segments.forEach((segment) =>
      ship.setSegmentActive(
        segment,
        +(
          active &&
          !(liveSource && segment.module.booster) &&
          (active === 'all'
            ? !segment.hull && !(segment.module instanceof SearchLight)
            : !!activeMount && segment.mount === activeMount) &&
          (segment.module !== fitting || fittingKey === key)
        ),
      ),
    );
  };

  const hullAt = (index: number) =>
    ship.segments.find(
      (segment) => segment.hull && segment.module === ship.hullSegments[index],
    );

  const draw = (time: number) => {
    frame = 0;

    if (!ship || !canvas.getClientRects().length) {
      updateAutogunSounds({ crafts: [], dt: 0 });
      return;
    }

    const box = canvas.getBoundingClientRect();
    const ratio = Math.min(devicePixelRatio, 2);
    const width = Math.round(box.width * ratio),
      height = Math.round(box.height * ratio);

    if (width === 0 || height === 0) {
      previousTime = 0;
      updateAutogunSounds({ crafts: [], dt: 0 });
      return;
    }

    const dt = Math.min((time - (previousTime || time)) / 1000, 0.05);

    previousTime = time;
    ship.updateModules(dt);
    updateActivation();

    const sourceMounts = liveSource?.mounts;

    ship.mounts.forEach(({ module }, index) => {
      const source = sourceMounts?.[index]?.module;

      if (
        !source ||
        !module ||
        module === fitting ||
        module.definitionId !== source.definitionId
      ) {
        return;
      }

      module.fireCooldown = source.fireCooldown;

      // Weapon warmup belongs to its deployment demonstration, not the berth.
      if (!module.chargeDuration) module.chargeCooldown = source.chargeCooldown;
    });

    // Keep drawing through the flare tail. Checking before the visual update
    // also lets the next frame replace a fitting once its flare reaches zero.
    const animating = ship.segments.some(
      (segment) =>
        segment.active || segment.activationProgress || segment.flare?.width,
    );

    ship.updateVisual(dt);

    updateAutogunSounds({
      crafts: pendingFitting.mount >= 0 ? [ship] : [],
      dt,
    });

    if (
      animating ||
      (liveSource &&
        ship.modules.some(
          (module) =>
            module.mount &&
            (module.fireCooldown > 0 ||
              (!module.chargeDuration && module.chargeCooldown > 0)),
        ))
    ) {
      requestDraw();
    } else {
      previousTime = 0;
    }

    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }

    const scale = Math.min(
      width / Math.max(115, ship.radius * 2.6),
      height / Math.max(100, ship.radius * 2.6),
    );

    if (hullIndex < 0) {
      renderShip({ target: canvas, ship, scale });
      return;
    }

    buffers ||= Array.from({ length: 4 }, () =>
      document.createElement('canvas'),
    );

    buffers.forEach((target) => {
      if (target.width !== width || target.height !== height) {
        target.width = width;
        target.height = height;
      }
    });

    const [buffer, selection, layer, insideMask] = buffers;
    const selected = hullAt(hullIndex);
    const selectedMount = ship.mounts[pendingFitting.mount];
    const inside =
      selectedMount?.hull === selected &&
      ship.segments.some(
        (segment) =>
          segment.mount === selectedMount &&
          segment.zIndex === renderingLayers.modulesInsideShipHull,
      );
    const isSelected = (segment: Segment) =>
      segment === selected || segment.mount?.hull === selected;

    const full = buffer.getContext('2d')!;
    const visible = selection.getContext('2d')!;
    const groups = [false, true].map((focused) =>
      ship.segments.filter(
        (segment) =>
          isSelected(segment) === focused &&
          (!inside ||
            segment.mount?.hull !== selected ||
            segment.mount === selectedMount),
      ),
    );

    full.clearRect(0, 0, width, height);
    visible.clearRect(0, 0, width, height);

    if (inside) {
      renderShip({
        target: insideMask,
        ship,
        segments: groups[1].filter(
          (segment) => segment.mount === selectedMount,
        ),
        scale,
        zIndex: renderingLayers.modulesInsideShipHull,
      });
    }

    // Keep normal occlusion in both images. Higher unselected layers erase
    // covered selection pixels; selection is raised only within its own layer.
    // An inside module remains visible through translucent overlapping hulls;
    // other modules on that hull are hidden until the selection changes.
    layers.forEach((zIndex) => {
      groups.forEach((segments, focused) => {
        renderShip({ target: layer, ship, segments, scale, zIndex });

        if (inside && zIndex === renderingLayers.shipHull) {
          const context = layer.getContext('2d')!;

          context.globalCompositeOperation = 'destination-out';
          context.drawImage(insideMask, 0, 0);
          context.globalCompositeOperation = 'source-over';
        }

        full.drawImage(layer, 0, 0);

        if (inside && focused && zIndex === renderingLayers.shipHull) {
          renderShip({
            target: layer,
            ship,
            segments: segments.filter((segment) => segment !== selected),
            scale,
            zIndex,
          });
        }

        visible.globalCompositeOperation = focused
          ? 'source-over'
          : 'destination-out';
        visible.drawImage(layer, 0, 0);
      });
    });

    // Add the visible selection's other half without building up opacity at
    // overlaps between unselected parts or exposing covered module geometry.
    const ctx = canvas.getContext('2d')!;

    ctx.clearRect(0, 0, width, height);
    ctx.globalAlpha = 0.5;
    ctx.drawImage(buffer, 0, 0);
    ctx.globalCompositeOperation = 'lighter';
    ctx.drawImage(selection, 0, 0);
    ctx.globalCompositeOperation = 'source-over';
    ctx.globalAlpha = 1;
  };

  const thumbnail = (
    target: HTMLCanvasElement,
    index: number,
    { outline = false } = {},
  ) => {
    const segment = hullAt(index);

    if (!segment || !Array.isArray(segment.points)) {
      // A destroyed hull has no segment; do not leave the previous image.
      if (thumbnails.get(target) !== '') {
        thumbnails.set(target, '');
        clearItemThumbnail(target);
        target.getContext('2d')!.clearRect(0, 0, target.width, target.height);
      }

      return;
    }

    const points = rotatePoints(
      segment.points,
      ship.rotation,
      rotatePoint(segment.localPosition, ship.rotation),
    );
    const size = Math.round(target.clientWidth * Math.min(devicePixelRatio, 2));
    const color = outline
      ? getComputedStyle(target).getPropertyValue('color')
      : undefined;
    const image = JSON.stringify([
      points,
      size,
      outline,
      outline ? color : [segment.health, segment.shades],
    ]);

    if (!size || thumbnails.get(target) === image) return;
    thumbnails.set(target, image);
    clearItemThumbnail(target);

    const xs = points.map((point) => point[0]),
      ys = points.map((point) => point[1]);
    const left = Math.min(...xs) - 1,
      top = Math.min(...ys) - 1;
    const width = Math.max(...xs) + 1 - left,
      height = Math.max(...ys) + 1 - top;

    target.width = target.height = size;
    const scale = size / Math.max(width, height);
    const x = (size - width * scale) / 2 - left * scale,
      y = (size - height * scale) / 2 - top * scale;

    if (outline) {
      const ctx = target.getContext('2d')!;

      ctx.strokeStyle = color;
      ctx.lineWidth = size / target.clientWidth;
      ctx.beginPath();
      points.forEach(([px, py]) => ctx.lineTo(x + px * scale, y + py * scale));
      ctx.closePath();
      ctx.stroke();
      return;
    }

    renderShip({
      target,
      ship,
      segments: [segment],
      scale,
      x,
      y,
    });
  };

  const requestDraw = () => {
    if (!frame) frame = requestAnimationFrame(draw);
  };

  const observer = new ResizeObserver(requestDraw);

  observer.observe(canvas);

  return {
    update(
      source?: Ship | ShipPreview,
      {
        hull = -1,
        mount = -1,
        candidate,
        active = true,
      }: {
        hull?: number;
        mount?: number;
        candidate?: Module | typeof Module;
        active?: boolean | 'all';
      } = {},
    ) {
      const live = source instanceof Ship ? source : undefined;
      const saved = Array.isArray(source) ? source : undefined;
      const states = live?.moduleStates.filter((state) => state.mount >= 0);
      const nextLoadout = JSON.stringify(
        live
          ? [
              live.definitionId,
              live.hullHealth.map((health) => health < 1),
              states.map(({ type, mount }) => [type, mount]),
            ]
          : saved && [
              saved[0],
              saved[2].map((health) => health < 1),
              saved[3].map(([type, mount]) => [type, mount]),
            ],
      );

      liveSource = live?.world && live.dockedTo ? live : undefined;

      // Equipping the displayed fitting commits its existing animation state.
      if (
        loadout !== nextLoadout &&
        live &&
        fitting &&
        !candidate &&
        nextLoadout ===
          JSON.stringify([
            ship.definitionId,
            ship.hullHealth.map((health) => health < 1),
            ship.moduleStates
              .filter((state) => state.mount >= 0)
              .map(({ type, mount }) => [type, mount]),
          ])
      ) {
        loadout = nextLoadout;
        fitting = undefined;
        fittingKey = '';
        replacedModule = 0;
      }

      const rebuilding = loadout !== nextLoadout;

      if (rebuilding) {
        updateAutogunSounds({ crafts: [], dt: 0 });
        loadout = nextLoadout;
        fitting = undefined;
        fittingKey = '';
        previousTime = 0;

        ship = new Ship({
          shipType: live?.definitionId || (saved?.[0] as ShipId),
          shades:
            live?.shades || (saved && paintColors[saved[1]]) || colors.white,
          rotation: -0.4,
        });

        if (live) {
          ship.hullHealth = live.hullHealth;
          ship.moduleStates = states;
        } else if (!saved) {
          mustang.initialLoadout.forEach(({ module, mount }) => {
            const Type = moduleTypesById.get(module)!;

            ship.fit(new Type(), ship.mounts[mount]);
          });
        }
      }

      if (live || saved) {
        ship.shades = live?.shades || paintColors[saved[1]] || colors.white;
        ship.hullHealth = live?.hullHealth || saved[2];

        ship.segments
          .filter((segment) => segment.hull)
          .forEach((segment) => {
            segment.shades = ship.shades;
          });

        const mounts = ship.mounts;

        const modules =
          states ||
          saved[3].map(([type, mount, paint, health]) => ({
            type,
            mount,
            health,
            healthActivated: undefined as number | undefined,
            shades: paintColors[paint] || colors.violet,
          }));

        modules.forEach((state) => {
          const Type = moduleTypes[state.type];
          let index = state.mount;

          if (!Type || !mounts[index]) return;

          // Cached Mustang previews may still use the old rear power-plant slot.
          if (
            saved &&
            ship.definitionId === 'mustang' &&
            index >= 3 &&
            index <= 6 &&
            !mounts[index].fits.includes(Type)
          ) {
            const updated = index === 6 ? 3 : index + 1;

            if (mounts[updated].fits.includes(Type)) index = updated;
          }

          const mount = mounts[index];

          if (saved && rebuilding) {
            ship.fit(new Type({ shades: state.shades }), mount);
          }

          const module = mount.module;

          if (!module) return;

          if (state.health != null) mount.health = state.health;
          mount.healthActivated =
            state.healthActivated ?? module.healthActivated;
          module.shades = state.shades || ship.shades;

          ship.segmentsAtMount(mount).forEach((segment) => {
            segment.shades = module.shades;
          });
        });
      }

      if (rebuilding) {
        ship.segments.forEach((segment) => {
          segment.active = segment.activationProgress = 0;
        });
      }

      hullIndex = hull;
      pendingFitting = { candidate, mount, active };

      if (mount < 0) updateAutogunSounds({ crafts: [], dt: 0 });
      updateActivation();
      requestDraw();
    },
    thumbnail,
    clearThumbnail: (target: HTMLCanvasElement) => thumbnails.delete(target),
    destroy: () => {
      updateAutogunSounds({ crafts: [], dt: 0 });
      observer.disconnect();
      cancelAnimationFrame(frame);
    },
  };
};

const shipThumbnails = new WeakMap<HTMLCanvasElement, string>();

const shipThumbnail = (
  target: HTMLCanvasElement,
  source: Ship,
  { zoom = 1 } = {},
) => {
  const size = Math.round(target.clientWidth * Math.min(devicePixelRatio, 2));
  const states = source.moduleStates.filter((state) => state.mount >= 0);
  const key = JSON.stringify([
    size,
    zoom,
    source.definitionId,
    source.hullHealth,
    source.shades,
    states,
  ]);

  if (!size || shipThumbnails.get(target) === key) return;

  const ship = new Ship({
    shipType: source.definitionId,
    shades: source.shades,
    rotation: -Math.PI / 4,
  });

  ship.hullHealth = source.hullHealth;
  ship.moduleStates = states;

  ship.segments.forEach((segment) => {
    segment.active = segment.activationProgress = segment.flareSize ? 1 : 0;
  });

  target.width = target.height = size;

  renderShip({
    target,
    ship,
    scale: (size * zoom) / (ship.radius * 2.6),
    glow: false,
  });

  shipThumbnails.set(target, key);
};

const itemThumbnails = new WeakMap<
  HTMLCanvasElement,
  { key: string; frame: number }
>();

const clearItemThumbnail = (target: HTMLCanvasElement) => {
  const thumbnail = itemThumbnails.get(target);

  if (thumbnail?.frame) cancelAnimationFrame(thumbnail.frame);
  itemThumbnails.delete(target);
};

const itemThumbnail = (
  target: HTMLCanvasElement,
  source: Module | ItemSpec,
  { animate = false } = {},
) => {
  const size = Math.round(target.clientWidth * Math.min(devicePixelRatio, 2));
  const isModule = source instanceof Module;
  const key = JSON.stringify([
    size,
    isModule ? source.definitionId : source.resource,
    source.shades,
    animate,
  ]);

  if (itemThumbnails.get(target)?.key === key) return;
  clearItemThumbnail(target);

  if (!size) return;

  const thumbnail = { key, frame: 0 };

  itemThumbnails.set(target, thumbnail);

  const object = isModule
    ? new Ship({
        rotation: -0.4,
        hullSegments: [
          {
            health: 1,
            points: [
              [-1, -1],
              [1, -1],
              [0, 1],
            ],
            mounts: [[{ x: 0, y: 1, fits: [source.definitionId] }]],
          },
        ],
      })
    : new Item(source, { rotation: -0.4 });

  let points: number[][];
  let module: Module | undefined;
  let segments: Segment[] = [];
  let animates = false;

  if (object instanceof Ship) {
    const Type = source.constructor as typeof Module;

    module = new Type({ shades: source.shades });
    object.fit(module);
    segments = object.segments.filter(
      (segment) => !segment.hull && !segment.catches && !segment.covers,
    );
    animates =
      animate &&
      (Boolean(module.updateVisual) ||
        segments.some((segment) => typeof segment.points === 'function'));

    points = segments.flatMap((segment) => {
      const outline =
        typeof segment.points === 'function'
          ? segment.points(segment)
          : segment.points;
      const radius = segment.radius?.(segment) || 0;
      const points = outline?.length
        ? [...outline]
        : [
            [-radius, -radius],
            [radius, radius],
          ];

      // Frame both ends of the motion once so deployment keeps a fixed scale.
      if (animates && typeof segment.points === 'function') {
        points.push(
          ...segment.points({ ...segment, active: 1, activationProgress: 1 }),
        );
      }

      const flareSize = segment.flareSize;

      if (animates && flareSize && !outline?.length) {
        points.push([-2.5 * flareSize, 0], [0, -flareSize], [0, flareSize]);
      }

      return rotatePoints(
        points,
        object.rotation,
        rotatePoint(segment.localPosition, object.rotation),
      );
    });
  } else {
    const radius = object.radius;

    points = rotatePoints(
      object.points || [
        [-radius, -radius],
        [radius, radius],
      ],
      object.rotation,
    );
  }

  if (!points.length) return;
  const xs = points.map(([x]) => x),
    ys = points.map(([, y]) => y);
  const centerX = (Math.min(...xs) + Math.max(...xs)) / 2,
    centerY = (Math.min(...ys) + Math.max(...ys)) / 2;

  if (object instanceof Ship) {
    segments.forEach((segment) => {
      rotatePoints(
        segment.lines?.flat() || [],
        object.rotation,
        rotatePoint(segment.localPosition, object.rotation),
      ).forEach(([x, y]) => {
        xs.push(x);
        ys.push(y);
      });
    });
  } else {
    rotatePoints(object.lines?.flat() || [], object.rotation).forEach(
      ([x, y]) => {
        xs.push(x);
        ys.push(y);
      },
    );

    if (object.glint) {
      const radius = object.radius;
      const [[x, y]] = rotatePoints(
        [[radius * 0.3, radius * -0.28]],
        object.rotation,
      );
      // Fit the upright sparkle by zooming out around the body's center.
      const reach = radius * 1.2;

      xs.push(x - reach, x + reach);
      ys.push(y - reach, y + reach);
    }
  }

  const width = Math.max(...xs.map((x) => Math.abs(x - centerX))) * 2 + 6,
    height = Math.max(...ys.map((y) => Math.abs(y - centerY))) * 2 + 6;
  const scale = size / Math.max(width, height);
  const x = size / 2 - centerX * scale,
    y = size / 2 - centerY * scale;

  target.width = target.height = size;

  if (object instanceof Ship) {
    const draw = () =>
      renderShip({ target, ship: object, segments, scale, x, y });

    draw();

    if (!animates || !module) return;

    const visualModule = module;
    const updateVisual =
      visualModule.updateVisual === Weapon.prototype.updateVisual
        ? undefined
        : visualModule.updateVisual?.bind(visualModule);
    let previousTime = 0;

    segments.forEach((segment) => object.setSegmentActive(segment, 1));

    const update = (time: number) => {
      thumbnail.frame = 0;

      if (!target.clientWidth) return clearItemThumbnail(target);

      const dt = Math.min((time - (previousTime || time)) / 1000, 0.05);

      previousTime = time;
      object.updateModules(dt);

      updateVisual?.({
        dt,
        segments,
        craft: object,
        effects: false,
      });

      draw();

      if (
        updateVisual ||
        visualModule.chargeCooldown > 0 ||
        segments.some((segment) => segment.activationProgress < 1)
      ) {
        thumbnail.frame = requestAnimationFrame(update);
      }
    };

    thumbnail.frame = requestAnimationFrame(update);
    return;
  }

  const ctx = target.getContext('2d')!;
  const previousContext = game.ctx,
    previousScale = game.scale;

  ctx.save();

  try {
    game.ctx = ctx;
    game.scale = scale;
    ctx.translate(x, y);
    ctx.scale(scale, scale);
    object.render();
  } finally {
    game.ctx = previousContext;
    game.scale = previousScale;
    ctx.restore();
  }
};

export default {
  createShipPreview,
  itemThumbnail,
  clearItemThumbnail,
  shipThumbnail,
};
