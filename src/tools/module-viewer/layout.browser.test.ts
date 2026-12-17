import { expect, test } from 'vitest';
import { page } from 'vitest/browser';
import { DockedScreen } from '../../client/ui/components/dock/docked-screen';
import '../../client/ui/dom/ui.css';
import '../../client/ui/dom/docked.css';
import viewer from './index';

test('module cards match the dock inspector across viewport sizes', async () => {
  document.querySelector('#ui').innerHTML = DockedScreen();
  const dock = document.querySelector<HTMLElement>('.dock-detail');
  const frame = document.createElement('iframe');

  frame.style.cssText =
    'position:fixed;inset:0;width:100%;height:100%;border:0';
  frame.srcdoc =
    '<!doctype html>' +
    viewer.replace('./main.ts', import.meta.resolve('./main.ts'));

  await new Promise<void>((resolve) => {
    frame.onload = () => resolve();
    document.body.append(frame);
  });

  const doc = frame.contentDocument;

  await doc.fonts.load('16px Gemetric');
  const cards = Array.from(
    doc.querySelectorAll<HTMLElement>('.dock-detail'),
  ).slice(0, 2);

  expect(cards).toHaveLength(2);

  const check = async (width: number, height: number, long = true) => {
    await page.viewport(width, height);
    const text = 'Detailed module description. '.repeat(long ? 180 : 1);

    for (const card of [dock, ...cards]) {
      card.innerHTML = `<h2 class="leading-tight text-lg uppercase">Module</h2><p class="mt-4">${text}</p><div class="mt-6">Power consumption</div>`;
      expect(card.scrollHeight > card.clientHeight).toBe(long);
    }

    for (const card of cards) {
      expect(card.offsetWidth).toBe(dock.offsetWidth);
      expect(card.offsetHeight).toBe(dock.offsetHeight);
    }

    return dock.offsetWidth;
  };

  await check(1440, 900, false);
  await check(1440, 900);
  const narrow = await check(1440, 600);
  const wide = await check(1600, 600);

  expect(wide).toBeGreaterThan(narrow);
  expect(await check(2100, 600)).toBe(wide);
});
