import { createMapIndicators, mapLabelSize } from './indicators';
import { colors } from '../../specs/colors';
import { senderColor } from './sender-color';
import { type Ship } from '../objects/ship';
import { type GameObject } from '../objects/game-object';
import { type Pose } from '../types';
import { type MapMarker } from '../protocol/network';
import { replication } from '../../specs/replication';
import { withAlpha } from '../utilities/color';
import * as Vec from '../utilities/vector';

export const mapRange = replication.entityUnload * 8;
export const isShipMarker = (marker: MapMarker) => marker.kind === 'ship';

/**
 * Render a sector viewport from field descriptions and lightweight contacts.
 */
export const renderSectorMap = ({
  ctx,
  ship,
  poses,
  mapCenter,
  mapMarkers,
  target,
  pointer,
  nextPortal,
  waypoint: missionWaypoint,
  route,
  traversedWormholeIds,
  displayName,
  displayScale,
  range = mapRange,
}: {
  ctx: CanvasRenderingContext2D;
  ship: Ship;
  poses: Map<number, Pose>;
  mapCenter: Vec.Value;
  mapMarkers: MapMarker[];
  target?: GameObject | MapMarker;
  pointer?: Vec.Value;
  nextPortal?: MapMarker;
  waypoint?: Vec.Value;
  route?: Vec.Value[];
  traversedWormholeIds?: ReadonlySet<number>;
  displayName: string;
  displayScale: number;
  range?: number;
}) => {
  const pose = poses.get(ship.id) || ship;
  const scale = 296 / range;

  const markers = createMapIndicators({
    ctx,
    ship,
    pose,
    radius: 298,
    displayScale,
    traversedWormholeIds,
  });

  const { iconRadius, outline } = markers;
  const offset = (position: Vec.Value) =>
    Vec.scale(Vec.subtract(position, mapCenter), scale);

  ctx.clearRect(0, 0, 600, 600);
  ctx.save();
  ctx.beginPath();
  ctx.arc(300, 300, 298, 0, Math.PI * 2);
  ctx.clip();
  ctx.translate(300, 300);
  ctx.lineWidth = 2 * displayScale;
  ctx.strokeStyle = withAlpha({ color: '#eef', alpha: 0.12 });
  ctx.beginPath();
  const spacing = 10000;

  for (let axis = 0; axis < 2; axis++) {
    const center = axis ? mapCenter.y : mapCenter.x;

    for (
      let value = Math.ceil((center - range) / spacing) * spacing;
      value <= center + range;
      value += spacing
    ) {
      const line = (value - center) * scale;

      ctx.moveTo(axis ? -300 : line, axis ? line : -300);
      ctx.lineTo(axis ? 300 : line, axis ? line : 300);
    }
  }

  ctx.stroke();
  ctx.lineJoin = 'round';

  const label = (name: string, y: number, color: string) => {
    ctx.font = `bold ${mapLabelSize * displayScale}px system-ui, sans-serif`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    ctx.lineWidth = 3 * displayScale;
    ctx.strokeStyle = outline;
    ctx.strokeText(name, 0, y);
    ctx.fillStyle = color;
    ctx.fillText(name, 0, y);
  };

  // Field circles use their real footprint; individual asteroid data is unused.
  mapMarkers.forEach((marker) => {
    if (marker.kind !== 'field') return;
    const position = offset(marker.position);
    const radius = marker.radius * scale;

    if (Vec.lengthSquared(position) > (298 + radius + 2 * displayScale) ** 2) {
      return;
    }

    ctx.beginPath();
    ctx.arc(position.x, position.y, radius, 0, Math.PI * 2);
    ctx.fillStyle = withAlpha({ color: '#fff', alpha: 0.05 });
    ctx.fill();
    ctx.strokeStyle = withAlpha({ color: '#fff', alpha: 0.65 });
    ctx.lineWidth = 1.5 * displayScale;
    ctx.stroke();
  });

  if (route) markers.route(route, offset);

  let pointed: MapMarker | undefined;
  let nearest = (iconRadius + 5 * displayScale) ** 2;

  mapMarkers.forEach((marker) => {
    if (
      marker.kind === 'field' ||
      (isShipMarker(marker) && (marker.definitionId || marker.id === ship.id))
    ) {
      return;
    }

    const waypoint = marker.id === nextPortal?.id;
    const targeted = !waypoint && marker.id === target?.id;
    const contact = targeted ? target : marker;
    const pose = isShipMarker(marker) ? poses.get(marker.id) : undefined;
    const position = offset(pose?.position || contact.position);

    const atRim =
      (waypoint || targeted || marker.kind === 'station') &&
      Vec.lengthSquared(position) >
        (298 + (waypoint ? 0 : 10 * displayScale)) ** 2;
    const point = atRim
      ? markers.direction({ offset: position, target: contact, targeted })
      : position;

    if (pointer && point) {
      const distance = Vec.distanceSquared(pointer, point);

      if (distance <= nearest) {
        nearest = distance;
        pointed = marker;
      }
    }

    if (atRim) return;

    ctx.save();
    ctx.translate(position.x, position.y);

    if (waypoint || targeted) {
      markers.highlight(waypoint ? colors.orange[2] : colors.violet[2]);
    }

    if (isShipMarker(marker)) {
      markers.contact(marker.color);
      label(
        marker.name,
        iconRadius + 5 * displayScale,
        senderColor(marker.senderRole || ''),
      );
    } else {
      markers.landmark(marker);

      if (marker.kind === 'station') {
        mapMarkers
          .filter(
            (contact) =>
              contact.kind === 'ship' &&
              contact.definitionId === String(marker.id),
          )
          .forEach((contact, index) => {
            label(
              contact.name,
              iconRadius + (5 + index * 16) * displayScale,
              senderColor(contact.senderRole || '', contact.id === ship.id),
            );
          });
      }
    }

    ctx.restore();
  });

  if (!ship.dockedTo) {
    const position = offset(pose.position);
    const ownRole =
      mapMarkers.find(
        (marker) => marker.kind === 'ship' && marker.id === ship.id,
      )?.senderRole || '';

    ctx.save();
    ctx.translate(position.x, position.y);

    markers.pilot();
    label(
      displayName,
      iconRadius * 2 + 5 * displayScale,
      senderColor(ownRole, true),
    );
    ctx.restore();
  }

  if (missionWaypoint) markers.mission(offset(missionWaypoint));

  ctx.restore();
  return pointed;
};
