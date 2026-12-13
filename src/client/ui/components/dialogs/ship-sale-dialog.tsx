import { money } from '../dock/format';

type ShipSaleDialogProps = {
  name: string;
  values: [string, number][];
  total: number;
};

export const ShipSaleDialog = ({
  name,
  values,
  total,
}: ShipSaleDialogProps) => (
  <dialog class="ui-card" data-ship-sale-dialog>
    <div class="grid gap-4">
      <h2 class="uppercase text-lg mb-4">Sell ship</h2>
      <p data-ship-sale-description>
        Are you sure you want to sell {name}, including all cargo and fitted
        modules?
      </p>
      <dl class="dock-sale-values grid uppercase" data-ship-sale-values>
        {values
          .filter(
            ([label, value]) =>
              value || (label !== 'Repairs' && label !== 'Refueling'),
          )
          .map(([label, value]) => (
            <>
              <dt>{label}</dt>
              <dd class="text-right">{money(value)}</dd>
            </>
          ))
          .join('')}
        <dt class="dock-sale-total">Total</dt>
        <dd class="dock-sale-total text-right">{money(total)}</dd>
      </dl>
      <div class="gap-4 mt-4 flex flex-wrap" data-action-group>
        <button class="ui-button uppercase" data-dialog-cancel>
          Cancel
        </button>
        <button class="ui-button uppercase" data-confirm-ship-sale>
          Sell ship
        </button>
      </div>
    </div>
  </dialog>
);
