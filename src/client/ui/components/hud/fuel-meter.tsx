export const FuelMeter = () => (
  <div class="hud-fuel grid" data-store="fuel">
    <span class="text-xs">E</span>
    <div class="hud-fuel-track ui-power-track ui-power-track-xs grid">
      <span />
      <span />
      <span />
      <span />
      <span />
      <span />
      <span />
      <span />
    </div>
    <span class="text-xs">F</span>
    <button class="ui-tooltip text-xs uppercase">
      Fuel
      <span class="ui-tooltip-content ui-card" id="hud-fuel-tooltip" />
    </button>
  </div>
);
