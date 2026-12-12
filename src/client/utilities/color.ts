/**
 * Apply numeric opacity to an opaque three- or six-digit hex color.
 */
export const withAlpha = ({
  color,
  alpha = 1,
}: {
  color: string;
  alpha?: number;
}) => {
  if (alpha === 1) return color;
  const hex =
    color.length === 4
      ? color.replace(/[\da-f]/gi, (digit) => digit + digit)
      : color;
  const opacity = Math.round(alpha * 255)
    .toString(16)
    .padStart(2, '0');

  return `${hex}${opacity}`;
};
