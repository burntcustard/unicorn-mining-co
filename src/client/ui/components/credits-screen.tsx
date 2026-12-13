export const CreditsScreen = () => (
  <div class="ui-screen ui-surface ui-backdrop h-full grid">
    <div class="ui-panel ui-card grid gap-6">
      <header class="flex items-center justify-between gap-6 flex-wrap">
        <h2 class="uppercase text-xl" id="credits-heading">
          Credits
        </h2>
        <button commandfor="ui" command="--back" class="uppercase ui-button">
          Back
        </button>
      </header>
      <div class="ui-prose grid gap-4">
        <p>
          Unicorn Mining Co is a space mining game originally created for
          Js13kGames. Explore the asteroid fields, collect cargo, and make your
          ship your own.
        </p>
        <p>
          Created by <a href="mailto:burntcustard@gmail.com">burntcustard</a>.
          Get in touch with feedback, discoveries, and tales from your travels.
        </p>
        <h3 class="uppercase text-lg">Built with thanks to</h3>
        <ul class="uppercase">
          <li class="mb-2">
            <a
              href="https://straker.github.io/kontra/"
              target="_blank"
              rel="noreferrer"
            >
              Kontra.js
            </a>
          </li>
          <li class="mb-2">
            <a
              href="https://piqnt.com/planck.js/"
              target="_blank"
              rel="noreferrer"
            >
              Planck.js
            </a>
          </li>
          <li class="mb-2">
            <a
              href="https://killedbyapixel.github.io/ZzFX/"
              target="_blank"
              rel="noreferrer"
            >
              ZzFX
            </a>
          </li>
        </ul>
        <p>
          Thank you to the people who build and share small game tools, and to
          every pilot who helps test the game.
        </p>
        <p>
          <a
            href="https://github.com/burntcustard/unicorn-mining-co"
            target="_blank"
            rel="noreferrer"
          >
            Source code and project information
          </a>
          {' and '}
          <a href="https://js13kgames.com/" target="_blank" rel="noreferrer">
            Js13kGames
          </a>
        </p>
      </div>
    </div>
  </div>
);
