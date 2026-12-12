import { SimulationSection } from '../components/telemetry/simulation-section';
import { SimulationReadout } from '../components/telemetry/simulation-readout';
import {
  RenderedSection,
  type FrameMetrics,
} from '../components/telemetry/rendered-section';
import { ClosestObject } from '../components/telemetry/closest-object';
import { RenderedPose } from '../components/telemetry/rendered-pose';
import { type SimulationWorld } from '../../simulation/world';
import { type GameObject } from '../../objects/game-object';
import { type Pose } from '../../types';
import { simulationStep } from '../../../specs/simulation';
import * as Vec from '../../utilities/vector';
import { hideUi } from './graphics';

/**
 * Keep fixed-tick simulation values separate from rendered poses. Tick/time
 * identify world data; presentation describes the most recently drawn frame.
 */
export const createTelemetry = ({
  element,
  readSample,
}: {
  element: HTMLElement;
  readSample: () => {
    world: SimulationWorld;
    shipId?: number;
    targetId?: number;
    connected: boolean;
    snapshotReceivedAt: number;
  };
}) => {
  const panel = document.createElement('div');

  panel.className = 'hud-telemetry ui-card grid gap-2 p-3';
  panel.hidden = true;

  element.append(panel);
  let lastRefresh = -1;

  const update = ({
    now,
    readPresentation,
  }: {
    now: number;
    readPresentation?: () => {
      frameTime: number;
      renderTime: number;
      canvas: HTMLCanvasElement;
      transform: DOMMatrix;
      playerPose?: Pose;
      targetPose?: Pose;
    };
  }) => {
    if (panel.hidden || element.hidden) return;

    const refresh = Math.floor(now / (simulationStep * 1000));

    if (refresh === lastRefresh) return;
    lastRefresh = refresh;
    const { world, shipId, targetId, connected, snapshotReceivedAt } =
      readSample();
    const age = snapshotReceivedAt
      ? Math.max(0, now - snapshotReceivedAt)
      : undefined;

    const presentation = readPresentation?.();

    const entity = (id?: number) => {
      const object =
        connected && id !== undefined ? world.entities.get(id) : undefined;

      return object && !object.dead ? object : undefined;
    };

    const player = entity(shipId);
    const target = entity(targetId);
    const parents = new Map<number, GameObject>();
    let rows = '';
    let renderedRows = '';
    let frame: FrameMetrics | undefined;

    const record = (role: string, object?: GameObject) => {
      const showDistance = role === 'Target' && !hideUi;
      const parent =
        object &&
        role !== 'Parent' &&
        object.localMovementRate > 0 &&
        object.localMovementParent &&
        entity(object.localMovementParent.id);

      rows += SimulationReadout({
        role,
        object,
        showDistance,
        distance:
          showDistance && player && object
            ? Vec.distance(player.position, object.position)
            : undefined,
        parent,
      });

      if (parent && parent !== player && parent !== target) {
        parents.set(parent.id, parent);
      }
    };

    record('Player', player);

    if (targetId !== undefined) record('Target', target);

    if (player && !hideUi) {
      let closest: GameObject | undefined;
      let closestDistanceSquared = Infinity;

      for (const object of world.entities.values()) {
        if (object === player || object.dead) continue;
        const distanceSquared = Vec.distanceSquared(
          player.position,
          object.position,
        );

        if (distanceSquared < closestDistanceSquared) {
          closest = object;
          closestDistanceSquared = distanceSquared;
        }
      }

      if (closest) {
        rows += ClosestObject({
          id: closest.id,
          distance: Math.sqrt(closestDistanceSquared),
          radius: closest.radius,
        });
      }
    }

    parents.forEach((parent) => record('Parent', parent));

    if (presentation) {
      const { canvas, transform } = presentation;
      const bounds = canvas.getBoundingClientRect();
      const pixelsX = bounds.width / canvas.width;
      const pixelsY = bounds.height / canvas.height;
      const scaleX = transform.a * pixelsX;
      const scaleY = transform.d * pixelsY;
      const offsetX = bounds.left + transform.e * pixelsX;
      const offsetY = bounds.top + transform.f * pixelsY;

      frame = {
        frameTime: presentation.frameTime,
        renderTime: presentation.renderTime,
        scaleX,
        offsetX,
        offsetY,
      };

      for (const [role, object, pose] of [
        ['Player', player, presentation.playerPose],
        ['Target', target, presentation.targetPose],
      ] as const) {
        if (!object || !pose) continue;

        renderedRows += RenderedPose({
          role,
          id: object.id,
          pose,
          x: pose.position.x * scaleX + offsetX,
          y: pose.position.y * scaleY + offsetY,
        });
      }
    }

    panel.innerHTML =
      SimulationSection({ tick: world.tick, age, rows }) +
      RenderedSection({ frame, rows: renderedRows });
  };

  return {
    toggle() {
      panel.hidden = !panel.hidden;
      lastRefresh = -1;
    },
    update,
  };
};
