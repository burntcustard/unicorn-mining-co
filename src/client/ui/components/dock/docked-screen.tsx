import { LaunchDialog } from '../dialogs/launch-dialog';
import { RenameDialog } from '../dialogs/rename-dialog';
import { DockInspector } from './dock-inspector';
import { DockInstruments } from './dock-instruments';
import { DockSidebar } from './dock-sidebar';

export const DockedScreen = () => (
  <div
    id="dock"
    class="dock-screen pt-7 pb-4 ui-surface ui-backdrop h-full grid"
  >
    <header class="dock-header flex items-center justify-between">
      <div class="flex items-center gap-6">
        <canvas class="dock-station-icon" width="96" height="96" />
        <div class="ui-heading-pair grid">
          <h1 class="text-lg uppercase" data-station />
          <span class="uppercase text-muted text-sm">Docked</span>
        </div>
      </div>
      <nav class="ui-tabs uppercase flex">
        {['Overview', 'Outfitting', 'Trade', 'Hangar', 'Missions']
          .map((label) => (
            <button
              commandfor="dock"
              command="--tab"
              class="ui-tab"
              value={label.toLowerCase()}
            >
              {label}
            </button>
          ))
          .join('')}
      </nav>
      <div class="ui-credits ui-heading-pair grid text-right text-outline">
        <span class="uppercase text-color text-sm">Available unicredits</span>
        <div class="text-lg" data-balance />
      </div>
    </header>
    <div class="dock-workspace mb-4">
      <h2
        class="dock-summary flex items-center text-xl uppercase"
        data-ship-name
      />
      <DockSidebar />
      <div class="ui-scroll" data-trade-stock hidden>
        <h2 class="uppercase">Buy from market</h2>
        <div data-stock-items />
      </div>
      <div class="dock-center grid gap-3">
        <span class="uppercase text-muted text-sm" data-fitting-preview hidden>
          Fitting preview
        </span>
        <canvas class="dock-preview h-full" />
        <DockInstruments />
      </div>
      <DockInspector />
    </div>
    <footer class="dock-footer flex items-center justify-between gap-2 text-muted text-sm">
      <div class="items-center flex-wrap gap-2">
        <button
          commandfor="dock"
          command="--launch"
          class="ui-control uppercase"
        >
          <kbd>Esc</kbd>
          <span data-back-label aria-live="polite">
            Launch
          </span>
          <canvas class="dock-launch-icon ui-icon" />
        </button>
        <p data-launch-unavailable hidden>
          Unavailable - no ship
        </p>
        <p data-queue-notice hidden>
          You’ll launch automatically.
        </p>
      </div>
      <div class="items-center gap-8 uppercase">
        <span class="ui-control">
          <span class="gap-1 flex items-center">
            <kbd>↑</kbd>
            <kbd>↓</kbd>
            <kbd>←</kbd>
            <kbd>→</kbd>
          </span>
          Navigate
        </span>
        <span class="ui-control">
          <span class="gap-1 flex items-center">
            <kbd>Enter</kbd>
            <kbd>Space</kbd>
          </span>
          Select
        </span>
      </div>
    </footer>
    <LaunchDialog />
    <RenameDialog />
    <dialog id="ship-sale-dialog" class="ui-card" />
  </div>
);
