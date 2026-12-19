import { ui, type Screen } from './ui';
import { type Ship } from '../../objects/ship';

type DockedModule = (typeof import('./docked'))['default'];
let loaded: DockedModule;
let loading: Promise<void>;
let dockedScreen: Screen;
let wanted = false;

const open = () => {
  if (!wanted || ui.current || !loaded) return;
  dockedScreen = loaded.createDocked();
  ui.push(dockedScreen);
};

export const preloadDockedUi = () =>
  (loading ||= import('./docked')
    .then(({ default: module }) => {
      loaded = module;
      open();
    })
    .catch(() => {
      loading = undefined;
    }));

export const syncDockedUi = ({
  ship,
  confirmedDock,
  available,
}: {
  ship: Ship;
  confirmedDock: number | undefined;
  available: boolean;
}) => {
  // Predicted contact can disappear on the next frame after reconciliation.
  wanted =
    available && Boolean(confirmedDock) && ship.dockedTo === confirmedDock;

  if (!wanted && dockedScreen && ui.current === dockedScreen) {
    ui.back();
    dockedScreen = undefined;
  }

  if (!wanted || ui.current) return;

  if (loaded) {
    open();
  } else {
    void preloadDockedUi();
  }
};
