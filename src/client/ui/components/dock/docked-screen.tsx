import { DockInspector } from './dock-inspector';
import { DockInstruments } from './dock-instruments';
import { DockSidebar } from './dock-sidebar';

export const DockedScreen = () => (
  <div class="dock-screen pt-7 px-10 pb-4 ui-surface ui-backdrop h-full grid">
    <header class="dock-header flex items-center justify-between gap-6">
      <div class="flex items-center gap-6">
        <span class="dock-station-icon" />
        <div class="ui-heading-pair grid">
          <h1 class="text-lg uppercase" data-station />
          <span class="uppercase text-muted text-sm">Docked</span>
        </div>
      </div>
      <nav class="ui-tabs h-full gap-6 uppercase flex">
        <button class="ui-tab" data-tab="overview" aria-current="page">
          Overview
        </button>
        <button class="ui-tab" data-tab="outfitting">
          Outfitting
        </button>
        <button class="ui-tab" data-tab="trade">
          Trade
        </button>
        <button class="ui-tab" data-tab="hangar">
          Hangar
        </button>
      </nav>
      <div class="ui-credits ui-heading-pair grid text-right text-outline">
        <span class="uppercase text-color text-sm">Available unicredits</span>
        <div class="text-lg" data-balance />
      </div>
    </header>
    <div class="dock-workspace grid mb-4">
      <h2
        class="dock-summary flex items-center text-xl uppercase"
        data-ship-name
      />
      <DockSidebar />
      <div class="ui-scroll" data-trade-stock hidden>
        <h2 class="uppercase">Buy from market</h2>
        <div data-stock-items role="group" />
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
    <footer class="dock-footer flex items-center justify-between text-muted text-sm">
      <button class="ui-control uppercase" data-launch>
        <kbd>Esc</kbd>
        <span data-back-label>Launch</span>
        <canvas class="dock-launch-icon ui-icon" />
      </button>
      <p class="ml-3 mr-auto" data-launch-unavailable hidden>
        Unavailable - no ship
      </p>
      <div class="flex items-center gap-8 uppercase">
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
  </div>
);
