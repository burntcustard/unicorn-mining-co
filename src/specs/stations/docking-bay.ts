import { colors } from '../colors';
import { rotatePoints } from '../geometry';
import { renderingLayers } from '../rendering-layers';

export const stationDefaults = {
  localMovementRadius: 600,
  mass: 1e9,
  zIndex: renderingLayers.stationHull,
};

const bayDepth = 41;
const bayLip = 94;
const bayCorner = 6;
export const bayInset = bayDepth * 0.65;

// Offset the chamfered opening evenly around the glowing pad.
export const bayRecess = (bay: number) => {
  const gap = 3;
  const bevel = gap * (Math.SQRT2 - 1);

  return {
    back: bay - gap,
    front: bay + bayDepth + gap,
    edge: bayLip + gap,
    cut: bayLip - bayCorner + bevel,
    notch: bay + bayCorner - bevel,
  };
};

/**
 * The floor and ceiling share the glow across the seam. An arriving ship
 * passes over the outer half and disappears beneath the inner one.
 */
export const dockingBay = ({
  back,
  angle,
}: {
  back: number;
  angle: number;
}) => {
  const nose = back + bayDepth;
  const seam = back + bayDepth / 2;
  const cut = bayLip - bayCorner;
  const outline = [
    [back, -cut],
    [back + bayCorner, -bayLip],
    [nose - bayCorner, -bayLip],
    [nose, -cut],
    [nose, cut],
    [nose - bayCorner, bayLip],
    [back + bayCorner, bayLip],
    [back, cut],
  ];

  const shared = {
    disablePhysics: true,
    fillAlpha: 0.3,
    glow: rotatePoints(outline, angle),
    shades: colors.green,
    unclosed: true,
  };

  return [
    {
      ...shared,
      points: rotatePoints(
        [[seam, -bayLip], ...outline.slice(2, 6), [seam, bayLip]],
        angle,
      ),
      zIndex: renderingLayers.stationFloor,
    },
    {
      ...shared,
      points: rotatePoints(
        [
          [seam, bayLip],
          ...outline.slice(6),
          ...outline.slice(0, 2),
          [seam, -bayLip],
        ],
        angle,
      ),
      zIndex: renderingLayers.modulesAboveStationHull,
    },
  ];
};
