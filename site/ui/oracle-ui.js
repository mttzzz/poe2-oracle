// Draws PoE2 Oracle's interface into the page from data, in place of screenshots: every element
// with `data-oracle="<component>"` gets that component (panel, market, xp, remnants, settings, hero) drawn
// from `data/<data-set or component>.<lang>.json` next to this file, `lang` being the element's
// `data-lang` or the page's. A component's `render(data, lang, options)` returns its element, or a
// promise of it; `options` is the element's own `data-*` (its dataset), for a component that draws
// more on request. `data-scale` sets the app's UI scale (default 1), `data-alt` what a screen reader
// says for the picture: the drawing's `[data-picture]` if it marks one -- a picture with notes round
// it, which stay text -- else all of it. `window.oracleUiReady` settles once every drawing is done,
// its fonts and icons loaded.

const here = new URL('.', import.meta.url)
const loaded = new Set()

/** @param {string} name */
function stylesheet(name) {
  const href = new URL(name, here).href
  if (loaded.has(href)) return
  loaded.add(href)
  const link = document.createElement('link')
  link.rel = 'stylesheet'
  link.href = href
  document.head.append(link)
}

async function stylesheetsReady() {
  /** @type {NodeListOf<HTMLLinkElement>} */
  const links = document.querySelectorAll('link[rel="stylesheet"]')
  await Promise.all(
    [...links]
      .filter((link) => loaded.has(link.href) && !link.sheet)
      .map((link) => new Promise((done) => link.addEventListener('load', done, { once: true }))),
  )
}

/** @param {HTMLElement} element */
async function draw(element) {
  const component = element.dataset.oracle
  const lang = element.dataset.lang || document.documentElement.lang || 'en'
  const set = element.dataset.set || component
  stylesheet('base.css')
  stylesheet(`${component}.css`)
  const [module, data] = await Promise.all([
    import(new URL(`${component}.js`, here).href),
    fetch(new URL(`data/${set}.${lang}.json`, here)).then((answer) => {
      if (!answer.ok) throw new Error(`${set}.${lang}.json: HTTP ${answer.status}`)
      return answer.json()
    }),
  ])
  await stylesheetsReady()
  await Promise.all([document.fonts.load(`500 16px "Alegreya SC"`), document.fonts.load(`700 16px "Philosopher"`)])
  element.classList.add('oui')
  element.lang = lang
  if (element.dataset.scale) element.style.setProperty('--oui-scale', element.dataset.scale)
  element.replaceChildren(await module.render(data, lang, element.dataset))
  if (element.dataset.alt) {
    const picture = element.querySelector('[data-picture]') ?? element
    picture.setAttribute('role', 'img')
    picture.setAttribute('aria-label', element.dataset.alt)
  }
  const loading = [...element.querySelectorAll('img')]
    .filter((image) => !image.complete)
    .map(
      (image) =>
        new Promise((done) => {
          image.addEventListener('load', done, { once: true })
          image.addEventListener('error', done, { once: true })
        }),
    )
  if ('fit' in element.dataset) loading.push(fitWidth(element, Number(element.dataset.scale ?? 1)))
  await Promise.all(loading)
}

/**
 * Shrinks `element`'s drawing, drawn at `scale`, to the width its container gives it -- as a
 * screenshot would shrink -- and follows the container as it resizes. The drawing's own width is
 * measured once, and again when the web fonts have loaded, which settles the promise: measuring
 * forces a layout, while a resize only rescales it by the room ResizeObserver has already laid out.
 * @param {HTMLElement} element
 * @param {number} scale
 */
async function fitWidth(element, scale) {
  const room = element.parentElement
  if (!room) return
  const measure = () => {
    element.style.setProperty('--oui-scale', String(scale))
    // Its width unconstrained: a drawing that wraps (the XP lines) would shrink to the room.
    element.style.width = 'max-content'
    const drawing = element.firstElementChild
    const width = drawing instanceof HTMLElement ? drawing.offsetWidth : 0
    element.style.width = ''
    return width
  }
  let natural = measure()
  const fit = () => {
    const width = room.clientWidth
    element.style.setProperty('--oui-scale', String(natural > width && width > 0 ? (scale * width) / natural : scale))
  }
  new ResizeObserver(fit).observe(room)
  await document.fonts.ready
  natural = measure()
  fit()
}

/** @type {NodeListOf<HTMLElement>} */
const places = document.querySelectorAll('[data-oracle]')
const oracleUiReady = Promise.all(
  [...places].map((element) =>
    draw(element).catch((error) => {
      console.error('oracle-ui:', element.dataset.oracle, error)
    }),
  ),
)
Object.assign(window, { oracleUiReady })
