import '../../src/client/style.css';
import '../../src/client/ui/dom/hud.css';

document.body.insertAdjacentHTML(
  'beforeend',
  '<canvas id="canvas"></canvas><div id="ui" class="hud ui-surface"></div>',
);
await document.fonts.load('16px Gemetric');
