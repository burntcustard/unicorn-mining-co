export const ChatPanel = () => (
  <div class="chat-panel ui-surface ui-card text-sm grid gap-3" hidden>
    <div class="chat-tabs ui-tabs gap-2 text-xs uppercase flex">
      <button class="ui-tab" aria-pressed="true">
        Sector
      </button>
      <button class="ui-tab" aria-pressed="false">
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
          <button class="ui-control" type="button">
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
      <button class="ui-control cargo-release" type="button">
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
