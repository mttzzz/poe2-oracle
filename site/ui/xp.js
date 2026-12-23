// The XP overlay's plates (crates/poe2-oracle/src/ui/xp_overlay.rs) where the app sets them on
// the game's HUD: the level plate with its gear on the flask panel's rail, the map plate on the
// skill panel's -- each figure a capture of its rail (img/hud-flask.webp, img/hud-skill.webp),
// side by side when both are given, with the app's own pixels of its plate laid over it
// (img/plate-*.png, which crates/poe2-oracle/examples/plate_art.rs draws from the app's code),
// ends and all. A plate reads its words the way the app puts them together (xp_tracker.rs Word):
// values in the HUD's cream, the words saying what they are muted, the rate in its gold, a small
// diamond between the parts. Like the app, a plate says as much as fits it, measured in its own
// typeface: its `words`, else the first of its `shorter` wordings that fits. Asked for (the page's
// `data-notes`), the figure gets `notes` round it (callout.js): each pointing at the word of a
// plate it explains, by that word's text, or at "gear" -- none for a word the wording left out.

import { callouts } from './callout.js'
import { diamond, h, svg, textMeasure } from './dom.js'

/** @typedef {'dot' | { value?: string, rate?: string, label?: string }} Word a word in its tone, or the dot */
/** @typedef {(Word | 'diamond')[]} Wording what a plate says, a "diamond" between its parts */
/** @typedef {{ rail: 'flask' | 'skill', words: Wording, shorter?: Wording[], dimmed?: boolean }} Plate */
/** @typedef {{ at: string, text: string, side?: import('./callout.js').Side }} Note */

// Each capture at 840 px (a 2x screen at the figure's 420 CSS px) and halved to 420 px, which a
// 1x screen or a phone, where the figure shrinks to a fraction of the page, is given instead.
/** @param {string} name */
const capture = (name) => ({
  full: new URL(`img/${name}.webp`, import.meta.url).href,
  half: new URL(`img/${name}-420.webp`, import.meta.url).href,
})
const HUD = { flask: capture('hud-flask'), skill: capture('hud-skill') }
const HUD_SIZES = '(max-width: 40rem) 50vw, 420px'
const ART = {
  flask: new URL('img/plate-flask.png', import.meta.url).href,
  skill: new URL('img/plate-skill.png', import.meta.url).href,
}

// The room a plate leaves its words, in HUD px: its width less its padding at either end
// (xp_overlay.rs room) -- the level plate's without the gear's square.
const ROOM = { flask: 210 - 2 * 7, skill: 234.5 - 2 * 7 }
// The space between a part's words, and the diamond between parts with its gaps (laid_width).
const WORD_GAP = 3
const PART_GAP = 2 * 5 + 4
// The plates' typeface: the interface language's game-styled one (fonts.rs interface_font).
/** @type {Record<string, string>} */
const FONTS = { en: '500 12px "Alegreya SC"', ru: '700 12px "Philosopher"' }

/**
 * Draws `data.plates` (see data/xp.en.json) in `lang`, "en" or "ru", and `data.notes` round them
 * when `options` (the page's `data-*`) has `notes`.
 * @param {{ plates: Plate[], notes?: Note[] }} data
 * @param {string} lang
 * @param {DOMStringMap} [options]
 */
export function render(data, lang, options = {}) {
  const plates = ['flask', 'skill'].flatMap((rail) => data.plates.find((plate) => plate.rail === rail) ?? [])
  const drawing = h(
    'div',
    'oui-xp',
    plates.map((plate) =>
      h(
        'div',
        `oui-xp-figure oui-xp-figure--${plate.rail}`,
        h('img', {
          class: 'oui-xp-hud',
          src: HUD[plate.rail].full,
          srcset: `${HUD[plate.rail].half} 420w, ${HUD[plate.rail].full} 840w`,
          sizes: HUD_SIZES,
          alt: '',
          decoding: 'async',
        }),
        h('img', { class: 'oui-xp-art', src: ART[plate.rail], alt: '', decoding: 'async' }),
        plate.rail === 'flask' ? levelPlate(plate, lang) : mapPlate(plate, lang),
      ),
    ),
  )
  return 'notes' in options && data.notes ? annotate(drawing, data.notes) : drawing
}

