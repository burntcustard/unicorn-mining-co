import '../style.css';
import '../../../font/font.css';
import '../../client/ui/dom/ui.css';
import '../../client/ui/dom/docked.css';
import './style.css';
import { simulationStep } from '../../specs/simulation';
import type { MissionOffer } from '../../client/protocol/network';
import * as Vec from '../../client/utilities/vector';
import { DockDetailHeader } from '../../client/ui/components/dock/dock-inspector';
import { MissionIcon } from '../../client/ui/components/dock/mission-icon';
import {
  MissionList,
  difficultyColors,
} from '../../client/ui/components/dock/mission-list';
import { MissionPanel } from '../../client/ui/components/dock/mission-panel';
import { missionKey } from '../../client/ui/components/dock/format';
import { drawMissionIcon } from '../../client/ui/dom/showroom';

type Job = MissionOffer & { pilot?: string; expiresAt?: number };

type Board = {
  id: number;
  station: string;
  position: Vec.Value;
  sector: string;
  players: number;
  round: number;
  active: Job[];
  offers: Job[];
};

const get = <T extends HTMLElement = HTMLElement>(id: string) =>
  document.getElementById(id) as T;
const world = get<HTMLSelectElement>('world');
const auto = get<HTMLInputElement>('auto');
const refresh = get<HTMLButtonElement>('refresh');
const filters = get<HTMLFormElement>('filters');
const search = get<HTMLInputElement>('search');
const sector = get<HTMLSelectElement>('sector');
const station = get<HTMLSelectElement>('station');
const kind = get<HTMLSelectElement>('kind');
const difficulty = get<HTMLSelectElement>('difficulty');
const state = get<HTMLSelectElement>('state');
const status = get('status');
const notice = get('notice');
const previous = get<HTMLButtonElement>('previous');
const next = get<HTMLButtonElement>('next');
const workspace = get('workspace');
const results = get('boards');
const detail = get('detail');
const pilot = get('pilot');

get('briefing').innerHTML = DockDetailHeader();

const preview = detail.querySelector<HTMLElement>('[data-mission-preview]');
const category = detail.querySelector('[data-category]');
const panel = detail.querySelector('[data-mission-panel]');

preview.hidden = false;

const perPage = 8;
let boards: Board[] = [];
let live = false;
let page = 0;
let version = '';
let selected = '';

const location = ({ station, position }: Board) =>
  `${station} at ${Math.round(position.x)} / ${Math.round(position.y)}`;

const updateOptions = (
  input: HTMLSelectElement,
  options: HTMLOptionElement[],
) => {
  const value = input.value;

  input.replaceChildren(...options);

  if (options.some((option) => option.value === value)) input.value = value;
};

const updateStations = () => {
  const local = boards.filter((board) => board.sector === sector.value);

  updateOptions(station, [
    new Option(sector.value ? 'All stations' : 'Select a sector first', ''),
    ...local.map((board) => new Option(location(board), String(board.id))),
  ]);
  station.disabled = !local.length;
};

const showDetails = (mission: Job) => {
  const key = missionKey(mission);
  const accepted = mission.pilot !== undefined;

  if (selected !== key) detail.scrollTop = 0;
  selected = key;
  detail.querySelector('[data-location]').textContent = mission.faction;
  detail.querySelector('[data-title]').textContent = mission.title;
  detail.querySelector('[data-description]').textContent = mission.description;
  category.textContent = mission.difficulty;
  category.className = difficultyColors.get(mission.difficulty) || 'text-color';
  preview.innerHTML = MissionIcon({ mission });
  drawMissionIcon(preview.querySelector('canvas'));
  pilot.hidden = !accepted;
  pilot.textContent = accepted
    ? 'Accepted by ' + (mission.pilot || 'an unnamed pilot')
    : '';

  panel.innerHTML = MissionPanel({
    mission,
    preview: accepted ? 'accepted' : 'offer',
  });

  get('mission-id').textContent = mission.id;
};

const renderBoard = (board: Board) => {
  const article = document.createElement('article');

  article.innerHTML =
    `<header class="flex items-center flex-wrap justify-between gap-2">
    <h2></h2><span class="text-muted text-sm"></span>
  </header>` + MissionList({ selected, board: { ...board, busy: true } });
  article.querySelector('h2').textContent =
    board.sector + ' / ' + location(board);
  const players = `${board.players} player${board.players === 1 ? '' : 's'}`;

  article.querySelector('header span').textContent =
    (live ? players + ' / ' : '') + 'Round ' + board.round;

  const jobs = [...board.active, ...board.offers];

  article
    .querySelectorAll<HTMLButtonElement>('.dock-mission-row')
    .forEach((row, index) => {
      row.removeAttribute('commandfor');
      row.removeAttribute('command');
      row.setAttribute('aria-controls', 'detail');

      row.onclick = () => {
        results
          .querySelector('[aria-pressed="true"]')
          ?.setAttribute('aria-pressed', 'false');
        row.ariaPressed = 'true';
        showDetails(jobs[index]);
      };
    });

  return article;
};

