import { escapeText } from '../element';

export const ModuleButton = ({
  binding,
  name,
}: {
  binding: string;
  name: string;
}) => (
  <button commandfor="hud-panels" command="--module" class="ui-control">
    <kbd>{escapeText(binding)}</kbd>
    <span class="text-sm">{name}</span>
  </button>
);