/**
 * @param {HTMLElement} drawing
 * @param {Note[]} notes
 */
function annotate(drawing, notes) {
  const drawn = [...drawing.querySelectorAll('.oui-xp-part > span')]
  return callouts(
    drawing,
    notes.flatMap(({ at, text: note, side }) => {
      const target =
        at === 'gear' ? drawing.querySelector('.oui-xp-gear') : drawn.find((word) => word.textContent === at)
      return target ? [{ text: note, side, target }] : []
    }),
  )
}

/**
 * The level plate's words, and its gear with the line between them.
 * @param {Plate} plate
 * @param {string} lang
 */
function levelPlate(plate, lang) {
  return [
    h('div', plateClass('level', plate), words(fit(plate, ROOM.flask, lang))),
    h('div', 'oui-xp-plate oui-xp-plate--gear', h('span', 'oui-xp-divider'), gear()),
  ]
}

/**
 * The map plate's words.
 * @param {Plate} plate
 * @param {string} lang
 */
function mapPlate(plate, lang) {
  return h('div', plateClass('map', plate), words(fit(plate, ROOM.skill, lang)))
}

/**
 * @param {string} kind
 * @param {Plate} plate
 */
function plateClass(kind, plate) {
  return `oui-xp-plate oui-xp-plate--${kind}${plate.dimmed ? ' oui-xp-plate--dim' : ''}`
}

/**
 * The longest wording that fits `room`, the last if none does (xp_overlay.rs Fit::choose), as
 * parts of words.
 * @param {Plate} plate
 * @param {number} room
 * @param {string} lang
 */
function fit(plate, room, lang) {
  const wordings = [plate.words, ...(plate.shorter ?? [])].map(parts)
  const context = textMeasure()
  context.font = FONTS[lang] ?? FONTS.en
  /** @param {Word[][]} wording */
  const width = (wording) =>
    wording.reduce(
      (total, part, index) =>
        total +
        (index > 0 ? PART_GAP : 0) +
        part.reduce((sum, word, at) => sum + (at > 0 ? WORD_GAP : 0) + context.measureText(text(word)).width, 0),
      0,
    )
  return wordings.find((wording) => width(wording) <= room) ?? wordings[wordings.length - 1]
}

/**
 * A wording's words split into its parts at each "diamond".
 * @param {Wording} wording
 */
function parts(wording) {
  /** @type {Word[]} */
  let part = []
  const all = [part]
  for (const word of wording) {
    if (word === 'diamond') all.push((part = []))
    else part.push(word)
  }
  return all
}

/** @param {Word} word */
function text(word) {
  return word === 'dot' ? '·' : (word.value ?? word.rate ?? word.label ?? '')
}

/**
 * Each word in its tone: a value, the rate, or a label -- and the dot between a part's groups,
 * which reads as a label.
 * @param {Word[][]} wording
 */
function words(wording) {
  return h(
    'div',
    'oui-xp-words',
    wording.map((part, index) => [
      index > 0 && diamond(4),
      h(
        'span',
        'oui-xp-part',
        part.map((word) => {
          const kind = word === 'dot' ? 'label' : ['value', 'rate', 'label'].find((key) => key in word)
          return h('span', `oui-xp-${kind}`, text(word))
        }),
      ),
    ]),
  )
}

// The gear glyph Segoe UI Symbol draws for ⚙, which the app sets there: a ring with eight square
// teeth round a dot, in em hundredths.
function gear() {
  const root = svg('svg', { class: 'oui-xp-gear', viewBox: '-50 -50 100 100', 'aria-hidden': 'true' })
  const teeth = svg('g', { fill: 'currentColor' })
  for (let tooth = 0; tooth < 8; tooth += 1) {
    teeth.append(svg('rect', { x: -3.5, y: -39.5, width: 7, height: 9.5, transform: `rotate(${tooth * 45})` }))
  }
  root.append(
    svg('circle', { r: 27.75, fill: 'none', stroke: 'currentColor', 'stroke-width': 8 }),
    svg('circle', { r: 6.5, fill: 'currentColor' }),
    teeth,
  )
  return root
}
