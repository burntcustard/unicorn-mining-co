export const TargetPanel = () => (
  <div class="hud-target ui-card" hidden>
    <div class="flex items-center justify-between text-muted gap-3">
      <span class="text-sm uppercase text-secondary">Target</span>
      <output class="text-sm" data-distance />
    </div>
    <div class="flex items-center gap-3 mt-4">
      <div class="hud-target-icon ui-icon flex-none" />
      <div>
        <h2 class="text-md" data-name />
        <span class="block text-sm text-muted" data-kind />
      </div>
    </div>
    <div class="text-sm mt-4" data-target-mission hidden>
      <span class="block text-green uppercase">Mission critical</span>
      <span data-delivery-title />
    </div>
    <p class="text-sm mt-4" data-description />
    <div class="flex items-center justify-between gap-3 mt-4" data-value-row>
      <span class="text-muted text-sm">Est. value</span>
      <output class="text-sm" data-value />
    </div>
  </div>
);
