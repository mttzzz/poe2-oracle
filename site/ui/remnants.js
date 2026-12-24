// The remnant prices beside the game's «Runeshape Combinations» book: the right part of the
// book, drawn in CSS with the game's own rune drawings (img/rune-*.png), and PoE2 Oracle's plate
// at its edge beside each row -- what the row's reward sells for in Exalted Orbs, gold for the
// dearest on screen, «few trades» for a rough price, and words instead of a price for a reward the
// Currency Exchange doesn't trade. The data is the book: its title and rewards as the game writes
// them in that language, each row's runes in order. The plate's words are the app's.

import { h, icon } from './dom.js'

/**
 * @typedef {{ runes: string[], reward: string, price?: number, fewTrades?: boolean }} Row
 *   a row without a price is one the exchange doesn't trade
 * @typedef {{ title: string, exalted: string, crowned: number, rows: Row[] }} RemnantsData
 *   `crowned` is the place, from 0, of the rune the book frames in gold in every row that has one
 */

// The app's words in Russian; English is the key.
/** @type {Record<string, string>} */
const RUSSIAN = {
  best: 'лучшее',
  'few trades': 'мало сделок',
  'not on the exchange': 'нет на бирже',
}

/**
 * Draws the book and its plates for `data` (see data/remnants.en.json) in `lang`, "en" or "ru".
 * @param {RemnantsData} data
 * @param {string} lang
 */
export function render(data, lang) {
  /** @param {string} text */
  const say = (text) => (lang === 'ru' ? (RUSSIAN[text] ?? text) : text)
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
            plate(row, row.price === dearest, data.exalted, lang, say),
          ),
        ),
      ),
    ),
  )
}

/**
 * A rune's tile: the first of a row is the remnant's own, framed in blue.
 * @param {string} name the game's id of the rune
 * @param {number} place in its row, from 0
 * @param {number} crowned
 */
function rune(name, place, crowned) {
  let kind = 'oui-remnants-rune'
  if (place === 0) kind += ' oui-remnants-rune--own'
  else if (place === crowned) kind += ' oui-remnants-rune--crowned'
  const src = new URL(`img/rune-${name.toLowerCase()}.png`, import.meta.url).href
  return h('span', kind, h('img', { src, alt: '', decoding: 'async' }))
}

/**
 * @param {Row} row
 * @param {boolean} best
 * @param {string} exalted the Exalted Orb's icon
 * @param {string} lang
 * @param {(text: string) => string} say
 */
function plate(row, best, exalted, lang, say) {
  const { price, fewTrades } = row
  if (price === undefined) {
    return h('span', 'oui-remnants-plate', h('span', 'oui-remnants-note', say('not on the exchange')))
  }
  const number = lang === 'ru' ? String(price).replace('.', ',') : String(price)
  const note = (best && 'best') || (fewTrades && 'few trades')
  return h(
    'span',
    `oui-remnants-plate${best ? ' oui-remnants-plate--best' : ''}`,
    icon(exalted, 21, 'exalted'),
    h('b', null, number),
    note && h('span', 'oui-remnants-note', say(note)),
  )
}
