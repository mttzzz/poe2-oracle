// The site's report form (report.html and ru/report.html). It sends the service the same JSON
// report the app's window does (crates/oracle-protocol: `kind` bug or idea, `source` "site") and
// says how it went, in the page's own words: they live on the form's data-* attributes, so both
// languages share this script. Without JavaScript the form stays hidden and a <noscript> note
// says why.

import { find } from './find.js'

const ENDPOINT = '/api/v1/reports'
// Report::check's limits: the text, trimmed, is at most 8000 characters, the contact 200.
const MAX_TEXT = 8000
const MAX_CONTACT = 200

const form = find(document, '#report', HTMLFormElement)
const text = find(form, '#text', HTMLTextAreaElement)
const contact = find(form, '#contact', HTMLInputElement)
const website = find(form, '#website', HTMLInputElement)
/** @type {NodeListOf<HTMLInputElement>} */
const kinds = form.querySelectorAll('input[name=kind]')
const send = find(form, 'button[type=submit]', HTMLButtonElement)
const counter = find(form, '#text-count', HTMLElement)
const status = find(form, '.status', HTMLElement)
const sent = find(document, '#report-sent', HTMLElement)
const sentStatus = find(sent, '.status', HTMLElement)
const another = find(sent, 'button', HTMLButtonElement)
let busy = false

/**
 * The page's own words: the form's data-* attribute `name`, its `{key}`s filled in from `values`.
 * @param {string} name
 * @param {Record<string, string | number>} [values]
 */
function words(name, values = {}) {
  return (form.dataset[name] ?? '').replace(/\{(?<key>\w+)\}/g, (whole, key) => String(values[key] ?? whole))
}

/** What the message is about: "bug" or "idea". */
function kind() {
  return [...kinds].find((radio) => radio.checked)?.value
}

/**
 * Characters as the service counts them: Unicode scalar values, not UTF-16 units.
 * @param {string} value
 */
function length(value) {
  return Array.from(value).length
}

function valid() {
  const body = text.value.trim()
  return body !== '' && length(body) <= MAX_TEXT && length(contact.value.trim()) <= MAX_CONTACT
}

function refresh() {
  counter.textContent = `${text.value.length} / ${MAX_TEXT}`
  send.disabled = busy || !valid()
}

function kindChanged() {
  text.placeholder = text.dataset[`placeholder${kind() === 'idea' ? 'Idea' : 'Bug'}`] ?? ''
}

/**
 * Why the service refused the report, in the app window's words and by its rules.
 * @param {Response} answer
 */
function reason(answer) {
  switch (answer.status) {
    case 400:
      return words('invalid')
    case 413:
      return words('tooLarge')
    case 429: {
      // Seconds; without them, an hour, as the app assumes.
      const seconds = Number.parseInt(answer.headers.get('Retry-After') ?? '', 10)
      const minutes = Number.isFinite(seconds) ? Math.max(1, Math.ceil(seconds / 60)) : 60
      return words('rateLimited', { minutes })
    }
    default:
      return words('unavailable')
  }
}

/**
 * Lets the form send again, saying what went wrong: `message`, or '' when nothing did.
 * @param {string} message
 */
function settle(message) {
  busy = false
  send.textContent = words('send')
  status.textContent = message ? words('failed', { reason: message }) : ''
  status.classList.toggle('error', Boolean(message))
  refresh()
}

async function submit() {
  if (busy || !valid()) return
  busy = true
  send.disabled = true
  send.textContent = words('sending')
  status.textContent = ''
  const report = {
    kind: kind(),
    source: 'site',
    text: text.value.trim(),
    website: website.value,
    // JSON leaves an undefined key out.
    contact: contact.value.trim() || undefined,
  }

  let answer
  try {
    answer = await fetch(ENDPOINT, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(report),
    })
  } catch {
    settle(words('noConnection', { host: location.host }))
    return
  }
  if (!answer.ok) {
    settle(reason(answer))
    return
  }
  const { id } = await answer.json().catch(() => ({ id: 0 }))
  settle('')
  form.hidden = true
  sent.hidden = false
  sentStatus.textContent = id ? words('sent', { id }) : words('sentNoId')
  another.focus()
}

form.addEventListener('submit', (event) => {
  event.preventDefault()
  // Says on the page itself how it went.
  void submit()
})

another.addEventListener('click', () => {
  form.reset()
  kindChanged()
  refresh()
  sent.hidden = true
  form.hidden = false
  text.focus()
})

for (const radio of kinds) radio.addEventListener('change', kindChanged)
text.addEventListener('input', refresh)
contact.addEventListener('input', refresh)

kindChanged()
refresh()
form.hidden = false
