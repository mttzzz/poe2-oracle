// The settings window (crates/poe2-oracle/src/ui/settings_view.rs, 1100 × 720 px) drawn from data:
// the title bar, the sidebar with the seven sections (the current one lit) and the version under
// them, and one section's page -- its title and summary over the ornament rule, then its groups,
// each a heading over a card of rows: a label, the notes under it and a control on the right. The
// app scrolls a page longer than its window and draws a scrollbar beside it (ui/scrollbar.rs); a
// drawing shows the page at its top, with the bar while the groups outgrow it, unless its data
// stretches the window to the page (`height`). The data (data/settings.<lang>.json) is SettingsData
// below.

import {
  button,
  card,
  diamond,
  gameFrame,
  h,
  keycaps,
  ornamentRule,
  sectionHeading,
  segmented,
  select,
  stepper,
  toggleSwitch,
} from './dom.js'
import { latestVersion } from './release.js'

/**
 * A hotkey recorder shows `keys` as keycaps, or `empty`; a stepper dims an end that can't move; a field is 250 px wide
 * unless it names its width.
 * @typedef {{ type: 'select', value: string }
 *   | { type: 'segmented', options: string[], picked: number }
 *   | { type: 'stepper', value: string, canDecrease?: boolean, canIncrease?: boolean }
 *   | { type: 'switch', on: boolean }
 *   | { type: 'keys', keys?: string[], empty?: string }
 *   | { type: 'button', label: string, kind?: 'primary' | 'secondary' | 'danger' }
 *   | { type: 'field', value?: string, placeholder?: string, width?: number }} Control
 */

/** @typedef {string | { text: string, tone?: 'dim' | 'text' | 'warning' }} Note a line under a row's label */

/**
 * `note` is one line or several, `control` one control or several side by side.
 * @typedef {{ label: string, note?: Note | Note[], control: Control | Control[] }} Row
 * @typedef {{ title: string, rows: Row[] }} Group
 */

/** @typedef {{ name?: string, text: string, keys?: string[] }} Regex */

/**
 * A section that is a list: the regular expressions.
 * @typedef {{
 *   intro: string,
 *   name_placeholder: string,
 *   empty_key: string,
 *   copy: string,
 *   add: string,
 *   rows: Regex[],
 * }} List
 */

/**
 * @typedef {object} SettingsData
 * @property {string} window the title bar's word after the app's name ("Settings")
 * @property {string[]} sections the sidebar's section names
 * @property {number} section the index of the one shown
 * @property {string} summary the shown section's line under its title
 * @property {string} version the sidebar's last line ("version {version}")
 * @property {string} app_version what {version} in `version` and in a row's label becomes when the service names no
 *   release (release.js); the latest release's version when it does
 * @property {'page'} [height] the window is as tall as its page, so a page longer than the app's 720 px shows whole,
 *   as in a window the player has stretched; left out, 720 px and a scrolled page
 * @property {Group[]} [groups]
 * @property {List} [list]
 */

const APP_NAME = 'PoE2 Oracle'

/** @param {SettingsData} data */
export async function render(data) {
  const version = (await latestVersion) ?? data.app_version
  /** @param {string} text */
  const named = (text) => text.replaceAll('{version}', version)
  const shown = {
    ...data,
    version: named(data.version),
    groups: (data.groups ?? []).map(({ title, rows }) => ({
      title,
      rows: rows.map((row) => ({ ...row, label: named(row.label) })),
    })),
  }
  return h(
    'div',
    data.height === 'page' ? 'oui-settings oui-settings--page' : 'oui-settings',
    titleBar(shown.window),
    h('div', 'oui-settings-body', sidebar(shown), page(shown)),
    gameFrame(),
  )
}

/** @param {string} word */
function titleBar(word) {
  return h(
    'div',
    'oui-settings-titlebar oui-titlebar',
    h(
      'div',
      'oui-settings-title',
      diamond(8),
      h('span', 'oui-display oui-settings-app', APP_NAME),
      h('span', 'oui-settings-dot', '·'),
      h('span', 'oui-display oui-settings-word', word),
    ),
    h('span', 'oui-settings-close', '×'),
  )
}

/** @param {SettingsData} data */
function sidebar(data) {
  return h(
    'div',
    'oui-settings-sidebar',
    h(
      'div',
      'oui-settings-nav',
      h('span', { class: 'oui-settings-marker', '--at': data.section }),
      data.sections.map((name, index) => {
        const current = index === data.section ? ' oui-settings-current' : ''
        return h('div', `oui-display oui-settings-section${current}`, name)
      }),
    ),
    h(
      'div',
      'oui-settings-about',
      h('div', 'oui-display oui-settings-brand', APP_NAME),
      h('div', 'oui-settings-version', data.version),
    ),
  )
}

