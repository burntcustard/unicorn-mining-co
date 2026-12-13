declare namespace JSX {
  type Element = string;

  type IntrinsicElements = {
    [Tag in keyof HTMLElementTagNameMap]: {
      [attribute: string]: string | boolean | number;
    };
  };
}
