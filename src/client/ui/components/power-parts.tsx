import {
  moduleCategories,
  moduleCategoryIds,
} from '../../../specs/modules/categories';
import { type Module } from '../../objects/modules/module';

type Consumer = { module: Module | typeof Module };

export type PowerEntry = Consumer & { value: number; highlighted?: boolean };

export const comparePowerEntries = (a: Consumer, b: Consumer) =>
  moduleCategoryIds.indexOf(a.module.category) -
  moduleCategoryIds.indexOf(b.module.category);

export type PowerPartsProps = {
  entries: PowerEntry[];
  scale: number;
};

/**
 * Shared stacked consumption segments for outfitting and flight instruments.
 */
export const PowerParts = ({ entries, scale }: PowerPartsProps) =>
  entries
    .map(({ module, value, highlighted = true }) => {
      const color = moduleCategories.get(module.category).color;
      const width = (value / scale) * 100;
      const opacity = highlighted ? '' : ';opacity:0.25';

      return (
        <span
          class="ui-power-part transition-width"
          style={`--ui-color:${color};width:${width}%${opacity}`}
        />
      );
    })
    .join('');
