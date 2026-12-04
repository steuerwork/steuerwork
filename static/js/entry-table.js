// Movable column lines for the entry table.
//
// Like a spreadsheet, columns have widths of their own, in CSS pixels,
// given by the table's <col width> attributes, which the server renders
// from the "entry-column-widths" cookie. Beschreibung, the last column, takes
// the rest of the content width unless it has been widened beyond it.
//
// This script puts a separator on each column line. The lines between two
// columns move width from one neighbour to the other. The table's right
// edge widens or narrows Beschreibung: beyond the content width the table
// grows and scrolls sideways; it never gets narrower than the content.
// Each line moves by dragging it or with the arrow keys while it has
// focus. The new widths go into the cookie.
//
// The header row sticks to the top of the window by CSS while the table
// fits the content. A table wider than the content scrolls sideways in an
// area of its own, where CSS can't keep the header at the window's top,
// so the script moves the header itself then.
//
// Without this script the table keeps the widths the server rendered.
const COOKIE = "entry-column-widths";
/** An earlier version's cookie with shares of the table; never read. */
const LEGACY_COOKIE = "entry-columns";
const COOKIE_MAX_AGE = 365 * 24 * 60 * 60;
/** Pixels moved by one arrow key press, and with Shift. */
const STEP = 8;
const BIG_STEP = 40;
/** The column Beschreibung, which takes the rest of the content width. */
const LAST = 4;
function enhance(table) {
    const area = table.parentElement;
    const min = Number(table.dataset["columnMin"]);
    const columns = Array.from(table.querySelectorAll("colgroup > col"));
    const headers = Array.from(table.querySelectorAll("thead th"));
    if (!area || !Number.isInteger(min) || columns.length <= LAST || headers.length !== columns.length) {
        return;
    }
    // Columns after Beschreibung, such as Storno, keep their widths.
    const trailing = columns
        .slice(LAST + 1)
        .reduce((sum, column) => sum + (Number(column.getAttribute("width")) || 0), 0);
    // Widths of the row number and the three fixed data columns, and
    // Beschreibung's own width if it has one.
    const widths = columns.slice(0, LAST).map((column) => Number(column.getAttribute("width")));
    if (widths.some((width) => !Number.isInteger(width) || width <= 0)) {
        return;
    }
    const own = columns[LAST]?.getAttribute("width");
    let description = own ? Number(own) : null;
    const names = headers.map((header) => (header.querySelector(".col-name") ?? header).textContent?.trim() ?? "");
    const rtl = getComputedStyle(table).direction === "rtl";
    /** What Beschreibung gets when it takes the rest of the content. */
    const rest = () => area.clientWidth - widths.reduce((sum, width) => sum + width, 0) - trailing - 1;
    const descriptionWidth = () => description ?? Math.max(rest(), min);
    const separators = [];
    const placeHeader = () => {
        // Only a table that scrolls sideways needs this; otherwise CSS keeps
        // the header at the top of the window.
        const wide = area.classList.contains("is-wide");
        const tableBox = table.getBoundingClientRect();
        const headerHeight = headers[0]?.getBoundingClientRect().height ?? 0;
        const shift = wide ? Math.min(Math.max(-tableBox.top, 0), tableBox.height - headerHeight) : 0;
        for (const header of headers) {
            header.style.transform = shift > 0 ? `translateY(${shift}px)` : "";
        }
        const bottom = tableBox.bottom;
        for (const separator of separators) {
            const top = separator.parentElement?.getBoundingClientRect().top ?? bottom;
            separator.style.blockSize = `${Math.max(0, bottom - top)}px`;
        }
    };
    const render = () => {
        // A Beschreibung narrower than the rest of the content takes the rest.
        if (description !== null && description <= rest()) {
            description = null;
        }
        widths.forEach((width, index) => columns[index]?.setAttribute("width", String(width)));
        if (description === null) {
            columns[LAST]?.removeAttribute("width");
        }
        else {
            columns[LAST]?.setAttribute("width", String(description));
        }
        area.classList.toggle("is-wide", description !== null);
        separators.forEach((separator, index) => {
            const left = index + 1;
            const leftWidth = left === LAST ? descriptionWidth() : (widths[left] ?? 0);
            if (left === LAST) {
                separator.setAttribute("aria-valuemin", String(Math.max(rest(), min)));
                separator.setAttribute("aria-valuemax", "6400");
                separator.setAttribute("aria-valuenow", String(leftWidth));
                separator.setAttribute("aria-valuetext", `${names[LAST]} ${leftWidth} Pixel breit`);
                return;
            }
            const rightWidth = left + 1 === LAST ? descriptionWidth() : (widths[left + 1] ?? 0);
            separator.setAttribute("aria-valuemin", String(min));
            separator.setAttribute("aria-valuemax", String(leftWidth + rightWidth - min));
            separator.setAttribute("aria-valuenow", String(leftWidth));
            separator.setAttribute("aria-valuetext", `${names[left]} ${leftWidth} Pixel, ${names[left + 1]} ${rightWidth} Pixel breit`);
        });
        placeHeader();
    };
    // Clear what an earlier version stored, so it can't come back.
    if (document.cookie.split(";").some((pair) => pair.trim().startsWith(`${LEGACY_COOKIE}=`))) {
        document.cookie = `${LEGACY_COOKIE}=; Path=/; Max-Age=0; SameSite=Lax`;
    }
    const save = () => {
        const data = [...widths.slice(1), ...(description === null ? [] : [description])].join(".");
        document.cookie = `${COOKIE}=${data}; Path=/; Max-Age=${COOKIE_MAX_AGE}; SameSite=Lax`;
    };
    /** Moves line `left` (after column `left`) by `delta` pixels from where it was. */
    const move = (left, from, fromDescription, delta) => {
        if (left === LAST) {
            description = Math.min(Math.max(fromDescription + delta, min), 6400);
        }
        else {
            const right = left + 1;
            const rightFrom = right === LAST ? fromDescription : (from[right] ?? 0);
            const total = (from[left] ?? 0) + rightFrom;
            const next = Math.min(Math.max((from[left] ?? 0) + delta, min), total - min);
            widths[left] = next;
            if (right === LAST) {
                // Beschreibung keeps its own width only if it has one.
                description = description === null ? null : total - next;
            }
            else {
                widths[right] = total - next;
            }
        }
        render();
    };
    for (let left = 1; left <= LAST; left += 1) {
        const header = headers[left];
        if (!header) {
            continue;
        }
        const separator = document.createElement("div");
        separator.className = left === LAST ? "col-separator col-separator-end" : "col-separator";
        separator.setAttribute("role", "separator");
        separator.setAttribute("aria-orientation", "vertical");
        separator.setAttribute("aria-label", left === LAST ? `Rechter Rand von ${names[LAST]}` : `Grenze zwischen ${names[left]} und ${names[left + 1]}`);
        separator.tabIndex = 0;
        separator.addEventListener("pointerdown", (event) => {
            if (event.button !== 0) {
                return;
            }
            event.preventDefault();
            separator.setPointerCapture(event.pointerId);
            separator.classList.add("is-dragging");
            const start = event.clientX;
            const from = [...widths];
            const fromDescription = descriptionWidth();
            const onMove = (moved) => {
                move(left, from, fromDescription, Math.round((moved.clientX - start) * (rtl ? -1 : 1)));
            };
            const onUp = () => {
                separator.removeEventListener("pointermove", onMove);
                separator.removeEventListener("pointerup", onUp);
                separator.removeEventListener("pointercancel", onUp);
                separator.classList.remove("is-dragging");
                save();
            };
            separator.addEventListener("pointermove", onMove);
            separator.addEventListener("pointerup", onUp);
            separator.addEventListener("pointercancel", onUp);
        });
        separator.addEventListener("keydown", (event) => {
            const step = event.shiftKey ? BIG_STEP : STEP;
            const forward = rtl ? -1 : 1;
            let delta;
            switch (event.key) {
                case "ArrowLeft":
                    delta = -step * forward;
                    break;
                case "ArrowRight":
                    delta = step * forward;
                    break;
                case "Home":
                    delta = -10_000;
                    break;
                case "End":
                    delta = left === LAST ? 0 : 10_000;
                    break;
                default:
                    return;
            }
            event.preventDefault();
            move(left, [...widths], descriptionWidth(), delta);
            save();
        });
        header.append(separator);
        separators.push(separator);
    }
    render();
    new ResizeObserver(render).observe(area);
    let pending = false;
    addEventListener("scroll", () => {
        if (!pending) {
            pending = true;
            requestAnimationFrame(() => {
                pending = false;
                placeHeader();
            });
        }
    }, { passive: true });
}
// Values in their usual form, and checked, as soon as a cell is left.
//
// The functions below read dates and amounts as the server does: they are
// ports of its readers (src/german.rs and the table's own checks), with
// the same outcomes for the same text, tested against the same cases on
// both sides. A value that reads unambiguously is rewritten in its usual
// form; anything else stays as typed. A value saving would refuse gets the
// server's message at its cell, which the page hands over in a template,
// so both say the same; an empty cell gets none, since what is missing is
// said on saving. The server checks everything again on saving and stays
// the only authority. Amounts are handled as digits in text, never as
// numbers, so no rounding can creep in.
/** White space as the server trims it: Unicode's, which differs from JavaScript's own. */
const trimStart = (text) => text.replace(/^\p{White_Space}+/u, "");
const trimEnd = (text) => text.replace(/\p{White_Space}+$/u, "");
const trim = (text) => trimStart(trimEnd(text));
/** ASCII digits only, as the server reads them; also true for "". */
const allDigits = (text) => /^[0-9]*$/.test(text);
const pad2 = (value) => String(value).padStart(2, "0");
/** Splits text into exactly three parts. */
function split3(text, separator) {
    const [first, second, third, ...more] = text.split(separator);
    return first !== undefined && second !== undefined && third !== undefined && more.length === 0
        ? [first, second, third]
        : null;
}
function daysInMonth(year, month) {
    const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
    return [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1] ?? 0;
}
/** A date written as TT.MM.JJJJ (day and month with one or two digits) or as ISO. */
function parseDate(text) {
    const trimmed = trim(text);
    if (trimmed === "") {
        return "date-empty";
    }
    let parts;
    const german = split3(trimmed, ".");
    const iso = german ? null : split3(trimmed, "-");
    if (german) {
        const [day, month] = german;
        if (day.length < 1 || day.length > 2 || month.length < 1 || month.length > 2) {
            return "date-format";
        }
        parts = german;
    }
    else if (iso) {
        const [year, month, day] = iso;
        if (day.length !== 2 || month.length !== 2) {
            return "date-format";
        }
        parts = [day, month, year];
    }
    else {
        return "date-format";
    }
    const [day, month, year] = parts;
    if (year.length !== 4 || !parts.every(allDigits)) {
        return "date-format";
    }
    const date = { year: Number(year), month: Number(month), day: Number(day) };
    return date.month < 1 || date.month > 12 || date.day < 1 || date.day > daysInMonth(date.year, date.month)
        ? "date-no-such-day"
        : date;
}
/**
 * A date typed short, completed for a table of `year`: 15.3. takes the
 * year, 15.3.26 its century. `null` for any other text.
 */
