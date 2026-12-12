export const PaintSwatch = ({
  index,
  color,
}: {
  index: number;
  color: string;
}) => (
  <button class="ui-button" style={`--paint:${color}`} data-paint={index}>
    <span />
  </button>
);
