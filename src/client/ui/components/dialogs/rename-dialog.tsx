export const RenameDialog = () => (
  <dialog id="rename-dialog" class="ui-card">
    <form method="dialog" class="grid gap-4">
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
        <button
          commandfor="rename-dialog"
          command="close"
          class="ui-button uppercase"
          type="button"
        >
          Cancel
        </button>
        <button class="ui-button uppercase" type="submit">
          Save name
        </button>
      </div>
    </form>
  </dialog>
);
