/**
 * Check the release before exchanging binary messages with a new server.
 */
export const checkForUpdate = () => {
  const current =
    globalThis.document?.documentElement?.getAttribute('data-build');

  // Development pages use Vite's own reload handling.
  if (current) return compareBuild(current);
};

async function compareBuild(current: string) {
  let next: string;

  try {
    const response = await fetch('/version.json', {
      cache: 'no-store',
      signal: AbortSignal.timeout(3000),
    });

    if (!response.ok) return false;
    next = await response.json();
  } catch {
    // A missing or unavailable marker shouldn't prevent playing.
    return false;
  }

  if (
    next === current ||
    typeof next !== 'string' ||
    !/^[a-f0-9]{16}$/.test(next)
  ) {
    return false;
  }

  // A stale HTML response must not start a reload loop.
  try {
    if (sessionStorage.getItem('game-update') === next) return true;
    sessionStorage.setItem('game-update', next);
  } catch {
    // With storage blocked the connection screen prompts for a manual reload.
    return true;
  }

  location.reload();
  return true;
}
