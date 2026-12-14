import { TradeRow, type TradeKind } from './trade-row';
import type { TradeEntry } from '../../docked-model';

type TradeTableProps = { name: string; entries: TradeEntry[]; kind: TradeKind };

export const TradeTable = ({ name, entries, kind }: TradeTableProps) => (
  <div
    class="dock-trade-table grid uppercase text-sm"
    data-trade-group={name.toLowerCase()}
  >
    <div class="dock-trade-heading text-muted">
      <h3 class="px-3">{name}</h3>
      <span class="px-3 text-right">Supply</span>
      <span class="px-3 text-right">{kind === 'cargo' ? 'Sell' : 'Buy'}</span>
    </div>
    <div class="dock-group">
      {entries.map((entry) => <TradeRow entry={entry} kind={kind} />).join('')}
    </div>
  </div>
);
