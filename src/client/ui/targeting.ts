import { targetKinds } from './target-kinds';
import { type GameObject } from '../objects/game-object';
import { type MapMarker } from '../protocol/network';
import { type Pose } from '../types';
import { type GameState } from '../game';
import * as Vec from '../utilities/vector';
import { camera } from '../camera';
import { colors } from '../../specs/colors';
import { cornerHexagonPath, pathOutline } from './path-outline';
import { renderText } from './text';
import { playSound } from '../audio/sound-loader';

type Bounds = { left: number; right: number; top: number; bottom: number };

type TargetView = {
  object: GameObject;
  position: Vec.Value;
  bounds: Bounds;
  distance: number;
};

/**
 * Bound target candidates around the rendered pose using object radius.
 */
export const targetBounds = (object: GameObject, pose: Pose): Bounds => ({
  left: pose.position.x - object.radius,
  right: pose.position.x + object.radius,
  top: pose.position.y - object.radius,
  bottom: pose.position.y + object.radius,
});

export class Targeting {
  private mapTarget?: MapMarker;
  private lastPosition?: Vec.Value;
  private candidates: TargetView[] = [];
  private targetId?: number;
  private targetView?: TargetView;
  private hovered?: TargetView;

  clear() {
    this.selectTarget();
    this.clearHover();
  }

  clearHover() {
    this.hovered = undefined;
  }

  targetAt(pointer?: Vec.Value) {
    this.selectTarget(this.pick(pointer));
  }

  targetMarker(marker?: MapMarker) {
    this.selectTarget(
      this.candidates.find(({ object }) => object.id === marker?.id),
      marker,
    );
  }

  cycleTarget(reverse = false) {
    const ordered = this.candidates.toSorted(
      (a, b) => a.distance - b.distance || a.object.id - b.object.id,
    );
    const index = ordered.findIndex(
      ({ object }) => object.id === this.targetId,
    );

    if (index < 0) {
      this.selectTarget(ordered.at(reverse ? -1 : 0));
      return;
    }

    const direction = reverse ? -1 : 1;

    this.selectTarget(
      ordered[(index + direction + ordered.length) % ordered.length],
    );
  }

  private selectTarget(view?: TargetView, marker?: MapMarker) {
    const id = view?.object.id ?? marker?.id;

    if (id !== undefined && id !== this.targetId) {
      playSound('acquire-target', { id });
    }

    if (id === undefined && this.targetId !== undefined) {
      playSound('lose-target', { id: this.targetId });
    }

    this.targetView = view;
    this.targetId = id;
    this.mapTarget = marker;
    this.lastPosition = undefined;
  }

  update({
    game,
    objects,
    mapMarkers,
    poses,
    ship,
    pointer,
    pointerMoved = false,
  }: {
    game: GameState;
    objects: GameObject[];
    mapMarkers?: MapMarker[];
    poses: Map<number, Pose>;
    ship: GameObject;
    pointer?: Vec.Value;
    pointerMoved?: boolean;
  }) {
    const shipPosition = poses.get(ship.id)?.position || ship.position;
    const previousCandidates = this.candidates;

    const contacts = objects
      .filter(
        (object) =>
          object !== ship &&
          object.id !== ship.id &&
          !object.dead &&
          !object.dockedTo &&
          !object.buried &&
          targetKinds.has(object.kind),
      )
      .map((object) => {
        const pose = poses.get(object.id) || object;

        return {
          object,
          position: Vec.clone(pose.position),
          bounds: targetBounds(object, pose),
          distance: Vec.distanceSquared(pose.position, shipPosition),
        };
      });

    this.candidates = contacts.filter(
      ({ bounds }) =>
        bounds.right >= camera.x &&
        bounds.left <= camera.x + game.width &&
        bounds.bottom >= camera.y &&
        bounds.top <= camera.y + game.height,
    );

    // Map targets can be outside the camera. Use the full object for aim and
    // gate access once it is nearby, without adding it to keyboard cycling.
    if (this.mapTarget) {
      const marker = mapMarkers?.find(
        (marker) =>
          marker.id === this.targetId &&
          marker.kind === this.mapTarget.kind &&
          !(marker.kind === 'ship' && marker.definitionId),
      );

      if (marker !== this.mapTarget) this.lastPosition = undefined;
      this.mapTarget = marker;

      if (!marker || this.targetObject?.dockedTo) this.selectTarget();
    }

    this.targetView = (this.mapTarget ? contacts : this.candidates).find(
      ({ object }) => object.id === this.targetId,
    );

    if (this.mapTarget && this.targetView) {
      this.lastPosition = this.targetView.position;
    } else if (
      !this.targetView &&
      !this.mapTarget &&
      this.targetId !== undefined
    ) {
      this.selectTarget();
    }

    const pointed = this.pick(pointer, pointerMoved ? undefined : this.hovered);

    if (
      !pointed ||
      pointerMoved ||
      pointed.object.id === this.hovered?.object.id
    ) {
      this.hovered = pointed;
      return;
    }

    const { object, position } = pointed;
    const previous = previousCandidates.find(
      (view) => view.object.id === object.id,
    );

    // Velocity covers repeated poses between ticks. Position also catches
    // movement imparted by another object, such as a rotating craft.
    this.hovered =
      object.velocity.x ||
      object.velocity.y ||
      (previous &&
        (previous.position.x !== position.x ||
          previous.position.y !== position.y))
        ? pointed
        : undefined;
  }

