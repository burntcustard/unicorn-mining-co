export type StatProps = { label: string; value: string };

export const Stat = ({ label, value }: StatProps) => (
  <div>
    <span class="block text-muted text-sm uppercase">{label}</span>
    <span class="text-color text-lg">{value}</span>
  </div>
);
