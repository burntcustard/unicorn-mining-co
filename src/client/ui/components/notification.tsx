import { colors } from '../../../specs/colors';
import { elementFromHtml, escapeText } from './element';
import type { Shades } from '../../types';

export type NotificationOptions = {
  heading: string | Text;
  surtitle?: string;
  description?: string;
  creditChange?: number;
  type: 'success' | 'warning' | 'alert' | 'info';
  shades?: Shades;
  centered?: boolean;
  countdown?: boolean;
  dismissible?: boolean;
};

const notificationStyles = new Map([
  ['success', { shades: colors.green, symbol: '☑' }],
  ['warning', { shades: colors.orange, symbol: '⚠' }],
  ['alert', { shades: colors.red, symbol: '⊗' }],
  ['info', { shades: colors.white, symbol: '🛈' }],
] as const);

export const Notification = ({
  heading,
  surtitle,
  description,
  creditChange,
  type,
  centered,
  countdown = !centered,
  dismissible = !centered,
  shades,
}: NotificationOptions) => {
  const { shades: defaultShades, symbol } = notificationStyles.get(type)!;
  const [, middle, bright] = shades ?? defaultShades;
  let creditColor = '';

  if (creditChange) {
    creditColor = creditChange > 0 ? ' text-green' : ' text-orange';
  }

  const panel = elementFromHtml(
    <div
      style={`--notification-middle-color:${middle};--notification-bright-color:${bright}`}
      class={`notification ${type} ui-surface${centered ? ' ui-card' : ''}`}
    >
      <div class="hud-notification-content">
        {surtitle && (
          <>
            <span class="hud-notification-surtitle">
              {escapeText(surtitle)}
            </span>{' '}
          </>
        )}
        <h3 />
        {creditChange !== undefined && (
          <span class={`hud-notification-credits${creditColor}`}>
            {creditChange > 0 && '+'}
            {(creditChange || 0).toLocaleString('en-US')}$
          </span>
        )}
        {description && <p>{escapeText(description)}</p>}
      </div>
      <div class="hud-notification-icon">{symbol}</div>
      {dismissible && (
        <button command="--dismiss" class="hud-notification-dismiss">
          <span>×</span>
        </button>
      )}
      {countdown && <div class="hud-notification-countdown" />}
      {!centered && (
        <button
          command="--expand"
          class="hud-notification-expand"
          tabindex="-1"
        >
          ⌃
        </button>
      )}
    </div>,
  );

  panel.querySelectorAll('button').forEach((button) => {
    button.commandForElement = panel;
  });

  // The HUD keeps a live text node for changing ammunition counts.
  panel.querySelector('h3').append(heading);
  return panel;
};
