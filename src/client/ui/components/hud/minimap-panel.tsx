export const MinimapPanel = () => (
  <div class="hud-map ui-card border-full" hidden>
    <div class="hud-map-toolbar">
      <div class="hud-map-zoom" inert>
        <button class="ui-control" type="button" data-map-zoom-in>
          <kbd>+</kbd>
        </button>
        <button class="ui-control" type="button" data-map-zoom-out>
          <kbd>-</kbd>
        </button>
      </div>
      <button
        class="ui-control"
        type="button"
        data-map-toggle
        aria-pressed="false"
      >
        <kbd data-map-key>Tab</kbd>
      </button>
    </div>
    <canvas height="300" />
  </div>
);
