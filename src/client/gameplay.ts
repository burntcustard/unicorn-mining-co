import { JumpGate } from './objects/jump-gate';
import { createHud } from './ui/dom/hud';
import { createTelemetry } from './ui/dom/telemetry';
import { portalSpec } from '../specs/portal';
import { createChat } from './ui/dom/chat';
import { Portal } from './objects/portal';
import { ui } from './ui/dom/ui';
import { clearNotifications, showNotification } from './ui/dom/notifications';
import { preloadDockedUi, syncDockedUi } from './ui/dom/docked-loader';
import { renderingLayers } from '../specs/rendering-layers';
import { clearFrame, hudContext, init, presentFrame } from './core';
import * as Vec from './utilities/vector';
import { Craft } from './objects/craft';
import { Projectile } from './objects/projectile';
import { Station } from './objects/station';

// @ifdef DEBUG
import {
  bindDebug,
  lights,
  renderDebug,
  renderDebugDemos,
} from './debug/debug';

// @endif
import {
  bindAction,
  initKeys,
  playerInput,
  cargoRelease,
  setMenuInput,
} from './input/input';
import { defaultKeybindings, matchesBinding } from './input/keybindings';
import { network } from './network/network';
import { missionState } from './network/mission-actions';
import { camera, centerCamera, followTarget, holeZoom } from './camera';
import { itemTypes } from '../specs/items';
import { maxPredictionTicks } from '../specs/prediction';

import {
  beginBeams,
  clearBeams,
  endBeams,
  revealBuriedItems,
} from './utilities/lighting';
import { adoptPlayerShip, player, readSlate } from './player';
import { renderSparks, sparks, updateSparks } from './effects/shrapnel';
import {
  clearAutogunShells,
  renderAutogunShells,
  updateAutogunShells,
} from './effects/autogun-shells';
import { effects, renderEffects, updateEffects } from './effects/effect';
import { presentEvents } from './effects/present-events';
import { GameLoop } from './game-loop';
import { Ship } from './objects/ship';
import { moduleControls } from './objects/control-ship';

import { colors, paintColors } from '../specs/colors';
import { drawRangeGuide } from './utilities/drawing';
import { glowBlur } from '../specs/lighting';
import { type Identity } from './ui/dom/identity';
import { game } from './game';

import { Item } from './objects/item';
import { beginSurfaces, endSurfaces } from './utilities/composited-surface';
import { beginSpectra, endSpectra } from './utilities/prism';

import { playSound, preloadSound, unlockAudio } from './audio/sound-loader';
import { updateHornDrillSounds } from './audio/update-horn-drill-sounds';
import { remoteSoundVolume } from './audio/remote-sound-volume';
import { presentWorldSounds } from './audio/present-world-sounds';
import { updateThrusterSounds } from './audio/update-thruster-sounds';
import { updateAutogunSounds } from './audio/update-autogun-sounds';
import { renderUI } from './ui/ui';
import { toggleFps } from './ui/fps';
import { Targeting } from './ui/targeting';
import { setSizing } from './ui/set-sizing';
import { type GameObject as SimulationObject } from './objects/game-object';

type Background = {
  renderBackground: (
    canvas: HTMLCanvasElement,
    ctx: CanvasRenderingContext2D,
    scale: number,
    x: number,
    y: number,
  ) => void;
};

void network.authenticated.then(() =>
  window.dispatchEvent(new Event('ui-identity')),
);

let gameStarted = false;
const targeting = new Targeting();
const recentPickups = new Map<number, number>();
let pickupWorld = network.world.random;

const presentItemPickup = ({
  itemId,
  resource,
}: {
  itemId: number;
  resource: number;
}) => {
  const { random, tick } = network.world;
  const name =
    player.ship.cargoContents.find(({ id }) => id === itemId)?.name ||
    itemTypes[resource]?.name;

  if (pickupWorld !== random) {
    pickupWorld = random;
    recentPickups.clear();
  }

  // The same pickup can return after a prediction correction. Keep it only
  // through the rollback window so a later pickup of released cargo can toast.
  recentPickups.forEach((collectedAt, id) => {
    if (tick - collectedAt > maxPredictionTicks) recentPickups.delete(id);
  });

  if (!name || recentPickups.has(itemId)) return;

  recentPickups.set(itemId, tick);
  showNotification({ heading: `${name} collected`, type: 'info' });
};

