"use strict";
// Movable column lines for the entry table.
//
// The table spans the content width; its columns are shares of it, in
// tenths of a percent, given by its <col width> attributes, which the
// server renders from the "entry-columns" cookie. This script puts a
// separator on each line between two data columns. Dragging it, or the
// arrow keys while it has focus, move width from one neighbour to the
// other, so the table keeps its width. The new shares go into the cookie,
// so the server renders them from then on.
//
// Without this script the table keeps the widths the server rendered.
const COOKIE = "entry-columns";
const COOKIE_MAX_AGE = 365 * 24 * 60 * 60;
/** Tenths of a percent moved by one arrow key press, and with Shift. */
const STEP = 10;
const BIG_STEP = 50;
function tenths(width) {
    const match = /^(\d{1,3})\.(\d)%$/.exec(width ?? "");
    return match ? Number(match[1]) * 10 + Number(match[2]) : null;
}
function percent(value) {
    return `${Math.floor(value / 10)}.${value % 10}%`;
}
function enhance(table) {
    const min = Number(table.dataset["columnMin"]);
    const columns = Array.from(table.querySelectorAll("colgroup > col"));
    const headers = Array.from(table.querySelectorAll("thead th"));
    const widths = columns.map((column) => tenths(column.getAttribute("width")));
    if (!Number.isInteger(min) || columns.length < 3 || headers.length !== columns.length) {
        return;
    }
    // The first column, the row number, keeps its share.
    const shares = [];
    for (const width of widths) {
        if (width === null) {
            return;
        }
        shares.push(width);
    }
    const names = headers.map((header) => header.textContent?.trim() ?? "");
    const separators = [];
    const render = () => {
        shares.forEach((share, index) => columns[index]?.setAttribute("width", percent(share)));
        // From the top of the header to the bottom of the table, not the
        // table's full height: the header starts inside the table's border,
        // and a separator reaching below the table would make its scroll
        // area scroll vertically.
        const bottom = table.getBoundingClientRect().bottom;
        separators.forEach((separator, index) => {
            const top = separator.parentElement?.getBoundingClientRect().top ?? bottom;
            separator.style.blockSize = `${Math.max(0, bottom - top)}px`;
            const left = index + 1;
            const right = left + 1;
            const leftShare = shares[left] ?? 0;
            const rightShare = shares[right] ?? 0;
            separator.setAttribute("aria-valuemin", String(Math.ceil(min / 10)));
            separator.setAttribute("aria-valuemax", String(Math.floor((leftShare + rightShare - min) / 10)));
            separator.setAttribute("aria-valuenow", String(Math.round(leftShare / 10)));
            separator.setAttribute("aria-valuetext", `${names[left]} ${Math.round(leftShare / 10)} Prozent, ${names[right]} ${Math.round(rightShare / 10)} Prozent`);
        });
    };
    const save = () => {
        const data = shares.slice(1).join(".");
        document.cookie = `${COOKIE}=${data}; Path=/; Max-Age=${COOKIE_MAX_AGE}; SameSite=Lax`;
    };
    /** Moves `delta` tenths from the column right of line `left` to the one left of it. */
    const move = (left, from, delta) => {
        const right = left + 1;
        const total = (from[left] ?? 0) + (from[right] ?? 0);
        const next = Math.min(Math.max((from[left] ?? 0) + delta, min), total - min);
        shares[left] = next;
        shares[right] = total - next;
        render();
    };
    const rtl = getComputedStyle(table).direction === "rtl";
    for (let left = 1; left < columns.length - 1; left += 1) {
        const header = headers[left];
        if (!header) {
            continue;
        }
        const separator = document.createElement("div");
        separator.className = "col-separator";
        separator.setAttribute("role", "separator");
        separator.setAttribute("aria-orientation", "vertical");
        separator.setAttribute("aria-label", `Grenze zwischen ${names[left]} und ${names[left + 1]}`);
        separator.tabIndex = 0;
        separator.addEventListener("pointerdown", (event) => {
            if (event.button !== 0) {
                return;
            }
            event.preventDefault();
            separator.setPointerCapture(event.pointerId);
            separator.classList.add("is-dragging");
            const start = event.clientX;
            const from = [...shares];
            const width = table.getBoundingClientRect().width;
            const onMove = (moved) => {
                const pixels = (moved.clientX - start) * (rtl ? -1 : 1);
                move(left, from, Math.round((pixels / width) * 1000));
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
            const from = [...shares];
            const total = (from[left] ?? 0) + (from[left + 1] ?? 0);
            let delta;
            switch (event.key) {
                case "ArrowLeft":
                    delta = -step * forward;
                    break;
                case "ArrowRight":
                    delta = step * forward;
                    break;
                case "Home":
                    delta = min - (from[left] ?? 0);
                    break;
                case "End":
                    delta = total - min - (from[left] ?? 0);
                    break;
                default:
                    return;
            }
            event.preventDefault();
            move(left, from, delta);
            save();
        });
        header.append(separator);
        separators.push(separator);
    }
    render();
    new ResizeObserver(render).observe(table);
}
for (const table of document.querySelectorAll("table.entry-table")) {
    enhance(table);
}
