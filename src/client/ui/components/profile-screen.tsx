export const ProfileScreen = () => (
  <div class="ui-screen ui-surface ui-backdrop h-full grid">
    <form class="ui-panel ui-card ui-profile grid gap-4">
      <h2 class="uppercase text-xl mb-4" id="profile-heading">
        Create profile
      </h2>
      <label class="uppercase" for="profile-name">
        Player name
      </label>
      <input
        class="ui-input"
        id="profile-name"
        name="player-name"
        required
        pattern="[\s\S]{1,16}"
        title="Use at most 16 characters."
        autocomplete="nickname"
        spellcheck="false"
      />
      <p>Choose a name up to 16 characters.</p>
      <p>
        The name will appear under to your ship on the map and in-game when
        targetted by another player. It cannot be changed later.
      </p>
      <div class="gap-4 mt-4 flex flex-wrap items-center" data-action-group>
        <button class="ui-button uppercase" type="submit">
          Play
        </button>
        <button
          commandfor="ui"
          command="--back"
          class="ui-button uppercase"
          type="button"
        >
          Back
        </button>
        <p class="ui-status ml-auto text-right" role="status" />
      </div>
    </form>
  </div>
);
