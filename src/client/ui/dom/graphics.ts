// Fixed positions also keep preferences stable across minified releases.
export const graphics: [boolean, boolean, boolean, number] = [
  true,
  true,
  true,
  1,
];

export const resolutions = [0.5, 0.75, 1, 1.5, 2];

export const restoreGraphics = () => {
  try {
    const saved = JSON.parse(
      localStorage.getItem('unicorn-graphics') || 'null',
    );

    if (Array.isArray(saved)) {
      for (let i = 0; i < 3; i++) {
        if (typeof saved[i] === 'boolean') graphics[i] = saved[i];
      }

      const resolution = saved[3];

      if (resolutions.includes(resolution)) graphics[3] = resolution;
    }
  } catch {
    /* Storage may be unavailable; defaults still work. */
  }
};

restoreGraphics();

export let backdropBlur = true;
export let nativeHud = true;
export let hideUi = false;
export let rendererPreference = 'canvas';

try {
  backdropBlur = localStorage.getItem('unicorn-backdrop-blur') !== 'false';
  nativeHud = localStorage.getItem('unicorn-native-hud') !== 'false';
  hideUi = localStorage.getItem('unicorn-hide-ui') === 'true';

  if (localStorage.getItem('unicorn-renderer') === 'webgl') {
    rendererPreference = 'webgl';
  }
} catch {
  /* Use the defaults when storage is unavailable. */
}

// The active canvas context is fixed until the page reloads.
export const useWebGL = rendererPreference === 'webgl';

const persist = (key: string, value: boolean | string) => {
  try {
    localStorage.setItem(key, String(value));
  } catch {
    /* Apply for this visit. */
  }

  if (key !== 'unicorn-renderer') {
    window.dispatchEvent(new Event('ui-graphics'));
  }
};

export const saveGraphics = () =>
  persist('unicorn-graphics', JSON.stringify(graphics));

export const saveBackdropBlur = (value: boolean) => {
  backdropBlur = value;
  persist('unicorn-backdrop-blur', value);
};

export const saveNativeHud = (value: boolean) => {
  nativeHud = value;
  persist('unicorn-native-hud', value);
};

export const saveHideUi = (value: boolean) => {
  hideUi = value;
  persist('unicorn-hide-ui', value);
};

export const saveRenderer = (value: string) => {
  rendererPreference = value;
  persist('unicorn-renderer', value);
};
