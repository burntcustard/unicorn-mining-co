import { elementFromHtml } from '../components/element';
import './ui.css';
import './notifications.css';
import { backdropBlur, hideUi } from './graphics';
import {
  mountNotifications,
  setToastNotificationsHidden,
} from './notifications';
import {
  playHoverSound,
  playNavigationSound,
  preloadSound,
  unlockAudio,
} from '../../audio/sound-loader';

export type Screen = {
  element: HTMLElement;
  update(): void;
  escape(): void;
  destroy(): void;
};

export const createScreen = (html: string) => {
  const element = elementFromHtml(html);
  const controller = new AbortController();

  return {
    element,
    signal: controller.signal,
    update() {},
    escape: () => ui.back(),
    destroy: () => controller.abort(),
  };
};

export const nextMenuTarget = ({
  group,
  direction,
  rows,
}: {
  group: ParentNode;
  direction: number;
  rows?: string;
}) => {
  const active = document.activeElement as HTMLElement;
  const selector = rows
    ? ':is(button, input, select):enabled'
    : 'button:enabled';
  let controls = [...group.querySelectorAll<HTMLElement>(selector)].filter(
    (control) => control.getClientRects().length,
  );

  if (rows) {
    const groups = Map.groupBy(
      controls,
      (control) => control.closest(rows) || control,
    );
    const current = groups.get(active?.closest(rows));
    // Bindings and paint swatches line up from the right, even on shorter rows.
    const column = current ? current.indexOf(active) - current.length : 0;

    controls = [...groups.values()].map((row) => {
      if (row === current) return active;
      return (
        row.find((control) => control.ariaCurrent === 'page') ||
        row.at(column) ||
        row[0]
      );
    });
  }

  const index = controls.indexOf(active);

  if (index < 0) return controls.at(direction > 0 ? 0 : -1);

  return controls[index + direction] || active;
};

const verticalDirection = (key: string) => {
  if (key === 'ArrowUp') return -1;
  return key === 'ArrowDown' ? 1 : 0;
};

export const focusMenuTarget = (
  target: HTMLElement | undefined,
  key: string,
) => {
  if (!target || target === document.activeElement) return;

  const play = () => {
    playNavigationSound(verticalDirection(key));
  };

  // Focus confirms the move before the docked focusin handler renders details.
  target.addEventListener('focus', play, { once: true });
  target.focus();
  target.removeEventListener('focus', play);
};

const root = document.querySelector<HTMLElement>('#ui');

mountNotifications(root);

const updateGraphics = () => {
  root.style.setProperty('--hud-opacity', hideUi ? '0' : '');
  setToastNotificationsHidden(hideUi);
  root.style.setProperty(
    '--ui-backdrop-filter',
    backdropBlur ? 'blur(4px)' : 'none',
  );
};

updateGraphics();
window.addEventListener('ui-graphics', updateGraphics);

const stack: Screen[] = [];

const notify = () => window.dispatchEvent(new Event('ui-navigation'));

const push = (screen: Screen) => {
  const previous = stack.at(-1);

  if (previous) previous.element.hidden = true;
  stack.push(screen);
  root.append(screen.element);
  screen.update();
  notify();
};

const back = () => {
  const entry = stack.pop();

  if (!entry) return;
  entry.destroy();
  entry.element.remove();
  const previous = stack.at(-1);

  if (previous) {
    previous.element.hidden = false;
    previous.update();
  }

  notify();
};

const clear = () => {
  while (stack.length) back();
};

root.oncommand = (event) => {
  const { command } = event as CommandEvent;

  if (command === '--back') stack.at(-1)?.escape();
};

const prepareActivation = (event: KeyboardEvent | PointerEvent) => {
  if (!stack.length || event.defaultPrevented) return;

  if (event instanceof KeyboardEvent) {
    if (event.key !== 'Enter' && event.key !== ' ') return;

    if (event.repeat && event.composedPath()[0] instanceof HTMLButtonElement) {
      event.preventDefault();
      return;
    }
  }

  if (event.isTrusted) {
    void unlockAudio()?.catch(() => {});

    void preloadSound().catch(() => {});
  }
};

root.addEventListener('pointerdown', prepareActivation);
root.addEventListener('keydown', prepareActivation);

root.addEventListener('pointerover', (event) => {
  const target = event.composedPath()[0];

  if (
    event.pointerType === 'touch' ||
    event.buttons ||
    !(target instanceof Element)
  ) {
    return;
  }

  const selector = 'button, input, select, textarea';
  const control = target.closest(selector);
  const related = event.relatedTarget;

  if (
    !control ||
    control.matches(':disabled, .chat-panel input') ||
    (related instanceof Element && related.closest(selector) === control)
  ) {
    return;
  }

  playHoverSound();
});

window.addEventListener('keydown', (event) => {
  if (event.key === 'Tab') root.classList.remove('ui-arrow-navigation');

  if (event.key === 'F6') {
    const dismiss = root.querySelector<HTMLButtonElement>(
      '.toast-notifications:not([hidden]) > :last-child > .hud-notification-dismiss',
    );

    if (dismiss) {
      event.preventDefault();
      dismiss.focus({ preventScroll: true });
    }
  }

  if (
    event.defaultPrevented ||
    event.altKey ||
    event.ctrlKey ||
    event.metaKey
  ) {
    return;
  }

  const vertical = verticalDirection(event.key);
  let direction = vertical;

  if (event.key === 'ArrowRight') {
    direction = 1;
  } else if (event.key === 'ArrowLeft') {
    direction = -1;
  }

  const screen = stack.at(-1)?.element;

  if (!direction || !screen) return;
  const focused = screen.querySelector<HTMLElement>(':focus');

  if (
    focused?.matches('select') &&
    (!CSS.supports('selector(:open)') || focused.matches(':open'))
  ) {
    return;
  }

  if (
    focused &&
    !focused.matches('button') &&
    (!vertical ||
      event.shiftKey ||
      event.isComposing ||
      !focused.matches('input, select'))
  ) {
    return;
  }

  const group =
    focused?.closest(
      vertical ? 'dialog' : 'nav, #controls-panel, [data-action-group], dialog',
    ) ||
    (!focused && screen.querySelector('nav')) ||
    screen;

  const target = nextMenuTarget({
    group,
    direction,
    rows: vertical ? '.ui-tabs, [data-action-group]' : undefined,
  });

  if (!target) return;
  event.preventDefault();
  root.classList.add('ui-arrow-navigation');

  focusMenuTarget(target, event.key);
});

export const ui = {
  element: root,
  push,
  back,
  clear,
  get current() {
    return stack.at(-1);
  },
};
