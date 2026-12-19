import { PowerLegend } from './power-legend';

export const DockInstruments = () => (
  <div class="dock-energy ui-card text-sm">
    <div class="dock-power">
      <div class="dock-power-summary flex items-center justify-between gap-3">
        <h2 class="uppercase">Power</h2>&#32;
        <span>
          <span class="text-muted uppercase">Output</span>&nbsp;
          <span data-output />
        </span>
        &#32;
        <span>
          <span class="text-muted uppercase">Storage</span>&nbsp;
          <span data-instrument-storage />
        </span>
      </div>
      <div data-power-bars />
      <div class="dock-energy-legend flex items-center justify-between mt-4 uppercase">
        <PowerLegend />
      </div>
    </div>
    <div class="dock-handling">
      <h2 class="uppercase">Handling</h2>
      <dl class="dock-overview-stats gap-3 mt-4 grid">
        <dt class="uppercase">Mass</dt>
        <dd data-instrument-mass />
        <dt class="uppercase">Acceleration</dt>
        <dd data-instrument-acceleration />
        <dt class="uppercase">Max speed</dt>
        <dd data-instrument-speed />
        <dt class="uppercase">Turn rate</dt>
        <dd data-instrument-turn />
      </dl>
    </div>
  </div>
);
