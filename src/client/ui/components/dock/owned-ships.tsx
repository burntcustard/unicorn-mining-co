import { ShipRow } from './ship-row';
import { player } from '../../../player';

export const OwnedShips = ({ selected }: { selected: string }) =>
  player.ships.length ? (
    <div class="dock-group uppercase text-sm">
      {player.ships
        .map((ship) => (
          <ShipRow
            id={`owned:${ship.id}`}
            selected={selected}
            name={ship.name}
            label={ship.id === player.ship.id ? 'PILOTING' : ''}
          />
        ))
        .join('')}
    </div>
  ) : (
    <p class="text-muted mt-4">You do not own any ships.</p>
  );
