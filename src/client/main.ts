import { playSound } from './audio/sound-loader';
import { checkForUpdate } from './network/version';
import { ui } from './ui/dom/ui';
import { createMainMenu } from './ui/dom/main-menu';
import { graphics, restoreGraphics } from './ui/dom/graphics';

window.addEventListener('ui-graphics', restoreGraphics);
window.addEventListener('vite:preloadError', checkForUpdate);

type Gameplay = (typeof import('./gameplay'))['default'];
let gameplay: Gameplay;
const canvas = document.querySelector<HTMLCanvasElement>('#canvas')!;
const skyCanvas =
  document.querySelector<HTMLCanvasElement>('#background-canvas')!;

const loadGameplay = async () =>
  (gameplay ||= (await import('./gameplay')).default);

const renderSky = () => {
  if (gameplay) return;
  const resolution = graphics[3] * (devicePixelRatio || 1);
  const width = Math.trunc(innerWidth * resolution);
  const height = Math.trunc(innerHeight * resolution);

  if (skyCanvas.width !== width || skyCanvas.height !== height) {
    skyCanvas.width = canvas.width = width;
    skyCanvas.height = canvas.height = height;
  }

  const background = (
    globalThis as typeof globalThis & {
      background: {
        renderBackground: (
          canvas: HTMLCanvasElement,
          ctx: CanvasRenderingContext2D,
          scale: number,
        ) => void;
      };
    }
  ).background;

  background.renderBackground(
    skyCanvas,
    skyCanvas.getContext('2d')!,
    (Math.min(innerWidth, innerHeight) / 1080) * resolution,
  );
};

window.addEventListener('resize', renderSky);
window.addEventListener('ui-graphics', renderSky);

const navigate = async (destination: string) => {
  const menu = ui.current;
  const { default: screens } = await import('./ui/dom/menu-screens');

  if (ui.current !== menu) return;

  if (destination === 'settings') ui.push(screens.createSettings());

  if (destination === 'credits') ui.push(screens.createCredits());

  if (destination === 'saves') ui.push(screens.createSaves());
};

const showMainMenu = () => {
  if (gameplay?.running) playSound('main-menu-open');

  ui.push(
    createMainMenu({
      running: Boolean(gameplay?.running),
      identity: gameplay?.running ? gameplay.identityPreview() : undefined,
      onNavigate: async (destination) => {
        if (destination === 'disconnect') {
          gameplay.leaveWorld();
          ui.clear();
          showMainMenu();
        } else {
          await navigate(destination);
        }
      },
      onPrepare: loadGameplay,
      onPlay: async () => {
        const menu = ui.current;
        const game = await loadGameplay();
        const profile = await game.prepareProfile();

        if (ui.current !== menu) return;

        if (!profile) {
          const { default: screens } = await import('./ui/dom/menu-screens');

          if (ui.current !== menu) return;

          ui.push(
            screens.createProfile({
              onSave: async (displayName) => {
                await game.createProfile(displayName);
                await game.start();
                playSound('main-menu-close');
                ui.clear();
              },
            }),
          );

          return;
        }

        await game.start();
        playSound('main-menu-close');
        ui.clear();
      },
    }),
  );
};

window.addEventListener('keydown', (event) => {
  // A held key repeats; only a fresh press should take another step.
  if (
    event.key !== 'Escape' ||
    event.repeat ||
    document.querySelector('dialog[open]')
  ) {
    return;
  }

  event.preventDefault();

  if (ui.current) {
    ui.current.escape();
  } else if (gameplay?.running) {
    showMainMenu();
  }
});

showMainMenu();
renderSky();
