import '../../src/client/style.css';
import '../../src/client/ui/dom/hud.css';

// Test files can share a browser session. Reset storage before game imports
// read preferences and choose the renderer for this document.
localStorage.clear();
sessionStorage.clear();

document.body.insertAdjacentHTML(
  'beforeend',
  '<canvas id="canvas"></canvas><div id="ui" class="hud ui-surface"></div>',
);
await document.fonts.load('16px Gemetric');
