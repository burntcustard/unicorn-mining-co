export const HangarActions = () => (
  <div class="grid gap-2 mt-6" data-hangar-actions hidden>
    <button
      commandfor="dock"
      command="--ship"
      value="BUY"
      class="ui-button flex items-center justify-between uppercase"
    >
      <span data-ship-buy-label>Buy</span>
      <span data-ship-price />
    </button>
    <button
      commandfor="dock"
      command="--ship"
      value="SPECIAL"
      class="ui-button flex items-center justify-between uppercase"
      hidden
    >
      <span>Buy</span>
      <span>Special offer</span>
    </button>
    <p data-special-offer hidden />
    <button
      commandfor="dock"
      command="--ship"
      value="PILOT"
      class="ui-button uppercase"
    >
      Pilot ship
    </button>
    <button
      commandfor="dock"
      command="--ship"
      value="REPAIR"
      class="ui-button flex items-center justify-between uppercase"
    >
      Repair all
      <span data-ship-repair />
    </button>
    <button
      commandfor="dock"
      command="--ship"
      value="REFUEL"
      class="ui-button flex items-center justify-between uppercase"
    >
      Refuel
      <span data-ship-refuel />
    </button>
    <button
      commandfor="ship-sale-dialog"
      command="show-modal"
      value="SELL"
      class="ui-button flex items-center justify-between uppercase"
    >
      Sell
      <span data-ship-sale />
    </button>
    <button
      commandfor="rename-dialog"
      command="show-modal"
      value="RENAME"
      class="ui-button uppercase"
    >
      Rename ship
    </button>
    <button
      commandfor="dock"
      command="--ship"
      value="PAINT"
      class="ui-button uppercase"
    >
      Hull paint
    </button>
  </div>
);
