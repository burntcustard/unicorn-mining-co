import { paintColors } from '../../../../specs/colors';
import { HangarActions } from './hangar-actions';

export const DockDetailHeader = () => (
  <>
    <div class="flex items-center justify-between gap-3 text-muted text-sm mb-6 uppercase">
      <span data-location />
      <span class="text-color" data-category />
    </div>
    <h2 class="leading-tight text-lg uppercase" data-title />
    <canvas class="block mt-4" data-detail-preview hidden />
    <div class="mt-4" data-mission-preview hidden />
    <p class="mt-4" data-description />
  </>
);

export const DockInspector = () => (
  <div class="dock-inspector gap-6 flex flex-col">
    <div data-candidate-panel hidden>
      <div class="flex items-center justify-between gap-3 mb-6 px-3">
        <h2 class="uppercase">Compatible modules</h2>
        <span class="uppercase text-muted text-sm">Price</span>
      </div>
      <nav
        class="dock-group ui-focus-panel uppercase text-sm"
        tabindex="-1"
        data-candidates
      />
    </div>
    <div class="dock-detail ui-card ui-scroll ui-focus-panel" tabindex="-1">
      <DockDetailHeader />
      <p class="mt-4" data-market-disabled hidden>
        Market disabled as you have no ship to store items in.
      </p>
      <button
        commandfor="dock"
        command="--tab"
        value="hangar"
        class="ui-button mt-4 uppercase"
        hidden
      >
        Purchase ship
      </button>
      <p class="ui-status mt-4" data-hangar-status hidden />
      <dl
        class="dock-overview-stats gap-4 mt-6 grid"
        data-hangar-stats
        hidden
      />
      <HangarActions />
      <div data-mission-panel hidden />
      <div
        class="flex items-center justify-between gap-3 mt-6"
        data-trade-price-panel
        hidden
      >
        <span class="uppercase text-sm" data-trade-price-label />
        <span data-trade-value />
      </div>
      <div class="mt-6" data-weapon-stats hidden />
      <div data-thruster-stats hidden />
      <div
        class="flex items-center justify-between gap-3 text-muted text-sm mt-6"
        data-weapon-dps
        hidden
      >
        <abbr tabindex="0" aria-label="Damage per second">
          DPS
        </abbr>
        <span data-dps />
      </div>
      <div data-module-power hidden />
      <div
        class="flex items-center justify-between gap-3 text-muted text-sm mt-6"
        data-mass-panel
        hidden
      >
        <span class="uppercase">Mass</span>
        <span data-mass />
      </div>
      <div
        class="flex items-center justify-between gap-3 text-muted text-sm mt-6"
        data-health-panel
      >
        <span class="uppercase">Health</span>
        <span data-health />
      </div>
      <div class="grid gap-2 text-color mt-6 uppercase" data-actions>
        <button
          commandfor="dock"
          command="--item"
          value="FIX"
          class="ui-button flex items-center justify-between"
        >
          Repair
          <span data-repair />
        </button>
        <button
          commandfor="dock"
          command="--item"
          value="REMOVE"
          class="ui-button"
        >
          Remove
        </button>
        <button
          commandfor="dock"
          command="--item"
          value="EQUIP"
          class="ui-button"
        >
          Equip
        </button>
        <button
          commandfor="dock"
          command="--item"
          value="SELL"
          class="ui-button flex items-center justify-between"
        >
          Sell
          <span data-sale />
        </button>
        <button
          commandfor="dock"
          command="--item"
          value="BUY"
          class="ui-button flex items-center justify-between"
        >
          <span data-buy-label>Buy</span>
          <span data-price />
        </button>
        <button
          commandfor="dock"
          command="--item"
          value="BUY_AMMO"
          class="ui-button flex items-center justify-between"
        >
          <span data-buy-ammo-label>Buy ammo</span>
          <span data-ammo-price />
        </button>
      </div>
      <div class="mt-6" data-paint-panel>
        <h3 class="uppercase text-sm" data-paint-heading>
          Module paint
        </h3>
        <p class="text-muted text-sm mt-4" data-paint-unsupported hidden>
          Painting unsupported on this module
        </p>
        <div
          class="gap-4 dock-paints mt-4 flex flex-wrap"
          data-action-group
          data-paints
        >
          {paintColors
            .map((shades, index) => (
              <button
                commandfor="dock"
                command="--paint"
                class="ui-button"
                style={`--paint:${shades[2]}`}
                value={index}
              >
                <span />
              </button>
            ))
            .join('')}
        </div>
      </div>
    </div>
  </div>
);
