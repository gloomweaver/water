// ---- the canvas: it belongs to the worker of the program, and this sends the pointer, the keys and the size

const area = $("#canvas"), KEYS = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down", " ": "space", Enter: "enter", Backspace: "backspace" };
const point = (what) => stage === "running" && runner.postMessage({ screen: what });
const measured = () => ({ wide: area.clientWidth, high: area.clientHeight, dots: devicePixelRatio });
// A new one for each run, because a canvas can only be given away once
function stretched() {
  view("#canvas");
  const e = document.createElement("canvas");
  area.replaceChildren(e);
  return { canvas: e.transferControlToOffscreen(), now: measured() };
}
new ResizeObserver(() => area.clientWidth && point(measured())).observe(area);
for (const what of ["pointermove", "pointerdown", "pointerup", "pointercancel"]) area.addEventListener(what, (e) => {
  if (what === "pointerdown") area.setPointerCapture(e.pointerId);
  const at = area.getBoundingClientRect();
  point({ x: e.clientX - at.left - area.clientLeft, y: e.clientY - at.top - area.clientTop, down: e.buttons > 0 });
});
area.addEventListener("keydown", (e) => {
  const key = KEYS[e.key] ?? ([...e.key].length === 1 ? e.key : "");
  if (!key || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  point({ key });
});
