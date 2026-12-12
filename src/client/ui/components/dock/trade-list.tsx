import { Module } from '../../../objects/modules/module';
import { TradeTable } from './trade-table';
import type { TradeEntry, TradeKind } from './trade-row';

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

  return (
    [
      [
        'Items',
        entries.filter(
          ([entry]) => !(entry instanceof Module) && !entry.rounds,
        ),
      ],
      ['Modules', entries.filter(([entry]) => entry instanceof Module)],
      [
        'Ammunition',
        entries.filter(([entry]) => !(entry instanceof Module) && entry.rounds),
      ],
    ] as const
  )
    .filter(([, group]) => group.length)
    .map(([name, group]) => (
      <TradeTable name={name} entries={group} kind={kind} />
    ))
    .join('');
};
