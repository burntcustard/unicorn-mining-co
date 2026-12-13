import { MainMenu } from '../components/main-menu';
import { createScreen } from './ui';
import { playerIdStorageKey, verifyIdentity, type Identity } from './identity';
import { fontText } from '../../utilities/font-text';
import { preloadSound } from '../../audio/sound-loader';

export const createMainMenu = ({
  running,
  identity,
  onPlay,
  onPrepare,
  onNavigate,
}: {
  running: boolean;
  identity?: Identity;
  onPlay: () => Promise<void>;
  onPrepare: () => Promise<unknown>;
  onNavigate: (destination: string) => Promise<void>;
}) => {
  const screen = createScreen(MainMenu(running));
  const play =
    screen.element.querySelector<HTMLButtonElement>('[command="--play"]');

  screen.escape = () => {
    if (running) play.click();
  };

  screen.element.oncommand = async (event) => {
    const { command, source } = event as CommandEvent;
    const button = source as HTMLButtonElement;

    button.disabled = true;

    try {
      if (button === play) {
        cancelPreview();
        await onPlay();
      } else {
        await onNavigate(command.slice(2));
      }
    } catch {
      /* Leave the menu available if a chunk cannot load. */
    } finally {
      button.disabled = false;

      if (button === play) schedulePreview();
    }
  };

  const playerId = localStorage.getItem(playerIdStorageKey);

  let shipPreview: ReturnType<
    (typeof import('./ship-preview'))['default']['createShipPreview']
  >;

  const showPreview = async (identity?: Identity) => {
    const { default: preview } = await import('./ship-preview');

    if (screen.signal.aborted) return;
    screen.element.querySelector<HTMLElement>('.ui-preview').hidden = false;
    const firstPreview = !shipPreview;

    shipPreview ||= preview.createShipPreview(
      screen.element.querySelector('canvas'),
    );
    shipPreview.update(identity?.[2]);

    if (firstPreview && !running) {
      // The preview's draw is already queued. Let that frame paint before
      // fetching and executing the remaining gameplay code.
      requestAnimationFrame(() => {
        setTimeout(() => {
          if (screen.signal.aborted) return;

          void onPrepare().catch(() => {
            /* Leave the menu usable if background preparation fails. */
          });
        });
      });
    }

    if (!identity) return;
    screen.element.querySelector<HTMLElement>('.ui-pilot').hidden =
      !identity[0];
    screen.element.querySelector('[data-pilot]').textContent = fontText(
      identity[0],
    );

    try {
      localStorage.setItem(
        'unicorn-preview',
        JSON.stringify([playerId, identity]),
      );
    } catch {
      /* The current preview works without storage. */
    }
  };

  const loadPreview = async () => {
    if (identity || !playerId) {
      return showPreview(identity);
    }

    try {
      const saved = JSON.parse(
        localStorage.getItem('unicorn-preview') || 'null',
      );

      if (saved?.[0] === playerId) await showPreview(saved[1]);
    } catch {
      /* Ignore an old or invalid preview and fetch the saved ship. */
    }

    if (screen.signal.aborted) return;

    // An uncached identity must not hold the preview or preparation behind HTTP.
    if (!shipPreview) await showPreview();
    await showPreview(await verifyIdentity(playerId, screen.signal));
  };

  let previewFrame = 0;
  let previewTimer = 0;
  let previewRequested = false;
  let previewLoaded = false;

  const cancelPreview = () => {
    cancelAnimationFrame(previewFrame);
    clearTimeout(previewTimer);
  };

  const schedulePreview = () => {
    cancelPreview();

    if (
      previewRequested ||
      previewLoaded ||
      screen.signal.aborted ||
      screen.element.hidden ||
      play.disabled
    ) {
      return;
    }

    previewFrame = requestAnimationFrame(() => {
      previewTimer = window.setTimeout(() => {
        previewRequested = true;

        void preloadSound().catch(() => {});

        void loadPreview()
          .then(() => {
            previewLoaded = true;
          })
          .catch(() => {
            /* Keep any cached preview; a later navigation can retry. */
          })
          .finally(() => {
            previewRequested = false;
          });
      });
    });
  };

  window.addEventListener('ui-navigation', schedulePreview, {
    signal: screen.signal,
  });

  const destroy = screen.destroy;

  screen.destroy = () => {
    destroy();
    cancelPreview();
    shipPreview?.destroy();
  };

  return screen;
};
