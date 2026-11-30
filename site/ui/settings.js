// The settings window (crates/poe2-oracle/src/ui/settings_view.rs, 1100 × 720 px) drawn from data:
// the title bar, the sidebar with the seven sections (the current one lit) and the version under
// them, and one section's page -- its title and summary over the ornament rule, then its groups,
// each a heading over a card of rows: a label, the notes under it and a control on the right. The
// app scrolls a page longer than its window and draws a scrollbar beside it (ui/scrollbar.rs); a
// drawing shows the page at its top, with the bar while the groups outgrow it, unless its data
// stretches the window to the page (`height`).
//
// Data (data/settings.<lang>.json):
//   window    the title bar's word after the app's name ("Settings")
//   sections  the sidebar's seven section names; `section` the index of the one shown
//   summary   the shown section's line under its title
//   version   the sidebar's last line ("version {version}")
//   app_version  what {version} in `version` and in a row's label becomes when the service names
//             no release (release.js); the latest release's version when it does
//   height    "page": the window is as tall as its page, so a page longer than the app's 720 px shows
//             whole, as in a window the player has stretched; left out, 720 px and a scrolled page
//   groups    [{ title, rows: [{ label, note?, control }] }]
//     note    a line under the label, or several; a line is a string (dim) or
//             { text, tone: "dim" | "text" | "warning" }
//     control one control, or several side by side:
//             { type: "select", value }                a select showing `value`
//             { type: "segmented", options, picked }  choices side by side, `picked` lit
//             { type: "stepper", value, canDecrease?, canIncrease? }   false dims that end
//             { type: "switch", on }
//             { type: "keys", keys, empty? }           a hotkey recorder: keycaps, or `empty`
//             { type: "button", label, kind? }         kind: primary | secondary | danger
//             { type: "field", value?, placeholder?, width? }   a text field, 250 px wide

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
} from "./dom.js";
import { latestVersion } from "./release.js";

const APP_NAME = "PoE2 Oracle";

export async function render(data) {
    const version = (await latestVersion) ?? data.app_version;
    const named = (text) => text.replaceAll("{version}", version);
    const shown = {
        ...data,
        version: named(data.version),
        groups: (data.groups ?? []).map((group) => ({
            ...group,
            rows: group.rows.map((row) => ({ ...row, label: named(row.label) })),
        })),
    };
    return h(
        "div",
        data.height === "page" ? "oui-settings oui-settings--page" : "oui-settings",
        titleBar(shown.window),
        h("div", "oui-settings-body", sidebar(shown), page(shown)),
        gameFrame(),
    );
}

function titleBar(word) {
    return h(
        "div",
        "oui-settings-titlebar oui-titlebar",
        h(
            "div",
            "oui-settings-title",
            diamond(8),
            h("span", "oui-display oui-settings-app", APP_NAME),
            h("span", "oui-settings-dot", "·"),
            h("span", "oui-display oui-settings-word", word),
        ),
        h("span", "oui-settings-close", "×"),
    );
}

function sidebar(data) {
    return h(
        "div",
        "oui-settings-sidebar",
        h(
            "div",
            "oui-settings-nav",
            h("span", { class: "oui-settings-marker", "--at": data.section }),
            data.sections.map((name, index) => {
                const current = index === data.section ? " oui-settings-current" : "";
                return h("div", `oui-display oui-settings-section${current}`, name);
            }),
        ),
        h(
            "div",
            "oui-settings-about",
            h("div", "oui-display oui-settings-brand", APP_NAME),
            h("div", "oui-settings-version", data.version),
        ),
    );
}

function page(data) {
    const groups = h("div", "oui-settings-page", data.list ? list(data.list) : data.groups.map(group));
    const thumb = h("span", "oui-settings-thumb");
    const bar = h("span", { class: "oui-settings-bar", hidden: true }, thumb);
    groups.append(bar);
    showOverflow(groups, bar, thumb);
    return h(
        "div",
        "oui-settings-content",
        h(
            "div",
            "oui-settings-header",
            h("div", "oui-display oui-settings-heading", data.sections[data.section]),
            h("div", "oui-settings-summary", data.summary),
            h("div", "oui-settings-rule", ornamentRule()),
        ),
        groups,
    );
}

