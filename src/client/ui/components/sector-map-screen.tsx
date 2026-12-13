export const SectorMapScreen = () => (
  <section class="sector-map-screen ui-surface ui-backdrop h-full grid px-10 pt-7 pb-4">
    <header class="sector-map-header flex items-center justify-between gap-6 uppercase">
      <h1 class="text-lg">Sector Map</h1>
      <div class="ui-heading-pair grid text-right" data-current-sector hidden>
        <span class="text-muted text-sm">Current sector</span>
        <strong class="sector-map-current text-outline text-lg" />
      </div>
    </header>
    <div class="sector-map-plot">
      <div class="sector-map-layout">
        <canvas />
        <div class="sector-map-dots" />
      </div>
      <p role="status">Loading sector map…</p>
    </div>
    <footer class="sector-map-footer flex flex-wrap items-center justify-between gap-3 text-muted text-sm uppercase">
      <button type="button" class="ui-control uppercase" data-close-sector-map>
        <kbd />
        <span>Close</span>
      </button>
      <div class="flex flex-wrap items-center gap-6">
        <span class="sector-map-sample flex items-center gap-2">Jump Gate</span>
        <span class="sector-map-sample sector-map-wormhole flex items-center gap-2">
          Discovered Wormhole
        </span>
      </div>
    </footer>
  </section>
);
