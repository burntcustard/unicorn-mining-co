import { colors } from '../../../specs/colors';
import { type Shades } from '../../types';

type NotificationOptions = {
  heading: string | Text;
  surtitle?: string;
  description?: string;
  creditChange?: number;
  type: 'success' | 'warning' | 'alert' | 'info';
  shades?: Shades;
  placement?: 'stack' | 'center';
  countdown?: boolean;
  dismissible?: boolean;
};

const notificationStyles = new Map([
  ['success', { shades: colors.green, symbol: '☑' }],
  ['warning', { shades: colors.orange, symbol: '⚠' }],
  ['alert', { shades: colors.red, symbol: '⊗' }],
  ['info', { shades: colors.white, symbol: '🛈' }],
] as const);

const countdowns = new WeakMap<Element, Animation>();
const expandedClass = 'toast-notifications-expanded';
const visibleSelector = ':nth-last-child(-n+3)';
const preparingClass = 'hud-notification-preparing';
let stack: HTMLElement;
let exits: HTMLElement;
let centered: HTMLElement;
let stackObserver: ResizeObserver;

const makeElement = <Tag extends keyof HTMLElementTagNameMap>(
  tag: Tag,
  className: string,
  textContent = '',
) => Object.assign(document.createElement(tag), { className, textContent });

const cancelCountdown = (panel: Element) => {
  countdowns.get(panel)?.cancel();
  countdowns.delete(panel);
};

const layoutStack = () => {
  if (stack.hidden || !stack.firstElementChild) return;

  const visible = Array.from(
    stack.querySelectorAll<HTMLElement>(`:scope > ${visibleSelector}`),
    (panel) => ({ panel, height: panel.offsetHeight }),
  ).reverse();
  let offset = 0;

  for (const { panel, height } of visible) {
    panel.style.setProperty('--toast-height', `${height}px`);
    panel.style.setProperty('--toast-offset', `${offset}px`);
    offset += height;
  }

  stack.style.setProperty('--toast-front-height', `${visible[0].height}px`);
  stack.style.setProperty('--toast-total-height', `${offset}px`);
  stack.style.setProperty('--toast-older-count', String(visible.length - 1));

  const preparing = stack.querySelectorAll(`.${preparingClass}`);

  if (!preparing.length) return;

  // Resolve wrapped card sizes before enabling the entrance transition.
  preparing[0].getBoundingClientRect();
  preparing.forEach((panel) => panel.classList.remove(preparingClass));

  for (const panel of preparing) {
    const countdown = countdowns.get(panel);

    if (!countdown || countdown.playState === 'finished') continue;
    const entrance = panel
      .getAnimations()
      .find(
        (animation) =>
          animation instanceof CSSTransition &&
          animation.transitionProperty === '--toast-entering',
      );

    if (!entrance) continue;
    // Hold the remaining time while hover continues to control pause and play.
    countdown.playbackRate = 0;

    const release = () => {
      if (countdowns.get(panel) === countdown) countdown.playbackRate = 1;
    };

    void entrance.finished.then(release, release);
  }
};

const syncStack = (expand?: boolean) => {
  const wasExpanded = stack.classList.contains(expandedClass);
  const newest = stack.lastElementChild;
  const expanded = (expand ?? wasExpanded) && !stack.hidden && newest !== null;
  const collapsed = wasExpanded && !expanded;

  stack.classList.toggle(expandedClass, expanded);

  for (const panel of stack.children as HTMLCollectionOf<HTMLElement>) {
    panel.inert =
      !panel.matches(visibleSelector) || (!expanded && panel !== newest);

    const countdown = countdowns.get(panel);

    if (expanded && countdown?.playState === 'running') countdown.pause();

    if (collapsed && countdown?.playState === 'paused') countdown.play();
  }

  layoutStack();
};

