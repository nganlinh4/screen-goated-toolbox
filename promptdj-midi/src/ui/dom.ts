/** Somebody asked the device for less motion. */
export const still = matchMedia('(prefers-reduced-motion: reduce)').matches;

type Props = Record<string, string | number | boolean | ((event: never) => void)>;

/** Makes an element. Functions become listeners, `html` is one of our own icons. */
export function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: Props = {}, ...children: (Node | string)[]): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (typeof value === 'function') element.addEventListener(name, value as unknown as EventListener);
    else if (name === 'html') element.innerHTML = String(value);
    else if (typeof value === 'boolean') element.toggleAttribute(name, value);
    else element.setAttribute(name, String(value));
  }
  element.append(...children);
  return element;
}
