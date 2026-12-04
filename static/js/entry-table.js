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
// Values in their usual form as soon as a cell is left.
//
// The server reads dates and amounts by the same rules and stays the only
// authority: these functions only rewrite what reads unambiguously and
// leave anything else as typed, for the server to explain on saving.
// Amounts are handled as text, never as numbers, so no rounding can
// creep in.
const pad2 = (value) => String(value).padStart(2, "0");
function daysInMonth(year, month) {
    const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
    return [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1] ?? 0;
}
/**
 * A date as TT.MM.JJJJ: written that way or as ISO, or typed short in a
 * table of `taxYear`: 15.3. takes the tax year, 15.3.26 its century.
 * `null` if the text isn't such a date.
 */
export function normaliseDate(text, taxYear) {
    const trimmed = text.trim();
    let day;
    let month;
    let year;
    const german = /^(\d{1,2})\.(\d{1,2})\.(\d{4}|\d{2})?$/.exec(trimmed);
    const iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(trimmed);
    if (german) {
        day = Number(german[1]);
        month = Number(german[2]);
        const written = german[3];
        year =
            written === undefined
                ? taxYear
                : written.length === 2
                    ? Math.floor(taxYear / 100) * 100 + Number(written)
                    : Number(written);
    }
    else if (iso) {
        year = Number(iso[1]);
        month = Number(iso[2]);
        day = Number(iso[3]);
    }
    else {
        return null;
    }
    if (month < 1 || month > 12 || day < 1 || day > daysInMonth(year, month)) {
        return null;
    }
    return `${pad2(day)}.${pad2(month)}.${String(year).padStart(4, "0")}`;
}
/** Whole euros and cents in German form, from digits only. */
function germanAmount(sign, euros, cents) {
    const digits = euros.replace(/^0+(?=\d)/, "");
    if (digits.length > 9) {
        return null;
    }
    const grouped = digits.replace(/\B(?=(\d{3})+$)/g, ".");
    const allZero = /^0*$/.test(digits) && /^0*$/.test(cents);
    return `${allZero ? "" : sign}${grouped},${cents.padEnd(2, "0")}`;
}
/**
 * An amount in German form with its sign, such as -1.234,50, from the ways
 * a typed amount may be written: 1234, 1.234,5, 15.50, 1 200,50, 15,-,
 * with + or - before it and € around it. `null` if the text isn't such an
 * amount.
 */
export function normaliseAmount(text) {
    let rest = text.trim();
    let sign = "";
    if (rest.startsWith("-") || rest.startsWith("+")) {
        sign = rest.startsWith("-") ? "-" : "";
        rest = rest.slice(1).trimStart();
    }
    rest = rest.replace(/€$/, "").trimEnd().replace(/^€/, "").trimStart();
    rest = rest.replace(/,--?$/, "");
    if (/[\s]/.test(rest)) {
        // Spaces, also no-break ones, only ever group thousands.
        rest = rest.replace(/[ \u00a0\u202f]/g, ".");
    }
    else if (/^\d+\.\d{1,2}$/.test(rest)) {
        // A lone full stop before one or two digits is a decimal point.
        rest = rest.replace(".", ",");
    }
    const match = /^(\d{1,3}(?:\.\d{3})+|\d+)(?:,(\d{1,2}))?$/.exec(rest);
    if (!match || match[1] === undefined) {
        return null;
    }
    return germanAmount(sign, match[1].replace(/\./g, ""), match[2] ?? "");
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
function formatOnLeaving(table) {
    const taxYear = Number(table.dataset["taxYear"]);
    table.addEventListener("focusout", (event) => {
        const input = event.target;
        if (input instanceof HTMLInputElement && input.type === "text") {
            tidy(input, taxYear);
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
function navigate(table) {
    const body = table.tBodies[0];
    const sheet = table.closest(".sheet");
    const keys = document.getElementById("sheet-keys");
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
    const makeActive = (target) => {
        if (active && active !== target) {
            active.tabIndex = -1;
        }
        active = target;
        target.tabIndex = 0;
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
        if (on && event.target === active && mode === "select") {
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
                to = at(row + (event.shiftKey ? -1 : 1), column);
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
    // Rows added by pasting are copies of an empty new row: the last row if
    // it is one, taken as the page came. Each gets an id of its own, made
    // here as the server makes them for "Weitere Zeilen"; the server checks
    // every row it is sent anyway.
    const taxYear = Number(table.dataset["taxYear"]);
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
        row.querySelectorAll("[tabindex]").forEach((element) => element.removeAttribute("tabindex"));
        row.querySelectorAll("input[type='text']").forEach((input) => {
            input.value = "";
            input.removeAttribute("aria-invalid");
            // Only the column's explanation stays; messages belong to the row copied.
            input.setAttribute("aria-describedby", input.getAttribute("aria-describedby")?.split(" ")[0] ?? "");
        });
        return row;
    })();
    /** Appends an empty row, or returns null if none may be added. */
    const addRow = () => {
        if (!blank || body.rows.length >= maxRows) {
            return null;
        }
        const row = blank.cloneNode(true);
        const number = body.rows.length + 1;
        row.id = `row-${number}`;
        const shown = row.querySelector(".row-head > span")?.lastChild;
        if (shown) {
            shown.textContent = String(number);
        }
        row.querySelectorAll("input[type='text']").forEach((input) => {
            input.id = input.id.replace(/-\d+$/, `-${number}`);
            input.setAttribute("aria-label", input.getAttribute("aria-label")?.replace(/\d+$/, String(number)) ?? "");
        });
        const entry = row.querySelector("input[name='entry']");
        if (entry) {
            entry.value = uuid();
        }
        body.append(row);
        if (on) {
            Array.from(row.cells, gridTarget).forEach((target) => (target.tabIndex = -1));
        }
        // The last two rows open their messages upwards.
        Array.from(body.rows).forEach((each, index) => each.classList.toggle("near-end", index >= body.rows.length - 2));
        return row;
    };
    const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`;
    // Pasting puts the values into the cells, from the active cell on, or
    // into the range from its first cell; a single value fills all of a
    // range. Cancelled rows are passed over, values beyond Beschreibung left
    // out, and rows added when the values run past the last row. Dates and
    // amounts take their usual form, as when a cell is left. While a cell
    // is being edited the browser pastes into it as usual.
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
                if (!addRow()) {
                    leftOut += rows.slice(index).reduce((sum, each) => sum + (width || each.length), 0);
                    break;
                }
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
                input.value = value.trim();
                tidy(input, taxYear);
                filled += 1;
                last = [row, Math.max(last[1], column)];
            });
            last = [row, last[1]];
            row += 1;
        }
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
    update();
    new ResizeObserver(update).observe(sheet);
}
for (const table of document.querySelectorAll("table.entry-table")) {
    enhance(table);
    formatOnLeaving(table);
    navigate(table);
}
