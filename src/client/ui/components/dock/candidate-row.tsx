import { Module } from '../../../objects/modules/module';
import { moduleCategories } from '../../../../specs/modules/categories';
import { icons } from '../../icons';
import { itemKey, money } from './format';

export const CandidateRow = ({ entry }: { entry: Module | typeof Module }) => (
  <button
    commandfor="dock"
    command="--select"
    class="ui-button dock-row flex items-center gap-2"
    value={itemKey(entry)}
    style={`--ui-color:${moduleCategories.get(entry.category).color}`}
  >
    <span>{icons.get(entry.icon)}</span>
    <span class="dock-row-text">{entry.name}</span>
    <small class="dock-row-text ml-auto">
      {entry instanceof Module ? 'IN CARGO' : money(entry.price)}
    </small>
  </button>
);
