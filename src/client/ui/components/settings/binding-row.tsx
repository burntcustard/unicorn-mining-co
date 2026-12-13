import {
  bindingEntries,
  bindingModes,
  bindingModeLabel,
  defaultKeybindings,
  hasBindingMode,
} from '../../../input/keybindings';

export const BindingRows = (modules = false) =>
  bindingEntries
    .map(([label, binding], index) => {
      const hasModes = hasBindingMode(binding);

      const moduleControl =
        hasModes || binding === defaultKeybindings.thrustBoost;

      if (modules !== moduleControl) return '';

      return (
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
                      commandfor="settings"
                      command={`--${mode}`}
                      value={index}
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
            <button
              commandfor="change-binding"
              command="show-modal"
              value={index}
              class="ui-button text-center"
            />
          </div>
        </div>
      );
    })
    .join('');
