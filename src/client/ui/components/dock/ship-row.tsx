import { escapeText } from '../element';

type ShipRowProps = {
  id: string;
  name: string;
  selected: string;
  label: string;
  special?: boolean;
};

export const ShipRow = ({
  id,
  name,
  selected,
  label,
  special,
}: ShipRowProps) => (
  <button
    commandfor="dock"
    command="--select"
    class="ui-button dock-row flex items-center gap-2"
    value={id}
    aria-pressed={selected === id}
  >
    <canvas data-ship-thumbnail />
    <span class="dock-row-text">{escapeText(name)}</span>
    {special ? (
      <span class="dock-row-text ml-auto">
        <span class="dock-offer">SPECIAL OFFER</span>!
      </span>
    ) : (
      <small class="dock-row-text ml-auto">{label}</small>
    )}
  </button>
);