function completeShortDate(text, year) {
    const parts = split3(trim(text), ".");
    if (!parts) {
        return null;
    }
    const [day, month, rest] = parts;
    const short = (part) => part.length >= 1 && part.length <= 2 && allDigits(part);
    if (!short(day) || !short(month)) {
        return null;
    }
    const start = `${day.padStart(2, "0")}.${month.padStart(2, "0")}.`;
    if (rest.length === 0) {
        return start + String(year).padStart(4, "0");
    }
    return rest.length === 2 && allDigits(rest) ? start + pad2(Math.floor(year / 100)) + rest : null;
}
/** A date typed into the table of `taxYear`. */
const readDate = (text, taxYear) => parseDate(completeShortDate(text, taxYear) ?? text);
/**
 * A date as TT.MM.JJJJ: written that way or as ISO, or typed short in a
 * table of `taxYear`. `null` if the text isn't such a date.
 */
export function normaliseDate(text, taxYear) {
    const date = readDate(text, taxYear);
    return typeof date === "string"
        ? null
        : `${pad2(date.day)}.${pad2(date.month)}.${String(date.year).padStart(4, "0")}`;
}
/** The largest number of cents the server can hold before it calls an amount too large. */
const I64_MAX = "9223372036854775807";
/** Text without the euro sign before or after it. */
function withoutEuro(text) {
    const rest = trimEnd(trim(text).replace(/€$/, ""));
    return trimStart(rest.replace(/^€/, ""));
}
/** Whole euros: digits, optionally grouped in thousands by full stops. */
function parseEuros(text) {
    const [first = "", ...groups] = text.split(".");
    if (first === "" || !allDigits(first) || groups.some((group) => group.length !== 3 || !allDigits(group))) {
        return "amount-format";
    }
    if (groups.length > 0 && first.length > 3) {
        return "amount-format";
    }
    const digits = (first + groups.join("")).replace(/^0+(?=\d)/, "");
    return digits.length > I64_MAX.length || (digits.length === I64_MAX.length && digits > I64_MAX)
        ? "amount-too-large"
        : digits;
}
/** An amount written the German way, 1.234,50, with € allowed around it. */
function parseAmount(text) {
    const rest = withoutEuro(text);
    if (rest === "") {
        return "amount-empty";
    }
    const comma = rest.indexOf(",");
    if (comma < 0) {
        // Without a comma, one or two digits after a full stop are cents
        // written with a decimal point.
        const dot = rest.lastIndexOf(".");
        const before = rest.slice(0, dot);
        const after = rest.slice(dot + 1);
        if (dot >= 0 && after.length >= 1 && after.length <= 2 && allDigits(after) && before !== "" && allDigits(before)) {
            return "amount-dot";
        }
    }
    const euros = parseEuros(comma < 0 ? rest : rest.slice(0, comma));
    if (euros.startsWith("amount-")) {
        return euros;
    }
    const cents = comma < 0 ? "00" : rest.slice(comma + 1);
    if (!allDigits(cents) || cents.length < 1 || cents.length > 2) {
        return "amount-format";
    }
    return { euros, cents: cents.padEnd(2, "0") };
}
/** An amount as typed into a form: also 15.50, 1 200,50 and 15,-. */
function parseTypedAmount(text) {
    let rest = withoutEuro(text);
    rest = rest.endsWith(",--") ? rest.slice(0, -3) : rest.endsWith(",-") ? rest.slice(0, -2) : rest;
    if (/[ \u00a0\u202f]/.test(rest)) {
        // Spaces only ever group thousands.
        const grouped = parseAmount(rest.replace(/[ \u00a0\u202f]/g, "."));
        return grouped === "amount-dot" ? "amount-format" : grouped;
    }
    const dot = rest.indexOf(".");
    const euros = rest.slice(0, dot);
    const cents = rest.slice(dot + 1);
    if (!rest.includes(",") && dot >= 0 && euros !== "" && allDigits(euros) && cents.length >= 1 && cents.length <= 2 && allDigits(cents)) {
        return parseAmount(`${euros},${cents}`);
    }
    return parseAmount(rest);
}
/** An amount as typed into the table, with + or - before it. */
function readAmount(text) {
    const trimmed = trim(text);
    const negative = trimmed.startsWith("-");
    const number = negative || trimmed.startsWith("+") ? trimmed.slice(1) : trimmed;
    if (/^[-+]/.test(trimStart(number))) {
        return "amount-format";
    }
    const amount = parseTypedAmount(number);
    return typeof amount === "string" ? amount : { negative, ...amount };
}
/** The most euro digits a payment may have: up to 999.999.999,99 €. */
const MAX_EURO_DIGITS = 9;
/**
 * An amount in German form with its sign, such as -1.234,50, from the ways
 * a typed amount may be written: 1234, 1.234,5, 15.50, 1 200,50, 15,-,
 * with + or - before it and € around it. `null` if the text isn't such an
 * amount, or one too large for a payment.
 */
