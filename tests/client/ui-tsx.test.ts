import assert from 'node:assert/strict';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';
import { compileUi } from '../../plugins/ui-tsx.ts';

test('TSX preserves expressions, nested components and boolean attributes', () => {
  const render = runInNewContext(
    compileUi(
      `
        const Label = ({ text }) => <span>{text}</span>;
        (items) => <button disabled={!items.length} aria-hidden={!items.length}>
          {items.length && items.map(([name, , value]) => (
            <><Label text={<b>{name}</b>} /> {value}</>
          )).join('')}
        </button>
      `,
      'button.tsx',
    ),
  );

  assert.equal(render([]), '<button disabled aria-hidden="true"></button>');
  assert.equal(
    render([['Fuel', null, 2]]),
    '<button aria-hidden="false"><span><b>Fuel</b></span> 2</button>',
  );
});

test('TSX rejects unsupported markup before it reaches the browser', () => {
  assert.throws(
    () => compileUi('<p {...props} />', 'p.tsx'),
    /Unsupported TSX spread/,
  );
  assert.throws(
    () => compileUi('<p onclick={fn} />', 'p.tsx'),
    /DOM event listener/,
  );
  assert.throws(
    () => compileUi('<Panel>text</Panel>', 'p.tsx'),
    /self-closing components/,
  );
});
