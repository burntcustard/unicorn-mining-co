import { escapeText } from '../element';

export const ModuleButton = ({
  binding,
  name,
}: {
  binding: string;
  name: string;
}) => (
  <button class="ui-control" type="button">
    <kbd>{escapeText(binding)}</kbd>
    <span class="text-sm">{name}</span>
  </button>
);
