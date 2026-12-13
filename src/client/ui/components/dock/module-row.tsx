import { moduleMaximumHealth } from '../../../objects/modules/module';
import { moduleCategories } from '../../../../specs/modules/categories';
import type { Mount } from '../../../types';
import { icons } from '../../icons';
import { formatHealth } from './format';

export const ModuleRow = ({
  mount,
  index,
}: {
  mount: Mount;
  index: number;
}) => {
  const module = mount.module;
  const color = module ? moduleCategories.get(module.category).color : '#bbc';

  return (
    <button
      commandfor="dock"
      command="--select"
      class={`ui-button dock-row flex items-center gap-2${module ? '' : ' dock-empty'}`}
      value={`mount:${index}`}
      style={`--ui-color:${color}`}
    >
      <span>{icons.get(module ? module.icon : './empty.svg')}</span>
      <span class="dock-row-text">{module ? module.name : 'Empty slot'}</span>
      {module && (
        <small class="dock-row-text ml-auto">
          {formatHealth(mount.health, moduleMaximumHealth(module))}
        </small>
      )}
    </button>
  );
};
