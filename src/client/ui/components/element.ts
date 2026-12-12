/**
 * Use the live document so countdowns can animate before their panel mounts.
 */
export const elementFromHtml = <T extends HTMLElement = HTMLElement>(
  html: string,
) => {
  const container = document.createElement('div');

  container.innerHTML = html;
  return container.firstElementChild as T;
};

export const escapeText = (text: string) =>
  text.replaceAll('&', '&amp;').replaceAll('<', '&lt;');