const updateTargetInput = () => {
  const targetId = targeting.targetObject?.id;

  if (playerInput.targetId === targetId) return;
  playerInput.targetId = targetId;
  network.recordInput({ input: { ...playerInput } });
};

const hud = createHud({
  onMapView: (position) => network.sectorMap(position),
  onMapTarget: (marker) => {
    targeting.targetMarker(marker);
    updateTargetInput();
  },
  onToggle: (Type) => {
    if (
      ui.current ||
      !gameStarted ||
      !network.connected ||
      network.shipDestroyed
    ) {
      return;
    }

    const control = moduleControls.find(
      ({ Type: control }) =>
        Type === control || Type.prototype instanceof control,
    );

    if (control.input === 'thrustBoost') {
      for (const active of [false, true, false]) {
        network.recordInput({ input: { ...playerInput, thrustBoost: active } });
      }
    } else {
      control.writeInput({
        input: playerInput,
        active: !control.readInput(playerInput),
      });

      network.recordInput({ input: { ...playerInput } });
    }

    unlockAudio();
    network.sendActivity();
  },
});

const telemetry = createTelemetry({
  element: hud.element,
  readSample: () => ({
    world: network.world,
    shipId: network.shipId,
    targetId: targeting.target?.id,
    connected: network.connected,
    snapshotReceivedAt: network.snapshotReceivedAt,
  }),
});

const chat = createChat({
  element: hud.element,
  network,
  input: playerInput,
  onCargoRelease: cargoRelease,
  onTyping: (typing) => setMenuInput(typing || Boolean(ui.current)),
});

let pointerPosition: Vec.Value | undefined;
let pointerClientPosition: Vec.Value | undefined;
let pointerMoved = false;

const background = (
  globalThis as typeof globalThis & { background: Background }
).background;

const skyCanvas =
  document.querySelector<HTMLCanvasElement>('#background-canvas');
const skyContext = skyCanvas.getContext('2d');

const renderSky = () => {
  if (
    skyCanvas.width !== game.canvas.width ||
    skyCanvas.height !== game.canvas.height
  ) {
    skyCanvas.width = game.canvas.width;
    skyCanvas.height = game.canvas.height;
  }

  background.renderBackground(
    skyCanvas,
    skyContext,
    game.scale,
    camera.x,
    camera.y,
  );
};

const { canvas, context } = init();

Object.assign(game, { canvas, ctx: context });
setSizing(game);
renderSky();

window.onresize = () => {
  setSizing(game);
  gameStarted || renderSky();
};

window.addEventListener('ui-graphics', () => {
  setSizing(game);
  gameStarted || renderSky();
});

const clearPointer = () => {
  pointerPosition = pointerClientPosition = undefined;
  pointerMoved = false;
  targeting.clearHover();
};

const syncNavigation = () => {
  hud.element.hidden = Boolean(ui.current);
  setMenuInput(Boolean(ui.current));

  if (ui.current) clearPointer();
};

syncNavigation();
window.addEventListener('ui-navigation', syncNavigation);

const pointerView = {
  position: Vec.create(),
  width: game.width,
  height: game.height,
};

const updatePointer = (event: MouseEvent) => {
  const rect = canvas.getBoundingClientRect();

  pointerClientPosition = Vec.create(event.clientX, event.clientY);
  pointerPosition = Vec.create(
    (event.clientX - rect.left) / rect.width,
    (event.clientY - rect.top) / rect.height,
  );
};

const worldPointer = () =>
  pointerPosition &&
  Vec.create(
    pointerView.position.x + pointerPosition.x * pointerView.width,
    pointerView.position.y + pointerPosition.y * pointerView.height,
  );

canvas.addEventListener('pointermove', (event) => {
  if (ui.current || !gameStarted) return;

  pointerMoved ||=
    event.clientX !== pointerClientPosition?.x ||
    event.clientY !== pointerClientPosition?.y;
  updatePointer(event);
});

canvas.addEventListener('click', (event) => {
  if (
    ui.current ||
    !gameStarted ||
    network.shipDestroyed ||
    event.button !== 0
  ) {
    return;
  }

  updatePointer(event);
  targeting.targetAt(worldPointer());
  updateTargetInput();
});

