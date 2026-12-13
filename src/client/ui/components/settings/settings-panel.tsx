import {
  graphics,
  resolutions,
  rendererPreference,
  nativeHud,
  hideUi,
  backdropBlur,
} from '../../dom/graphics';
import { BindingRows } from './binding-row';

export const SettingsPanel = () => (
  <div
    id="settings"
    class="pt-7 px-10 pb-4 ui-surface ui-backdrop h-full ui-settings gap-6 grid"
  >
    <header class="flex items-center justify-between gap-6 flex-wrap">
      <h2 class="uppercase text-xl" id="settings-heading">
        Settings
      </h2>
      <button commandfor="ui" command="--back" class="uppercase ui-button">
        Back
      </button>
    </header>
    <nav class="ui-tabs gap-6 uppercase flex">
      <button
        commandfor="controls-panel"
        command="--tab"
        class="ui-tab"
        aria-current="page"
      >
        Controls
      </button>
      <button commandfor="graphics-panel" command="--tab" class="ui-tab">
        Graphics
      </button>
    </nav>
    <div class="ui-scroll grid gap-4 content-start" id="controls-panel">
      <p>
        Select a binding and press a key. Escape cancels. Tab, Enter and Escape
        remain available for menus.
      </p>
      <h3 class="uppercase text-sm text-muted mt-6">Ship controls</h3>
      <div data-bindings>{BindingRows()}</div>
      <hr class="mt-4" />
      <h3 class="uppercase text-sm text-muted mt-12">Modules</h3>
      <div data-module-bindings>{BindingRows(true)}</div>
      <button
        commandfor="settings"
        command="--reset"
        class="uppercase ui-button justify-self-start"
      >
        Reset to defaults
      </button>
    </div>
    <div class="ui-scroll grid gap-6 content-start" id="graphics-panel" hidden>
      <h3 class="uppercase text-sm text-muted">Effects</h3>
      <div>
        {['Stars', 'Clouds', 'Sparkles']
          .map((label, index) => (
            <label class="uppercase flex items-center justify-between gap-6 py-2">
              {label}
              <input
                type="checkbox"
                name="graphic"
                value={index}
                checked={graphics[index]}
              />
            </label>
          ))
          .join('')}
        <label class="uppercase flex items-center justify-between gap-6 py-2">
          Backdrop blur
          <input type="checkbox" name="backdrop-blur" checked={backdropBlur} />
        </label>
        <p>
          Turn off backdrop blur to reduce rendering work. Changes apply
          immediately.
        </p>
      </div>
      <hr class="mt-4" />
      <h3 class="uppercase text-sm text-muted mt-6">Display</h3>
      <div>
        <label class="uppercase flex items-center justify-between gap-6 py-2">
          Hide UI
          <input type="checkbox" name="hide-ui" checked={hideUi} />
        </label>
        <p>
          Makes in-game HUD panels transparent while keeping their content and
          controls available in the DOM. Menus and docked UI stay visible. Off
          by default. Changes apply immediately.
        </p>
      </div>
      <div>
        <label class="uppercase flex items-center justify-between gap-6 py-2">
          World renderer
          <select class="ui-input shrink-0" name="renderer">
            <option value="canvas">Canvas (default)</option>
            <option value="webgl" selected={rendererPreference === 'webgl'}>
              WebGL2
            </option>
          </select>
        </label>
        <p>
          Canvas renderer looks slightly better, however WebGL2 may improve
          performance. Reload to apply.
        </p>
      </div>
      <div>
        <label class="uppercase flex items-center justify-between gap-6 py-2">
          World rendering resolution
          <select class="ui-input shrink-0" name="resolution">
            {resolutions
              .map((scale) => (
                <option value={scale} selected={scale === graphics[3]}>
                  {scale * 100}%
                </option>
              ))
              .join('')}
          </select>
        </label>
        <p>
          Changes apply immediately. Lower resolution reduces rendering work.
        </p>
      </div>
      <div>
        <label class="uppercase flex items-center justify-between gap-6 py-2">
          HUD resolution
          <select class="ui-input shrink-0" name="hud-resolution">
            <option value="native">Native display (default)</option>
            <option value="world" selected={!nativeHud}>
              Match world
            </option>
          </select>
        </label>
        <p>
          Native keeps text sharp with display scaling. Match world can reduce
          memory and rendering work. Changes apply immediately.
        </p>
      </div>
    </div>
    <p class="ui-status" role="status" />
    <dialog id="change-binding" class="ui-card">
      <div class="grid gap-4">
        <h3 class="uppercase text-lg mb-4">Change key</h3>
        <p id="binding-prompt" />
        <p class="ui-status" role="status" />
        <div class="gap-4 mt-4 flex flex-wrap" data-action-group>
          <button
            commandfor="change-binding"
            command="close"
            class="uppercase ui-button"
          >
            Cancel
          </button>
        </div>
      </div>
    </dialog>
  </div>
);
