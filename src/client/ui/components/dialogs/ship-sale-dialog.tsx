import { escapeText } from '../element';
import { money } from '../dock/format';

type ShipSaleConfirmationProps = {
  name: string;
  values: [string, number][];
  total: number;
};

export const ShipSaleConfirmation = ({
  name,
  values,
  total,
}: ShipSaleConfirmationProps) => (
  <form method="dialog" class="grid gap-4">
    <h2 class="uppercase text-lg mb-4">Sell ship</h2>
    <p data-ship-sale-description>
      Are you sure you want to sell {escapeText(name)}, including all cargo and
      fitted modules?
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
      <button
        commandfor="ship-sale-dialog"
        command="close"
        type="button"
        class="ui-button uppercase"
      >
        Cancel
      </button>
      <button type="submit" class="ui-button uppercase">
        Sell ship
      </button>
    </div>
  </form>
);