canvas.addEventListener('pointerleave', clearPointer);

const regionalObjects = new Map<number, SimulationObject>();

let shellSector = network.sectorName;

const materialize = ({ entity }: { entity: SimulationObject }) => {
  const object = entity.addToScene();

  object.networked = 1;
  regionalObjects.set(entity.id, object);
  return object;
};

const refreshReplication = () => {
  if (shellSector !== network.sectorName) {
    shellSector = network.sectorName;
    clearAutogunShells();
  }

  const entities = [...network.world.entities.values()];

  const wanted = new Set(entities.map(({ id }) => id));

  entities.forEach((entity) => {
    const old = regionalObjects.get(entity.id);

    if (old !== entity) {
      old?.remove();
      spriteCount = -1;
      materialize({ entity });
    }
  });

  [...regionalObjects].forEach(([id, object]) => {
    if (!wanted.has(id)) {
      object.remove();
      regionalObjects.delete(id);
    }
  });
};

let ownedShips: Ship[] | undefined;

const syncPlayerShip = () => {
  const ship = network.world.entities.get(network.shipId);

  if (!(ship instanceof Ship)) return;

  const changed = player.ship !== ship;

  if (changed || ownedShips !== network.ownedShips) {
    if (changed) refreshReplication();
    adoptPlayerShip({ ship, ownedShips: network.ownedShips });
    ownedShips = network.ownedShips;

    if (changed) centerCamera(game, ship);
  }
};

const craftSoundVolume = (craft: Craft) =>
  craft.id === player.ship.id
    ? 1
    : remoteSoundVolume({
        position: craft.position,
        view: camera,
        width: game.width,
        height: game.height,
      });

const syncSimulationObjects = (dt: number) => {
  regionalObjects.forEach((object) => {
    if (object instanceof Craft && object !== player.ship) {
      object.updateVisual(dt);
    }
  });
};

// @ifdef DEBUG
// Lets the console (and automated checks) watch the clock the client is
// predicting on against the last tick the server reported.
Object.assign(window, { game, network, player });
// @endif

const activeRadius = 2000;
let activeSprites: SimulationObject[] = [];
let activeTime = 0;
let spriteCount = 0;

initKeys({
  onActivity: () => network.sendActivity(),
  onChange: (input) => network.recordInput({ input }),
  onKeyDown: (event) => {
    const { key } = event;

    if (key === 'Enter' && chat.focus()) {
      event.preventDefault();
      return true;
    }

    if (
      !network.shipDestroyed &&
      !(network.shipStranded && key.toLowerCase() === 'r')
    ) {
      return false;
    }

    network.requestRespawn();
    return true;
  },
});

setMenuInput(Boolean(ui.current));

bindAction(defaultKeybindings.targetNext, (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  targeting.cycleTarget(event.shiftKey);
  updateTargetInput();
});

bindAction(defaultKeybindings.requestGateAccess, (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  chat.requestGateAccess();
});

bindAction(defaultKeybindings.fpsCounter, (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  toggleFps();
});

bindAction(defaultKeybindings.miniMap, (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  hud.toggleMap();
});

type SectorMapModule = (typeof import('./ui/dom/sector-map'))['default'];
let sectorMapModule: SectorMapModule | undefined;
let sectorMap: ReturnType<SectorMapModule['createSectorMap']> | undefined;
let openingSectorMap: symbol | undefined;

const preloadSectorMap = async () => {
  sectorMapModule = (await import('./ui/dom/sector-map')).default;
};

const prepareSectorMap = (opening = false) => {
  const map = network.galacticMap;

  if (!sectorMap && (map || opening)) {
    sectorMap = sectorMapModule?.createSectorMap();
  }

  sectorMap?.prepare({ map, worldSeed: network.worldSeed ?? 0 });

  return sectorMap;
};