/**
 * A list section -- the regular expressions: what they are and how they get in, then a row each
 * (its name, its search string, its key, the copy button and the ×) and the button that adds one.
 */
function list({ intro, name_placeholder, empty_key, copy, add, rows }) {
    return h(
        "div",
        "oui-settings-list",
        h("div", "oui-settings-list-intro", intro),
        h(
            "div",
            "oui-card",
            rows.flatMap((row, index) => [
                index > 0 && h("div", "oui-settings-hairline"),
                regexRow(row, { name_placeholder, empty_key, copy }),
            ]),
        ),
        h("div", "oui-settings-list-add", button(add)),
    );
}

/** A regular expression's row: its name, its search string, its key, the copy button and the ×. */
function regexRow({ name, text, keys }, { name_placeholder, empty_key, copy }) {
    return h(
        "div",
        "oui-settings-regex",
        h(
            "span",
            { class: "oui-settings-field oui-settings-field--name" },
            name ? h("span", null, name) : h("span", "oui-settings-muted", name_placeholder),
        ),
        h("span", { class: "oui-settings-field oui-settings-field--text" }, h("span", null, text)),
        h(
            "span",
            "oui-settings-recorder",
            keys?.length ? keycaps(keys) : h("span", "oui-settings-muted", empty_key),
        ),
        button(copy),
        h("span", "oui-settings-remove", "×"),
    );
}

/**
 * Sizes the scrollbar once the page is laid out, and again as its size or the fonts change: the
 * thumb is the share of the groups that the page shows, as in the app, and the bar is there only
 * while they overflow it. It stays hidden for a page that fits.
 */
function showOverflow(groups, bar, thumb) {
    const size = () => {
        const overflow = groups.scrollHeight > groups.clientHeight;
        bar.hidden = !overflow;
        if (overflow) thumb.style.setProperty("--share", groups.clientHeight / groups.scrollHeight);
    };
    new ResizeObserver(size).observe(groups);
    document.fonts.ready.then(size);
}

/** A group: its heading over a card of its rows, an inset hairline between them. */
function group({ title, rows }) {
    return h(
        "div",
        "oui-settings-group",
        sectionHeading(title),
        card(rows.map((row, index) => [index > 0 && h("div", "oui-settings-hairline"), settingRow(row)])),
    );
}

function settingRow({ label, note, control }) {
    const notes = [note ?? []].flat();
    return h(
        "div",
        "oui-settings-row",
        h(
            "div",
            "oui-settings-label",
            h("div", null, label),
            notes.map((line) =>
                typeof line === "string"
                    ? h("div", "oui-settings-note", line)
                    : h("div", `oui-settings-note oui-settings-note--${line.tone || "dim"}`, line.text),
            ),
        ),
        h("div", "oui-settings-control", [control].flat().map(controlFor)),
    );
}

function controlFor(control) {
    switch (control.type) {
        case "select":
            return select(control.value);
        case "segmented":
            return segmented(control.options, control.picked);
        case "stepper": {
            const element = stepper(control.value);
            if (control.canDecrease === false) element.firstChild.classList.add("oui-settings-end");
            if (control.canIncrease === false) element.lastChild.classList.add("oui-settings-end");
            return element;
        }
        case "switch":
            return toggleSwitch(control.on);
        case "keys":
            return h(
                "span",
                "oui-settings-recorder",
                control.keys?.length ? keycaps(control.keys) : h("span", "oui-settings-muted", control.empty),
            );
        case "button":
            return button(control.label, control.kind);
        case "field":
            return h(
                "span",
                { class: "oui-settings-field", "--w": control.width },
                control.value
                    ? h("span", null, control.value)
                    : h("span", "oui-settings-muted", control.placeholder),
            );
        default:
            throw new Error(`settings: no control of type ${control.type}`);
    }
}
