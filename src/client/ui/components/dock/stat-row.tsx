import type { StatProps } from './stat';

export const StatRow = ({ label, value, title = '' }: StatProps) => (
  <div
    class="flex items-center justify-between gap-3 text-muted text-sm mt-6"
    title={title}
  >
    <span class="uppercase">{label}</span>
    <span>{value}</span>
  </div>
);
