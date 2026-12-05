// Sends each form once. A second click on a submit button, or Enter
// pressed again, while the first submission is still on its way would
// send the form a second time. Payments and imports carry an id, so the
// server stores them once, but the user waits for a second answer, which
// can read differently from the first, such as "already saved".
//
// Until the next page arrives, further submissions of the same form are
// ignored and the button that sent it is marked unavailable, which also
// shows a progress pointer. The form works again after a few seconds in
// any case, in case the request was stopped, and at once when the page
// comes back from the browser's history. Without this script every form
// still works; the server stays the safeguard.

// A module, like every page script: its names stay its own.
export {};

/** How long a form waits for its next page before it can be sent again. */
const RELEASE_AFTER_MS = 5000;

interface Sending {
  /** The button that sent the form, if this script marked it. */
  marked: HTMLElement | null;
  timer: number;
}

const sending = new Map<HTMLFormElement, Sending>();

function release(form: HTMLFormElement): void {
  const state = sending.get(form);
  if (!state) {
    return;
  }
  window.clearTimeout(state.timer);
  state.marked?.removeAttribute("aria-disabled");
  sending.delete(form);
}

// On the document, so a form's own handlers have run first: a submission
// one of them stopped is not marked.
document.addEventListener("submit", (event) => {
  const form = event.target;
  if (!(form instanceof HTMLFormElement) || event.defaultPrevented) {
    return;
  }
  if (sending.has(form)) {
    event.preventDefault();
    return;
  }
  const button = event.submitter instanceof HTMLElement ? event.submitter : null;
  // A button that is already marked for another reason keeps its mark.
  const marked = button && !button.hasAttribute("aria-disabled") ? button : null;
  marked?.setAttribute("aria-disabled", "true");
  sending.set(form, { marked, timer: window.setTimeout(() => release(form), RELEASE_AFTER_MS) });
});

addEventListener("pageshow", () => {
  for (const form of [...sending.keys()]) {
    release(form);
  }
});
