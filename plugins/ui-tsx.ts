import { voidHtmlTags } from 'html-tags';
import ts from 'typescript';
import { booleanAttributes } from './boolean-attributes.ts';

const voidElements = new Set<string>(voidHtmlTags);
const literal = (text: string) => text.replace(/[\\`]|\$\{/g, '\\$&');
const interpolate = (code: string) => '${' + code + '}';

/**
 * Compile TSX to HTML templates and component calls before property mangling.
 * Expressions insert raw HTML. Use DOM text APIs for untrusted content.
 */
export function compileUi(source: string, path: string) {
  const file = ts.createSourceFile(
    path,
    source,
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TSX,
  );

  const error = (message: string) => new Error(`${message} in ${path}`);

  // Replace only JSX, preserving the surrounding TypeScript verbatim.
  function code(node: ts.Node): string {
    let cursor = node.getStart();
    let result = '';

    function visit(child: ts.Node): void {
      if (!ts.isJsxChild(child)) return child.forEachChild(visit);
      result += source.slice(cursor, child.getStart());
      result += component(child) ?? '`' + markup(child) + '`';
      cursor = child.end;
    }

    visit(node);
    return result + source.slice(cursor, node.end);
  }

  function attribute(prop: ts.JsxAttributeLike) {
    if (!ts.isJsxAttribute(prop)) throw error('Unsupported TSX spread');
    const name = prop.name.getText();
    const value = prop.initializer;

    if (!value || ts.isStringLiteral(value)) return { name, value };

    if (ts.isJsxExpression(value) && value.expression) {
      return { name, value: value.expression };
    }

    throw error(`Unsupported TSX attribute ${name}`);
  }

  function component(node: ts.JsxChild) {
    if (!ts.isJsxSelfClosingElement(node)) return;
    const tag = node.tagName.getText();

    if (!/^[A-Z]/.test(tag)) return;

    const props = node.attributes.properties.map((prop) => {
      const { name, value } = attribute(prop);
      // Leave identifiers unquoted for the property mangler.
      const key = /^[\w$]+$/.test(name) ? name : JSON.stringify(name);

      if (!value) return `${key}: true`;
      const arg = ts.isStringLiteral(value)
        ? JSON.stringify(value.text)
        : code(value);

      return `${key}: ${arg}`;
    });

    const args = props.length ? `{${props.join(',')}}` : '';

    return `${tag}(${args})`;
  }

  function htmlAttribute(prop: ts.JsxAttributeLike) {
    const { name, value } = attribute(prop);

    if (/^on/i.test(name)) throw error('Use a DOM event listener');

    if (!value) return ' ' + name;

    if (ts.isStringLiteral(value)) {
      const text = literal(value.text).replaceAll('"', '&quot;');
      const quoted = /^[a-zA-Z0-9.-]+$/.test(text) ? text : `"${text}"`;

      return ` ${name}=${quoted}`;
    }

    const arg = code(value);

    if (booleanAttributes.has(name)) {
      return interpolate(`(${arg}) ? " ${name}" : ""`);
    }

    const content = ts.isTemplateExpression(value)
      ? arg.slice(1, -1)
      : interpolate(arg);

    return ` ${name}="${content}"`;
  }

  function markup(node: ts.JsxChild): string {
    if (ts.isJsxText(node)) {
      // Discard indentation but preserve inline spaces between expressions.
      const text = node.text.replace(/^[ \t]*[\r\n]\s*|\s*[\r\n][ \t]*$/g, '');

      return literal(text.replace(/[ \t\r\n]+/g, ' '));
    }

    if (ts.isJsxExpression(node)) {
      const exp = node.expression;

      if (!exp) return '';
      return ts.isBinaryExpression(exp) && exp.operatorToken.getText() === '&&'
        ? interpolate(`${code(exp.left)} ? ${code(exp.right)} : ''`)
        : interpolate(code(exp));
    }

    if (ts.isJsxFragment(node)) return node.children.map(markup).join('');
    const call = component(node);

    if (call) return interpolate(call);
    const opening = ts.isJsxElement(node) ? node.openingElement : node;
    const tag = opening.tagName.getText();

    if (/^[A-Z]/.test(tag)) throw error('Use self-closing components');
    const attrs = opening.attributes.properties.map(htmlAttribute).join('');
    const start = `<${tag}${attrs}>`;
    const children = ts.isJsxElement(node)
      ? node.children.map(markup).join('')
      : '';

    return voidElements.has(tag) ? start : `${start}${children}</${tag}>`;
  }

  return code(file);
}
