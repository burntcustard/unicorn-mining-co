import { type WorldSound } from '../protocol/sounds';
import { remoteSoundVolume } from './remote-sound-volume';
import { playSound } from './sound-loader';
import * as Vec from '../utilities/vector';

/**
 * Play each authoritative gameplay sound with its source's volume multiplier.
 */
export const presentWorldSounds = ({
  sounds,
  playerNumber,
  view,
}: {
  sounds: WorldSound[];
  playerNumber?: number;
  view: { position: Vec.Value; width: number; height: number };
}) =>
  sounds.forEach(({ effect, id, by, position }) => {
    const volume =
      by === playerNumber
        ? 1
        : remoteSoundVolume({
            position,
            view: view.position,
            width: view.width,
            height: view.height,
          });

    // Light and hard shield contacts share one buffer and repeat cooldown.
    const softBounce = effect === 10;

    playSound(softBounce ? 5 : effect, {
      id,
      by,
      volume: softBounce ? volume * 0.2 : volume,
    });
  });
