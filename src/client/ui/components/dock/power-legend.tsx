import {
  moduleCategories,
  moduleCategoryIds,
  type ModuleCategory,
} from '../../../../specs/modules/categories';

const categoryClasses = new Map<ModuleCategory, string>([
  ['core', 'text-violet'],
  ['offense', 'text-orange'],
  ['utility', 'text-green'],
]);

export const PowerLegend = () =>
  moduleCategoryIds
    .map((category) => (
      <span class={categoryClasses.get(category)}>
        {moduleCategories.get(category).name}
      </span>
    ))
    .join('');
