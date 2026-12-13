import { formatHealth, hullNumber } from './format';
import { ModuleRow } from './module-row';
import type { Mount } from '../../../types';

type HullGroupProps = {
  index: number;
  current: number;
  maximum: number;
  mounts: Mount[];
  hullIndexOf: (index: number) => number;
};

export const HullGroup = ({
  index,
  current,
  maximum,
  mounts,
  hullIndexOf,
}: HullGroupProps) => (
  <div class="dock-group mb-2">
    <button
      commandfor="dock"
      command="--select"
      class="ui-button dock-row flex items-center gap-2"
      value={`hull:${index}`}
    >
      <canvas data-hull={index} />
      <span class="dock-row-text">Hull {hullNumber(index)}</span>
      <small class="dock-row-text ml-auto">
        {formatHealth(current, maximum)}
      </small>
    </button>
    {mounts
      .map((mount, at) =>
        hullIndexOf(at) === index ? <ModuleRow mount={mount} index={at} /> : '',
      )
      .join('')}
  </div>
);
