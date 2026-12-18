# UI components

Keep one component per `.tsx` file. The [build transform](../../../../plugins/ui-tsx.ts)
compiles TSX into HTML template strings and ordinary function calls. Vite and
Vitest use this transform. No JSX runtime ships to the browser.
Run component tests in Vitest. The Node test loader uses standard JSX semantics,
so Node tests of the compiler should call `compileUi` or `renderPage` directly.

The game and each development tool use an `index.tsx` entry page. Default-export
one self-contained `<html>` element and reference the startup modules with
`<script>` tags. The [Vite plugin](../../../../plugins/page.ts) adds the doctype
and serves or builds `index.html`. Keep imports and interactive UI in the
startup modules and their components.

Keep simple, single-use markup in its parent. Extract a component when it
is reused or represents a distinct part of the UI, such as the minimap.
Use a fragment for siblings that belong together and must remain direct
children of the same element, such as a power bar and its label.

- Use HTML attribute names such as `class` and `for`. Write empty elements as
  `<span />`. The compiler emits closing tags where HTML requires them.
- Use self-closing component calls such as `<Stat label="Fuel" value={fuel} />`
  with explicit props. Use `.join('')` for lists.
- Use `{condition && <Panel />}` for optional children. A falsy condition,
  including zero, renders nothing. Props, strings and array callbacks use
  ordinary JavaScript rules.
- Boolean attributes such as `hidden`, `checked` and `disabled` are omitted
  when false. ARIA values remain strings.
- Expressions insert raw HTML. Use `escapeText` for untrusted text in a text
  position. Set untrusted attribute values through DOM APIs.
  [Chat](../dom/chat.ts) uses text nodes for player messages.
- Use `elementFromHtml` when a component needs a live element. Keep event
  listeners, focus, and updates in the controller under `../dom`.
