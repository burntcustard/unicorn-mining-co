import { plasmaExplosion } from '../../specs/effects/plasma-explosion';
import { autogunExplosion } from '../../specs/effects/autogun-explosion';
import { playSound } from '../audio/sound-loader';
import { type SimulationEvent } from '../protocol/events';
import { sprayDamage } from './shrapnel';
import { addEffect } from './effect';

/**
 * Present gameplay without running it again or putting audio into shared state.
 */
export const presentEvents = ({
  events,
  onItemCollected,
  onMessage,
  playerNumber,
}: {
  events: SimulationEvent[];
  onItemCollected?: (item: { itemId: number; resource: number }) => void;
  onMessage?: (note: { message: string; unlock?: string }) => void;
  playerNumber?: number;
  shipId?: number;
}) => {
  // A dedicated explosion replaces its source's generic damage sparks.
  // Collect first: a collision can precede the explosion in the same batch.
  const sources = new Set(
    events
      .filter((event) => event.type === 'explosion')
      .map((event) => event.objectId),
  );

  events.forEach((event) => {
    if (event.type === 'explosion') {
      if (event.effect === autogunExplosion) {
        playSound('autogun-ammo-explode', { id: event.objectId });
      } else if (event.effect === plasmaExplosion) {
        playSound('plasma-accelerator-ammo-explode', { id: event.objectId });
      }

      addEffect({
        effect: event.effect,
        position: event.position,
      });
    } else if (event.type === 'itemCollected') {
      if (event.by !== playerNumber) return;

      onItemCollected?.(event);

      if (event.message) {
        onMessage?.({ message: event.message, unlock: event.unlock });
      }
    } else if (
      event.type === 'drillDamage' ||
      event.type === 'laserDamage' ||
      event.type === 'objectDestroyed'
    ) {
      if (event.type === 'objectDestroyed' && sources.has(event.objectId)) {
        return;
      }

      sprayDamage({
        position: event.position,
        color: event.color,
        damage:
          event.type === 'objectDestroyed'
            ? Math.min(2, event.damage)
            : event.damage,
      });
    } else if (event.type === 'collision') {
      event.colors.forEach((color, index) => {
        if (
          event.damage[index] > 0 &&
          !sources.has(index ? event.b : event.a)
        ) {
          sprayDamage({
            position: event.position,
            color,
            damage: Math.min(2, event.damage[index]),
          });
        }
      });
    }
  });
};
