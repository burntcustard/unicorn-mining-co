import { Module } from '../../../objects/modules/module';
import { player } from '../../../player';
import type { ItemSpec } from '../../../../specs/items/types';
import { moduleCategories } from '../../../../specs/modules/categories';
import { buyLabel, money, tradeKey } from './format';

export type TradeKind = 'cargo' | 'shop';
export type TradeEntry = [Module | ItemSpec, number];

export const TradeRow = ({
  entry: [entry, count],
  kind,
}: {
  entry: TradeEntry;
  kind: TradeKind;
}) => {
  const ship = player.ship;
  const price = money(entry.price || 0);
  const color =
    entry instanceof Module
      ? moduleCategories.get(entry.category).color
      : '#eef';
  const selling = kind === 'cargo';

  return (
    <button
      commandfor="dock"
      command="--trade"
      class="ui-button dock-row dock-trade-row"
      disabled={!player.ships.length}
      value={`${kind}:${tradeKey(entry)}`}
      style={`--ui-color:${color}`}
      aria-disabled={
        !player.ships.length ||
        (!selling &&
          (ship.cargoContents.length >= ship.cargoSpace ||
            player.credits < entry.price))
      }
    >
      <span
        class="px-3 dock-trade-name flex gap-2"
        data-trade-action={selling ? 'SELL' : buyLabel(entry.price, 'BUY')}
      >
        <span class="dock-row-text">{entry.name}</span>
      </span>
      <small class="px-3 text-right dock-trade-supply grid">
        <span class="dock-row-text">{count.toLocaleString('en-US')}</span>
      </small>
      <small class="px-3 text-right dock-trade-price grid">
        <span class="dock-row-text">{price}</span>
      </small>
    </button>
  );
};
