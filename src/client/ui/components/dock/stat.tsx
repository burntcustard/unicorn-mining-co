export type StatProps = { label: string; value: string; title?: string };

export const Stat = ({ label, value, title = '' }: StatProps) => (
  <div title={title}>
    <span class="block text-muted text-sm uppercase">{label}</span>
    <span class="text-color text-lg">{value}</span>
  </div>
);
