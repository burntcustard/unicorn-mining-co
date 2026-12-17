import { voidHtmlTags } from 'html-tags';
import { RolldownMagicString } from 'rolldown';
import { parseAst } from 'rolldown/parseAst';
import { Visitor, type ESTree } from 'rolldown/utils';
import { booleanAttributes } from './boolean-attributes.ts';

const voidElements = new Set<string>(voidHtmlTags);
const literal = (text: string) => text.replace(/[\\`]|\$\{/g, '\\$&');
const interpolate = (code: string) => '${' + code + '}';

/**
 * Compile TSX to HTML templates and component calls before property mangling.
 * Expressions insert raw HTML. Use DOM text APIs for untrusted content.
 */
export function compileUi(source: string, path: string) {
  const file = parseAst(source, { lang: 'tsx', preserveParens: true }, path);
  const output = new RolldownMagicString(source);
  const code = ({ start, end }: ESTree.Span) => output.slice(start, end);
  const error = (message: string) => new Error(`${message} in ${path}`);

  function attribute(prop: ESTree.JSXAttributeItem, component: boolean) {
    if (prop.type !== 'JSXAttribute') throw error('Unsupported TSX spread');
    const name = code(prop.name);
    const { value } = prop;

    if (value?.type === 'JSXElement' || value?.type === 'JSXFragment') {
      throw error(`Unsupported TSX attribute ${name}`);
    }

    const arg =
      value?.type === 'JSXExpressionContainer' ? value.expression : value;
    const isString = arg?.type === 'Literal' && typeof arg.value === 'string';

    if (component) {
      // Leave identifiers unquoted for the property mangler.
      const key = /^[\w$]+$/.test(name) ? name : JSON.stringify(name);

      if (!arg) return `${key}: true`;
      return `${key}: ${isString ? JSON.stringify(arg.value) : code(arg)}`;
    }

    if (/^on/i.test(name)) throw error('Use a DOM event listener');

    if (!arg) return ' ' + name;

    if (isString) {
      const text = literal(arg.value).replaceAll('"', '&quot;');

      return ` ${name}=` + (/^[a-zA-Z0-9.-]+$/.test(text) ? text : `"${text}"`);
    }

    const expression = code(arg);

    if (booleanAttributes.has(name)) {
      return interpolate(`(${expression}) ? " ${name}" : ""`);
    }

    const content =
      arg.type === 'TemplateLiteral' && arg.expressions.length
        ? expression.slice(1, -1)
        : interpolate(expression);

    return ` ${name}="${content}"`;
  }

  function child(node: ESTree.JSXChild) {
    if (node.type === 'JSXText') {
      // Discard indentation but preserve inline spaces between expressions.
      const text = node.value.replace(/^[ \t]*[\r\n]\s*|\s*[\r\n][ \t]*$/g, '');

      return literal(text.replace(/[ \t\r\n]+/g, ' '));
    }

    if (node.type === 'JSXSpreadChild') throw error('Unsupported TSX spread');

    if (node.type === 'JSXExpressionContainer') {
      const exp = node.expression;

      if (exp.type === 'JSXEmptyExpression') return '';
      return exp.type === 'LogicalExpression' && exp.operator === '&&'
        ? interpolate(`${code(exp.left)} ? ${code(exp.right)} : ''`)
        : interpolate(code(exp));
    }

    // Inline nested templates and interpolate component calls.
    const value = code(node);

    return value.startsWith('`') ? value.slice(1, -1) : interpolate(value);
  }

  function element(node: ESTree.JSXElement | ESTree.JSXFragment) {
    const children = node.children.map(child).join('');

    if (node.type === 'JSXFragment') return '`' + children + '`';
    const { name, attributes, selfClosing } = node.openingElement;
    const tag = code(name);
    const component = /^[A-Z]/.test(tag);

    if (component && !selfClosing) throw error('Use self-closing components');
    const props = attributes.map((prop) => attribute(prop, component));

    if (component) {
      const args = props.length ? `{${props.join(',')}}` : '';

      return `${tag}(${args})`;
    }

    const start = `<${tag}${props.join('')}>`;
    const html = voidElements.has(tag) ? start : `${start}${children}</${tag}>`;

    return '`' + html + '`';
  }

  // Compile inside out so each expression already contains its nested templates.
  const replace = (node: ESTree.JSXElement | ESTree.JSXFragment) =>
    output.overwrite(node.start, node.end, element(node));

  new Visitor({
    'JSXElement:exit': replace,
    'JSXFragment:exit': replace,
  }).visit(file);

  return code(file);
}
