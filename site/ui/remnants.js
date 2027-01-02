// The remnant prices beside the game's «Runeshape Combinations» book: the book from the screen's
// left edge to its page's right one, drawn in CSS with the game's own rune drawings
// (img/rune-*.png), and PoE2 Oracle's plate on the page's left margin beside each row. A plate has
// the price of the row's reward and Exalted Orb's icon under it, or beside it when the reward is
// several, with what makes up the price under both: gold for the dearest row on screen, a grey
// question mark for a random reward. The data is a book of the maintainer's own game: its title and
// rewards as the game writes them in that language, each row's runes in order.

import { h, icon } from './dom.js'

/**
 * @typedef {{ runes: string[], reward: string, price?: number, count?: number, piece?: number }} Row
 *   `price` is the whole reward's: `count` pieces for `piece` each; a random reward has none
 * @typedef {{ title: string, exalted: string, crowned: number, rows: Row[] }} RemnantsData
 *   `crowned` is the place, from 0, of the rune the book frames in gold in every row that has one
 */

/**
 * Draws the book and its plates for `data` (see data/remnants.en.json) in `lang`, "en" or "ru".
 * @param {RemnantsData} data
 * @param {string} lang
 */
export function render(data, lang) {
  const dearest = Math.max(...data.rows.map((row) => row.price ?? 0))
  return h(
    'div',
    'oui-remnants',
    h(
      'div',
      'oui-remnants-book',
      h('div', 'oui-remnants-title oui-display', data.title),
      h(
        'div',
        'oui-remnants-rows',
        data.rows.map((row) =>
          h(
            'div',
            'oui-remnants-row',
            row.runes.map((name, place) => rune(name, place, data.crowned)),
            h('span', 'oui-remnants-reward oui-display', row.reward),
            plate(row, row.price === dearest, data.exalted, lang),
          ),
        ),
      ),
    ),
  )
}

/**
 * A rune's tile: the first of a row is the remnant's own, framed in blue, and in gold too if it's the
 * crowned one.
 * @param {string} name the game's id of the rune
 * @param {number} place in its row, from 0
 * @param {number} crowned
 */
function rune(name, place, crowned) {
  let kind = 'oui-remnants-rune'
  if (place === 0) kind += ' oui-remnants-rune--own'
  if (place === crowned) kind += ' oui-remnants-rune--crowned'
  const src = new URL(`img/rune-${name.toLowerCase()}.png`, import.meta.url).href
  return h('span', kind, h('img', { src, alt: '', decoding: 'async' }))
}

/**
 * @param {Row} row
 * @param {boolean} best
 * @param {string} exalted the Exalted Orb's icon
 * @param {string} lang
 */
function plate(row, best, exalted, lang) {
  const { price, count, piece } = row
  if (price === undefined) {
    return h('span', 'oui-remnants-plate oui-remnants-plate--dim', h('b', null, '?'))
  }
  const written = (/** @type {number} */ number) => (lang === 'ru' ? String(number).replace('.', ',') : String(number))
  let kind = 'oui-remnants-plate'
  if (best) kind += ' oui-remnants-plate--best'
  const whole = h('b', null, written(price))
  if (count === undefined || piece === undefined) return h('span', kind, whole, icon(exalted, 17, 'exalted'))
  return h(
    'span',
    kind,
    h('span', 'oui-remnants-whole', whole, icon(exalted, 14, 'exalted')),
    h('small', null, `${count}×${written(piece)}`),
  )
}
