export const DockSidebar = () => (
  <div class="ui-scroll" data-sidebar role="complementary">
    <div data-overview>
      <p class="text-muted mt-4" data-ship-required hidden>
        You do not own any ships.
      </p>
      <dl class="dock-overview-stats gap-4 mb-8 grid">
        <dt class="uppercase">Hull</dt>
        <dd data-hull-total />
        <dt class="uppercase">Modules fitted</dt>
        <dd data-module-count />
        <dt class="uppercase">Mass</dt>
        <dd data-ship-mass />
        <dt class="uppercase">Cargo</dt>
        <dd data-cargo-total />
        <dt class="uppercase">Fuel</dt>
        <dd data-fuel />
        <dt class="uppercase">Power output</dt>
        <dd data-generation />
        <dt class="uppercase">Power storage</dt>
        <dd data-power-storage />
      </dl>
      <nav class="grid gap-3 mt-6 uppercase">
        <button class="ui-button flex items-center justify-between" data-refuel>
          Refuel
          <span data-fuel-price />
        </button>
        <button
          class="ui-button flex items-center justify-between"
          data-repair-all
        >
          Repair all
          <span data-repair-total />
        </button>
        <button class="ui-button" data-hull-paint>
          Hull paint
        </button>
      </nav>
    </div>
    <div data-outfitting hidden>
      <div class="flex items-center justify-between gap-3 mb-6 px-3">
        <h2 class="uppercase">Loadout</h2>
        <span class="uppercase text-muted text-sm">Health</span>
      </div>
      <nav class="text-sm uppercase" data-loadout />
    </div>
    <div data-trade hidden>
      <h2 class="uppercase">Sell from cargo</h2>
      <div data-trade-items role="group" />
    </div>
    <div data-hangar hidden>
      <h2 class="uppercase mb-4">Your ships</h2>
      <nav class="mb-8" data-owned-ships />
      <h2 class="uppercase mb-4">Ships for sale</h2>
      <nav class="dock-group uppercase text-sm" data-ships-for-sale />
    </div>
  </div>
);
