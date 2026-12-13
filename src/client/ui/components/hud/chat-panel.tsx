export const ChatPanel = () => (
  <div
    id="chat"
    class="chat-panel ui-surface ui-card text-sm grid gap-3"
    hidden
  >
    <div class="chat-tabs ui-tabs gap-2 text-xs uppercase flex">
      <button
        commandfor="chat"
        command="--sector"
        class="ui-tab"
        aria-pressed="true"
      >
        Sector
      </button>
      <button
        commandfor="chat"
        command="--global"
        class="ui-tab"
        aria-pressed="false"
      >
        Global
      </button>
    </div>
    <div class="chat-log grid gap-2" role="log" hidden />
    <template>
      <div class="chat-contact">
        <p class="mb-2">
          <strong />
          <span />
        </p>
        <div class="uppercase text-outline text-secondary">
          <button command="--request" class="ui-control">
            <kbd />
            <span>Request access</span>
          </button>
        </div>
      </div>
    </template>
    <div
      data-cargo-release
      class="uppercase text-outline text-secondary"
      hidden
    >
      <button
        commandfor="chat"
        command="--release"
        class="ui-control cargo-release"
        aria-pressed="false"
      >
        <kbd>
          <span />
          <span />
        </kbd>
        <span>Release Cargo</span>
      </button>
    </div>
    <input class="ui-input" placeholder="Press ENTER to chat" maxlength="240" />
  </div>
);
