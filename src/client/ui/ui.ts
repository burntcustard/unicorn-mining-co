import { player } from '../player';
import { colors } from '../../specs/colors';
import { renderIndicators } from './indicators';
import * as Vec from '../utilities/vector';
import { renderText } from './text';
import { renderFps } from './fps';

export const renderUI = (
  game: GameState,
  stations: Array<{ position: Vec.Value; radius: number }>,
  {
    nextPortal,
    shipDestroyed,
    shipStranded,
  }: {
    nextPortal?: (typeof stations)[number];
    shipDestroyed: boolean;
    shipStranded: boolean;
  },
) => {
  if (!shipDestroyed && !shipStranded && !game.uiVisible) return;

  game.ctx.save();
  game.ctx.globalAlpha = 1;

  if (shipDestroyed || shipStranded) {
    let message = 'YOU DIED - PRESS ANY KEY TO RESPAWN';

    if (!shipDestroyed) {
      const reason = player.ship.fuel <= 0 ? 'OUT OF FUEL' : 'NO THRUSTER';

      message = `${reason} - PRESS R TO RESPAWN`;
    }

    renderText({
      game,
      text: message,
      x: game.uiWidth / 2,
      y: game.uiHeight / 2 + (shipDestroyed ? 0 : 40),
      size: Math.min(1, (game.uiWidth - 24) / (message.length * 13)),
      align: 0,
    });

    if (shipDestroyed || !game.uiVisible) {
      game.ctx.restore();
      return;
    }
  }

  renderIndicators(game, stations, colors.green[2], 10000);

  if (nextPortal) {
    renderIndicators(game, [nextPortal], colors.orange[2], Infinity);
  }

  renderFps({ game, x: game.uiWidth / 2 - 40, y: game.uiHeight - 65 });

  game.ctx.restore();
};

import { type GameState } from '../game';
