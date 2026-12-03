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
    const names = headers.map((header) => header.textContent?.trim() ?? "");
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
function formatOnLeaving(table) {
    const taxYear = Number(table.dataset["taxYear"]);
    table.addEventListener("focusout", (event) => {
        const input = event.target;
        if (!(input instanceof HTMLInputElement) || input.type !== "text") {
            return;
        }
        const value = input.name === "date" && Number.isInteger(taxYear)
            ? normaliseDate(input.value, taxYear)
            : input.name === "amount"
                ? normaliseAmount(input.value)
                : null;
        if (value !== null && value !== input.value) {
            input.value = value;
        }
    });
}
for (const table of document.querySelectorAll("table.entry-table")) {
    enhance(table);
    formatOnLeaving(table);
}
