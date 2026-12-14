import { Module } from '../../../objects/modules/module';
import { TradeTable } from './trade-table';
import type { TradeKind } from './trade-row';
import type { TradeEntry } from '../../docked-model';

export const TradeList = ({
  entries,
  kind,
}: {
  entries: TradeEntry[];
  kind: TradeKind;
}) => {
  if (!entries.length) {
    return (
      <p class="text-muted mt-4">
        {kind === 'cargo' ? 'No cargo to sell.' : 'No stock available.'}
      </p>
    );
  }

  const groups = Map.groupBy(entries, ([item]) => {
    if (item instanceof Module) return 'Modules';
    return item.rounds ? 'Ammunition' : 'Items';
  });

  return (['Items', 'Modules', 'Ammunition'] as const)
    .filter((name) => groups.has(name))
    .map((name) => (
      <TradeTable name={name} entries={groups.get(name)} kind={kind} />
    ))
    .join('');
};
