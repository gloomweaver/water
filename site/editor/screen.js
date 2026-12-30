// The canvas of a program, which draws in its own worker. screen.water sends a frame as lines of text, in units of 1/64 pixel and with `end` as
// the last one. The answer starts the next frame: the time, the size, the pointer and the key, as one line.
class WaterScreen {
  constructor({ canvas, now }) {
    this.canvas = canvas; this.on = canvas.getContext("2d"); this.now = now; this.key = ""; this.begun = performance.now(); this.rest = "";
    this.text = new TextDecoder();
  }
  hear(what) { Object.assign(this.now, what); if (what.key) this.key = what.key; }
  // Draws what is there, and calls `next` with the answer when the browser wants another picture
  write(bytes, next) {
    this.rest += this.text.decode(bytes, { stream: true });
    if (!this.rest.endsWith("end\n")) return;
    const lines = this.rest.split("\n"), { wide, high, dots } = this.now, g = this.on;
    this.rest = "";
    const w = Math.max(1, Math.round(wide * dots)), h = Math.max(1, Math.round(high * dots));
    if (this.canvas.width !== w || this.canvas.height !== h) Object.assign(this.canvas, { width: w, height: h });
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, w, h);
    g.scale(dots, dots);
    for (const line of lines) this.draw(g, line);
    requestAnimationFrame(() => {
      const { wide, high, x, y, down } = this.now, time = (performance.now() - this.begun) / 1000;
      next(new TextEncoder().encode([time, wide, high, x ?? wide / 2, y ?? high / 2, down ? 1 : 0, this.key].join(" ")));
      this.key = "";
    });
  }
  draw(g, line) {
    const w = line.split(" "), n = (i) => w[i] / 64, color = (i) => "#" + w[i];
    if (w[0] === "rect") { g.fillStyle = color(5); g.fillRect(n(1), n(2), n(3), n(4)); }
    else if (w[0] === "circle") { g.fillStyle = color(4); g.beginPath(); g.arc(n(1), n(2), Math.max(0, n(3)), 0, 2 * Math.PI); g.fill(); }
    else if (w[0] === "line") { g.strokeStyle = color(6); g.lineWidth = n(5); g.beginPath(); g.moveTo(n(1), n(2)); g.lineTo(n(3), n(4)); g.stroke(); }
    else if (w[0] === "text") { g.fillStyle = color(4); g.font = `${n(3)}px ui-monospace, Menlo, Consolas, monospace`; g.fillText(w.slice(5).join(" "), n(1), n(2)); }
  }
}
