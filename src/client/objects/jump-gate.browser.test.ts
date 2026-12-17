import { expect, test } from 'vitest';
import { JumpGate } from './jump-gate';
import { jumpGateSpec } from '../../specs/jump-gate';
import * as Vec from '../utilities/vector';

test('only the interrupted gate beam changes when the gate fully opens', () => {
  const canvas = document.createElement('canvas');

  canvas.width = canvas.height = 800;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });

  const gate = new JumpGate({
    position: Vec.create(400, 400),
    opening: 0.75,
    openingTarget: 1,
    blockedBeams: 2,
  });

  const pixels = () => {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    gate.render({ ctx });
    return jumpGateSpec.beamOffsets.map((y) =>
      [...ctx.getImageData(400, Math.floor(400 + y), 1, 1).data].join(),
    );
  };

  const interrupted = pixels();

  gate.update(jumpGateSpec.openingDuration / 1000);
  const reopened = pixels();

  expect(reopened.map((pixel, index) => pixel !== interrupted[index])).toEqual(
    jumpGateSpec.beamOffsets.map((_, index) => index === 1),
  );
  expect(gate.opening).toBe(1);
  expect(gate.blockedBeams).toBe(0);
});
