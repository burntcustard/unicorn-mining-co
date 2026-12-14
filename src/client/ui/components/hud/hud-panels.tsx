import { CargoIndicator } from './cargo-indicator';
import { FuelMeter } from './fuel-meter';
import { PowerMeter } from './power-meter';
import { TargetPanel } from './target-panel';
import { MinimapPanel } from './minimap-panel';

export const HudPanels = () => (
  <div id="hud-panels" class="hud-panels">
    <div
      class="hud-modules grid gap-2 uppercase text-outline text-secondary"
      hidden
    />
    <div class="hud-stores grid" hidden>
      <div class="hud-stores-panel ui-card" />
      <CargoIndicator />
      <FuelMeter />
      <PowerMeter />
    </div>
    <div
      class="hud-sector ui-card ui-heading-pair grid text-center text-outline"
      hidden
    >
      <div class="text-sm">
        <span class="text-muted uppercase">Sector:</span>
        <div class="text-color" data-sector />
      </div>
      <div class="text-lg" data-coordinates />
    </div>
    <div
      class="hud-credits ui-credits ui-card ui-heading-pair grid text-right text-outline"
      hidden
    >
      <span class="text-color text-sm" data-pilot />
      <output class="text-lg" data-credits />
    </div>
    <div class="hud-mission ui-card grid gap-1 text-center text-outline" hidden>
      <span class="text-sm text-green uppercase" data-mission-title />
      <span class="text-sm" data-mission-progress />
    </div>
    <TargetPanel />
    <MinimapPanel />
  </div>
);