/** @param {SettingsData & { groups: Group[] }} data */
function page(data) {
  const groups = h('div', 'oui-settings-page', data.list ? list(data.list) : data.groups.map(group))
  const thumb = h('span', 'oui-settings-thumb')
  const bar = h('span', { class: 'oui-settings-bar', hidden: true }, thumb)
  groups.append(bar)
  showOverflow(groups, bar, thumb)
  return h(
    'div',
    'oui-settings-content',
    h(
      'div',
      'oui-settings-header',
      h('div', 'oui-display oui-settings-heading', data.sections[data.section]),
      h('div', 'oui-settings-summary', data.summary),
      h('div', 'oui-settings-rule', ornamentRule()),
    ),
    groups,
  )
}

/**
 * A list section -- the regular expressions: what they are and how they get in, then a row each
 * (its name, its search string, its key, the copy button and the ×) and the button that adds one.
 * @param {List} section
 */
function list({ intro, name_placeholder, empty_key, copy, add, rows }) {
  return h(
    'div',
    'oui-settings-list',
    h('div', 'oui-settings-list-intro', intro),
    h(
      'div',
      'oui-card',
      rows.flatMap((row, index) => [
        index > 0 && h('div', 'oui-settings-hairline'),
        regexRow(row, { name_placeholder, empty_key, copy }),
      ]),
    ),
    h('div', 'oui-settings-list-add', button(add)),
  )
}

/**
 * A regular expression's row: its name, its search string, its key, the copy button and the ×.
 * @param {Regex} regex
 * @param {Pick<List, 'name_placeholder' | 'empty_key' | 'copy'>} words
 */
function regexRow({ name, text, keys }, { name_placeholder, empty_key, copy }) {
  return h(
    'div',
    'oui-settings-regex',
    h(
      'span',
      { class: 'oui-settings-field oui-settings-field--name' },
      name ? h('span', null, name) : h('span', 'oui-settings-muted', name_placeholder),
    ),
    h('span', { class: 'oui-settings-field oui-settings-field--text' }, h('span', null, text)),
    h('span', 'oui-settings-recorder', keys?.length ? keycaps(keys) : h('span', 'oui-settings-muted', empty_key)),
    button(copy),
    h('span', 'oui-settings-remove', '×'),
  )
}

/**
 * Sizes the scrollbar once the page is laid out, and again as its size or the fonts change: the
 * thumb is the share of the groups that the page shows, as in the app, and the bar is there only
 * while they overflow it. It stays hidden for a page that fits.
 * @param {HTMLElement} groups
 * @param {HTMLElement} bar
 * @param {HTMLElement} thumb
 */
function showOverflow(groups, bar, thumb) {
  const size = () => {
    const overflow = groups.scrollHeight > groups.clientHeight
    bar.hidden = !overflow
    if (overflow) thumb.style.setProperty('--share', String(groups.clientHeight / groups.scrollHeight))
  }
  new ResizeObserver(size).observe(groups)
  // Only measures once more; nothing here waits for it.
  void document.fonts.ready.then(size)
}

/**
 * A group: its heading over a card of its rows, an inset hairline between them.
 * @param {Group} group
 */
function group({ title, rows }) {
  return h(
    'div',
    'oui-settings-group',
    sectionHeading(title),
    card(rows.map((row, index) => [index > 0 && h('div', 'oui-settings-hairline'), settingRow(row)])),
  )
}

/** @param {Row} row */
function settingRow({ label, note, control }) {
  const notes = [note ?? []].flat()
  return h(
    'div',
    'oui-settings-row',
    h(
      'div',
      'oui-settings-label',
      h('div', null, label),
      notes.map((line) =>
        typeof line === 'string'
          ? h('div', 'oui-settings-note', line)
          : h('div', `oui-settings-note oui-settings-note--${line.tone || 'dim'}`, line.text),
      ),
    ),
    h('div', 'oui-settings-control', [control].flat().map(controlFor)),
  )
}

/** @param {Control} control */
function controlFor(control) {
  switch (control.type) {
    case 'select':
      return select(control.value)
    case 'segmented':
      return segmented(control.options, control.picked)
    case 'stepper': {
      const element = stepper(control.value)
      if (control.canDecrease === false) element.firstElementChild?.classList.add('oui-settings-end')
      if (control.canIncrease === false) element.lastElementChild?.classList.add('oui-settings-end')
      return element
    }
    case 'switch':
      return toggleSwitch(control.on)
    case 'keys':
      return h(
        'span',
        'oui-settings-recorder',
        control.keys?.length ? keycaps(control.keys) : h('span', 'oui-settings-muted', control.empty),
      )
    case 'button':
      return button(control.label, control.kind)
    case 'field':
      return h(
        'span',
        { class: 'oui-settings-field', '--w': control.width },
        control.value ? h('span', null, control.value) : h('span', 'oui-settings-muted', control.placeholder),
      )
    default:
      throw new Error(`settings: no such control: ${JSON.stringify(control)}`)
  }
}
