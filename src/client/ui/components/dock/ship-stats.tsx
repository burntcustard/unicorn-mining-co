import type { Ship } from '../../../objects/ship';
import { formatHealth } from './format';

export const ShipStats = ({ ship }: { ship: Ship }) => (
  <>
    <dt>Hull</dt>
    <dd>{formatHealth(ship.hullHealthTotal, ship.hullMaxHealth)}</dd>
    <dt>Modules fitted</dt>
    <dd>
      {ship.mounts.filter((mount) => mount.module).length}/{ship.mounts.length}
    </dd>
    <dt>Cargo</dt>
    <dd>
      {ship.cargoContents.length}/{ship.cargoSpace}
    </dd>
    <dt>Fuel</dt>
    <dd>
      {Math.round(ship.fuel)}/{ship.fuelCapacity} L
    </dd>
  </>
);
