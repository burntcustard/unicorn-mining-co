// Milliseconds between firing and the case clearing the opening cover.
export const turretEjectionDelay = 35;

/**
 * Length of the cover projected onto the deck as it tips open, holds and closes.
 */
export const ejectionCoverScale = (elapsed: number) => {
  const open = Math.max(
    0,
    Math.min(1, elapsed / turretEjectionDelay, (145 - elapsed) / 70),
  );

  return Math.cos(open * Math.PI * 0.46);
};