export function normaliseAmount(text) {
    const amount = readAmount(text);
    if (typeof amount === "string" || amount.euros.length > MAX_EURO_DIGITS) {
        return null;
    }
    const zero = amount.euros === "0" && amount.cents === "00";
    const grouped = amount.euros.replace(/\B(?=(\d{3})+$)/g, ".");
    return `${amount.negative && !zero ? "-" : ""}${grouped},${amount.cents}`;
}
/**
 * What saving would refuse in the cell `name` of the table of `taxYear`,
 * named as the page's messages are, or `null`: also for an empty cell.
 */
export function cellProblem(name, text, taxYear) {
    switch (name) {
        case "date": {
            const date = readDate(text, taxYear);
            if (typeof date === "string") {
                return date === "date-empty" ? null : date;
            }
            return date.year === taxYear ? null : "date-other-year";
        }
        case "amount": {
            const amount = readAmount(text);
            if (typeof amount === "string") {
                return amount === "amount-empty" ? null : amount === "amount-too-large" ? amount : "amount-format";
            }
            if (amount.euros.length > MAX_EURO_DIGITS) {
                return "amount-too-large";
            }
            return amount.euros === "0" && amount.cents === "00" ? "amount-zero" : null;
        }
        case "reference": {
            const reference = trim(text);
            if ([...reference].length > 50) {
                return "reference-too-long";
            }
            return /\p{Cc}/u.test(reference) ? "reference-control" : null;
        }
        case "description":
            return [...trim(text)].length > 300 ? "description-too-long" : null;
        default:
            return null;
    }
}
/** Puts a date or amount in a cell into its usual form, where it reads unambiguously. */
function tidy(input, taxYear) {
    const value = input.name === "date" && Number.isInteger(taxYear)
        ? normaliseDate(input.value, taxYear)
        : input.name === "amount"
            ? normaliseAmount(input.value)
            : null;
    if (value !== null && value !== input.value) {
        input.value = value;
    }
}
/** How long a new message waits before it is spoken, so it follows the next cell's name. */
const SPEAK_DELAY = 500;
let speaking = null;
/** Says a cell's new message through the page's polite live region, a moment later. */
function speak(input, text) {
    const status = document.getElementById("sheet-status");
    const cell = input.closest("td");
    const row = input.closest("tr");
    const column = cell?.closest("table")?.tHead?.rows[0]?.cells[cell.cellIndex]?.querySelector(".col-name");
    if (!status || !cell || !row || !column) {
        return;
    }
    silence(null);
    const said = `Zeile ${row.sectionRowIndex + 1}, ${column.textContent?.trim() ?? ""}: ${text}`;
    speaking = { input, timer: window.setTimeout(() => (status.textContent = said), SPEAK_DELAY) };
}
/** Takes back what is being said about `input` (or anything, with null). */
function silence(input) {
    if (speaking && (input === null || speaking.input === input)) {
        window.clearTimeout(speaking.timer);
        speaking = null;
    }
}
/**
 * Marks `input`'s cell with the message for its value, as the server marks
 * it, or clears the mark and its line in the error summary. Returns the
 * message now shown, if it is a new one.
 */
function check(input, taxYear) {
    const cell = input.closest("td");
    const messages = document.getElementById("cell-messages");
    if (!cell || !(messages instanceof HTMLTemplateElement) || !Number.isInteger(taxYear)) {
        return null;
    }
    const problem = cellProblem(input.name, input.value, taxYear);
    const text = problem
        ? (messages.content.querySelector(`[data-problem='${problem}']`)?.textContent ?? null)
        : null;
    const id = `${input.id}-error`;
    let shown = cell.querySelector(".cell-error");
    const described = (input.getAttribute("aria-describedby") ?? "")
        .split(" ")
        .filter((token) => token !== "" && token !== id);
    if (text === null) {
        shown?.remove();
        cell.classList.remove("cell-invalid");
        input.removeAttribute("aria-invalid");
        input.setAttribute("aria-describedby", described.join(" "));
        silence(input);
        document.querySelector(`.error-summary a[href='#${CSS.escape(input.id)}']`)?.closest("li")?.remove();
        return null;
    }
    const fresh = shown?.textContent !== text;
    if (!shown) {
        shown = document.createElement("span");
        shown.className = "cell-error";
        shown.id = id;
        cell.append(shown);
    }
    shown.textContent = text;
    cell.classList.add("cell-invalid");
    input.setAttribute("aria-invalid", "true");
    input.setAttribute("aria-describedby", [...described, shown.id].join(" "));
    return fresh ? text : null;
}
/**
 * Checks `input` after its value changed; a Beleg-Nr. also checks the
 * row's Beschreibung, which may be left out once a Beleg-Nr. is given.
 */
function recheck(input, taxYear) {
    const text = check(input, taxYear);
    if (input.name === "reference" && trim(input.value) !== "") {
        const description = input.closest("tr")?.querySelector("input[name='description']");
        if (description) {
            check(description, taxYear);
        }
    }
    return text;
}
function checkOnLeaving(table) {
    const taxYear = Number(table.dataset["taxYear"]);
    table.addEventListener("focusout", (event) => {
        const input = event.target;
        if (input instanceof HTMLInputElement && input.type === "text") {
            tidy(input, taxYear);
        }
    });
    // A changed value is checked as its cell is left, never while typing.
    table.addEventListener("change", (event) => {
        const input = event.target;
        if (input instanceof HTMLInputElement && input.type === "text") {
            const text = recheck(input, taxYear);
            if (text !== null) {
                speak(input, text);
            }
        }
    });
}
/** The columns with values, Beleg-Nr. to Beschreibung, which a range covers. */
const FIRST_VALUE = 1;
const LAST_VALUE = 4;
/** How long a range has to stay unchanged before it is announced. */
const ANNOUNCE_DELAY = 400;
/** The value a cell holds: its control's, or a cancelled row's stored one. */
const valueOf = (cell) => cell.querySelector("input[name]:not([type='checkbox'])")?.value ?? "";
/**
 * Rows of values as tab-separated text, as spreadsheets put it on the
 * clipboard: a value with a tab, line break or quote is quoted, its quotes
 * doubled.
 */
