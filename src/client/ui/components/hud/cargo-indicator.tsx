export const CargoIndicator = () => (
  <div class="hud-cargo grid" data-store="cargo">
    <output class="flex items-baseline text-outline">
      <span class="text-lg mr-1" data-cargo-current />
      <span class="text-xs text-secondary">/&#8201;</span>
      <span class="text-xs text-secondary" data-cargo-capacity />
    </output>
    <button class="ui-tooltip text-xs uppercase">
      Cargo
      <span data-cargo-full hidden>
        &nbsp;Full
      </span>
      <span class="ui-tooltip-content ui-card" id="hud-cargo-tooltip" />
    </button>
  </div>
);
