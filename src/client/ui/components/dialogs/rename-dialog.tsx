export const RenameDialog = () => (
  <dialog class="ui-card" data-ship-rename-dialog>
    <form class="grid gap-4">
      <h2 class="uppercase text-lg mb-4">Rename ship</h2>
      <label class="uppercase" for="ship-name">
        Ship name
      </label>
      <input
        class="ui-input"
        id="ship-name"
        required
        pattern="(?! +$)[A-Za-z0-9 \-]{1,16}"
        autocomplete="off"
        spellcheck="false"
      />
      <p>Use 1 to 16 letters (A-Z, a-z), digits (0-9), spaces or hyphens.</p>
      <div class="gap-4 mt-4 flex flex-wrap" data-action-group>
        <button class="ui-button uppercase" type="button" data-dialog-cancel>
          Cancel
        </button>
        <button
          class="ui-button uppercase"
          type="button"
          data-confirm-ship-name
        >
          Save name
        </button>
      </div>
    </form>
  </dialog>
);
