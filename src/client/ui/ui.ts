import { player } from '../player';
import { type GameState } from '../game';
import { renderText } from './text';
import { renderFps } from './fps';

export const renderUI = (
  game: GameState,
  {
    shipDestroyed,
    shipStranded,
  }: {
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
  }

  if (!shipDestroyed && game.uiVisible) {
    renderFps({ game, x: game.uiWidth / 2 - 40, y: game.uiHeight - 65 });
  }

  game.ctx.restore();
};
