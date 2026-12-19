// Pointer capture keeps a drag continuous when the pointer leaves the canvas.
// A pinch becomes a one-finger orbit again when the second finger lifts.
export function gestures(canvas, signal, orbit, zoom) {
  const pointers = new Map();
  function separation() {
    const [a, b] = pointers.values();
    return Math.hypot(a.x - b.x, a.y - b.y);
  }
  canvas.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || pointers.size >= 2) return;
    canvas.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  }, { signal });
  canvas.addEventListener("pointermove", (event) => {
    const prev = pointers.get(event.pointerId);
    if (!prev) return;
    const x = event.clientX, y = event.clientY;
    const pinch = pointers.size === 2;
    const before = pinch && separation();
    pointers.set(event.pointerId, { x, y });
    if (pinch) {
      const after = separation();
      if (before > 2 && after > 2) zoom(before / after);
    } else {
      orbit((prev.x - x) * .007, (y - prev.y) * .005);
    }
  }, { signal });
  for (const name of ["pointerup", "pointercancel", "lostpointercapture"]) {
    canvas.addEventListener(name, (event) => pointers.delete(event.pointerId), { signal });
  }
  canvas.addEventListener("wheel", (event) => {
    // Let the product page scroll until the shopper engages the inline tour.
    if (canvas.dataset.expanded !== "true" && document.activeElement !== canvas && !event.ctrlKey) return;
    event.preventDefault();
    const pixels = event.deltaY * (event.deltaMode ? 16 : 1);
    zoom(Math.exp(Math.min(.35, Math.max(-.35, pixels * (event.ctrlKey ? .009 : .0015)))));
  }, { passive: false, signal });
}
