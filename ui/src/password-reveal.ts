// Shows the button next to a password field that reveals what was typed,
// so a password can be checked without a second field to repeat it.
// Without this script the button stays hidden and the field works as
// usual.

// A module, like every page script: its names stay its own.
export {};

for (const button of document.querySelectorAll<HTMLButtonElement>("button.password-reveal")) {
  const field = document.getElementById(button.getAttribute("aria-controls") ?? "");
  if (!(field instanceof HTMLInputElement)) continue;
  button.hidden = false;
  button.addEventListener("click", () => {
    const shown = field.type === "password";
    field.type = shown ? "text" : "password";
    button.setAttribute("aria-pressed", String(shown));
    button.textContent = shown ? "Verbergen" : "Anzeigen";
  });
  // A revealed password is hidden again before the form leaves, so the
  // browser doesn't offer to remember it as plain text.
  field.form?.addEventListener("submit", () => {
    field.type = "password";
  });
}