window.addEventListener(
  'keydown',
  async (event) => {
    if (
      !gameStarted ||
      event.defaultPrevented ||
      event.repeat ||
      event.isComposing ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      !matchesBinding(defaultKeybindings.sectorMap, event.key.toLowerCase()) ||
      (event.target instanceof Element &&
        event.target.closest('input, textarea, select, [contenteditable]')) ||
      document.querySelector('dialog[open]')
    ) {
      return;
    }

    const previous = ui.current;

    if (
      previous &&
      previous !== sectorMap?.screen &&
      !previous.element.matches('.dock-screen')
    ) {
      return;
    }

    event.preventDefault();

    if (previous && previous === sectorMap?.screen) {
      ui.back();
      return;
    }

    if (!network.connected || openingSectorMap) return;

    const opening = sectorMapModule ? undefined : Symbol();

    try {
      if (opening) {
        openingSectorMap = opening;
        await preloadSectorMap();

        if (openingSectorMap !== opening) return;
      }

      if (!gameStarted || !network.connected || ui.current !== previous) return;

      prepareSectorMap(true)?.open();
    } catch {
      if (gameStarted && (!opening || openingSectorMap === opening)) {
        showNotification({ heading: 'Sector Map unavailable', type: 'alert' });
      }
    } finally {
      if (openingSectorMap === opening) openingSectorMap = undefined;
    }
  },
  { capture: true },
);

for (const [binding, direction] of [
  [defaultKeybindings.mapZoomIn, 1],
  [defaultKeybindings.mapZoomOut, -1],
] as const) {
  bindAction(binding, (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    hud.zoomMap(direction);
  });
}

bindAction(defaultKeybindings.telemetry, (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  telemetry.toggle();
});

// @ifdef DEBUG
bindDebug(game);
// @endif

game.camera = camera;

let previousFrameAt = 0;
let previousTransit = 0;
const gateOpening = new Map<number, number>();

