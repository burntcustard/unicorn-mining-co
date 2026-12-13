import { ConfirmationDialog } from './confirmation-dialog';

export const SavesPanel = (hasSave: boolean) => (
  <div id="saves" class="ui-screen ui-surface ui-backdrop h-full grid">
    <div class="ui-panel ui-card grid gap-6">
      <header class="flex items-center justify-between gap-6 flex-wrap">
        <h2 class="uppercase text-xl" id="saves-heading">
          Saves
        </h2>
        <button commandfor="ui" command="--back" class="uppercase ui-button">
          Back
        </button>
      </header>
      <div class="grid gap-4">
        <h3 class="uppercase text-lg">Your private ID</h3>
        <p>
          This ID grants access to your pilot and ship. Keep a copy somewhere
          private.
        </p>
        <label class="uppercase grid gap-2">
          Private ID
          <input
            class="ui-input"
            data-private-id
            type="password"
            readonly
            autocomplete="off"
          />
        </label>
        <div class="gap-2 flex flex-wrap items-center" data-action-group>
          <button
            commandfor="saves"
            command="--copy"
            disabled={!hasSave}
            class="uppercase ui-button"
          >
            Copy
          </button>
          <button
            commandfor="clear-save"
            command="show-modal"
            disabled={!hasSave}
            class="uppercase ui-button"
          >
            Clear save
          </button>
          <button
            commandfor="saves"
            command="--reveal"
            disabled={!hasSave}
            class="uppercase ui-button ui-button-toggle"
            aria-pressed="false"
          >
            <span>Reveal</span>
            <span>Hide</span>
          </button>
          <p
            class="ui-status ml-auto text-right"
            role="status"
            data-save-status
          >
            {!hasSave &&
              'Connecting to create a pilot, or import an existing private ID.'}
          </p>
        </div>
        <p>
          Clear Save removes your access to a pilot and all game progress. Keep
          your private ID to return to it.
        </p>
      </div>
      <form class="grid gap-4" data-import autocomplete="off">
        <h3 class="uppercase text-lg">Import a pilot</h3>
        <label class="uppercase grid gap-2">
          Private ID
          <input
            class="ui-input"
            data-import-id
            type="password"
            required
            autocomplete="off"
            spellcheck="false"
          />
        </label>
        <div class="gap-4 flex flex-wrap items-center" data-action-group>
          <button class="uppercase ui-button" type="submit">
            Verify ID
          </button>
          <p
            class="ui-status ml-auto text-right"
            role="status"
            data-import-status
          />
        </div>
      </form>
      <ConfirmationDialog clear />
      <ConfirmationDialog />
    </div>
  </div>
);
