export const ConfirmationDialog = ({
  clear = false,
}: { clear?: boolean } = {}) => {
  const action = clear ? 'Clear Save' : 'Switch pilot';
  const id = clear ? 'clear-save' : 'import-save';

  return (
    <dialog id={id} class="ui-card">
      <div class="grid gap-4">
        <h3 class="uppercase text-lg mb-4">
          {clear ? action : 'Switch pilot?'}
        </h3>
        {!clear && <p data-preview />}
        <p>
          {clear
            ? 'Are you sure you want to clear your save? Once cleared, it can only be retrieved by importing its private ID.'
            : 'Your current pilot will remain on the server. Save their private ID before switching. The game will reload with the imported identity.'}
        </p>
        <div class="gap-4 mt-4 flex flex-wrap" data-action-group>
          <button
            commandfor={id}
            command="close"
            class="uppercase ui-button"
            value="cancel"
            autofocus={clear}
          >
            Cancel
          </button>
          <button
            commandfor={id}
            command="close"
            class="uppercase ui-button"
            value="confirm"
          >
            {action}
          </button>
        </div>
      </div>
    </dialog>
  );
};
