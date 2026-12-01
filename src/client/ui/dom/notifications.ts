import { colors } from '../../../specs/colors';

type NotificationOptions = {
  message: string | Text;
  type: 'success' | 'warning' | 'alert' | 'info';
  placement?: 'stack' | 'center';
  countdown?: boolean;
  dismissible?: boolean;
};

const countdownColors = {
  success: colors.green[2],
  warning: colors.orange[2],
  alert: colors.red[2],
  info: colors.cyan[2],
};

const countdowns = new WeakMap<Element, Animation>();
const expandedClass = 'toast-notifications-expanded';
const overflowClass = 'hud-notification-overflow';
const preparingClass = 'hud-notification-preparing';
let stack: HTMLElement;
let exits: HTMLElement;
let centered: HTMLElement;
let stackObserver: ResizeObserver;

const cancelCountdown = (panel: Element) => {
  countdowns.get(panel)?.cancel();
  countdowns.delete(panel);
};

const layoutStack = () => {
  if (stack.hidden || !stack.firstElementChild) return;

  const visible = [...stack.children].slice(-3).reverse() as HTMLElement[];
  const heights = visible.map((panel) => panel.offsetHeight);
  let offset = 0;

  visible.forEach((panel, index) => {
    panel.style.setProperty('--toast-height', `${heights[index]}px`);
    panel.style.setProperty('--toast-offset', `${offset}px`);
    offset += heights[index];
  });

  stack.style.setProperty('--toast-front-height', `${heights[0]}px`);
  stack.style.setProperty('--toast-total-height', `${offset}px`);
  stack.style.setProperty('--toast-older-count', String(visible.length - 1));

  const preparing = stack.querySelectorAll(`.${preparingClass}`);

  if (!preparing.length) return;

  // Resolve wrapped card sizes before enabling the entrance transition.
  preparing[0].getBoundingClientRect();
  preparing.forEach((panel) => panel.classList.remove(preparingClass));
};

const syncStack = (expand = stack.classList.contains(expandedClass)) => {
  const expanded = expand && !stack.hidden && Boolean(stack.lastElementChild);
  const collapsed = !expanded && stack.classList.contains(expandedClass);
  const panels = [...stack.children] as HTMLElement[];

  stack.classList.toggle(expandedClass, expanded);

  panels.forEach((panel, index) => {
    const overflow = index < panels.length - 3;

    panel.classList.toggle(overflowClass, overflow);
    panel.inert = overflow || (!expanded && panel !== stack.lastElementChild);

    const countdown = countdowns.get(panel);

    if (expanded && countdown?.playState === 'running') countdown.pause();

    if (collapsed && countdown?.playState === 'paused') countdown.play();
  });

  layoutStack();
};

const retireStackNotification = (panel: HTMLElement) => {
  stackObserver.unobserve(panel);

  if (stack.hidden || panel.classList.contains(overflowClass)) {
    return panel.remove();
  }

  const { left, top, width, height } = panel.getBoundingClientRect();
  const { opacity } = getComputedStyle(panel);
  const { height: shellHeight, insetInlineStart } = getComputedStyle(
    panel,
    '::before',
  );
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

  Object.assign(panel.style, {
    left: `${left}px`,
    top: `${top}px`,
    width: `${width}px`,
    height: `${height}px`,
    opacity,
  });

  panel.style.setProperty('--toast-shell-height', shellHeight);
  panel.style.setProperty('--toast-inset', insetInlineStart);

  // Keep the departing card out of the live stack and its hover area.
  exits.append(panel);
  panel.addEventListener('animationend', () => panel.remove(), { once: true });
};

export const mountNotifications = (root: HTMLElement) => {
  stack = document.createElement('div');
  stackObserver = new ResizeObserver(layoutStack);
  exits = document.createElement('div');
  centered = document.createElement('div');
  stack.className = 'toast-notifications';
  exits.className = 'hud-notification-exits';
  exits.inert = true;
  centered.className = 'center-notifications';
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
  for (const panel of stack.children) cancelCountdown(panel);
  stackObserver.disconnect();
  stack.replaceChildren();
  exits.replaceChildren();
  stack.classList.remove(expandedClass);
};

export const showNotification = ({
  message,
  type,
  placement = 'stack',
  countdown = placement === 'stack',
  dismissible = placement === 'stack',
}: NotificationOptions) => {
  if (!stack) return () => {};

  const panel = document.createElement('div');
  const text = document.createElement('span');

  panel.className = `notification ${type} ui-surface ui-card text-center uppercase`;
  text.append(message);
  panel.append(text);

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
    const button = document.createElement('button');

    button.setAttribute('type', 'button');
    button.className = 'hud-notification-dismiss text-lg';
    button.setAttribute('aria-label', 'Dismiss');
    button.textContent = '×';
    button.addEventListener('click', dismiss);
    panel.append(button);
  }

  if (countdown) {
    const bar = document.createElement('div');

    bar.className = 'hud-notification-countdown';
    bar.style.backgroundColor = countdownColors[type];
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
