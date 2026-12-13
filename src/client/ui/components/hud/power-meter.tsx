export const PowerMeter = () => (
  <div class="grid items-center" data-store="power">
    <div tabindex="0" class="ui-tooltip gap-1">
      <span class="text-xs text-color">🗲</span>
      <output class="text-xs" data-power-label />
      <span class="ui-tooltip-content ui-card text-xs" id="hud-power-tooltip" />
    </div>
    <div class="grid gap-1">
      <div class="ui-power-track ui-power-track-sm" data-power-storage>
        <span class="ui-power-part" />
      </div>
      <div
        class="ui-power-track ui-power-track-xxs ui-power-marked"
        data-power-usage-bar
      />
    </div>
    <output class="grid text-outline leading-tight text-right">
      <span class="text-xs text-color" data-power-generation />
      <span class="text-xs text-color" data-power-usage />
    </output>
    <output class="flex items-baseline gap-1 text-outline text-color">
      <span class="text-lg" data-power-net />
      <span class="text-xs">MW</span>
    </output>
  </div>
);
