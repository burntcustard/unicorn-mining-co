import { bindingModes, bindingModeLabel } from '../../../input/keybindings';

type BindingRowProps = { label: string; hasModes: boolean };

export const BindingRow = ({ label, hasModes }: BindingRowProps) => (
  <div
    class="flex items-center justify-between gap-6 py-2 uppercase"
    data-action-group
  >
    <span>{label}</span>
    <div class="flex items-center gap-4">
      {hasModes && (
        <div class="ui-binding-modes flex">
          {bindingModes
            .map((mode) => (
              <button
                class="ui-button"
                title={
                  mode === 'hold'
                    ? 'Active while held; shared keys wait 0.5 seconds'
                    : 'Press to toggle on or off'
                }
              >
                {bindingModeLabel(mode)}
              </button>
            ))
            .join('')}
        </div>
      )}
      <button class="ui-button text-center" data-binding />
    </div>
  </div>
);
