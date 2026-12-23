/**
 * The first element `selector` finds in `root`, of the kind the script goes on to use. A page and its scripts are
 * written together, so an element that isn't there is a mistake in one of them.
 * @template {Element} T
 * @param {ParentNode} root
 * @param {string} selector
 * @param {new () => T} kind
 * @returns {T}
 */
export function find(root, selector, kind) {
  const element = root.querySelector(selector)
  if (!(element instanceof kind)) throw new Error(`the page has no ${kind.name} at ${selector}`)
  return element
}
