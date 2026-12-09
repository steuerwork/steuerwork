// Shows the summary's print button and lets it open the browser's print
// dialog, where the page can also be saved as a PDF. Without this script
// the button stays hidden and the page says how to print with the
// keyboard instead.
for (const button of document.querySelectorAll("button[data-print]")) {
    button.hidden = false;
    button.addEventListener("click", () => window.print());
}
export {};