const gameLoop = GameLoop({
  render: ({ dt, now }) => {
    const renderStartedAt = performance.now();
    const frameTime = previousFrameAt ? now - previousFrameAt : 0;

    previousFrameAt = now;
    const predicted = network.predictFrame({ now });
    const ownShots = network.predictedShots.filter(
      ({ projectile }) => projectile.playerNumber === network.playerNumber,
    );

    const remotePoses = network.presentedPoses({ now, predicted });

    const observedShip = game.viewShip;
    const viewShip = observedShip || player.ship;
    const predictedViewShip = predicted.entities.get(viewShip.id);
    const renderedShip =
      predictedViewShip instanceof Ship ? predictedViewShip : viewShip;
    const playerPose = remotePoses.get(viewShip.id) || renderedShip;
    const ownShip = predicted.entities.get(network.shipId);
    const transit =
      ownShip instanceof Ship ? Math.sign(ownShip.transitTime) : 0;

    if (transit && transit !== previousTransit) {
      playSound(transit < 0 ? 'wormhole-in' : 'wormhole-out');
    }

    previousTransit = transit;

    for (const [id, entity] of predicted.entities) {
      if (entity.kind !== 'jumpGate') continue;
      const gate = entity as JumpGate;
      const previous = gateOpening.get(id);

      if (previous !== undefined && gate.openingTarget > previous) {
        playSound('jump-gate-open', { id });
      }

      gateOpening.set(id, gate.openingTarget);
    }

    for (const id of gateOpening.keys()) {
      if (!predicted.entities.has(id)) gateOpening.delete(id);
    }

    const transitPortal = renderedShip.transitTime
      ? predicted.entities.get(renderedShip.transitGate)
      : undefined;

    if (!network.shipDestroyed || observedShip) {
      let pullDuration: number | undefined;

      if (transitPortal) {
        pullDuration =
          renderedShip.transitTime > 0 ? 0 : portalSpec.pullDuration / 1000;
      }

      followTarget(
        game,
        {
          position: transitPortal?.position || playerPose.position,
          dockedTo: transitPortal?.id || viewShip.dockedTo,
        },
        dt,
        pullDuration,
      );
    }

    // The sky slides past at its own pace, so it moves itself.
    renderSky();

    const { ctx, scale } = game;
    const zoom = network.shipDestroyed ? 1 : holeZoom(renderedShip.transitTime);
    const focus = playerPose.position;

    beginSurfaces();
    beginBeams();
    beginSpectra();

    ctx.save();
    ctx.scale(scale, scale);
    ctx.translate(focus.x - camera.x, focus.y - camera.y);
    ctx.scale(zoom, zoom);
    ctx.translate(-focus.x, -focus.y);

    // Keep the guide centered on the rendered ship. Beyond visual range the
    // transport's snapshot position still guides both Mini Map views.
    const convoy = observedShip ? undefined : network.convoy;
    const convoyPosition =
      convoy && (remotePoses.get(convoy.id) || convoy).position;
    const escortRadius = missionState.active[0]?.escortRadius;

    if (convoyPosition && escortRadius && game.uiVisible) {
      ctx.save();
      ctx.translate(convoyPosition.x, convoyPosition.y);

      drawRangeGuide({
        ctx,
        radius: escortRadius,
        color: colors.orange[2],
        alpha: 0.32,
      });

      ctx.restore();
    }

    const outsideHangars = activeSprites.filter((object) => {
      if (!(object instanceof Ship)) return true;

      const prediction = predicted.entities.get(object.id);
      const ship = prediction instanceof Ship ? prediction : object;

      return !ship.insideHangar(remotePoses.get(ship.id)?.position);
    });

    const visibleSprites = outsideHangars.filter((object) => {
      // Moving craft can project beams beyond their hull. An unfitted station
      // only extends as far as its orbital guide and docking glow.
      if (
        object instanceof Craft &&
        (!(object instanceof Station) ||
          object.segments.some((segment) =>
            segment.mounts?.some((mount) => mount.module),
          ))
      ) {
        return true;
      }

      const { position } = remotePoses.get(object.id) || object;
      let radius: number;

      if (object instanceof Station) {
        radius = Math.max(
          object.radius + (glowBlur * 2) / scale,
          object.localMovementRadius || 0,
        );
      } else if (object instanceof Projectile) {
        radius = object.renderRadius + 3;
      } else if (object instanceof Item) {
        radius = object.radius * 2 + 3;
      } else {
        radius = object.radius + 3;
      }

      return (
        position.x + radius >= camera.x &&
        position.x - radius <= camera.x + game.width &&
        position.y + radius >= camera.y &&
        position.y - radius <= camera.y + game.height
      );
    });

    for (const { projectile, weapon, deadline } of ownShots) {
      weapon.presentShot({ craft: player.ship, deadline });

      if (
        !projectile.dead &&
        !network.world.entities.has(projectile.id) &&
        predicted.entities.get(projectile.id) === projectile
      ) {
        visibleSprites.push(projectile);
      }
    }

    const renderedCrafts = visibleSprites
      .filter(
        (object): object is Craft | Portal =>
          (object instanceof Craft || object instanceof Portal) && !object.dead,
      )
      .map((craft) => {
        const prediction = predicted.entities.get(craft.id);

        return (prediction instanceof Craft || prediction instanceof Portal) &&
          prediction.constructor === craft.constructor
          ? prediction
          : craft;
      });

    const lightObjects = outsideHangars.map((object) => {
      const prediction = predicted.entities.get(object.id);

      return prediction && prediction.constructor === object.constructor
        ? prediction
        : object;
    });

    updateAutogunShells({
      dt: dt * 1000,
      objects: lightObjects,
      poses: remotePoses,
    });

    const shellView = {
      position: camera,
      width: game.width,
      height: game.height,
    };

    // Craft layers are global: a station floor can sit under every ship while
    // its hull and roof sit over them. Thruster glows sit above flares, below hulls.
    for (const zIndex of Object.values(renderingLayers)) {
      visibleSprites
        .filter((object) => object.scenery && object.zIndex === zIndex)
        .forEach((object) => {
          object.render({ pose: remotePoses.get(object.id) });
          // A detached segment keeps its contents in view until it breaks apart.
          object.segments ||
            object.renderContents?.forEach((item: SimulationObject) =>
              item.render(),
            );
        });

      if (zIndex === renderingLayers.scenery) {
        // Cargo still inside asteroids with contents shows only through the slice
        // the SearchLight is crossing, as if the lamp lets a pilot peer inside
        // @ifdef DEBUG
        if (lights) {
          // @endif
          revealBuriedItems({
            sprites: visibleSprites,
            scenery: lightObjects,
            predicted: predicted.entities,
            poses: remotePoses,
          });
          // @ifdef DEBUG
        }
        // @endif

        visibleSprites.forEach(
          (item) =>
            item.item &&
            !item.buried &&
            !item.dead &&
            item.render({ pose: remotePoses.get(item.id) }),
        );
      }

      renderedCrafts.forEach((craft) => {
        craft.render({
          scenery: lightObjects,
          poses: remotePoses,
          zIndex,
          pose: remotePoses.get(craft.id),
        });
      });

      renderAutogunShells({ ctx, zIndex, view: shellView });

      if (zIndex === renderingLayers.stationFloor) endSpectra(ctx);
    }

    endSurfaces();
    endBeams();

    visibleSprites.forEach(
      (object) =>
        object instanceof Projectile &&
        !object.dead &&
        object.render({ pose: remotePoses.get(object.id) }),
    );

    renderEffects({ ctx, poses: remotePoses });
    // Sparks off the HornDrill sit over the asteroids and ships they come off
    renderSparks(ctx);

    ctx.restore();

    // @ifdef DEBUG
    game.ctx = hudContext();

    renderDebug({
      game,
      sprites: outsideHangars,
      ship: renderedShip,
      poses: remotePoses,
    });

    renderDebugDemos(game);
    game.ctx = ctx;
    // @endif

    syncDockedUi({
      ship: player.ship,
      confirmedDock: network.confirmedDock(player.ship.id),
      available: Boolean(
        !observedShip &&
        game.uiVisible &&
        network.connected &&
        !network.shipDestroyed,
      ),
    });

    if (!ui.current) {
      // Project world-anchored HUD elements through the same zoom while keeping
      // controls and text at their normal UI size. Restore the sky's camera below.
      const baseCamera = Vec.clone(camera);

      const view =
        zoom === 1
          ? game
          : {
              ...game,
              scale: scale * zoom,
              width: game.width / zoom,
              height: game.height / zoom,
            };

      Vec.setXY(
        camera,
        focus.x + (baseCamera.x - focus.x) / zoom,
        focus.y + (baseCamera.y - focus.y) / zoom,
      );

      Vec.set(pointerView.position, camera);
      pointerView.width = view.width;
      pointerView.height = view.height;

      targeting.update({
        game: view,
        objects: outsideHangars,
        mapMarkers: network.mapMarkers,
        poses: remotePoses,
        ship: renderedShip,
        pointer: worldPointer(),
        pointerMoved,
      });

      pointerMoved = false;

      updateTargetInput();

      game.ctx = view.ctx = hudContext();

      if (!network.shipDestroyed) {
        targeting.render(
          view,
          game.uiVisible && !observedShip
            ? missionState.active[0]?.targets
            : undefined,
        );
      }

      hud.update({
        ship: renderedShip,
        isPlayerShip: renderedShip.id === player.ship.id,
        credits: player.credits,
        displayName: network.displayName,
        sectorName: network.sectorName,
        worldSeed: network.worldSeed,
        mapReady: network.mapReady,
        traversedWormholeIds: network.traversedWormholeIds,
        target: targeting.target,
        objects: game.sprites,
        stationMarkers: network.stationMarkers,
        nextPortal: sectorMap?.nextPortal(network.mapMarkers),
        asteroidPositions: network.asteroidPositions,
        convoyPosition,
        mapMarkers: network.mapMarkers,
        poses: remotePoses,
        shown:
          gameStarted &&
          !ui.current &&
          network.connected &&
          !network.shipDestroyed &&
          game.uiVisible,
      });

      renderUI(view, {
        shipDestroyed: network.shipDestroyed && !observedShip,
        shipStranded: network.shipStranded,
      });

      game.ctx = ctx;
      Vec.set(camera, baseCamera);
    }

    telemetry.update({
      now,
      readPresentation: () => {
        const transform = new DOMMatrix()
          .scale(scale, scale)
          .translate(focus.x - camera.x, focus.y - camera.y)
          .scale(zoom, zoom)
          .translate(-focus.x, -focus.y);
        const target = targeting.targetObject;

        return {
          frameTime,
          renderTime: performance.now() - renderStartedAt,
          canvas: game.canvas,
          transform,
          playerPose,
          targetPose: target && (remotePoses.get(target.id) || target),
        };
      },
    });
  },
  update: ({ dt, now }) => {
    updateEffects(dt * 1000);

    if (
      !gameStarted ||
      ui.current ||
      !network.connected ||
      network.shipDestroyed
    ) {
      hud.setShown(false);
    }

    chat.update(
      targeting.targetObject,
      gameStarted && !ui.current && network.connected,
    );

    const updated = network.updateFrame({ input: playerInput, dt, now });

    prepareSectorMap();

    if (updated) {
      refreshReplication();
      syncPlayerShip();
      ui.current?.update();

      const events = network.takeEvents();

      if (
        events.some(
          (event) =>
            event.type === 'docked' &&
            event.playerNumber === network.playerNumber,
        )
      ) {
        moduleControls.forEach(({ writeInput }) =>
          writeInput({ input: playerInput, active: false }),
        );
      }

      presentEvents({
        events,
        onItemCollected: presentItemPickup,
        onMessage: readSlate,
        playerNumber: network.playerNumber,
        shipId: network.shipId,
      });
    }

    syncSimulationObjects(dt);

    presentWorldSounds({
      sounds: network.takeSounds(),
      playerNumber: network.playerNumber,
      view: { position: camera, width: game.width, height: game.height },
    });

    // Things that happen at 15 Hz, or as soon as sprites
    // come or go, so shipwreck fragments are not left out: refresh the active tier.
    activeTime += dt;

    if (activeTime >= 1 / 15 || spriteCount !== game.sprites.length) {
      activeTime %= 1 / 15;
      spriteCount = game.sprites.length;
      const center = (game.viewShip || player.ship).position;

      activeSprites = game.sprites.filter(
        (sprite) =>
          !sprite.dead && Vec.distance(sprite.position, center) <= activeRadius,
      );
    }

    // Presentation follows the display rate, not the network tick rate.
    updateSparks(dt * 1000);
    player.ship.updateVisual(dt);
    updateHornDrillSounds({ crafts: game.crafts, volume: craftSoundVolume });
    updateThrusterSounds({ crafts: game.crafts, volume: craftSoundVolume });
    updateAutogunSounds({ crafts: game.crafts, dt, volume: craftSoundVolume });

    activeSprites.forEach(
      (sprite) => !sprite.dead && !sprite.networked && sprite.update(dt),
    );
  },
});

