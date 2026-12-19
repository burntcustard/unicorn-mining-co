import { playSound } from '../../audio/sound-loader';
import {
  Notification,
  type NotificationOptions,
} from '../components/notification';

const countdowns = new WeakMap<Element, Animation>();
const expandedClass = 'toast-notifications-expanded';
const visibleSelector = ':nth-last-child(-n+3)';
const preparingClass = 'hud-notification-preparing';
let toastNotifications: HTMLElement;
let exits: HTMLElement;
let centerNotifications: HTMLElement;
let toastObserver: ResizeObserver;
let hovered = false;
let touchExpanded = false;

const container = (className: string) =>
  Object.assign(document.createElement('div'), { className });

const cancelCountdown = (panel: Element) => {
  countdowns.get(panel)?.cancel();
  countdowns.delete(panel);
};

const layoutToastNotifications = () => {
  if (toastNotifications.hidden || !toastNotifications.firstElementChild) {
    return;
  }

  const visible = Array.from(
    toastNotifications.querySelectorAll<HTMLElement>(
      `:scope > ${visibleSelector}`,
    ),
    (panel) => ({ panel, height: panel.offsetHeight }),
  ).reverse();
  let offset = 0;

  for (const { panel, height } of visible) {
    panel.style.setProperty('--toast-height', `${height}px`);
    panel.style.setProperty('--toast-offset', `${offset}px`);
    offset += height;
  }

  toastNotifications.style.setProperty(
    '--toast-front-height',
    `${visible[0].height}px`,
  );
  toastNotifications.style.setProperty('--toast-total-height', `${offset}px`);
  toastNotifications.style.setProperty(
    '--toast-older-count',
    String(visible.length - 1),
  );

  const preparing = toastNotifications.querySelectorAll(`.${preparingClass}`);

  if (!preparing.length) return;

  // Resolve wrapped card sizes before enabling the entrance transition.
  preparing[0].getBoundingClientRect();
  preparing.forEach((panel) => panel.classList.remove(preparingClass));
};

const syncToastNotifications = () => {
  const newest = toastNotifications.lastElementChild;
  const visible = newest !== null && !toastNotifications.hidden;

  if (!visible) hovered = false;

  if (!visible || toastNotifications.childElementCount < 2) {
    touchExpanded = false;
  }

  const expanded =
    visible &&
    (hovered ||
      touchExpanded ||
      toastNotifications.matches(':has(.hud-notification-dismiss:focus)'));

  toastNotifications.classList.toggle(expandedClass, expanded);

  for (const panel of toastNotifications.children as HTMLCollectionOf<HTMLElement>) {
    panel.inert =
      !panel.matches(visibleSelector) || (!expanded && panel !== newest);

    const countdown = countdowns.get(panel);

    if (expanded && countdown?.playState === 'running') countdown.pause();

    if (!expanded && countdown?.playState === 'paused') countdown.play();
  }

  layoutToastNotifications();
};

const retireToastNotification = (panel: HTMLElement) => {
  toastObserver.unobserve(panel);

  if (toastNotifications.hidden || !panel.matches(visibleSelector)) {
    return panel.remove();
  }

  const { left, top } = panel.getBoundingClientRect();
  const panelStyle = getComputedStyle(panel);
  const { opacity } = panelStyle;
  const flash = panelStyle.getPropertyValue('--notification-flash');
  const {
    height: shellHeight,
    insetInlineStart,
    borderTopColor,
  } = getComputedStyle(panel, '::before');
  const bar = panel.querySelector<HTMLElement>('.hud-notification-countdown');

  for (const child of panel.children as HTMLCollectionOf<HTMLElement>) {
    child.style.opacity = getComputedStyle(child).opacity;
  }

  if (bar) {
    bar.style.scale = getComputedStyle(bar).scale;
  }

  panel.style.inset = `${top}px auto auto ${left}px`;
  panel.style.opacity = opacity;
  panel.style.setProperty('--toast-shell-height', shellHeight);
  panel.style.setProperty('--toast-inset', insetInlineStart);
  panel.style.setProperty('--ui-line', borderTopColor);
  panel.style.setProperty('--notification-flash', flash);

  // Keep departing toasts out of the hover area.
  exits.append(panel);

  panel.addEventListener('animationend', (event) => {
    if (event.animationName === 'hud-notification-disappear') panel.remove();
  });
};

export const mountNotifications = (root: HTMLElement) => {
  toastNotifications = container('toast-notifications');
  toastObserver = new ResizeObserver(layoutToastNotifications);
  exits = container('hud-notification-exits');
  centerNotifications = container('center-notifications');
  exits.inert = true;
  root.append(toastNotifications, exits, centerNotifications);

  for (const type of ['pointerenter', 'pointerleave'] as const) {
    toastNotifications.addEventListener(type, (event) => {
      if (event.pointerType === 'touch') return;
      hovered = type === 'pointerenter';
      syncToastNotifications();
    });
  }

  toastNotifications.addEventListener('focusin', syncToastNotifications);
  toastNotifications.addEventListener('focusout', () =>
    requestAnimationFrame(syncToastNotifications),
  );

  root.ownerDocument.addEventListener(
    'pointerdown',
    (event) => {
      if (touchExpanded && !event.composedPath().includes(toastNotifications)) {
        touchExpanded = false;
        syncToastNotifications();
      }
    },
    { capture: true },
  );
};

export const setToastNotificationsHidden = (hidden: boolean) => {
  toastNotifications.hidden = hidden;

  if (hidden) exits.replaceChildren();
  syncToastNotifications();
};

export const clearNotifications = () => {
  toastObserver.disconnect();

  for (const container of [toastNotifications, centerNotifications]) {
    for (const panel of container.children) cancelCountdown(panel);
    container.replaceChildren();
  }

  exits.replaceChildren();
  syncToastNotifications();
};

export const showNotification = (options: NotificationOptions) => {
  if (!toastNotifications) return () => {};

  const { centered } = options;
  const panel = Notification(options);

  const dismiss = () => {
    if (panel.parentElement === toastNotifications) {
      retireToastNotification(panel);
      syncToastNotifications();
    } else if (panel.parentElement === centerNotifications) {
      panel.remove();
    }

    cancelCountdown(panel);
  };

  panel.oncommand = (event) => {
    const { command } = event as CommandEvent;

    if (command === '--dismiss') {
      playSound('notification-dismiss');
      return dismiss();
    }

    touchExpanded = !touchExpanded;
    syncToastNotifications();
  };

  const bar = panel.querySelector('.hud-notification-countdown');

  if (bar) {
    const animation = bar.animate(
      { scale: ['1 1', '0 1'] },
      {
        // Quoted keys preserve the browser's names in the production build.
        ['duration']: 10000,
        ['delay']: centered || toastNotifications.hidden ? 0 : 200,
        fill: 'both',
      },
    );

    animation.onfinish = dismiss;
    countdowns.set(panel, animation);
  }

  if (centered) {
    const previous = centerNotifications.firstElementChild;

    if (previous) cancelCountdown(previous);
    centerNotifications.replaceChildren(panel);
  } else {
    panel.classList.add(preparingClass);
    toastNotifications.append(panel);
    toastObserver.observe(panel);
    syncToastNotifications();
  }

  return dismiss;
};