  private pick(pointer?: Vec.Value, retained?: TargetView) {
    if (!pointer) return;

    const pointed = this.candidates.filter(
      ({ bounds }) =>
        pointer.x >= bounds.left &&
        pointer.x <= bounds.right &&
        pointer.y >= bounds.top &&
        pointer.y <= bounds.bottom,
    );

    return (
      (retained &&
        pointed.find(({ object }) => object.id === retained.object.id)) ??
      pointed.toSorted(
        (a, b) =>
          (a.bounds.right - a.bounds.left) * (a.bounds.bottom - a.bounds.top) -
            (b.bounds.right - b.bounds.left) *
              (b.bounds.bottom - b.bounds.top) || a.distance - b.distance,
      )[0]
    );
  }

  get target() {
    if (this.targetObject) return this.targetObject;
    // On leaving snapshot range the map can be several seconds older.
    // Keep the last observed position until the next marker update arrives.
    return this.lastPosition
      ? { ...this.mapTarget, position: this.lastPosition }
      : this.mapTarget;
  }

  get targetObject() {
    return this.targetView?.object;
  }

  get hoveredObject() {
    return this.hovered?.object;
  }

  render(game: GameState, targets?: number[]) {
    if (targets) {
      for (const view of this.candidates) {
        if (
          view.object.kind === 'asteroid' &&
          targets.includes(view.object.id)
        ) {
          this.renderIndicator(game, view, true);
        }
      }
    }

    if (this.hovered && this.hovered.object.id !== this.targetId) {
      this.renderIndicator(game, this.hovered);
    }

    if (this.targetView) this.renderIndicator(game, this.targetView);
  }

  private renderIndicator(game: GameState, view: TargetView, mission = false) {
    const { object, position } = view;
    const targeted = !mission && view === this.targetView;
    const ratio = game.scale / game.uiScale;
    const center = Vec.create(
      (position.x - camera.x) * ratio,
      (position.y - camera.y) * ratio,
    );
    const radius = object.radius * ratio;
    // Leave the purple target corners visible inside the orange mission marker.
    const reach = ((radius + (mission ? 12 : 5)) * 2) / Math.sqrt(3);

    const path = cornerHexagonPath({
      center,
      reach,
      cornerLength: Math.sqrt(radius),
    });

    const { ctx } = game;
    const targetAlpha = targeted ? 0.9 : 0.5;

    ctx.save();
    ctx.globalAlpha *= mission ? 0.75 : targetAlpha;
    ctx.scale(game.uiScale, game.uiScale);
    ctx.strokeStyle = mission ? colors.orange[2] : colors.violet[2];
    ctx.lineWidth = 2;
    ctx.lineJoin = 'bevel';
    pathOutline({ ctx, path });
    ctx.stroke(path);
    ctx.restore();

    if (!targeted) return;

    (object.targetLabel || object.name).split('\n').forEach((text, index) => {
      renderText({
        game,
        text,
        x: center.x,
        y: center.y + radius + 10 + index * 12,
        align: 0,
        color: colors.violet[2],
      });
    });
  }
}