// Prepare assets alongside the connection, without creating a screen or audio.
const assetsReady = Promise.all([
  document.fonts.load('16px Gemetric').catch(() => {}),
  preloadDockedUi(),
  preloadSectorMap().catch(() => {}),
  preloadSound().catch(() => {}),
]);

const start = async () => {
  // Initialize audio alongside world entry instead of blocking the first
  // flight control. A real key gesture still resumes a suspended context.
  preloadSound()
    .then((sound) => sound.unlockAudio())
    .catch(() => {});

  await Promise.all([assetsReady, network.enterWorld()]);

  if (gameStarted) return;
  refreshReplication();
  syncPlayerShip();
  player.started = true;

  if (network.shipDestroyed) {
    centerCamera(game, { position: network.spawnPosition });
  }

  game.uiVisible = true;

  gameStarted = true;
  prepareSectorMap();
  gameLoop.start();
};

const leaveWorld = () => {
  network.leaveWorld();
  gameStarted = player.started = game.uiVisible = false;
  gameLoop.stop();

  openingSectorMap = undefined;
  sectorMap?.dispose();
  sectorMap = undefined;
  hud.setShown(false);
  chat.update(undefined, false);

  syncDockedUi({
    ship: player.ship,
    available: false,
    confirmedDock: undefined,
  });

  targeting.clear();
  playerInput.targetId = undefined;
  recentPickups.clear();
  clearNotifications();
  effects.length = sparks.length = 0;
  clearAutogunShells();
  updateHornDrillSounds({ crafts: [] });
  updateThrusterSounds({ crafts: [] });
  updateAutogunSounds({ crafts: [], dt: 0 });

  previousFrameAt = previousTransit = 0;
  gateOpening.clear();
  // Retire the world canvases that are composited outside the foreground frame.
  beginSurfaces();
  endSurfaces();
  clearBeams();
  clearFrame();
  presentFrame();
};

const identityPreview = (): Identity => {
  const { ship, credits } = player;

  return [
    network.displayName,
    credits,
    [
      ship.definitionId || 'mustang',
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
    ],
  ];
};

export default {
  start,
  leaveWorld,
  async prepareProfile() {
    await network.authenticated;
    return network.displayName;
  },
  createProfile: (displayName: string) => network.createProfile(displayName),
  identityPreview,
  get running() {
    return gameStarted;
  },
};
