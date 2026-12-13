export const MinimapPanel = () => (
  <div class="hud-map ui-card border-full" hidden>
    <div class="hud-map-toolbar">
      <div class="hud-map-zoom" inert>
        <button commandfor="hud-panels" command="--zoom-in" class="ui-control">
          <kbd>+</kbd>
        </button>
        <button commandfor="hud-panels" command="--zoom-out" class="ui-control">
          <kbd>-</kbd>
        </button>
      </div>
      <button
        commandfor="hud-panels"
        command="--toggle"
        class="ui-control"
        aria-pressed="false"
      >
        <kbd data-map-key>Tab</kbd>
      </button>
    </div>
    <canvas height="300" />
  </div>
);
