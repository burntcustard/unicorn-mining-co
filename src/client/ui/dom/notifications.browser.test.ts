import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { preloadSound } from '../../audio/sound-loader';
import { player, readSlate, syncPaintUnlocks } from '../../player';
import { clearNotifications, showNotification } from './notifications';
import { ui } from './ui';

const stack = ui.element.querySelector('.toast-notifications');
const center = ui.element.querySelector('.center-notifications');
const countdown = (card: Element) =>
  card
    .querySelector('.hud-notification-countdown')
    .getAnimations()
    .find((animation) => animation.constructor === Animation);

afterEach(clearNotifications);

test('shows the paint unlock once and the coordinates from every recovered message', () => {
  const paints = player.unlockedPaints.slice();

  onTestFinished(() => {
    player.unlockedPaints = paints;
  });

  syncPaintUnlocks(0);
  readSlate({ message: 'X 1,200', unlock: 'CYAN' });
  readSlate({ message: 'Y 400', unlock: 'CYAN' });
  expect(
    Array.from(stack.querySelectorAll('h3'), (heading) => heading.textContent),
  ).toEqual(['CARGO FOUND - CYAN UNLOCKED', 'X 1,200', 'Y 400']);
});

test('expands the latest three toasts on hover and pauses expiry until the pointer leaves', async () => {
  const play = vi.spyOn(await preloadSound(), 'playSound');

  for (const heading of ['First', 'Second', 'Third', 'Latest']) {
    showNotification({ type: 'info', heading });
  }

  const [first, second, third, latest] = [
    ...stack.querySelectorAll<HTMLElement>('.notification'),
  ];
  const timers = [first, second, third, latest].map(countdown);
  const dismiss = latest.querySelector('[command="--dismiss"]');

  expect(timers[3].effect.getTiming()).toMatchObject({
    delay: 200,
    duration: 10000,
  });

  expect([...stack.querySelectorAll(':scope > :not([inert])')]).toEqual([
    latest,
  ]);
  await userEvent.hover(dismiss);
  expect(first.inert).toBe(true);
  expect([second, third, latest].some((card) => card.inert)).toBe(false);
  expect(timers.every((timer) => timer.playState === 'paused')).toBe(true);
  await expect
    .poll(
      () =>
        third.getBoundingClientRect().top -
        second.getBoundingClientRect().bottom,
    )
    .toBeCloseTo(8, 0);

  await userEvent.click(dismiss);
  expect(play).toHaveBeenCalledWith('notification-dismiss');
  expect(stack.lastElementChild).toBe(third);
  expect(timers[3].playState).toBe('idle');
  await userEvent.hover(third.querySelector('[command="--dismiss"]'));
  expect(first.inert).toBe(false);
  await userEvent.pointer({ coords: { x: 0, y: 0 } });
  await expect.poll(() => timers[0].playState).toBe('running');
  expect(second.inert).toBe(true);
  timers[0].finish();
  await expect.poll(() => stack.childElementCount).toBe(2);
  expect(stack.firstElementChild).toBe(second);
  expect(play).toHaveBeenCalledOnce();
});

test('keeps connection alerts separate from receipts and cancels replaced countdowns', () => {
  showNotification({
    type: 'success',
    heading: 'Cargo Hatch',
    surtitle: 'Sold:',
    creditChange: 1200,
  });

  expect(stack.querySelector('.hud-notification-credits').textContent).toBe(
    '+1,200$',
  );
  const receipt = countdown(stack.firstElementChild);

  showNotification({
    type: 'warning',
    heading: 'Away',
    centered: true,
    countdown: true,
  });

  const replaced = countdown(center.firstElementChild);

  showNotification({ type: 'alert', heading: 'Disconnected', centered: true });
  expect(replaced.playState).toBe('idle');
  expect(center.querySelector('h3').textContent).toBe('Disconnected');
  expect(
    center.querySelector('button, .hud-notification-countdown'),
  ).toBeNull();
  clearNotifications();
  expect(receipt.playState).toBe('idle');
  expect(ui.element.querySelector('.notification')).toBeNull();
});
