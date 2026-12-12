import { HangarActions } from './hangar-actions';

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
    <div
      class="dock-detail ui-card ui-scroll ui-focus-panel"
      tabindex="-1"
      role="complementary"
    >
      <div class="flex items-center justify-between gap-3 text-muted text-sm mb-6 uppercase">
        <span data-location />
        <span class="text-color" data-category />
      </div>
      <h2 class="leading-tight text-lg uppercase" data-title />
      <canvas class="block mx-auto mt-4" data-detail-preview hidden />
      <p class="mt-4" data-description />
      <p class="mt-4" data-market-disabled hidden>
        Market disabled as you have no ship to store items in.
      </p>
      <button class="ui-button mt-4 uppercase" data-purchase-ship hidden>
        Purchase ship
      </button>
      <p class="ui-status mt-4" role="status" data-hangar-status hidden />
      <dl
        class="dock-overview-stats gap-4 mt-6 grid"
        data-hangar-stats
        hidden
      />
      <HangarActions />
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
        title="Maximum direct-hit damage per second while firing continuously"
        hidden
      >
        <span class="uppercase">DPS</span>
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
          class="ui-button flex items-center justify-between"
          data-command="FIX"
        >
          Repair
          <span data-repair />
        </button>
        <button class="ui-button" data-command="REMOVE">
          Remove
        </button>
        <button class="ui-button" data-command="EQUIP">
          Equip
        </button>
        <button
          class="ui-button flex items-center justify-between"
          data-command="SELL"
        >
          Sell
          <span data-sale />
        </button>
        <button
          class="ui-button flex items-center justify-between"
          data-command="BUY"
        >
          <span data-buy-label>Buy</span>
          <span data-price />
        </button>
        <button
          class="ui-button flex items-center justify-between"
          data-command="BUY_AMMO"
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
        />
      </div>
    </div>
  </div>
);