const retireStackNotification = (panel: HTMLElement) => {
  stackObserver.unobserve(panel);

  if (stack.hidden || !panel.matches(visibleSelector)) {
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
    bar.style.scale =
      countdowns.get(panel)?.playState === 'finished'
        ? '0 1'
        : getComputedStyle(bar).scale;
  }

  panel.style.inset = `${top}px auto auto ${left}px`;
  panel.style.opacity = opacity;
  panel.style.setProperty('--toast-shell-height', shellHeight);
  panel.style.setProperty('--toast-inset', insetInlineStart);
  panel.style.setProperty('--ui-line', borderTopColor);
  panel.style.setProperty('--notification-flash', flash);

  // Keep the departing card out of the live stack and its hover area.
  exits.append(panel);

  panel.addEventListener('animationend', (event) => {
    if (event.animationName === 'hud-notification-disappear') panel.remove();
  });
};

export const mountNotifications = (root: HTMLElement) => {
  stack = makeElement('div', 'toast-notifications');
  stackObserver = new ResizeObserver(layoutStack);
  exits = makeElement('div', 'hud-notification-exits');
  centered = makeElement('div', 'center-notifications');
  exits.inert = true;
  root.append(stack, exits, centered);

  stack.addEventListener('pointerenter', (event) => {
    if (event.pointerType !== 'touch') syncStack(true);
  });

  stack.addEventListener('pointerleave', (event) => {
    if (event.pointerType !== 'touch') syncStack(false);
  });
};

export const setNotificationStackHidden = (hidden: boolean) => {
  stack.hidden = hidden;

  if (hidden) exits.replaceChildren();
  syncStack();
};

export const clearNotifications = () => {
  for (const panel of [...stack.children, ...centered.children]) {
    cancelCountdown(panel);
  }

  stackObserver.disconnect();
  stack.replaceChildren();
  exits.replaceChildren();
  centered.replaceChildren();
  stack.classList.remove(expandedClass);
};

export const showNotification = ({
  heading,
  surtitle,
  description,
  creditChange,
  type,
  shades,
  placement = 'stack',
  countdown = placement === 'stack',
  dismissible = placement === 'stack',
}: NotificationOptions) => {
  if (!stack) return () => {};

  const { shades: defaultShades, symbol } = notificationStyles.get(type)!;
  const [, middle, bright] = shades ?? defaultShades;
  const panel = makeElement('div', `notification ${type} ui-surface ui-card`);
  const content = makeElement('div', 'hud-notification-content');
  const title = document.createElement('h3');
  const icon = makeElement('div', 'hud-notification-icon', symbol);

  panel.style.setProperty('--notification-middle-color', middle);
  panel.style.setProperty('--notification-bright-color', bright);

  if (surtitle) {
    content.append(
      makeElement('span', 'hud-notification-surtitle', surtitle),
      ' ',
    );
  }

  title.append(heading);
  content.append(title);

  if (creditChange !== undefined) {
    const gained = creditChange > 0;
    const amount = makeElement(
      'span',
      'hud-notification-credits',
      `${gained ? '+' : ''}${(creditChange || 0).toLocaleString('en-US')}$`,
    );

    if (creditChange) {
      amount.classList.add(gained ? 'text-green' : 'text-orange');
    }

    content.append(amount);
  }

  if (description) {
    const detail = document.createElement('p');

    detail.textContent = description;
    content.append(detail);
  }

  icon.setAttribute('aria-hidden', 'true');
  panel.append(content, icon);

  const dismiss = () => {
    if (panel.parentElement === stack) {
      retireStackNotification(panel);
      syncStack();
    } else if (panel.parentElement === centered) {
      panel.remove();
    }

    cancelCountdown(panel);
  };

  if (dismissible) {
    const button = makeElement('button', 'hud-notification-dismiss', '×');

    button.setAttribute('type', 'button');
    button.setAttribute('aria-label', 'Dismiss');
    panel.addEventListener('click', dismiss);
    panel.append(button);
  }

  if (countdown) {
    const bar = makeElement('div', 'hud-notification-countdown');

    panel.append(bar);
    const animation = bar.animate({ scale: ['1 1', '0 1'] }, 10000);

    animation.onfinish = dismiss;
    countdowns.set(panel, animation);
  }

  if (placement === 'stack') {
    panel.classList.add(preparingClass);
    stack.append(panel);
    stackObserver.observe(panel);
    syncStack();
  } else {
    panel.setAttribute('role', type === 'alert' ? 'alert' : 'status');

    if (centered.firstElementChild) cancelCountdown(centered.firstElementChild);
    centered.replaceChildren(panel);
  }

  return dismiss;
};
