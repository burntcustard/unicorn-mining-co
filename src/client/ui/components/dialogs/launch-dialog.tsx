export const LaunchDialog = () => (
  <dialog id="launch-dialog" class="ui-card">
    <div class="grid gap-4">
      <p>Launch unavailable. Visit the hangar to purchase a new ship.</p>
      <div class="gap-4 mt-4 flex flex-wrap" data-action-group>
        <button
          commandfor="launch-dialog"
          command="close"
          class="ui-button uppercase"
        >
          Cancel
        </button>
        <button
          commandfor="dock"
          command="--tab"
          value="hangar"
          class="ui-button uppercase"
        >
          Hangar
        </button>
      </div>
    </div>
  </dialog>
);
