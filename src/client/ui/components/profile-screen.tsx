export const ProfileScreen = () => (
  <div class="ui-screen ui-surface ui-backdrop h-full grid">
    <form class="ui-panel ui-card ui-profile grid gap-4">
      <h2 class="uppercase text-xl mb-4">Create profile</h2>
      <label class="uppercase" for="profile-name">
        Player name
      </label>
      <input
        class="ui-input"
        id="profile-name"
        name="player-name"
        required
        pattern="[\s\S]{1,16}"
        autocomplete="nickname"
        spellcheck="false"
      />
      <p>Choose a name up to 16 characters.</p>
      <p>
        Your name appears below your ship on the map and when another player
        targets you. You can’t change it later.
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
        <p class="ui-status ml-auto text-right" />
      </div>
    </form>
  </div>
);
