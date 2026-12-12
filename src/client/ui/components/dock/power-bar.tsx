import { PowerParts, type PowerPartsProps } from '../power-parts';

type PowerBarProps = PowerPartsProps & {
  label: string;
  total: number;
  output: number;
};

export const PowerBar = ({
  label,
  total,
  output,
  scale,
  entries,
}: PowerBarProps) => (
  <>
    <div class="dock-power-label flex items-center justify-between gap-3 mt-4 mb-2">
      <span class="uppercase text-muted">{label}</span>
      <span>{total.toFixed(1)} MW</span>
    </div>
    <div class="ui-power-track">
      <PowerParts entries={entries} scale={scale} />
      {output && (
        <span
          class="ui-power-marker"
          title={`Output: ${output.toFixed(1)} MW`}
          style={`left:${(output / scale) * 100}%`}
        />
      )}
    </div>
  </>
);
