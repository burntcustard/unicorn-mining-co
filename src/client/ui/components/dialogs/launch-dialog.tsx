export const LaunchDialog = () => (
  <dialog class="ui-card" data-launch-unavailable-dialog>
    <div class="grid gap-4">
      <p>Launch unavailable. Visit the hangar to purchase a new ship.</p>
      <div class="gap-4 mt-4 flex flex-wrap" data-action-group>
        <button class="ui-button uppercase" data-dialog-cancel>
          Cancel
        </button>
        <button class="ui-button uppercase" data-visit-hangar>
          Hangar
        </button>
      </div>
    </div>
  </dialog>
);
