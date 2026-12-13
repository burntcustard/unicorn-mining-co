export const HangarActions = () => (
  <div class="grid gap-2 mt-6" data-hangar-actions hidden>
    <button
      class="ui-button flex items-center justify-between uppercase"
      data-hangar-command="BUY"
    >
      <span data-ship-buy-label>Buy</span>
      <span data-ship-price />
    </button>
    <button
      class="ui-button flex items-center justify-between uppercase"
      data-hangar-command="SPECIAL"
      hidden
    >
      <span>Buy</span>
      <span>Special offer</span>
    </button>
    <p data-special-offer hidden />
    <button class="ui-button uppercase" data-hangar-command="PILOT">
      Pilot ship
    </button>
    <button
      class="ui-button flex items-center justify-between uppercase"
      data-hangar-command="REPAIR"
    >
      Repair all
      <span data-ship-repair />
    </button>
    <button
      class="ui-button flex items-center justify-between uppercase"
      data-hangar-command="REFUEL"
    >
      Refuel
      <span data-ship-refuel />
    </button>
    <button
      class="ui-button flex items-center justify-between uppercase"
      data-hangar-command="SELL"
    >
      Sell
      <span data-ship-sale />
    </button>
    <button class="ui-button uppercase" data-hangar-command="RENAME">
      Rename ship
    </button>
    <button class="ui-button uppercase" data-hangar-command="PAINT">
      Hull paint
    </button>
  </div>
);
