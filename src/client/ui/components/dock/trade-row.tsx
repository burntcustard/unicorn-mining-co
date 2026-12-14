import { Module } from '../../../objects/modules/module';
import { player } from '../../../player';
import { missionState } from '../../../network/mission-actions';
import {
  isMissionCargo,
  readyDelivery,
  tradeName,
  type TradeEntry,
} from '../../docked-model';
import { escapeText } from '../element';
import { moduleCategories } from '../../../../specs/modules/categories';
import { buyLabel, money, tradeKey } from './format';

export type TradeKind = 'cargo' | 'shop';

export const TradeRow = ({
  entry: row,
  kind,
}: {
  entry: TradeEntry;
  kind: TradeKind;
}) => {
  const [entry, count] = row;
  const ship = player.ship;
  const selling = kind === 'cargo';
  const tradeAction = selling ? 'SELL' : buyLabel(entry.price, 'BUY');
  const missionCargo = isMissionCargo(row);
  const delivery = selling ? readyDelivery(row) : undefined;
  const price =
    missionCargo && !delivery
      ? 'Mission'
      : money(delivery?.reward ?? entry.price ?? 0);
  const color =
    entry instanceof Module
      ? moduleCategories.get(entry.category).color
      : '#eef';

  return (
    <button
      commandfor="dock"
      command="--trade"
      class="ui-button dock-row dock-trade-row"
      disabled={!player.ships.length}
      value={`${kind}:${tradeKey(row)}`}
      style={`--ui-color:${color}`}
      aria-disabled={
        (missionCargo && (!delivery || missionState.busy)) ||
        !player.ships.length ||
        (!selling &&
          (ship.cargoContents.length >= ship.cargoSpace ||
            player.credits < entry.price))
      }
    >
      <span
        class="px-3 dock-trade-name flex gap-2"
        data-trade-action={missionCargo ? 'COMPLETE' : tradeAction}
      >
        <span class="dock-row-text">{escapeText(tradeName(row))}</span>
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