export function toTsv(rows) {
    const quote = (value) => (/[\t\r\n"]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value);
    return rows.map((row) => row.map(quote).join("\t")).join("\r\n");
}
/**
 * Rows of values from tab-separated text as spreadsheets write it: lines
 * end with CR LF, LF or CR, a quoted value may hold tabs, line breaks and
 * doubled quotes, and a final line break ends the last row rather than
 * starting an empty one.
 */
export function fromTsv(text) {
    const rows = [];
    let row = [];
    let value = "";
    let index = 0;
    let quoted = false;
    while (index < text.length) {
        const char = text[index] ?? "";
        if (quoted) {
            if (char === '"' && text[index + 1] === '"') {
                value += '"';
                index += 2;
                continue;
            }
            if (char === '"') {
                quoted = false;
            }
            else {
                value += char;
            }
            index += 1;
            continue;
        }
        if (char === '"' && value === "") {
            quoted = true;
        }
        else if (char === "\t") {
            row.push(value);
            value = "";
        }
        else if (char === "\r" || char === "\n") {
            row.push(value);
            rows.push(row);
            row = [];
            value = "";
            if (char === "\r" && text[index + 1] === "\n") {
                index += 1;
            }
        }
        else {
            value += char;
        }
        index += 1;
    }
    if (value !== "" || row.length > 0) {
        row.push(value);
        rows.push(row);
    }
    return rows;
}
/** A random version 4 UUID, also where `crypto.randomUUID` is missing. */
function uuid() {
    const bytes = crypto.getRandomValues(new Uint8Array(16));
    bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x40;
    bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
    const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}
/** Rows of values as a plain HTML table, for pasting into other programs. */
export function toHtmlTable(rows) {
    const escape = (value) => value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
    const body = rows.map((row) => `<tr>${row.map((value) => `<td>${escape(value)}</td>`).join("")}</tr>`).join("");
    return `<table><tbody>${body}</tbody></table>`;
}
/** The element of a cell that takes focus: its control or link, or the cell. */
function gridTarget(cell) {
    return cell.querySelector("a[href], input:not([type='hidden'])") ?? cell;
}
const isText = (element) => element instanceof HTMLInputElement && element.type === "text";
/** Sent by the grid on the table after a change it made itself, such as a paste. */
const CHANGED = "sheet-change";
function navigate(table) {
    const body = table.tBodies[0];
    const sheet = table.closest(".sheet");
    const keys = document.getElementById("sheet-keys");
    const tools = document.getElementById("sheet-tools");
    const short = document.getElementById("sheet-keys-short");
    if (!body || !sheet) {
        return;
    }
    const rtl = getComputedStyle(table).direction === "rtl";
    let on = false;
    let active = null;
    let mode = "select";
    /** The value the active cell had when it was reached. */
    let before = "";
    let pointing = false;
    const taxYear = Number(table.dataset["taxYear"]);
    const cellOf = (element) => {
        const cell = element instanceof Element ? element.closest("td, th") : null;
        return cell instanceof HTMLTableCellElement && cell.parentElement?.parentElement === body ? cell : null;
    };
    const at = (row, column) => body.rows[row]?.cells[column] ?? null;
    const targets = () => Array.from(body.rows).flatMap((row) => Array.from(row.cells, gridTarget));
    const positionOf = (element) => {
        const cell = cellOf(element);
        return cell ? [cell.parentElement.sectionRowIndex, cell.cellIndex] : null;
    };
    const isValue = (column) => column >= FIRST_VALUE && column <= LAST_VALUE;
    const lastRow = () => body.rows.length - 1;
    // A range of several cells: from its anchor to its corner. The active
    // cell keeps focus and the range is announced, as in spreadsheets.
    const status = document.getElementById("sheet-status");
    const names = Array.from(table.querySelectorAll("thead th"), (header) => (header.querySelector(".col-name") ?? header).textContent?.trim() ?? "");
    let anchor = null;
    let corner = null;
    let marked = [];
    let announcing = 0;
    const range = () => {
        if (!anchor || !corner || (anchor[0] === corner[0] && anchor[1] === corner[1])) {
            return null;
        }
        return {
            top: Math.min(anchor[0], corner[0]),
            bottom: Math.max(anchor[0], corner[0]),
            left: Math.min(anchor[1], corner[1]),
            right: Math.max(anchor[1], corner[1]),
        };
    };
    const describe = (chosen) => {
        const rows = chosen.top === chosen.bottom ? `Zeile ${chosen.top + 1}` : `Zeilen ${chosen.top + 1} bis ${chosen.bottom + 1}`;
        const columns = chosen.left === chosen.right
            ? `Spalte ${names[chosen.left]}`
            : `Spalten ${names[chosen.left]} bis ${names[chosen.right]}`;
        const allRows = chosen.top === 0 && chosen.bottom === lastRow();
        const allColumns = chosen.left === FIRST_VALUE && chosen.right === LAST_VALUE;
        if (allRows && allColumns) {
            return "Alle Zeilen ausgewählt";
        }
        return allRows ? `${columns} ausgewählt` : allColumns ? `${rows} ausgewählt` : `${columns}, ${rows} ausgewählt`;
    };
    const announce = (text) => {
        clearTimeout(announcing);
        if (!status) {
            return;
        }
        if (!text) {
            status.textContent = "";
            return;
        }
        // Newer news than a cell's message still waiting to be said.
        silence(null);
        // Only once the range rests, so moving it doesn't flood the speech.
        announcing = setTimeout(() => {
            status.textContent = text;
        }, ANNOUNCE_DELAY);
    };
    /** Marks the cells of the range, and only those. */
    const mark = () => {
        for (const cell of marked) {
            cell.removeAttribute("aria-selected");
            cell.classList.remove("is-selected", "range-top", "range-bottom", "range-start", "range-end");
        }
        marked = [];
        const chosen = range();
        if (!chosen) {
            announce("");
            return;
        }
        for (let row = chosen.top; row <= chosen.bottom; row += 1) {
            for (let column = chosen.left; column <= chosen.right; column += 1) {
                const cell = at(row, column);
                if (!cell) {
                    continue;
                }
                cell.setAttribute("aria-selected", "true");
                cell.classList.add("is-selected");
                cell.classList.toggle("range-top", row === chosen.top);
                cell.classList.toggle("range-bottom", row === chosen.bottom);
                cell.classList.toggle("range-start", column === chosen.left);
                cell.classList.toggle("range-end", column === chosen.right);
                marked.push(cell);
            }
        }
        announce(describe(chosen));
    };
    const choose = (from, to) => {
        anchor = from;
        corner = to;
        mark();
    };
    /** Moves focus to the cell at `position`, scrolled into view. */
    const reach = (position) => {
        const cell = at(...position);
        const target = cell ? gridTarget(cell) : null;
        if (target) {
            target.focus({ preventScroll: true });
            target.scrollIntoView({ block: "nearest", inline: "nearest" });
        }
    };
    /** The range's start for extending it: its anchor, or the active cell. */
    const start = () => {
        if (anchor) {
            return anchor;
        }
        const position = positionOf(active);
        return position && isValue(position[1]) ? position : null;
    };
    const setMode = (next) => {
        mode = next;
        table.toggleAttribute("data-editing", next !== "select");
    };
    const select = (target) => {
        setMode("select");
        if (isText(target)) {
            target.select();
        }
    };
    const edit = (input) => {
        setMode("edit");
        const end = input.value.length;
        input.setSelectionRange(end, end);
    };
    /** The active cell's column, kept when its row is removed. */
    let activeColumn = FIRST_VALUE;
    const makeActive = (target) => {
        if (active && active !== target) {
            active.tabIndex = -1;
        }
        active = target;
        target.tabIndex = 0;
        activeColumn = positionOf(target)?.[1] ?? activeColumn;
    };
    const update = () => {
        const wanted = getComputedStyle(table).display === "table";
        if (wanted === on) {
            return;
        }
        on = wanted;
        const all = targets();
        if (on) {
            table.setAttribute("role", "grid");
            table.setAttribute("aria-multiselectable", "true");
            if (keys) {
                keys.hidden = false;
            }
            if (tools) {
                tools.hidden = false;
            }
            if (short) {
                table.setAttribute("aria-describedby", short.id);
            }
            all.forEach((target) => (target.tabIndex = -1));
            const focused = document.activeElement;
            const start = focused instanceof HTMLElement && all.includes(focused)
                ? focused
                : active && all.includes(active)
                    ? active
                    : (all[1] ?? all[0]);
            if (start) {
                makeActive(start);
            }
        }
        else {
            choose(null, null);
            table.removeAttribute("role");
            table.removeAttribute("aria-multiselectable");
            table.removeAttribute("aria-describedby");
            table.removeAttribute("data-editing");
            if (keys) {
                keys.hidden = true;
            }
            if (tools) {
                tools.hidden = true;
            }
            all.forEach((target) => target.removeAttribute("tabindex"));
        }
    };
    // Shift+click extends the range to the clicked cell; focus stays.
    table.addEventListener("mousedown", (event) => {
        const position = on && event.shiftKey && event.button === 0 ? positionOf(event.target) : null;
        const from = position ? start() : null;
        if (!position || !from || (event.target instanceof Element && event.target.closest(".icon-link"))) {
            return;
        }
        event.preventDefault();
        choose(from, [position[0], Math.min(Math.max(position[1], FIRST_VALUE), LAST_VALUE)]);
    });
    // A click on a column heading selects the column, on a row number the
    // row; with Shift from the range's anchor. Their links stay links.
    table.addEventListener("click", (event) => {
        const element = event.target instanceof Element ? event.target : null;
        const header = element?.closest("th");
        if (!on || !header || element?.closest(".icon-link, .col-separator") || event.button !== 0) {
            return;
        }
        const from = event.shiftKey ? start() : null;
        if (header.parentElement?.parentElement === table.tHead) {
            const column = header.cellIndex;
            if (!isValue(column)) {
                return;
            }
            if (from) {
                choose([0, from[1]], [lastRow(), column]);
                return;
            }
            reach([0, column]);
            choose([0, column], [lastRow(), column]);
            return;
        }
        const row = positionOf(header)?.[0];
        if (row === undefined) {
            return;
        }
        if (from) {
            choose([from[0], FIRST_VALUE], [row, LAST_VALUE]);
            return;
        }
        reach([row, FIRST_VALUE]);
        choose([row, FIRST_VALUE], [row, LAST_VALUE]);
    });
    table.addEventListener("pointerdown", (event) => {
        if (!on || event.shiftKey) {
            return;
        }
        if (event.target === active && isText(active) && mode === "select") {
            // A click into the selected cell places the caret there.
            setMode("edit");
        }
        pointing = true;
    });
    addEventListener("pointerup", () => {
        pointing = false;
    });
    // A calendar for each date, where the browser can open its date picker
    // from a script: the button at the end of a date cell, or Alt+Down in
    // it, opens the browser's own picker, which writes the chosen day back
    // as TT.MM.JJJJ, one step that can be undone. The picker is an invisible
    // date field moved into the cell each time, so it opens there; it has no
    // name and is never sent. The button stays out of the Tab order, which
    // goes from field to field as without the script.
    const picker = "showPicker" in HTMLInputElement.prototype ? document.createElement("input") : null;
    let picking = null;
    if (picker) {
        picker.type = "date";
        picker.className = "date-picker";
        picker.tabIndex = -1;
        picker.setAttribute("aria-hidden", "true");
        picker.setAttribute("aria-label", "Kalender");
        if (Number.isInteger(taxYear)) {
            picker.min = `${String(taxYear).padStart(4, "0")}-01-01`;
            picker.max = `${String(taxYear).padStart(4, "0")}-12-31`;
        }
        for (const input of body.querySelectorAll("input[name='date'][type='text']")) {
            const field = document.createElement("span");
            field.className = "date-field";
            const button = document.createElement("button");
            button.type = "button";
            button.className = "date-button";
            button.tabIndex = -1;
            button.setAttribute("aria-label", (input.getAttribute("aria-label") ?? "").replace(/^[^,]*/, "Kalender öffnen"));
            button.title = "Kalender öffnen (Alt+Pfeil nach unten)";
            const icon = document.createElement("span");
            icon.className = "icon icon-calendar";
            icon.setAttribute("aria-hidden", "true");
            button.append(icon);
            input.replaceWith(field);
            field.append(input, button);
        }
    }
    const openCalendar = (input) => {
        if (!picker) {
            return;
        }
        // What was typed so far is a step of its own.
        commit();
        const shown = normaliseDate(input.value, taxYear);
        picker.value = shown ? shown.split(".").reverse().join("-") : "";
        input.parentElement?.append(picker);
        picking = input;
        try {
            picker.showPicker();
        }
        catch {
            picking = null;
        }
    };
    picker?.addEventListener("change", () => {
        const input = picking;
        const [year, month, day] = picker.value.split("-");
        if (!input?.isConnected || !year || !month || !day) {
            return;
        }
        const from = input.value;
        const value = `${day}.${month}.${year}`;
        input.value = value;
        if (value !== from) {
            record("Datum gewählt", [{ kind: "value", input, from, to: value }]);
        }
        if (input === active) {
            before = value;
        }
        // The cell is selected with its new date, as after moving to it.
        if (document.activeElement === input) {
            if (on) {
                select(input);
            }
        }
        else {
            input.focus();
        }
    });
    table.addEventListener("keydown", (event) => {
        const input = event.target;
        if (picker &&
            event.altKey &&
            !event.ctrlKey &&
            !event.metaKey &&
            event.key === "ArrowDown" &&
            input instanceof HTMLInputElement &&
            input.name === "date" &&
            input.type === "text") {
            event.preventDefault();
            openCalendar(input);
        }
    });
    // The button leaves focus where it was, so the cell isn't left.
    table.addEventListener("mousedown", (event) => {
        if (event.target instanceof Element && event.target.closest(".date-button")) {
            event.preventDefault();
        }
    });
    table.addEventListener("click", (event) => {
        const button = event.target instanceof Element ? event.target.closest(".date-button") : null;
        const input = button?.parentElement?.querySelector("input[name='date']");
        if (input) {
            openCalendar(input);
        }
    });
    table.addEventListener("focusin", (event) => {
        const cell = on ? cellOf(event.target) : null;
        const target = cell ? gridTarget(cell) : null;
        if (!target || target !== event.target) {
            return;
        }
        // Moving to another cell ends a range; selecting rows or columns sets
        // theirs after moving.
        choose(null, null);
        makeActive(target);
        before = isText(target) ? target.value : "";
        if (pointing && isText(target)) {
            setMode("edit");
        }
        else {
            select(target);
        }
    });
    table.addEventListener("input", (event) => {
        // Ticking Storno is no typing.
        if (on && event.target === active && isText(active) && mode === "select") {
            setMode("type");
            choose(null, null);
        }
    });
    table.addEventListener("keydown", (event) => {
        const target = event.target;
        const cell = on && target === active && !event.isComposing ? cellOf(target) : null;
        if (!cell || !(target instanceof HTMLElement) || event.defaultPrevented) {
            return;
        }
        const text = isText(target) ? target : null;
        const row = cell.parentElement.sectionRowIndex;
        const column = cell.cellIndex;
        const last = (body.rows[row]?.cells.length ?? 1) - 1;
        const plain = !event.altKey && !event.ctrlKey && !event.metaKey;
        const forward = rtl ? -1 : 1;
        let to;
        switch (event.key) {
            case "ArrowUp":
            case "ArrowDown":
            case "ArrowLeft":
            case "ArrowRight": {
                if (!plain || mode === "edit") {
                    return;
                }
                const sideways = event.key === "ArrowLeft" ? -forward : event.key === "ArrowRight" ? forward : 0;
                if (event.shiftKey) {
                    // Extends the range; the active cell stays.
                    const from = mode === "select" ? start() : null;
                    if (!from) {
                        return;
                    }
                    event.preventDefault();
                    const [cornerRow, cornerColumn] = corner ?? from;
                    const down = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
                    const next = [
                        Math.min(Math.max(cornerRow + down, 0), lastRow()),
                        Math.min(Math.max(cornerColumn + sideways, FIRST_VALUE), LAST_VALUE),
                    ];
                    choose(from, next);
                    at(...next)?.scrollIntoView({ block: "nearest", inline: "nearest" });
                    return;
                }
                to = sideways === 0 ? at(row + (event.key === "ArrowDown" ? 1 : -1), column) : at(row, column + sideways);
                break;
            }
            case "Home":
            case "End": {
                if (event.altKey || event.metaKey || event.shiftKey || mode !== "select") {
                    return;
                }
                const end = event.key === "End";
                to = event.ctrlKey
                    ? end
                        ? at(body.rows.length - 1, (body.rows[body.rows.length - 1]?.cells.length ?? 1) - 1)
                        : at(0, 0)
                    : at(row, end ? last : 0);
                break;
            }
            case "Tab": {
                if (!plain) {
                    return;
                }
                // The next field in reading order, as without the script.
                const cells = Array.from(body.rows).flatMap((each) => Array.from(each.cells));
                const step = event.shiftKey ? -1 : 1;
                to = null;
                for (let index = cells.indexOf(cell) + step; index >= 0 && index < cells.length; index += step) {
                    const candidate = cells[index];
                    if (candidate && gridTarget(candidate) instanceof HTMLInputElement) {
                        to = candidate;
                        break;
                    }
                }
                break;
            }
            case "Enter": {
                if (!plain || target instanceof HTMLAnchorElement) {
                    return;
                }
                // Never submits the form from the grid.
                event.preventDefault();
                if (text && mode === "select" && !event.shiftKey) {
                    edit(text);
                    return;
                }
                // Enter in the last row adds a row below it, as in a spreadsheet.
                to = at(row + (event.shiftKey ? -1 : 1), column) ?? (event.shiftKey ? null : extend(column));
                if (!to) {
                    select(target);
                    return;
                }
                break;
            }
            case " ": {
                // Shift+Space selects whole rows, Ctrl+Space whole columns: those
                // of the range, or of the active cell.
                if (mode !== "select" || event.altKey || event.metaKey || event.shiftKey === event.ctrlKey) {
                    return;
                }
                if (event.shiftKey) {
                    event.preventDefault();
                    choose([anchor?.[0] ?? row, FIRST_VALUE], [corner?.[0] ?? row, LAST_VALUE]);
                    return;
                }
                const from = start();
                if (!from) {
                    return;
                }
                event.preventDefault();
                choose([0, from[1]], [lastRow(), corner?.[1] ?? from[1]]);
                return;
            }
            case "F2": {
                if (text && mode === "select") {
                    event.preventDefault();
                    edit(text);
                }
                return;
            }
            case "Escape": {
                if (text && mode !== "select") {
                    event.preventDefault();
                    text.value = before;
                    select(text);
                }
                return;
            }
            default:
                return;
        }
        const destination = to ? gridTarget(to) : null;
        if (!destination) {
            // Nothing that way: the key does what it would do anyway.
            return;
        }
        event.preventDefault();
        destination.focus({ preventScroll: true });
        destination.scrollIntoView({ block: "nearest", inline: "nearest" });
    });
    /** The values of the range, or of the active cell alone, row by row. */
    const chosenValues = () => {
        const position = positionOf(active);
        const chosen = range() ??
            (position && isValue(position[1])
                ? { top: position[0], bottom: position[0], left: position[1], right: position[1] }
                : null);
        if (!chosen) {
            return null;
        }
        const rows = [];
        for (let row = chosen.top; row <= chosen.bottom; row += 1) {
            const values = [];
            for (let column = chosen.left; column <= chosen.right; column += 1) {
                const cell = at(row, column);
                values.push(cell ? valueOf(cell) : "");
            }
            rows.push(values);
        }
        return rows;
    };
    /** Whether clipboard events are the grid's: a selected cell has focus. */
    const ours = () => on && mode === "select" && document.activeElement === active && active !== null;
    // Copying puts the selected values on the clipboard as tab-separated
    // text and as a plain HTML table; through the copy event, so no
    // clipboard permission is needed. While a cell is edited, the browser
    // copies the marked text as usual.
    document.addEventListener("copy", (event) => {
        const values = ours() ? chosenValues() : null;
        if (!values || !event.clipboardData) {
            return;
        }
        event.preventDefault();
        event.clipboardData.setData("text/plain", toTsv(values));
        event.clipboardData.setData("text/html", toHtmlTable(values));
        const count = values.length * (values[0]?.length ?? 0);
        if (count > 1) {
            announce(`${count} Zellen kopiert`);
        }
    });
    // Cutting a range would clear cells a different way than typing does;
    // it is left out. A single cell cuts its text as any field does.
    document.addEventListener("cut", (event) => {
        if (ours() && range()) {
            event.preventDefault();
            announce("Mehrere Zellen lassen sich kopieren, nicht ausschneiden.");
        }
    });
    // New rows are copies of an empty new row: the last row if it is one,
    // taken as the page came. Each gets an id of its own, made here as the
    // server makes them for "Weitere Zeilen", and element ids with a number
    // no other row had; the server checks every row it is sent anyway.
    const maxRows = Number(table.dataset["maxRows"]) || 0;
    const blank = (() => {
        const last = body.rows[body.rows.length - 1];
        const version = last?.querySelector("input[name='version']");
        if (!last || !version || version.value !== "" || last.classList.contains("row-cancelled")) {
            return null;
        }
        const row = last.cloneNode(true);
        row.removeAttribute("id");
        row.querySelectorAll(".cell-error").forEach((message) => message.remove());
        row.querySelectorAll(".cell-invalid").forEach((cell) => cell.classList.remove("cell-invalid"));
        row.querySelectorAll("[tabindex]:not(.date-button)").forEach((element) => element.removeAttribute("tabindex"));
        row.querySelectorAll("input[type='text']").forEach((input) => {
            // Empty as it came, too, so an added row holds nothing to lose.
            input.defaultValue = "";
            input.value = "";
            input.removeAttribute("aria-invalid");
            // Only the column's explanation stays; messages belong to the row copied.
            input.setAttribute("aria-describedby", input.getAttribute("aria-describedby")?.split(" ")[0] ?? "");
        });
        return row;
    })();
    let serial = body.rows.length;
    /** A new empty row, not yet in the table, or null if none may be added. */
    const newRow = () => {
        if (!blank || body.rows.length >= maxRows) {
            return null;
        }
        const row = blank.cloneNode(true);
        serial += 1;
        row.id = `row-${serial}`;
        row.querySelectorAll("input[type='text']").forEach((input) => {
            input.id = input.id.replace(/-\d+$/, `-${serial}`);
        });
        const entry = row.querySelector("input[name='entry']");
        if (entry) {
            entry.value = uuid();
        }
        if (on) {
            Array.from(row.cells, gridTarget).forEach((target) => (target.tabIndex = -1));
        }
        return row;
    };
    /**
     * Numbers the rows in their order, in the row headers and the controls'
     * names, after rows were added, inserted or removed; the last two rows
     * open their messages upwards.
     */
    const renumber = () => {
        Array.from(body.rows).forEach((row, index) => {
            const number = String(index + 1);
            const shown = row.querySelector(".row-head > span")?.lastChild;
            if (shown && shown.textContent !== number) {
                shown.textContent = number;
            }
            row.querySelectorAll("input[aria-label], button[aria-label]").forEach((input) => {
                const label = input.getAttribute("aria-label") ?? "";
                const renamed = label.replace(/\d+$/, number);
                if (renamed !== label) {
                    input.setAttribute("aria-label", renamed);
                }
            });
            row.classList.toggle("near-end", index >= body.rows.length - 2);
        });
    };
    const done = [];
    const undone = [];
    const HISTORY = 200;
    const button = (action) => tools?.querySelector(`button[data-action='${action}']`) ?? null;
    const undoButton = button("undo");
    const redoButton = button("redo");
    const showHistory = () => {
        const show = (control, steps, name, keys) => {
            const step = steps[steps.length - 1];
            control?.setAttribute("aria-disabled", String(!step));
            control?.setAttribute("title", step ? `${name}: ${step.label} (${keys})` : `${name} (${keys})`);
        };
        show(undoButton, done, "Rückgängig", "Strg+Z");
        show(redoButton, undone, "Wiederholen", "Strg+Y");
        button("insert")?.setAttribute("aria-disabled", String(!blank || body.rows.length >= maxRows));
    };
    const record = (label, changes) => {
        if (changes.length === 0) {
            return;
        }
        for (const change of changes) {
            if (change.kind === "value") {
                recheck(change.input, taxYear);
            }
        }
        done.push({ label, changes });
        if (done.length > HISTORY) {
            done.shift();
        }
        undone.length = 0;
        showHistory();
        table.dispatchEvent(new Event(CHANGED));
    };
    /**
     * Records what was typed into the active cell, in its usual form, if it
     * changed since the cell was reached.
     */
    const commit = () => {
        if (!on || !isText(active) || !active.isConnected) {
            return;
        }
        tidy(active, taxYear);
        if (active.value !== before) {
            record("Zelle geändert", [{ kind: "value", input: active, from: before, to: active.value }]);
            before = active.value;
        }
    };
    // Leaving a cell takes what was typed there as one step; the value is
    // already in its usual form, since that happens first.
    table.addEventListener("focusout", (event) => {
        if (event.target === active) {
            commit();
        }
    });
    table.addEventListener("change", (event) => {
        const input = event.target;
        if (input instanceof HTMLInputElement && input.type === "checkbox" && input.name === "cancel") {
            record(input.checked ? "Storno angekreuzt" : "Storno-Haken entfernt", [
                { kind: "check", input, from: !input.checked, to: input.checked },
            ]);
        }
    });
    /**
     * Shows `target`: with `focus` it gets focus, otherwise it only becomes
     * the grid's tab stop, so a toolbar button keeps focus.
     */
    const land = (target, focus) => {
        if (!target || !on) {
            return;
        }
        if (focus) {
            target.focus({ preventScroll: true });
        }
        else {
            makeActive(target);
        }
        target.scrollIntoView({ block: "nearest", inline: "nearest" });
    };
    /** The control in `row` at the active cell's column, or its first value. */
    const sameColumn = (row) => {
        const cell = row?.cells[activeColumn] ?? row?.cells[FIRST_VALUE];
        return cell ? gridTarget(cell) : null;
    };
    /** Undoes the last step, or redoes the last undone one. */
    const replay = (back, focus) => {
        const step = (back ? done : undone).pop();
        if (!step) {
            announce(back ? "Nichts rückgängig zu machen" : "Nichts zu wiederholen");
            return;
        }
        choose(null, null);
        const changes = back ? [...step.changes].reverse() : step.changes;
        let shown = null;
        for (const change of changes) {
            if (change.kind === "value") {
                change.input.value = back ? change.from : change.to;
                recheck(change.input, taxYear);
                shown = change.input;
            }
            else if (change.kind === "check") {
                change.input.checked = back ? change.from : change.to;
                shown = change.input;
            }
            else if (change.added !== back) {
                body.insertBefore(change.row, change.next);
                shown = sameColumn(change.row);
            }
            else {
                const next = change.row.nextElementSibling ?? change.row.previousElementSibling;
                change.row.remove();
                shown = sameColumn(next instanceof HTMLTableRowElement ? next : null);
            }
        }
        (back ? undone : done).push(step);
        renumber();
        showHistory();
        if (!active?.isConnected) {
            active = null;
        }
        land(shown, focus);
        if (isText(active)) {
            before = active.value;
            if (document.activeElement === active) {
                select(active);
            }
        }
        announce(`${back ? "Rückgängig" : "Wiederholt"}: ${step.label}`);
    };
    const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`;
    /** Adds up to `count` empty rows at the end; returns those added. */
    const append = (count) => {
        const added = [];
        for (let index = 0; index < count; index += 1) {
            const row = newRow();
            if (!row) {
                break;
            }
            body.append(row);
            added.push(row);
        }
        return added;
    };
    /**
     * Rows appended at the end. Replayed in order, each goes to the end
     * again, so none needs a neighbour that isn't back yet.
     */
    const appended = (rows) => rows.map((row) => ({ kind: "row", row, added: true, next: null }));
    /** Inserts an empty row below the active one, or above it. */
    const insert = (above, focus) => {
        commit();
        const current = active ? cellOf(active)?.parentElement : undefined;
        const row = newRow();
        if (!row) {
            announce(`Mehr als ${maxRows} Zeilen gehen nicht auf einmal.`);
            return;
        }
        choose(null, null);
        body.insertBefore(row, current ? (above ? current : current.nextElementSibling) : null);
        record("Zeile eingefügt", [{ kind: "row", row, added: true, next: row.nextElementSibling }]);
        renumber();
        land(sameColumn(row), focus);
        announce(`Zeile ${row.sectionRowIndex + 1} eingefügt`);
    };
    /** Removes the new rows of the range, or the active row if it is new. */
    const remove = (focus) => {
        commit();
        const position = positionOf(active);
        const chosen = range();
        const top = chosen?.top ?? position?.[0];
        const bottom = chosen?.bottom ?? position?.[0];
        if (top === undefined || bottom === undefined) {
            return;
        }
        const rows = Array.from(body.rows).slice(top, bottom + 1);
        const removable = rows.filter((row) => row.querySelector("input[name='version']")?.value === "");
        if (removable.length === 0) {
            announce("Gespeicherte Zahlungen lassen sich nicht entfernen, nur stornieren.");
            return;
        }
        choose(null, null);
        const changes = removable.map((row) => {
            const next = row.nextElementSibling;
            row.remove();
            return { kind: "row", row, added: false, next };
        });
        // The table keeps at least one row to type into.
        if (body.rows.length === 0) {
            changes.push(...appended(append(1)));
        }
        record(removable.length === 1 ? "Zeile entfernt" : `${removable.length} Zeilen entfernt`, changes);
        renumber();
        land(sameColumn(body.rows[Math.min(top, body.rows.length - 1)]), focus);
        const kept = rows.length - removable.length;
        announce(`${plural(removable.length, "Zeile", "Zeilen")} entfernt` +
            (kept > 0 ? `, ${plural(kept, "gespeicherte Zahlung", "gespeicherte Zahlungen")} bleibt: stornieren statt entfernen` : ""));
    };
    /** Empties the cells of the range; cancelled rows keep their values. */
    const clear = () => {
        const chosen = range();
        if (!chosen) {
            return;
        }
        const changes = [];
        for (let row = chosen.top; row <= chosen.bottom; row += 1) {
            for (let column = chosen.left; column <= chosen.right; column += 1) {
                const input = at(row, column)?.querySelector("input[type='text']");
                if (input && input.value !== "") {
                    changes.push({ kind: "value", input, from: input.value, to: "" });
                    input.value = "";
                }
            }
        }
        record(changes.length === 1 ? "Zelle geleert" : `${changes.length} Zellen geleert`, changes);
        if (isText(active)) {
            before = active.value;
        }
        announce(`${plural(changes.length, "Zelle", "Zellen")} geleert`);
    };
    // The grid's own keys for rows and undo; see "Tastatur".
    table.addEventListener("keydown", (event) => {
        const target = event.target;
        if (!on || target !== active || event.isComposing || event.defaultPrevented || event.metaKey) {
            return;
        }
        const key = event.key.toLowerCase();
        if (event.altKey && !event.ctrlKey && (key === "insert" || key === "delete")) {
            event.preventDefault();
            if (key === "insert") {
                insert(event.shiftKey, true);
            }
            else if (!event.shiftKey) {
                remove(true);
            }
            return;
        }
        if (mode !== "select" || event.altKey) {
            return;
        }
        if (event.ctrlKey && (key === "z" || key === "y")) {
            event.preventDefault();
            replay(key === "z" && !event.shiftKey, true);
            return;
        }
        if (!event.ctrlKey && !event.shiftKey && (key === "delete" || key === "backspace") && range()) {
            event.preventDefault();
            clear();
        }
    });
    // The toolbar acts on the active cell's row, or on the range. Inserting
    // moves into the new row; the other buttons keep focus, so they can be
    // pressed again.
    tools?.addEventListener("click", (event) => {
        const control = event.target instanceof Element ? event.target.closest("button") : null;
        if (!control || control.getAttribute("aria-disabled") === "true") {
            return;
        }
        switch (control.dataset["action"]) {
            case "insert":
                insert(false, true);
                break;
            case "remove":
                remove(false);
                break;
            case "undo":
                replay(true, false);
                break;
            case "redo":
                replay(false, false);
                break;
        }
    });
    // The toolbar is one tab stop; the arrow keys move between its buttons.
    // Browsers with focusgroup do this themselves.
    if (tools && !("focusGroup" in HTMLElement.prototype)) {
        const items = Array.from(tools.querySelectorAll("button"));
        items.forEach((item, index) => (item.tabIndex = index === 0 ? 0 : -1));
        tools.addEventListener("focusin", (event) => {
            if (event.target instanceof HTMLButtonElement && items.includes(event.target)) {
                items.forEach((item) => (item.tabIndex = item === event.target ? 0 : -1));
            }
        });
        tools.addEventListener("keydown", (event) => {
            const index = event.target instanceof HTMLButtonElement ? items.indexOf(event.target) : -1;
            const forward = getComputedStyle(tools).direction === "rtl" ? -1 : 1;
            const step = event.key === "ArrowRight" ? forward : event.key === "ArrowLeft" ? -forward : 0;
            const next = event.key === "Home"
                ? 0
                : event.key === "End"
                    ? items.length - 1
                    : step !== 0 && index >= 0
                        ? (index + step + items.length) % items.length
                        : null;
            if (next === null || event.altKey || event.ctrlKey || event.metaKey) {
                return;
            }
            event.preventDefault();
            items[next]?.focus();
        });
    }
    // "Weitere Zeilen" adds the rows here, without reloading the page; in
    // the card layout too. Without the script the server adds them.
    const MORE_ROWS = 5;
    sheet.querySelector("button[name='action'][value='more']")?.addEventListener("click", (event) => {
        if (!blank) {
            return;
        }
        event.preventDefault();
        commit();
        const added = append(MORE_ROWS);
        if (added.length === 0) {
            announce(`Mehr als ${maxRows} Zeilen gehen nicht auf einmal.`);
            return;
        }
        record(added.length === 1 ? "Zeile angefügt" : `${added.length} Zeilen angefügt`, appended(added));
        renumber();
        land(sameColumn(added[0]), false);
        announce(`${plural(added.length, "Zeile", "Zeilen")} angefügt`);
    });
    /** For Enter in the last row: adds a row below it and returns its cell in `column`. */
    const extend = (column) => {
        commit();
        const added = append(1);
        if (added.length === 0) {
            return null;
        }
        record("Zeile angefügt", appended(added));
        renumber();
        return added[0]?.cells[column] ?? null;
    };
    // Pasting puts the values into the cells, from the active cell on, or
    // into the range from its first cell; a single value fills all of a
    // range. Cancelled rows are passed over, values beyond Beschreibung left
    // out, and rows added when the values run past the last row. Dates and
    // amounts take their usual form, as when a cell is left. One paste is
    // one step to undo. While a cell is being edited the browser pastes
    // into it as usual.
    document.addEventListener("paste", (event) => {
        const position = ours() ? positionOf(active) : null;
        const text = event.clipboardData?.getData("text/plain") ?? "";
        if (!position || position[1] > LAST_VALUE) {
            return;
        }
        event.preventDefault();
        const values = fromTsv(text);
        if (values.length === 0) {
            return;
        }
        const chosen = range();
        const single = values.length === 1 && values[0]?.length === 1;
        const top = chosen?.top ?? position[0];
        const left = chosen?.left ?? Math.max(position[1], FIRST_VALUE);
        const rows = single && chosen ? Array(chosen.bottom - chosen.top + 1).fill(values[0] ?? []) : values;
        const width = single && chosen ? chosen.right - chosen.left + 1 : 0;
        const changes = [];
        let row = top;
        let filled = 0;
        let added = 0;
        let leftOut = 0;
        let last = [top, left];
        for (const [index, line] of rows.entries()) {
            while (body.rows[row]?.classList.contains("row-cancelled")) {
                row += 1;
            }
            if (row >= body.rows.length) {
                const more = append(1);
                if (more.length === 0) {
                    leftOut += rows.slice(index).reduce((sum, each) => sum + (width || each.length), 0);
                    break;
                }
                changes.push(...appended(more));
                added += 1;
            }
            const cells = width > 0 ? Array(width).fill(line[0] ?? "") : line;
            cells.forEach((value, offset) => {
                const column = left + offset;
                const cell = column <= LAST_VALUE ? at(row, column) : null;
                const input = cell?.querySelector("input[type='text']");
                if (!input) {
                    leftOut += 1;
                    return;
                }
                const from = input.value;
                input.value = value.trim();
                tidy(input, taxYear);
                if (input.value !== from) {
                    changes.push({ kind: "value", input, from, to: input.value });
                }
                filled += 1;
                last = [row, Math.max(last[1], column)];
            });
            last = [row, last[1]];
            row += 1;
        }
        if (added > 0) {
            renumber();
        }
        record(filled === 1 ? "Zelle eingefügt" : `${filled} Zellen eingefügt`, changes);
        // What was pasted stays selected, as in spreadsheets.
        choose(filled > 1 ? [top, left] : null, filled > 1 ? last : null);
        if (isText(active)) {
            before = active.value;
            active.select();
        }
        const parts = [`${plural(filled, "Zelle", "Zellen")} eingefügt`];
        if (added > 0) {
            parts.push(`${plural(added, "Zeile", "Zeilen")} angefügt`);
        }
        if (leftOut > 0) {
            parts.push(`${plural(leftOut, "Wert", "Werte")} ohne Platz in der Tabelle weggelassen`);
        }
        announce(parts.join(", "));
    });
    showHistory();
    update();
    new ResizeObserver(update).observe(sheet);
}
// Leaving the page with input that isn't saved asks first, with the
// browser's own question: when a cell or Storno tick differs from what the
// page came with, a row with values the page came with was removed, or the
// server sent the table back with input not stored yet (data-unsaved).
// Undoing everything asks nothing again. The listener is added only once
// something changed, so an untouched page can stay in the browser's
// back/forward cache. Saving the table doesn't ask.
function warnBeforeLeaving(table) {
    const form = table.closest("form");
    const body = table.tBodies[0];
    if (!form || !body) {
        return;
    }
    const filled = Array.from(body.rows).filter((row) => Array.from(row.querySelectorAll("input[type='text']")).some((input) => input.defaultValue !== ""));
    const unsaved = () => form.hasAttribute("data-unsaved") ||
        filled.some((row) => !row.isConnected) ||
        Array.from(body.querySelectorAll("input")).some((input) => input.type === "checkbox" ? input.checked !== input.defaultChecked : input.type === "text" && input.value !== input.defaultValue);
    let saving = false;
    const ask = (event) => {
        if (!saving && unsaved()) {
            event.preventDefault();
            // Older browsers ask only when this is set.
            event.returnValue = "";
        }
    };
    let armed = false;
    const arm = () => {
        if (!armed) {
            armed = true;
            addEventListener("beforeunload", ask);
        }
    };
    form.addEventListener("input", arm);
    form.addEventListener("change", arm);
    table.addEventListener(CHANGED, arm);
    if (form.hasAttribute("data-unsaved")) {
        arm();
    }
    form.addEventListener("submit", () => {
        saving = true;
    });
    // Back on this page from the next one, nothing is being saved.
    addEventListener("pageshow", () => {
        saving = false;
    });
}
for (const table of document.querySelectorAll("table.entry-table")) {
    enhance(table);
    checkOnLeaving(table);
    navigate(table);
    warnBeforeLeaving(table);
}