const render = () => {
  const query = search.value.trim().toLowerCase();
  const matches = (job: Job) =>
    (!kind.value || job.kind === kind.value) &&
    (!difficulty.value || job.difficulty === difficulty.value) &&
    (!query ||
      [
        job.title,
        job.id,
        job.shortDescription,
        job.description,
        job.sector,
        job.pilot,
      ]
        .join(' ')
        .toLowerCase()
        .includes(query));

  const filtered = boards
    .filter(
      (board) =>
        (!sector.value || board.sector === sector.value) &&
        (!station.value || String(board.id) === station.value),
    )
    .map((board) => ({
      ...board,
      offers: state.value === 'active' ? [] : board.offers.filter(matches),
      active: state.value === 'offers' ? [] : board.active.filter(matches),
    }))
    .filter((board) => board.offers.length || board.active.length);

  const total = filtered.reduce(
    (sum, board) => sum + board.offers.length + board.active.length,
    0,
  );
  const pages = Math.max(1, Math.ceil(filtered.length / perPage));

  page = Math.min(page, pages - 1);
  get('count').textContent =
    `${total.toLocaleString('en-US')} mission${total === 1 ? '' : 's'} at ${filtered.length} station${filtered.length === 1 ? '' : 's'}`;
  get('page').textContent = `${page + 1} / ${pages}`;
  previous.disabled = page === 0;
  next.disabled = page + 1 === pages;
  notice.hidden = total > 0;
  notice.textContent = 'No missions match these filters.';
  workspace.hidden = get('summary').hidden = !total;
  const visible = filtered.slice(page * perPage, (page + 1) * perPage);
  const jobs = visible.flatMap((board) => [...board.active, ...board.offers]);

  if (jobs.length) {
    showDetails(jobs.find((job) => missionKey(job) === selected) ?? jobs[0]);
  } else {
    selected = '';
  }

  results.replaceChildren(...visible.map(renderBoard));
  results
    .querySelectorAll<HTMLCanvasElement>('[data-mission-icon]')
    .forEach(drawMissionIcon);
};

const showPage = (index: number) => {
  page = index;
  results.scrollTop = 0;
  render();
};

previous.onclick = () => showPage(page - 1);
next.onclick = () => showPage(page + 1);
filters.onsubmit = (event) => event.preventDefault();

filters.oninput = (event) => {
  if (event.target === sector) updateStations();
  showPage(0);
};

filters.onreset = () =>
  queueMicrotask(() => {
    updateStations();
    showPage(0);
  });

const label = (key: string) => {
  if (key === 'local') return 'Local world';

  if (key.startsWith('reset-')) {
    return (
      'Reset ' + new Date(Number(key.slice(6)) / 1e6).toLocaleString('en-US')
    );
  }

  return key.replace(
    /^world-(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2}).*/,
    'Backup $1-$2-$3 $4:$5:$6 UTC',
  );
};

// A pilot who logged out may still have an assignment on the clock.
const advanceClock = (tick: number) => {
  let changed = false;

  for (const board of boards) {
    if (!board.active.length) continue;

    board.active = board.active.filter((job) => {
      if (!job.expiresAt) return true;

      const minutes = Math.ceil(((job.expiresAt - tick) * simulationStep) / 60);

      if (minutes !== job.minutesLeft) changed = true;
      job.minutesLeft = minutes;
      return minutes > 0;
    });
  }

  if (changed) render();
};

const load = async (automatic = false) => {
  if (refresh.disabled) return;

  refresh.disabled = world.disabled = true;
  status.toggleAttribute('data-error', false);

  if (!automatic) status.textContent = 'Loading mission boards…';

  try {
    if (!automatic) {
      const list = await fetch('/api/missions');

      if (!list.ok) throw new Error(await list.text());

      const keys: string[] = await list.json();

      updateOptions(
        world,
        keys.map((key) => new Option(label(key), key)),
      );
    }

    const response = await fetch(
      '/api/missions?world=' + encodeURIComponent(world.value),
      {
        headers: automatic && version ? { 'If-None-Match': version } : {},
      },
    );

    let tick = Number(response.headers.get('X-World-Tick'));

    if (response.status === 304) {
      if (live) advanceClock(tick);
    } else {
      if (!response.ok) throw new Error(await response.text());

      const snapshot = await response.json();
      const source = response.headers.get('X-World-Source');

      version = response.headers.get('ETag');
      live = source === 'Live';
      tick = snapshot.tick;
      boards = snapshot.boards;
      boards.sort((a, b) => b.players - a.players);
      get('source').textContent = `${source} / Seed ${snapshot.seed}`;
      const sectors = [...new Set(boards.map((board) => board.sector))].sort(
        (a, b) => a.localeCompare(b, 'en-US'),
      );

      updateOptions(sector, [
        new Option('All sectors', ''),
        ...sectors.map((name) => new Option(name, name)),
      ]);
      updateStations();
      render();
    }

    if (tick || response.status !== 304) {
      get('tick').textContent = 'Tick ' + tick.toLocaleString('en-US');
    }

    status.textContent = 'Checked ' + new Date().toLocaleTimeString('en-US');
  } catch (error) {
    status.toggleAttribute('data-error', true);
    status.textContent = error instanceof Error ? error.message : String(error);

    if (!version) notice.textContent = 'Mission boards unavailable.';
  } finally {
    refresh.disabled = world.disabled = false;
  }
};

world.onchange = () => {
  selected = '';
  workspace.hidden = true;
  results.scrollTop = 0;
  version = '';
  boards = [];
  page = 0;
  results.replaceChildren();
  get('source').textContent = '';
  get('tick').textContent = '';
  get('summary').hidden = true;
  notice.hidden = false;
  notice.textContent = 'Loading mission boards…';
  load();
};

refresh.onclick = () => load();

auto.onchange = () => {
  if (auto.checked) load(true);
};

setInterval(() => {
  if (auto.checked && !document.hidden) load(true);
}, 5000);

load();
