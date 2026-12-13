export default (
  <html lang="en-US">
    <head>
      <meta charset="UTF-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1.0" />
      <title>Unicorn Mining Co</title>
      <link
        rel="preload"
        href="/font/gemetric.woff2"
        as="font"
        type="font/woff2"
        crossorigin
      />
      <link rel="stylesheet" href="/src/client/style.css" />
    </head>
    <body>
      <canvas id="background-canvas" style="opacity: 0" />
      <canvas id="canvas" style="opacity: 0" />
      <div
        id="connection-status"
        hidden
        role="status"
        class="ui-surface ui-card text-center"
      >
        CONNECTING TO GAME...
      </div>
      <div id="ui" class="hud ui-surface" />
      <script type="module" src="src/client/background/background-boot.ts" />
      <script type="module" src="src/client/main.ts" />
    </body>
  </html>
);
