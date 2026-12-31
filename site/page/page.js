// The page itself: tabs, text and canvases. Output shown anywhere comes from REC, which holds what the real programs printed.
const $ = (q, e = document) => e.querySelector(q),
  $$ = (q, e = document) => [...e.querySelectorAll(q)],
  esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const calm = matchMedia("(prefers-reduced-motion:reduce)"),
  now = () => performance.now() / 1000,
  stamp = (s) => `<span class="stamp">${s}</span>`;
// What a program of the page prints. Without WebAssembly this is null, and the recording is shown.
const live = async (name, args, files) => {
  const r = await run(name, args, files);
  return r ? (r.out + r.err).replace(/\n$/, "") : null;
};

// Code
for (const e of $$(".src[data-code]")) e.innerHTML = colored(e.textContent, e.dataset);
// Shows where a line goes on
{
  const look = (e) => e.classList.toggle("more-right", e.scrollWidth - e.clientWidth - e.scrollLeft > 2),
    sizes = new ResizeObserver((all) => all.forEach((it) => look(it.target)));
  for (const e of $$("pre")) {
    e.addEventListener("scroll", () => look(e), { passive: true });
    sizes.observe(e);
  }
}

// Tabs
const on = {},
  cur = {};
for (const list of $$("[data-tabs]")) {
  const k = list.dataset.tabs,
    tabs = $$("[role=tab]", list);
  const pick = (i, focus) => {
    cur[k] = i;
    tabs.forEach((b, j) => {
      b.setAttribute("aria-selected", j == i);
      b.tabIndex = j == i ? 0 : -1;
    });
    if (focus) tabs[i].focus();
    for (const p of $$(`[data-${k}]`))
      p.classList.contains("cmd") ? p.toggleAttribute("inert", +p.dataset[k] != i) : (p.hidden = !p.dataset[k].split(" ").includes("" + i));
    on[k]?.(i);
  };
  tabs.forEach((b, i) => (b.onclick = () => pick(i)));
  list.onkeydown = (e) => {
    const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key],
      n = tabs.length;
    if (d) {
      e.preventDefault();
      pick((cur[k] + d + n) % n, 1);
    } else if (e.key == "Home" || e.key == "End") {
      e.preventDefault();
      pick(e.key == "Home" ? 0 : n - 1, 1);
    }
  };
  list.pick = pick;
}
const again = {};
for (const b of $$("[data-again]")) b.onclick = () => again[b.dataset.again]();

// progress of something that started at `a` and takes `d` seconds
const prog = (a, d) => (calm.matches ? 1 : clamp((now() - a) / d));

const ready = art.start().catch((e) => console.error(e));
const films = [];
// Without motion a picture is only drawn again when something in it changed
const touch = () => calm.matches && (art.glass ? sweep(0) : films.forEach((s) => s.seen && s.draw(0)));

// All pictures that can be seen, in one frame. Their canvas is a bit higher than the window and lies behind the text. It moves with the
// page and is only put somewhere else together with new pictures, so they never come apart from the text
const AROUND = matchMedia("(pointer: coarse)").matches ? 300 : 150; // a finger can scroll quicker than pictures are drawn
let sweeping = 0;
function sweep(dt) {
  const cv = $("#glass"),
    seen = films.filter((s) => s.seen && s.place());
  if (!seen.length) return;
  const wide = document.documentElement.clientWidth,
    // A phone's window grows and shrinks with the address bar, and a new size costs time
    want = innerHeight + 2 * AROUND,
    high = cv.wide == wide && cv.high > want && cv.high < want + 200 ? cv.high : want,
    z = Math.min(devicePixelRatio, 2),
    top = Math.round(clamp(scrollY - AROUND, 0, Math.max(0, document.documentElement.offsetHeight - high)));
  if (cv.wide != wide || cv.high != high) {
    cv.style.width = (cv.wide = wide) + "px";
    cv.style.height = (cv.high = high) + "px";
  }
  cv.style.transform = `translateY(${top}px)`;
  art.glass.clear(Math.round(wide * z), Math.round(high * z));
  for (const s of seen) s.show(dt, z, top - scrollY);
  art.glass.end();
}
function swept(ms) {
  if (calm.matches || !films.some((s) => s.seen)) return (sweeping = 0);
  requestAnimationFrame(swept);
  sweep(clamp(ms - (sweeping || ms), 0, 100) / 1000);
  sweeping = ms;
}

// Without motion the canvas still has to follow the page
addEventListener("scroll", () => art.glass && touch(), { passive: true });
addEventListener("resize", () => art.glass && touch());

// A picture with every pixel of the screen. `make` gives the numbers for a picture, after `dt` seconds, and `most` is the largest
// width in pixels
let beat = 16; // milliseconds between two frames of the screen
function film(cv, pic, make, most) {
  const s = { w: 0, h: 0, seen: false },
    who = films.push(s) - 1;
  let w,
    h,
    // How many pictures were asked for and are not here. Two, so that one that comes late does not hold up the next one
    open = 0,
    again = false,
    fine = 1, // less than 1 on computers that are too slow for every pixel
    count = 0,
    cost = 0,
    last = 0;
  const size = () => {
    const r = cv.getBoundingClientRect(),
      z = Math.min(devicePixelRatio, 2, most / Math.max(1, r.width)) * fine;
    s.w = r.width;
    s.h = r.height;
    w = Math.max(16, Math.round(r.width * z));
    h = Math.max(8, Math.round(r.height * z));
    s.fit?.();
  };
  s.draw = async (dt) => {
    // On a tab that is not shown it has no size, and there is nothing to draw
    if (!s.w || !s.h) return;
    if (s.own) return own(dt, Math.min(devicePixelRatio, 2));
    if (open > (calm.matches ? 0 : 1)) return (again = true);
    open++;
    const done = await art.draw(who, { pic, w, h, wide: s.w, t: calm.matches ? 2 : now(), numbers: make(dt) });
    open--;
    if (!done) return;
    // The first pictures are slower. After them it finds out once how many pixels this computer can do
    s.took = done.took;
    s.count = done.count;
    if (++count > 20) cost += done.took / 40;
    if (count == 60) {
      const room = clamp(beat, 8, 17) * 0.8;
      if (cost > room && fine == 1) {
        fine = Math.max(0.55, Math.sqrt(room / cost));
        size();
      }
    }
    if (again) {
      again = false;
      if (calm.matches) s.draw(0);
    }
  };
  // The same on the canvas for all
  let box;
  s.place = () => (box = cv.getBoundingClientRect()).width > 0 && box.height > 0;
  s.show = (dt, z, top) => {
    s.w = box.width;
    s.h = box.height;
    if (s.own) return own(dt, z);
    const job = {
      pic,
      x: Math.round(box.left * z),
      y: Math.round((box.top - top) * z),
      w: Math.round(s.w * z),
      h: Math.round(s.h * z),
      wide: s.w,
      t: calm.matches ? 2 : now(),
    };
    if (s.helper != null && !calm.matches) return ahead(job, dt);
    const done = art.page({ ...job, numbers: make(dt) });
    s.took = done.took;
    s.count = done.count;
  };
  // A helper thinks of the next picture while the page draws the last one. If that takes longer than a frame, the picture moves slower,
  // and the page does not
  let late = 0,
    busy = false,
    kept;
  const ahead = async (job, dt) => {
    late += dt;
    if (kept) {
      if (kept.field) art.glass.table(4, kept.field.wide, kept.field.numbers);
      art.glass.draw(kept.shapes, job.t, job);
    }
    if (busy || !s.helper) return;
    busy = true;
    const numbers = make(late);
    late = 0;
    const done = await s.helper.draw(0, { ...job, numbers, keep: true });
    if (done.shapes) kept = done;
    s.took = done.took;
    s.count = done.count;
    busy = false;
  };
  // On a canvas of its own, in the same frame: `s.own` has the canvas and, without a GPU, no `glass`. The processor begins with fewer
  // pixels, and gets as many as it can do in 4 milliseconds, so that the page still has time for the rest
  const own = (dt, most) => {
    const { cv, glass } = s.own,
      all = glass || calm.matches,
      z = all ? most : (s.own.z ??= Math.min(1, most)),
      job = { pic, x: 0, y: 0, w: Math.round(s.w * z), h: Math.round(s.h * z), wide: s.w, t: calm.matches ? 2 : now(), numbers: make(dt) };
    art.page.by(glass);
    glass?.clear(job.w, job.h);
    const { took } = art.page(job, cv);
    glass?.end();
    if (!all && (s.own.count = (s.own.count ?? 0) + 1) < 25) {
      if (s.own.count > 4) s.own.cost = (s.own.cost ?? 0) + took / 20;
      if (s.own.count == 24) s.own.z = clamp(z * Math.sqrt(4 / s.own.cost), 0.6, most);
    }
    art.page.by(art.glass);
  };
  let before = 0;
  const loop = (ms) => {
    if (!s.seen || calm.matches) return;
    requestAnimationFrame(loop);
    if (ms > before) beat = mix(beat, Math.min(ms - before, 34), 0.05);
    before = ms;
    if (open > 1) return;
    const dt = clamp(ms - last, 0, 100) / 1000;
    last = ms;
    s.draw(dt);
  };
  const show = () => {
    if (!s.seen) return;
    s.first?.();
    s.first = null;
    if (art.glass) {
      if (calm.matches) sweep(0);
      else if (!sweeping) requestAnimationFrame(swept);
      return;
    }
    s.draw(0);
    requestAnimationFrame(loop);
  };
  size();
  ready.then(() => {
    if (!art.glass) art.hang(who, cv);
    new ResizeObserver(() => {
      size();
      if (s.seen) art.glass ? touch() : s.draw(0);
    }).observe(cv);
    new IntersectionObserver(
      (e) => {
        const was = s.seen;
        s.seen = e[0].isIntersecting;
        if (!was) show();
      },
      { rootMargin: art.glass ? AROUND + "px 0px" : "0px" },
    ).observe(cv);
    calm.addEventListener("change", show);
  });
  return s;
}

// Top. Water from above: the pointer pulls a wave behind it, a click is a stone, and sometimes it rains
{
  const cv = $("#sea"),
    // Everywhere above the water, also next to the text
    over = (p) => p.x >= 0 && p.y >= 0 && p.x < s.w && p.y < s.h;
  let hits = [],
    at = null,
    rain = 0,
    left = 0;
  const s = film(
    cv,
    "sea",
    (dt) => {
      const text = $(".lead").getBoundingClientRect(),
        t = now();
      if (t > rain && dt) {
        rain = t + 0.5 + Math.random() * 1.6;
        hits.push(Math.random() * s.w, Math.random() * s.h * 0.8, 1.6, 1.4 + Math.random() * 1.6);
      }
      const all = hits;
      hits = [];
      // The waves take 60 steps a second, however fast the screen is
      left = Math.min(3.9, left + dt * 60);
      const steps = Math.floor(left);
      left -= steps;
      return [steps, (text.right + 20) / s.w, at?.x ?? -999, at?.y ?? -999, ...all];
    },
    1000,
  );
  const where = (e) => {
    const r = cv.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  addEventListener("pointermove", (e) => {
    const p = where(e);
    if (!over(p)) return (at = null);
    if (at && e.pointerType == "mouse") {
      const far = Math.hypot(p.x - at.x, p.y - at.y);
      if (hits.length < 40) hits.push(p.x, p.y, 2.2, Math.min(1.1, far * 0.03));
    }
    at = p;
  });
  document.documentElement.addEventListener("pointerleave", () => (at = null));
  addEventListener("pointerdown", (e) => {
    const p = where(e);
    if (over(p)) hits.push(p.x, p.y, 2.4, 3.2);
  });
}
// The frame around what has the focus is for those who move with the keyboard
addEventListener("pointerdown", () => document.documentElement.classList.add("mouse"));
addEventListener("keydown", (e) => {
  if (/^(Tab|Arrow.*|Home|End)$/.test(e.key) && !e.metaKey) document.documentElement.classList.remove("mouse");
});
for (const b of $$(".cmd"))
  b.onclick = async () => {
    const e = $("em", b);
    let ok = true;
    const text = b.dataset.start == "0" ? $("#brew").textContent.replace("\n", " && ") : "read the code";
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      ok = false;
      const r = document.createRange();
      r.selectNodeContents($("span", b));
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    }
    e.textContent = ok ? "copied" : "selected";
    setTimeout(() => (e.textContent = "copy"), 1600);
  };

// Numbers, from bench.json. Each program is drawn with what its language is named after
{
  const list = $("#bench .list");
  let bars = [],
    at = 0;
  // All tubes fill equally fast, so the shortest time is full first
  const s = film(
    $("#bench canvas"),
    "tubes",
    () => {
      const come = calm.matches ? 1 : Math.max(0, now() - at) / 1.4;
      return bars.flatMap((b) => {
        const full = b.x + b.w * b.part;
        return [b.x, b.x + b.w, b.y, b.r, Math.min(full, b.x + b.w * come), come < b.part ? 190 : 26, b.what];
      });
    },
    2400,
  );
  s.fit = () => {
    const o = list.getBoundingClientRect();
    bars = $$(".t i", list).map((e) => {
      const r = e.getBoundingClientRect();
      return { x: r.left - o.left, y: r.top - o.top + r.height / 2, w: r.width, r: r.height / 2, part: +e.dataset.part, what: +e.dataset.what };
    });
  };
  s.first = () => (at = now());
  on.bench = (i) => {
    const { what, note, rows } = REC.bench.tabs[i];
    list.innerHTML =
      `<p class="rowh">${what}</p>` +
      rows
        .map(([name, values, digits, unit]) => {
          const top = Math.max(...values);
          return `<div class="row"><h3>${name}</h3><dl>${values
            .map((v, k) => `<dt>${REC.bench.programs[k]}</dt><dd class="t"><i data-part="${v / top}" data-what="${k}"></i></dd><dd>${v.toLocaleString("en", { minimumFractionDigits: digits, maximumFractionDigits: digits }) + unit}</dd>`)
            .join("")}</dl></div>`;
        })
        .join("");
    [...$("#notes").children].forEach((p, k) => p.classList.toggle("on", k == note));
    at = now();
    s.fit();
    touch();
  };
}

// Macros
{
  const g = [1, 1, 0],
    bt = $$("#glasses button"),
    box = $("#glasses");
  let under = -1,
    moved = 0,
    before = null;
  const bar = film(
    $("canvas", box),
    "glasses",
    (dt) => {
      // Without motion the glasses are full at once
      const s = [calm.matches ? 3 : dt, under, moved, ...g];
      moved = 0;
      return s;
    },
    1100,
  );
  box.onpointermove = (e) => {
    const r = box.getBoundingClientRect();
    if (before != null) moved = clamp(moved + e.clientX - before, -60, 60);
    before = e.clientX;
    under = Math.floor(((e.clientX - r.left) / r.width) * 3);
  };
  box.onpointerleave = () => {
    under = -1;
    before = null;
  };
  const N = [
    ["tap", "0"],
    ["<fizz>", "3"],
    ["rain & ice", "2"],
  ];
  const show = async () => {
    const m = g[0] | (g[1] << 1) | (g[2] << 2);
    const txt = (await live("menu", N.filter((_, i) => g[i]).flat())) ?? REC.menu[m];
    $("#menuout").innerHTML = esc(txt.replace(/\n\s*\n/g, "\n")).replace(
      /(tap|&lt;fizz>|&amp;lt;fizz&amp;gt;|rain &amp;amp; ice)/g,
      "<i>$1</i>",
    );
  };
  bt.forEach(
    (b, i) =>
      (b.onclick = () => {
        g[i] ^= 1;
        b.setAttribute("aria-pressed", !!g[i]);
        show();
        touch();
      }),
  );
  show();
  film($("#duck canvas"), "duck", () => [], 2400);
  let shown = 0;
  const tube = film($("#tube canvas"), "tubes", () => [4, tube.w - 4, tube.h / 2, tube.h * 0.34, calm.matches ? tube.w - 4 : Math.min(tube.w - 4, (now() - shown) * 900), 190, 0], 2400);
  const TRY = [
      "a drinks menu as HTML. <b>click a glass to add or remove it.</b>",
      "",
      "a picture in the source, and the duck that this page draws from it.",
      "",
      "the waves in this water, and what the macro made of them.",
    ],
    WRONG = [, "menu_b", , "duck_bad"],
    SAY = [
      "<code>html!:</code> is an ordinary Water macro. it checks the tags while your program compiles, and escapes what you put in.",
      "<code>pixels!:</code> reads a picture while your program compiles. the letters and bits in this page's pictures are made with it, too.",
      "<code>@shader</code> reads a Water function while your program compiles, and writes it again for the GPU. it is how this page draws its water.",
    ];
  // Who draws the tube. The page's own way needs nothing more, and each of the others gets a canvas when it is wanted first
  const ALL = Object.keys(WAYS),
    ways = {};
  ready.then(() => $("[data-tabs=by]").pick(ALL.indexOf(art.by)));
  on.by = async (i) => {
    const way = ALL[i];
    $("#made").innerHTML = lines(esc(REC.shader[way]));
    $("#made").scrollTop = 0;
    if (way != art.by && !ways[way]) {
      const cv = document.createElement("canvas");
      cv.hidden = true;
      $("#tube").append(cv);
      ways[way] = (async () => (way == "cpu" ? { cv } : { cv, glass: await art.reach(way, cv) }))();
    }
    const own = way == art.by ? null : await ways[way];
    if (cur.by != i) return;
    const works = !own || way == "cpu" || own.glass;
    tube.own = works ? own : null;
    $$("#tube canvas").forEach((cv, n) => n && (cv.hidden = cv != tube.own?.cv));
    $$("#by button")[i].classList.toggle("not", !works);
    $("#by p").innerHTML = works ? `<b>${WAYS[way]}</b> draws this tube.` : `no ${WAYS[way]} here, <b>${WAYS[art.by]}</b> draws this.`;
    touch();
  };
  // On top of each other, so that the tabs below stay where they are
  $("#macrosay").innerHTML = SAY.map((s) => `<span>${s}</span>`).join("");
  on.macro = (i) => {
    const e = $("#menuerr"),
      t = $("#macros .try");
    $("#macros .two").hidden = i != 0;
    $("#duck").hidden = i != 2;
    $("#tube").hidden = $("#by").hidden = i != 4;
    shown = now();
    $$("#macrosay span").forEach((e, n) => (e.style.visibility = n == i >> 1 ? "" : "hidden"));
    t.innerHTML = TRY[i];
    t.hidden = !TRY[i];
    e.hidden = !WRONG[i];
    if (WRONG[i]) e.innerHTML = errhtml(ERR[WRONG[i]]);
  };
}
// What a terminal shows. A line that is too long goes on further in than it began
const lines = (html) =>
  html
    .split("\n")
    .map((l) => `<span class="ln" style="--in:${l.search(/\S|$/)}ch">${l || "\n"}</span>`)
    .join("");
function errhtml(s) {
  return lines(
    esc(s)
    .replace(/(error|warning)\[\w+\]|FsError\.Denied|Permission denied|Operation not permitted/g, "<b>$&</b>")
    .replace(/\^/g, "<b>^</b>"),
  );
}

for (const e of $$("[data-out]")) e.innerHTML = errhtml(REC[e.dataset.out]);
for (const e of $$("[data-said]")) e.innerHTML = errhtml(REC.guards[e.dataset.said]);

// Errors
{
  let at = now();
  const WAY = ["ok", "missing", "empty"],
    src = $("#errsrc"),
    L = $$("#errsrc>span");
  film($("#pipe canvas"), "pipe", (dt) => [calm.matches ? 3 : dt, cur.err, prog(at, 1.7) * 1.02], 2400).first = () => again.err();
  on.err = (i) => {
    at = now();
    live("errs", [], [{ "name.txt": "Ada\n" }, {}, { "name.txt": "\n" }][i]).then((o) => {
      if (cur.err == i) $("#errsay").innerHTML = stamp("prints") + esc(o ?? REC.errs[WAY[i]]);
    });
    L.forEach((l) => (l.style.opacity = ""));
    const hot = i == 1 ? "fs.read(path)?" : i == 2 ? "return Unnamed" : "Hello";
    L.forEach((l) => l.classList.toggle("wet", l.textContent.includes(hot)));
    touch();
  };
  again.err = () => on.err(cur.err);
}

// One command
{
  const T = [
    ["water run hello.water", "a small program. <b>run it.</b>"],
    ["water check tap.water", "<code>match</code> has to know every name of an enum. <b>see what the compiler says.</b>"],
    ["water test hello.water", "tests sit next to the code. <b>run them.</b>"],
    ["water lint depth.water", "it compiles, but it could be better. <b>ask for advice.</b>"],
    ["water fmt ugly.water", "an unhappy file. <b>format it.</b>"],
  ];
  on.tool = (i) => {
    $("#tooltry").innerHTML = T[i][1];
    $("#tools .app span").textContent = T[i][0].split(" ")[2].split(".")[0];
    $("#term").innerHTML = `<b>$</b> <s>${T[i][0]}</s>\n` + (i == 4 ? `<b>$</b> <s>cat ugly.water</s>\n` : "") + errhtml(ERR["tool" + i]);
  };
}

// Property tests
{
  let at = -99;
  const RUN = [
    {
      a: ["−18183939…", "1", "435", "−18", "50887410…"],
      lv: REC.tank.fail,
      run: ["tank", "-1818393969145124894", "1", "435", "-18", "508874107201110095"],
      h: "the first five of a random list",
    },
    { a: ["41", "60"], lv: REC.tank.min, run: ["tank", "41", "60"], h: "after shrinking" },
    { a: ["41", "60"], lv: REC.tank.fix, run: ["tank_fixed", "41", "60"], h: "the same two buckets" },
    { a: ["41", "60"], lv: REC.tank.fix, run: ["tank_fixed", "41", "60"], h: "the same two buckets" },
  ];
  const st = film($("#tank canvas"), "tank", () => {
    const r = RUN[cur.tank],
      n = r.lv.length,
      p = prog(at, n * 0.55) * n;
    $$("#tank .steps [data-i]").forEach((e) => (e.style.opacity = +e.dataset.i < p - 0.95 || e.dataset.k == "a" ? 1 : 0));
    return [p, 100, 128, ...r.lv.map(Number)];
  }, 2400);
  on.tank = async (i) => {
    const [prog0, ...args] = RUN[i].run,
      o = await live(prog0, args);
    if (cur.tank != i) return;
    if (o) RUN[i].lv = o.split("\n");
    at = calm.matches ? 0 : now();
    const r = RUN[i],
      n = r.lv.length,
      x = (k) => 4.5 + ((k + 0.5) * (94 - 4.5)) / n;
    $("#tank .steps").innerHTML =
      `<span style="left:0;top:${80 - (70 * 100) / 128}%;transform:translateY(-50%)">100</span><span class="idle" style="right:0;top:0;transform:none">${r.h}</span>` +
      r.a
        .map(
          (a, k) =>
            `<span data-i="${k}" data-k="a" style="left:${x(k)}%;top:84%" class="${+r.lv[k] > 100 ? "bad" : ""}">pour<br>${a}</span><span data-i="${k}" style="left:${x(k)}%;top:calc(${80 - (70 * r.lv[k]) / 128}% - 1.6em)" class="${+r.lv[k] > 100 ? "bad" : ""}">${r.lv[k]}</span>`,
        )
        .join("");
    $("#tanksay").innerHTML = [
      stamp("fails") + "the fifth bucket takes the level to 103. five numbers are more than anyone wants to debug.",
      stamp("fails") + "amounts = [41, 60]. assertion failed: 101 &lt;= 100",
      stamp("passes") + "the tank stops at 100, and so do the random ones.",
      stamp("holds") + "for every level and every amount. before the fix, the proof named the same two: level = 41, amount = 60.",
    ][i];
    touch();
  };
  st.first = again.tank = () => on.tank(cur.tank);
}

// Proofs. A search for 10, the list with which the compiler shows what is wrong, and the two numbers that Z3 finds
{
  const BAD = ERR.sorted_bad.match(/xs = \[(.*?)\]\s+x = (-?\d+)/),
    PAIR = ["x1", "x2"].map((x) => ERR.middle[0].match(`\\(${x} (\\d+)\\)`)[1]),
    LIST = [2, 3, 5, 7, 9, 12, 14, 17],
    few = BAD[1].split(", ").map(Number),
    // The list, what is looked for, and where low, high and mid are
    AT = [
      [LIST, 10, 0, 8],
      [LIST, 10, 5, 8, 4],
      [LIST, 10, 5, 5],
      [few, +BAD[2], few.length, few.length, few.length],
      // Not to scale, or the first one could not be seen
      [[5, 85, 92], 85, 3, 3],
    ],
    // With `fix it`, the last glass has a number between the two
    LAST = [92, 45],
    names = [`a = ${PAIR[0]}`, `b = ${PAIR[1]}`, "a + b"],
    fix = $("#fix"),
    // The number at the bottom, so that glasses for negative ones have a height, too
    base = (xs, x) => (Math.min(...xs, x) > 0 ? 0 : Math.min(...xs, x) - 3),
    sign = (n) => ("" + n).replace("-", "\u2212"),
    box = $("#stairs .steps");
  let fixed = 0,
    last = LAST[0],
    full = [], // when each glass began to fill
    was;
  const st = film($("#stairs canvas"), "stairs", (dt) => {
    const [xs, x] = AT[cur.proof],
      high = (v) => (v - base(xs, x)) / (Math.max(...xs, x) - base(xs, x));
    last = calm.matches ? LAST[fixed] : mix(last, LAST[fixed], 1 - Math.exp(-6 * dt));
    if (cur.proof == 4) return [3, high(85), ...xs.flatMap((v, k) => [high(k == 2 ? last : v), prog(full[k], 0.6)])];
    return [xs.length + (xs == few), high(x), ...xs.flatMap((v, k) => [high(v), prog(full[k], 0.6)])];
  }, 2400);
  const broken = '<span class="stamp broken">broken</span>';
  const SAY = [
    stamp("true") + "nothing was looked at. both sides are empty, so nothing in them is wrong.",
    stamp("still true") + "9 is less than 10. the list is sorted, so all before it are less, too. low goes behind it.",
    stamp("true at the end") + "the sides meet, and 10 is in neither. so <code>None</code> is right, for every sorted list.",
    stamp("fails") + `one character too much. when low and high meet, the loop goes on and wants xs[${few.length}], which is not there.`,
    broken + "these two numbers are too large together.",
    stamp("proven") + "no numbers break it.",
  ];
  $("#proofsay").innerHTML = SAY.map((s) => `<p class="say">${s}</p>`).join("");
  $("#prooferr").innerHTML = errhtml(ERR.sorted_bad).replace("FAIL", "<b>$&</b>");
  for (const e of $$(".proven")) e.innerHTML = errhtml(ERR.sorted).replace("(proven)", "<b>$&</b>");
  $("#proofs .app span").textContent = ERR.middle[0].split("\n")[0];
  $$("#z3 pre").forEach((e, k) => (e.innerHTML = lines(esc(ERR.middle[k].replace(/.*\n/, ""))
    // Broken where one would do it by hand
    .replace(/(\(assert \(not \(and) (\(.*?\d\) \w+\)) /, "$1\n  $2\n  ")
    .replace(/^sat$/m, '<b>$&</b>  <i class="note">; yes, these two break it</i>')
    .replace(/^unsat$/m, '<b>$&</b>  <i class="note">; no such numbers</i>')
    .replace(/^;.*|\u2026/gm, '<i class="note">$&</i>'))));
  // The line changes in the code, and all that follows from it in the picture, the question and the answer
  fix.onclick = () => {
    fixed = 1 - fixed;
    fix.textContent = fixed ? "break it again" : "fix it";
    for (const e of [$("#middle"), $("#z3")]) [...e.children].forEach((it, k) => (it.hidden = k != fixed));
    $("#middle").classList.add("changed");
    on.proof(4);
  };
  on.proof = (i) => {
    const [xs, x, low, high, mid] = AT[i],
      places = xs.length + (xs == few),
      left = (k) => 4.5 + (91 * k) / places,
      known = (k) => k < low || k >= high;
    names[2] = fixed ? "a + (b \u2212 a) / 2" : "a + b";
    if (xs != was) {
      full = [];
      box.innerHTML = xs.map((v, k) => `<span style="left:${left(k + 0.5)}%;top:82%" class="${i == 4 && k == 2 ? (fixed ? "third" : "third bad") : ""}">${i == 4 ? names[k] : sign(v)}</span>`).join("") +
        (xs == few ? `<span class="bad" style="left:${left(few.length + 0.5)}%;top:82%">?</span>` : "") +
        `<span class="want" style="left:${left(0)}%;top:${78 - (62 * (x - base(xs, x))) / (Math.max(...xs, x) - base(xs, x))}%">${i == 4 ? "the largest Int" : "x = " + sign(x)}</span>` +
        '<span class="mid"></span><span class="at"></span><span class="at high"></span>';
      was = xs;
    } else if (i == 4) {
      const e = $$("span", box)[2];
      e.textContent = names[2];
      e.classList.toggle("bad", !fixed);
    }
    // One after another, from the outside to where the sides end
    const start = now() + 0.35;
    xs.forEach((_, k) => (full[k] = known(k) ? Math.min(full[k] ?? Infinity, start + 0.09 * (k < low ? k : xs.length - 1 - k)) : Infinity));
    const [a, b] = $$(".at", box);
    a.hidden = b.hidden = i == 4;
    a.textContent = "low";
    b.textContent = "high";
    a.style.left = left(low) + "%";
    b.style.left = left(high) + "%";
    const m = $(".mid", box);
    m.textContent = mid == null ? "" : "mid";
    m.style.cssText = `left:${left((mid ?? 0) + 0.5)}%;top:91%`;
    m.classList.toggle("bad", i == 3);
    $$("#proofsay p").forEach((p, k) => (p.style.visibility = k == (i == 4 ? i + fixed : i) ? "" : "hidden"));
    touch();
  };
  st.first = () => on.proof(cur.proof);
}

// The plumbing. The water runs through the calls until a capability is missing. A tap, a key or a finger puts a piece into its gap, in the
// picture and in the code, and takes it out again. plumbing.water knows the same places
{
  const box = $("#plumbing"),
    knobs = $$("button", box),
    [MAIN, ONE, TWO, HINT, FS, NET] = $$(".tag", box),
    SAVE = [0.26, 180],
    CHARGE = [0.75, 348],
    // The pieces: in which round, where they belong, where they wait on the shelf, what they are, and their lines in the code
    PIECE = [
      { round: 0, home: SAVE, rest: [0.52, 56], name: "the tube for files", says: "with fs", line: /^  with fs$/ },
      { round: 0, home: CHARGE, rest: [0.81, 56], name: "the tube for the network", says: "with net", line: /^  with net$/ },
      { round: 1, home: CHARGE, rest: [0.66, 56], name: "the narrow tube", says: "net.limit", line: /^  with net = / },
      { round: 2, home: SAVE, rest: [0.66, 56], name: "the closed tube", says: "mock fs", line: /mock fs|write\(_/ },
    ].map((p) => ({ ...p, is: false, at: { x: 0, y: 0 }, near: 0, gaps: [] })),
    // How far the water has come, how full the glasses are, and how much runs over
    water = { come: 0, save: 0, on: 0, charge: 0, flood: 0 };
  let hold = null,
    touched = false,
    seen = 0;
  const round = () => cur.plumb ?? 0,
    ours = () => PIECE.filter((p) => p.round == round()),
    place = ([x, y]) => ({ x: x * box.clientWidth, y }),
    far = (p) => Math.hypot(p.at.x - place(p.home).x, p.at.y - p.home[1]);
  // Each line of a piece can be empty
  for (const e of $$(".plumb .src")) {
    e.innerHTML = e.innerHTML
      .split("\n")
      // With its line break, so that one that isn't there leaves no hole
      .map((l, n, all) => {
        const text = l.replace(/<[^>]*>/g, ""),
          k = PIECE.findIndex((p) => p.line.test(text));
        return `<span>${k < 0 ? `<span class="line">${l}</span>` : `<span class="gap" data-k="${k}" style="--in:${text.search(/\S/)}ch">${l}</span>`}${n < all.length - 1 ? "\n" : ""}</span>`;
      })
      .join("");
  }
  for (const e of $$(".gap")) PIECE[e.dataset.k].gaps.push(e);
  // Where the water is in the code: on its way to the first gap, there, on its way to the second one, and there
  const RUNS = [/^  store\(/, /^fn save\(/, /^  pay\(/, /^fn charge\(/].map((find) => $$(".plumb .line").find((e) => find.test(e.textContent)));
  let runs = null;
  const light = (e) => {
    if (e == runs) return;
    runs?.classList.remove("runs");
    e?.classList.add("runs");
    runs = e;
  };
  const next = (k) => `<button data-next="${k}">${["", "next: too much water", "next: a full disk"][k]}</button>`,
    [dry, half, denied, untested, tested] = ERR.order;
  const SAY = [
    `<pre class="err">${errhtml(dry)}</pre>`,
    `<pre class="err">${errhtml(half)}</pre>`,
    `<p class="say">${stamp("compiles")}<code>checkout</code>, <code>store</code> and <code>pay</code> never mention files or a network. ${next(1)}</p>`,
    `<p class="say">${stamp("too much")}this compiles, but <code>charge</code> can reach every server there is.</p>`,
    `<p class="say">${stamp("enough")}the bank, and nothing else. a try for <code>ads:443</code> gives <code>${esc(denied.match(/NetError\.\w+/)[0])}</code>. ${next(2)}</p>`,
    `<pre class="err">${errhtml(untested)}</pre>`,
    `<p class="say">${stamp("ok")}${esc(tested.split("\n")[0].slice(2).trim())}. <code>save</code> gets the disk of the test, three calls below. <button data-out>take it out</button></p>`,
  ];
  $("#plumbsay").innerHTML = SAY.map((s) => `<div>${s}</div>`).join("");
  const show = () => {
    const k = round(),
      mine = ours(),
      // The compiler tells about the first gap first, whatever is in the second one
      said = k ? 2 * k + 1 + mine[0].is : mine[0].is ? 1 + mine[1].is : 0;
    [...$("#plumbsay").children].forEach((e, n) => (e.hidden = n != said));
    // The limit stands where `with net` was
    const [, open, limit] = PIECE,
      tight = k == 1 && limit.is,
      away = (p) => (p == limit && !tight) || (p == open && tight);
    for (const p of PIECE)
      for (const e of p.gaps) {
        e.classList.toggle("now", p.round == k);
        e.classList.toggle("gone", p.round == k && !p.is);
        e.parentNode.style.display = away(p) ? "none" : "";
      }
    [ONE, TWO].forEach((e, n) => {
      const p = mine[n];
      knobs[n].hidden = !p;
      e.hidden = !p || p.is;
      if (!p) return;
      e.textContent = p.says;
      e.style.left = p.rest[0] * 100 + "%";
      knobs[n].setAttribute("aria-label", (p.is ? "take out " : "put in ") + p.name);
      knobs[n].setAttribute("aria-pressed", p.is);
    });
    HINT.hidden = mine.every((p) => p.is);
    MAIN.textContent = k == 2 ? "test" : "main";
    FS.textContent = k == 2 ? (mine[0].is ? "full" : "fake") : "Fs";
    NET.textContent = k == 2 ? "fake" : "Net";
    FS.classList.toggle("empty", !k && !mine[0].is);
    NET.classList.toggle("empty", !k && !mine[1].is);
    box.parentNode.dataset.round = k;
    touch();
  };
  const put = (p, there) => {
    if (p.is == there) return;
    p.is = there;
    show();
  };
  // Toward `to`, as much as `up` and `down` allow in a second
  const go = (name, to, up, down, dt) => {
    const v = water[name];
    water[name] = calm.matches ? to : v < to ? Math.min(to, v + up * dt) : Math.max(to, v - down * dt);
  };
  const numbers = (dt) => {
    const k = round(),
      mine = ours();
    seen += dt;
    const fits = mine.map((p, n) => {
      const home = place(p.home),
        rest = place(p.rest),
        held = hold?.p == p;
      if (!held) {
        // The one that is needed looks to its gap now and then
        const look = p.is || touched || calm.matches || (n && !mine[0].is) ? 0 : 0.12 * Math.max(0, Math.sin(seen * 2.1)) ** 6,
          s = calm.matches ? 1 : 1 - Math.exp(-dt * 13);
        p.at.x = mix(p.at.x, p.is ? home.x : mix(rest.x, home.x, look), s);
        p.at.y = mix(p.at.y, p.is ? home.y : mix(rest.y, home.y, look), s);
      }
      const fits = p.is && !(held && hold.moved) && far(p) < 4;
      if (fits) Object.assign(p.at, home);
      p.near = mix(p.near, held && hold.moved && far(p) < 90 ? 1 : 0, calm.matches ? 1 : 1 - Math.exp(-dt * 12));
      knobs[n].style.transform = `translate(${p.at.x}px,${p.at.y}px)`;
      return fits;
    });
    const fs = k ? !(k == 2 && fits[0]) : fits[0],
      net = k ? true : fits[1];
    go("come", 1, 1.6, 4, dt);
    go("save", fs && water.come == 1 ? 0.8 : 0, 0.75, 1.3, dt);
    go("on", water.save == 0.8 ? 1 : 0, 0.9, 3, dt);
    go("charge", net && water.on == 1 ? (k == 1 && !fits[0] ? 1 : 0.62) : 0, 0.55, water.on == 1 && net ? 0.3 : 1.1, dt);
    go("flood", water.charge == 1 ? 1 : 0, 0.8, 1.6, dt);
    light(k ? null : RUNS[water.come < 1 ? 0 : water.save < 0.8 ? 1 : water.on < 1 ? 2 : 3]);
    const of = (n) => (mine[n] ? [mine[n].at.x, mine[n].at.y, fits[n], mine[n].near] : [0, 0, false, 0]);
    return [k, ...of(0), ...of(1), water.come, water.save, water.on, water.charge, water.flood];
  };
  film($("canvas", box), "plumbing", numbers, 1400).first = () => on.plumb(round());
  on.plumb = (k) => {
    const mine = ours(),
      fs = k ? !(k == 2 && mine[0].is) : mine[0].is,
      net = fs && (k > 0 || mine[1].is);
    // The first round begins with the pipe filling up, and the second with a glass that is nearly empty
    Object.assign(water, { come: k ? 1 : 0, save: k && fs ? 0.8 : 0, on: k && fs ? 1 : 0, charge: k && net ? (k == 1 && !mine[0].is ? 0.06 : 0.62) : 0, flood: 0 });
    for (const p of mine) Object.assign(p.at, place(p.is ? p.home : p.rest));
    hold = null;
    show();
  };
  const spot = (e) => {
    const r = box.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  let dragged = false;
  knobs.forEach((knob, n) => {
    knob.onpointerdown = (e) => {
      if (e.button) return;
      touched = true;
      dragged = false;
      const p = ours()[n],
        s = spot(e);
      hold = { p, dx: p.at.x - s.x, dy: p.at.y - s.y, x: s.x, y: s.y, moved: false };
      knob.setPointerCapture(e.pointerId);
    };
    knob.onpointermove = (e) => {
      if (!hold) return;
      const s = spot(e),
        { p } = hold;
      if (!hold.moved && Math.hypot(s.x - hold.x, s.y - hold.y) < 6) return;
      hold.moved = dragged = true;
      p.at.x = clamp(s.x + hold.dx, 20, box.clientWidth - 20);
      p.at.y = clamp(s.y + hold.dy, 20, box.clientHeight - 20);
      if (p.is && far(p) > 30) put(p, false);
      touch();
    };
    knob.onpointerup = knob.onpointercancel = (e) => {
      if (!hold) return;
      const { p, moved } = hold;
      if (moved) put(p, e.type == "pointerup" && far(p) < 90);
      hold = null;
      touch();
    };
    // Also what a key does. After it was moved, the click is only the end of that
    knob.onclick = () => {
      const p = ours()[n];
      touched = true;
      if (!dragged) put(p, !p.is);
      dragged = false;
    };
  });
  $("#plumbsay").onclick = (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    touched = true;
    if (b.dataset.next) $("[data-tabs=plumb]").pick(+b.dataset.next);
    else put(ours()[0], false);
    knobs[0].focus({ preventScroll: true });
  };
  on.plumb(0);
}

// How many stars the repository has. GitHub answers without a key, and the browser keeps the number for an hour. Without an answer there is
// no number
addEventListener("load", async () => {
  let kept;
  const show = (n) => ($("#stars").innerHTML = `<span>${n < 1000 ? n : (n < 1e5 ? Math.floor(n / 100) / 10 : Math.floor(n / 1000)) + "k"}<span class="sr"> ${n == 1 ? "star" : "stars"}</span></span>`);
  try {
    kept = JSON.parse(localStorage.stars);
  } catch {}
  if (Date.now() - kept?.at < 3600000 && kept.count >= 0) return show(kept.count);
  try {
    const r = await fetch($("#stars").dataset.from, { credentials: "omit", referrerPolicy: "no-referrer", signal: AbortSignal.timeout(8000) }),
      count = (await r.json()).stargazers_count;
    if (!r.ok || !(count >= 0)) return;
    show(count);
    localStorage.stars = JSON.stringify({ count, at: Date.now() });
  } catch {}
});

// The liquid. liquid.water moves and draws it; this part says how much time went by and where the pointer is
{
  const cv = $("#liquid"),
    usual = innerWidth < 640 ? 1024 : 2048,
    slider = $("#many"),
    hand = { x: 448, y: 208, dx: 0, dy: 0, since: 0, splash: 0 };
  let many = usual,
    dots = 0,
    said;
  // How many there are. After a turn of the slider that takes a few seconds, because they come and go one by one
  const say = (n) => n && n != said && ($("#parts").textContent = (said = n).toLocaleString("en"));
  say(usual);
  // Each step is the same part more, from 256 to 16 times as many as usual
  slider.max = 8 * Math.log2(usual / 16);
  slider.value = 8 * Math.log2(usual / 256);
  slider.oninput = () => {
    many = Math.round(2 ** (slider.value / 8)) * 256;
    if (slider.value % 8) many = Math.round((256 * 2 ** (slider.value / 8)) / 64) * 64;
    if (calm.matches) say(many);
    slider.setAttribute("aria-valuetext", many + " particles");
    slider.style.setProperty("--at", slider.value / slider.max);
    touch();
  };
  slider.oninput();
  $("#dots").onclick = (e) => {
    dots = 1 - dots;
    e.currentTarget.setAttribute("aria-pressed", !!dots);
    touch();
  };
  const s = film(
    cv,
    "liquid",
    (dt) => {
      const pull = hand.since && now() - hand.since > 0.2 ? 1 : 0,
        s = [many, Math.min(0.7, dt * 33), hand.x, hand.y, hand.dx, hand.dy, pull, hand.splash, usual, dots];
      hand.dx = hand.dy = hand.splash = 0;
      return s;
    },
    2200,
  );
  if (!calm.matches) {
    s.helper = false; // it is on its way, and until then there is no picture, so that the liquid begins only once
    ready.then(async () => {
      s.helper = art.glass ? await art.helper() : null;
      if (art.glass) return;
      // The processor draws the pixels, too, so there is less time for particles, and the number would not be only theirs
      $("#took").parentNode.hidden = true;
      slider.max -= 16;
      slider.oninput();
    });
  }
  // Frames of this page, and how long Water worked on the last picture
  let frames = 0,
    since = 0,
    took = 0;
  const count = (ms) => {
    requestAnimationFrame(count);
    if (!s.seen || !since) return (since = s.seen ? ms : 0), (frames = took = 0);
    frames++;
    took += s.took || 0;
    if (frames % 6 == 0) say(s.count);
    if (ms - since < 500) return;
    $("#fps").textContent = Math.round((frames * 1000) / (ms - since));
    $("#took").textContent = (took / frames).toFixed(1);
    since = ms;
    frames = took = 0;
  };
  if (!calm.matches) requestAnimationFrame(count);
  const at = (e) => {
    const r = cv.getBoundingClientRect(),
      x = ((e.clientX - r.left) / r.width) * 896,
      y = ((e.clientY - r.top) / r.height) * 416;
    if (e.type == "pointermove") {
      hand.dx = clamp(hand.dx + x - hand.x, -40, 40);
      hand.dy = clamp(hand.dy + y - hand.y, -40, 40);
    }
    hand.x = x;
    hand.y = y;
  };
  const free = () => (hand.since = 0);
  cv.onpointerenter = cv.onpointermove = at;
  cv.onpointerdown = (e) => {
    if (e.button) return;
    at(e);
    cv.setPointerCapture(e.pointerId);
    hand.since = now();
    hand.splash = 18;
  };
  cv.onpointerup = cv.onpointercancel = cv.onlostpointercapture = cv.onblur = free;
  cv.onkeydown = (e) => {
    const way = { ArrowLeft: [-36, 0], ArrowRight: [36, 0], ArrowUp: [0, -36], ArrowDown: [0, 36] }[e.key];
    if (way) {
      hand.x = clamp(hand.x + (hand.dx = way[0]), 0, 896);
      hand.y = clamp(hand.y + (hand.dy = way[1]), 0, 416);
    } else if (e.key == " " || e.key == "Enter") {
      if (!e.repeat) {
        hand.since = now();
        hand.splash = 18;
      }
    } else return;
    e.preventDefault();
  };
  cv.onkeyup = free;
}

// Memory. A bubble shows a value, and below it is the name of its variable. In the first five tabs it goes where the program takes it
// (`water ir` shows what is copied and what isn't), and in the others there is a bubble for each letter
{
  // In lines that are short enough for a bubble
  const wrap = (text) =>
      text.split(" ").reduce((all, w) => {
        const last = all.split("\n").at(-1);
        return all + (!all ? "" : last.length + w.length < 8 ? " " : "\n") + w;
      }, ""),
    [HELLO, LOUD, LETTER, , COUNTED] = REC.memory,
    TEXT = wrap(LETTER.slice(4)),
    [LETTERS, WORDS] = COUNTED.match(/\d+/g);
  // Each stop in `at` is when the value is there, x and y as parts of the picture, and how far it is below that, counted in radii. `name`
  // is there from `since` until `till`, and at `end` it is freed. `part` is its size, and `high` puts the text at its top, because another
  // value will be inside. `calls` says when the function on the right runs, and `lines` when which line of the code does
  const SCENES = [
    {
      rooms: [0.66, 0.72],
      title: "greeting",
      calls: [[-1, 99, "caller"]],
      lines: [[0.2, 1], [1.4, 2], [2.6, 3]],
      all: [
        { is: `["hello",\n"ocean"]`, name: "parts", part: 1.2, at: [[0.2, 0.125, 0.5]], end: 5.4 },
        { is: HELLO.slice(0, -1).replace(" ", "\n"), name: "line", at: [[1.4, 0.335, 0.5]], end: 4.8 },
        { is: HELLO.replace(" ", "\n"), at: [[2.6, 0.535, 0.5], [3.6, 0.535, 0.5], [4.5, 0.86, 0.5]] },
      ],
      long: 8.4,
    },
    {
      rooms: [0.6, 0.66],
      title: "invite",
      calls: [[1.3, 4.4, "count"], [4.9, 8, "shout"], [8.8, 99, "caller"]],
      lines: [[0.2, 1], [1.4, 2], [2.4, 7], [3.4, 2], [5, 3], [6, 9], [7, 3], [8.3, 4]],
      lent: [0.16, 0.335, [[1.7, 3.8], [5.3, 7.4]]],
      all: [
        { is: TEXT, name: "text", at: [[0.2, 0.16, 0.335], [1.4, 0.16, 0.335], [2.3, 0.83, 0.335], [3.4, 0.83, 0.335], [4.3, 0.16, 0.335], [5, 0.16, 0.335], [5.9, 0.83, 0.335], [7, 0.83, 0.335], [7.9, 0.16, 0.335]], end: 11.3 },
        { is: LOUD.split(" ")[0], name: "words", size: 1.5, part: 0.8, since: 4.2, at: [[2.7, 0.83, 0.74], [3.4, 0.83, 0.74], [4.3, 0.44, 0.335]], end: 11 },
        { is: wrap(LOUD.split(": ")[1]), name: "loud", since: 7.8, at: [[6.3, 0.83, 0.74], [7, 0.83, 0.74], [7.9, 0.16, 0.74]], end: 10.7 },
        { is: wrap(LOUD), part: 1.15, at: [[8.5, 0.44, 0.74], [9.5, 0.44, 0.74], [10.4, 0.83, 0.5]] },
      ],
      long: 14.2,
    },
    {
      rooms: [0.6, 0.66],
      title: "invite",
      calls: [[-1, 99, "caller"]],
      lines: [[0.2, 5], [1.8, 6]],
      all: [
        { is: LETTER.slice(0, 2), name: "Letter", part: 1.45, high: true, at: [[1.8, 0.43, 0.5], [4.2, 0.43, 0.5], [5.2, 0.83, 0.5]] },
        { is: TEXT, name: "text", till: 2.2, at: [[0.2, 0.14, 0.5], [2.2, 0.14, 0.5], [3.2, 0.43, 0.5, 0.22], [4.2, 0.43, 0.5, 0.22], [5.2, 0.83, 0.5, 0.22]] },
      ],
      long: 8.6,
    },
    {
      rooms: [0.6, 0.66],
      title: "invite",
      calls: [[-1, 99, "caller"]],
      lines: [[0.2, 5], [1.6, 6], [3.8, 7], [5.9, 8]],
      // `[first, second]`: when it is there, its middle, and half of the way between the two
      list: [[5.9, 0.3, 0.69, 0.13, 0], [7.1, 0.3, 0.69, 0.13, 0], [8.2, 0.83, 0.545, 0, 0.19]],
      all: [
        { is: "Ada", name: "first", till: 7.1, part: 1.45, high: true, at: [[1.6, 0.17, 0.69], [7.1, 0.17, 0.69], [8.2, 0.83, 0.355]] },
        { is: LETTER.slice(0, 2), name: "second", till: 7.1, part: 1.45, high: true, at: [[3.8, 0.43, 0.69], [7.1, 0.43, 0.69], [8.2, 0.83, 0.735]] },
        { is: TEXT, name: "text", till: 4.2, at: [[0.2, 0.3, 0.265], [4.2, 0.3, 0.265], [5.2, 0.43, 0.69, 0.22], [7.1, 0.43, 0.69, 0.22], [8.2, 0.83, 0.735, 0.22]] },
        { is: TEXT, name: "a copy", since: 2.3, till: 3, at: [[1.9, 0.3, 0.265], [2.2, 0.3, 0.265], [3.2, 0.17, 0.69, 0.22], [7.1, 0.17, 0.69, 0.22], [8.2, 0.83, 0.355, 0.22]] },
      ],
      long: 11.8,
    },
    {
      rooms: [0.27, 0.73],
      title: "letters",
      calls: [[-1, 99, "words"]],
      lines: [[0.2, 1], [1.3, 3], [2.2, 4], [3.4, 5]],
      all: [
        { is: "still\nwaters\nrun deep", name: "shared", at: [[0.2, 0.5, 0.32]], end: 8.4 },
        { is: "", part: 0.45, at: [[1.3, 0.5, 0.32], [2.1, 0.135, 0.5]], end: 4.2 },
        { is: "", part: 0.45, at: [[2.2, 0.5, 0.32], [3, 0.865, 0.5]], end: 5.6 },
        { is: LETTERS, name: "letters", part: 0.56, since: 4.9, at: [[4.2, 0.135, 0.5], [4.4, 0.135, 0.5], [5.2, 0.35, 0.72]], end: 8 },
        { is: WORDS, name: "words", part: 0.56, since: 6.3, at: [[5.6, 0.865, 0.5], [5.8, 0.865, 0.5], [6.6, 0.65, 0.72]], end: 8 },
        { is: wrap(COUNTED), part: 1.05, at: [[7, 0.5, 0.75]] },
      ],
      // How many handles there are, since when
      count: [[0.4, 1], [1.3, 2], [2.2, 3], [4.2, 2], [5.6, 1], [8.4, 0]],
      long: 11,
    },
  ];
  const TX = Object.keys(REC.longest);
  let k = 0,
    at = now(),
    line = -1,
    letters = [],
    titles = [];
  // The lines of the code in each tab
  const code = SCENES.concat(0, 0).map((_, n) => {
    const e = $(`#lifetimes [data-mem="${n}"] .src`);
    e.innerHTML = e.innerHTML.split("\n").map((l) => `<span class="line">${l}</span>`).join("\n");
    return $$(".line", e);
  });
  // Editors show this behind a value that is copied, with the same word
  $("i:last-of-type", code[3][6]).insertAdjacentHTML("beforebegin", '<b class="copies"></b>');
  // Lights up the one that runs, `when` seconds after the start
  const light = (lines, when) => {
    const runs = calm.matches ? -1 : (lines.findLast(([t]) => t <= when)?.[1] ?? -1);
    if (runs == line) return;
    line = runs;
    code[cur.mem].forEach((e, n) => e.classList.toggle("runs", n == line));
  };
  const box = $("#bub");
  let st,
    hand = null;
  const put = (sort, text) => {
    const e = document.createElement(sort == "tag" ? "span" : "i");
    e.className = sort;
    e.textContent = text;
    box.append(e);
    return e;
  };
  const title = (text, x) => {
    const e = put("tag", text);
    e.style.cssText = `left:${x * 100}%;top:16px`;
    return e;
  };
  // The rooms of an arena, and of the one who asked for the number
  const PLACE = [0.76, 0.81];
  const lay = () => {
    $$("i, .tag", box).forEach((e) => e.remove());
    letters = [];
    if (!st) return;
    const scene = SCENES[cur.mem],
      W = box.clientWidth,
      H = box.clientHeight,
      big = Math.min(38, W * 0.083);
    if (scene) {
      title(scene.title, scene.rooms[0] / 2);
      titles = scene.calls.map(([since, till, name]) => ({ since, till, e: title(name, (scene.rooms[1] + 1) / 2) }));
      if (scene.count) titles.count = title("", 0.5);
      if (scene.lent) (titles.lent = put("under", "lent")).style.cssText = `left:${scene.lent[0] * W}px;top:${scene.lent[1] * H + big + 6}px;transform:translateX(-50%)`;
      letters = scene.all.map((v, n) => {
        const e = put("value", v.is),
          r = big * (v.part ?? 1);
        e.style.fontSize = Math.max(10.7, big * 0.33) * (v.size ?? 1) + "px";
        return { ...v, n, e, r, big, W, H, under: v.name && put("under", v.name) };
      });
      return;
    }
    title("scratch", PLACE[0] / 2);
    title("caller", (PLACE[1] + 1) / 2);
    const words = TX[k].split(" "),
      wide = W * PLACE[0],
      low = 58,
      rows =
        W < 620
          ? words.reduce(
              (a, w) => {
                const l = a.at(-1);
                if (l.join("").length + w.length > 7) a.push([w]);
                else l.push(w);
                return a;
              },
              [[]],
            )
          : [words];
    const lens = rows.map((r) => r.join("").length + (r.length - 1) * 0.9),
      r = Math.min(27, (wide - 34) / Math.max(...lens) / 2.12, (H - 40 - low) / rows.length / 2.35);
    let n = 0;
    rows.forEach((row, j) => {
      let x = (wide - lens[j] * r * 2.12) / 2 + r,
        y = (H + 34 - low) / 2 + (j - (rows.length - 1) / 2) * r * 2.35;
      row.forEach((w) => {
        for (const c of w) {
          letters.push({ x, y, r, e: put("letter", c), n: n++ });
          x += r * 2.12;
        }
        x += r * 2.12 * 0.9;
      });
    });
    letters.under = put("under", "words");
    letters.under.style.cssText = `left:${wide / 2}px;top:${letters.at(-1).y + r + 9}px;transform:translateX(-50%)`;
    // What `fold` finds goes to the caller
    if (cur.mem == 5) letters.found = { e: put("letter", REC.longest[TX[k]]), from: [wide / 2, H - 40], to: [((PLACE[1] + 1) / 2) * W, H / 2], r: Math.min(26, big * 0.9) };
  };
  // Where something with stops is, `when` seconds after the start
  const spot = (stops, when) => {
    const k = Math.max(0, stops.findLastIndex(([t]) => t <= when)),
      from = stops[k],
      to = stops[k + 1] ?? from,
      part = to == from ? 0 : step(0, 1, (when - from[0]) / (to[0] - from[0]));
    return { part, all: from.map((v, n) => mix(v, to[n] ?? 0, part)), moves: to.some((v, n) => n && v != from[n]) };
  };
  const shown = (since, till, when) => step(since, since + 0.3, when) * (1 - step(till, till + 0.3, when));
  // The pointer pushes bubbles away, and they come back
  box.onpointermove = (e) => {
    const r = box.getBoundingClientRect();
    hand = { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  box.onpointerleave = () => (hand = null);
  st = film(
    $("canvas", box),
    "bubbles",
    (dt) => {
      const esc = cur.mem == 6,
        scene = SCENES[cur.mem],
        a = calm.matches ? 1.8 : now() - at,
        t = calm.matches ? 2 : now(),
        T = 4,
        soft = 1 - Math.exp(-7.7 * dt),
        W = box.clientWidth,
        H = box.clientHeight;
      // Then it starts again
      if (a > (scene?.long ?? T + 4) && !esc && !calm.matches) at = now();
      if (scene) {
        // Without motion: what there is before anything ends
        const when = calm.matches ? Math.min(...scene.all.map((v) => v.end ?? scene.long)) - 0.1 : now() - at;
        if (titles.count) titles.count.textContent = ((n) => n + (n == 1 ? " handle" : " handles"))(scene.count.findLast(([t]) => t <= when)?.[1] ?? 0);
        light(scene.lines, when);
        // The room on the right is there while its function runs
        let open = 0;
        for (const c of titles) {
          const k = shown(c.since, c.till, when);
          c.e.style.opacity = k;
          open = Math.max(open, k);
        }
        const [x, y, loans] = scene.lent ?? [0, 0, []],
          lent = Math.max(0, ...loans.map(([from, to]) => shown(from, to, when)));
        if (titles.lent) titles.lent.style.opacity = lent;
        let list = [0, 0, 0, 0];
        if (scene.list && when >= scene.list[0][0]) {
          const [, x, y, across, down] = spot(scene.list, when).all,
            r = letters[0].r + 5;
          list = [x * W, y * H, across * W + r, down * H + r];
        }
        return [
          scene.rooms[0] * W,
          mix(1, scene.rooms[1], open) * W,
          x * W,
          y * H,
          letters[0].big,
          lent,
          ...list,
          ...letters.flatMap((l) => {
            const up = clamp((when - l.at[0][0]) / 0.35),
              pop = clamp((when - (l.end ?? 99)) / 0.6),
              { part, all, moves } = spot(l.at, when),
              // A list keeps its values in order
              sway = scene.list && when > scene.list[0][0] ? 0 : 1,
              x = all[1] * W + sway * Math.sin(t * 0.9 + l.n * 2.1) * 1.2,
              y = all[2] * H + (all[3] ?? 0) * l.big - (moves ? sway * Math.sin(part * Math.PI) * 14 : 0) + sway * Math.sin(t * 1.6 + l.n) * 1.6;
            l.e.style.transform = `translate(${x}px,${y - (l.high ? l.r * 0.72 : 0)}px) translate(-50%,-50%)`;
            l.e.style.opacity = pop > 0 || up < 0.6 ? 0 : 1;
            if (l.under) {
              l.under.style.transform = `translate(${x}px,${y + l.r + 6}px) translateX(-50%)`;
              l.under.style.opacity = pop > 0 ? 0 : shown(l.since ?? l.at[0][0], l.till ?? 99, when);
            }
            return up <= 0 ? [] : [x, y, l.r * step(0, 1, up), pop];
          }),
        ];
      }
      light([[0, 1], [0.3, 2], [2.2, 3]], now() - at);
      const f = letters.found,
        all = letters.flatMap((l) => {
          const up = clamp((a - l.n * 0.035) / 0.5),
            pop = esc || calm.matches ? 0 : clamp((a - T - 0.25 * ((l.n * 0.618) % 1)) / 0.6),
            dx = l.x - (hand?.x ?? 1e4),
            dy = l.y - (hand?.y ?? 1e4),
            far = Math.hypot(dx, dy) || 1,
            push = Math.max(0, 1 - far / 95) * 34;
          l.px = mix(l.px ?? 0, (dx / far) * push, soft);
          l.py = mix(l.py ?? 0, (dy / far) * push, soft);
          const x = l.x + l.px + Math.sin(t * 0.9 + l.n * 2.1) * 1.6,
            y = l.y + l.py + (1 - step(0, 1, up)) * 70 + Math.sin(t * 1.6 + l.n) * 2.8;
          l.e.style.transform = `translate(${x}px,${y}px) translate(-50%,-50%)`;
          l.e.style.opacity = pop > 0 || up <= 0 ? 0 : up;
          return up <= 0 ? [] : [x, y, l.r, pop];
        });
      letters.under.style.opacity = shown(0.6, esc || calm.matches ? 99 : T, a);
      if (f && a > 2.4) {
        const part = step(3, 3.9, a),
          x = mix(f.from[0], f.to[0], part),
          y = mix(f.from[1], f.to[1], part) + Math.sin(t * 1.6) * 1.6;
        f.e.style.transform = `translate(${x}px,${y}px) translate(-50%,-50%)`;
        all.push(x, y, f.r * step(2.4, 2.75, a), 0);
      }
      if (f) f.e.style.opacity = +(a > 2.6);
      return [PLACE[0] * W, PLACE[1] * W, 0, 0, 0, 0, 0, 0, 0, 0, ...all];
    },
    2400,
  );
  new ResizeObserver(lay).observe(box);
  $("#buberr").innerHTML = errhtml(ERR.arena_bad);
  const long = async () => stamp("returns " + ((await live("longest", [TX[k]])) ?? REC.longest[TX[k]])) + "the number leaves. the words are freed together.",
    SAY = [
      stamp(`returns "${HELLO}"`) + "the result goes to the caller. <code>line</code> and <code>parts</code> are freed at the end of the function.",
      stamp("no copy") + "a call borrows, and you write nothing for it. <code>count</code> and <code>shout</code> read the text, and it still belongs to <code>invite</code>.",
      stamp("no copy") + "this is the last use of <code>text</code>, so the letter takes it. the text stays where it is in memory, and has another owner.",
      stamp("one copy") + "Ada's letter is stored while <code>text</code> is still needed, so it gets a copy. Bo's is the last use and takes it. editors show the <code>copy</code>, too.",
      stamp("one text, three handles") + "tasks share no variables, but they can read what is in an <code>Arc</code>. the last handle frees it.",
      "",
      stamp("does not compile") + "the words would be gone before anyone read them.",
    ];
  $("#bubsay").innerHTML = SAY.map((s) => `<p class="say">${s}</p>`).join("");
  const says = $$("#bubsay p");
  on.mem = async (i) => {
    at = now();
    line = -1;
    for (const e of $$("#lifetimes .runs")) e.classList.remove("runs");
    says.forEach((p, n) => (p.style.visibility = n == i ? "" : "hidden"));
    const b = $("#lifetimes .again");
    b.style.visibility = i == 6 ? "hidden" : "";
    b.textContent = i == 5 ? "next" : "replay";
    lay();
    touch();
    if (i == 5) says[5].innerHTML = await long();
  };
  again.mem = () => {
    if (cur.mem == 5) k = (k + 1) % TX.length;
    on.mem(cur.mem);
  };
  st.first = () => on.mem(cur.mem);
}

// Tasks. The times are the ones in tasks.water: 300, 900 and 1500 ms
{
  let at = now();
  const N = ["kettle", "bath", "pool"],
    // With two at once, the kettle begins when the bath is full
    B = () => [cur.task == 1 ? 900 : 0, 0, 0],
    E = () => [cur.task == 1 ? 1200 : 300, 900, 1500],
    ADD = ["2", "150", "40,000"],
    MAX = 1700,
    box = $("#lanes"),
    G = () => (box.clientWidth < 560 ? [74, 84] : [100, 150]);
  const st = film($("#lanes canvas"), "lanes", () => {
    const [a, b] = G(),
      ms = calm.matches ? MAX : Math.min(MAX, (now() - at) * 1000 * 0.8);
    $$("#lanes [data-ms]").forEach((e) => (e.style.opacity = ms >= +e.dataset.ms ? 1 : 0));
    return [a, st.w - b, ms / MAX, ...E().flatMap((e, i) => [B()[i] / MAX, e / MAX])];
  }, 2400);
  const lay = () => {
    const [a, b] = G(),
      W = box.clientWidth,
      T = E(),
      x = (ms) => a + (ms / MAX) * (W - a - b),
      H = 100 / 3.7,
      line = (ms, l, s = "") =>
        `<span data-ms="${ms}" style="left:${x(ms)}px;top:0;${s}">${l}</span><span data-ms="${ms}" style="left:${x(ms)}px;top:1.6em;bottom:0;border-left:1px dashed #6b7680"></span>`;
    $("#lanes .steps").innerHTML =
      N.map(
        (n, i) =>
          `<span style="left:0;top:${H * (i + 1.25)}%;transform:translateY(-50%)">${n}</span><span data-ms="${T[i]}" style="right:0;top:${H * (i + 1.25)}%;transform:translateY(-50%)" class="${cur.task == 2 && !i ? "bad" : ""}">${cur.task == 3 ? "+" + ADD[i] : cur.task == 2 ? (i ? "too late" : "first") : T[i] + " ms"}</span>`,
      ).join("") + (cur.task == 2 ? line(300, "recv") + line(1500, "return") : line(1500, "return"));
  };
  on.task = (i) => {
    at = now();
    lay();
    $("#tasksay").innerHTML = [
      stamp("prints") + esc(REC.tasks.slice(0, 4).join(", ")),
      stamp(`returns "${esc(REC.tasks[5])}"`) + "in the order of join. only two run at once, so the kettle waits for the bath.",
      stamp('returns "kettle"') + "recv takes the first result. the scope still waits for the pool.",
      stamp("prints") + esc(REC.litres) + ". one task at a time can change the number.",
    ][i];
    touch();
  };
  again.task = () => on.task(cur.task);
  st.first = again.task;
  new ResizeObserver(lay).observe(box);
}

// 16 bytes at once
{
  const T = REC.text,
    n = T.length,
    box = $("#tape"),
    win = $(".win", box),
    end = $(".end", box);
  let byte = "e",
    pos = 0,
    auto = now(),
    c = 10,
    x0 = 4,
    drag = null,
    found = [],
    bs;
  for (const [i, ch] of [...T].entries()) {
    const e = document.createElement("span");
    e.className = "by";
    e.textContent = ch == " " ? "·" : ch;
    e.dataset.i = i;
    box.append(e);
  }
  bs = $$(".by", box);
  const st = film($("#tape canvas"), "tape", () => {
    if (auto != null) {
      const p = calm.matches ? 1 : clamp((now() - auto) / 3.4),
        k = Math.min(3, (p * 4) | 0);
      pos = [0, 16, 32, 48][k];
      if (p >= 1) auto = null;
      place();
    }
    return [c, n, x0, pos, ...found];
  }, 2400);
  const place = () => {
    const trap = pos + 16 > n,
      W = box.clientWidth;
    x0 = 4 - clamp((pos + 8) * c - W / 2, 0, Math.max(0, (n + 3) * c + 6 - W));
    bs.forEach((e, i) => (e.style.left = x0 + (i + 0.5) * c + "px"));
    end.style.left = x0 + n * c + "px";
    box.classList.toggle("trap", trap);
    win.style.transform = `translateX(${x0 + pos * c}px)`;
    $("span", win).style.cssText = pos > 30 ? "left:auto;right:0" : "";
    found = [];
    bs.forEach((e, i) => {
      const hit = T[i] == byte && (auto == null || i < pos + 16);
      if (hit) found.push(i);
      e.classList.toggle("hit", hit);
    });
    box.setAttribute("aria-valuenow", pos);
    box.setAttribute("aria-valuetext", `bytes ${pos} to ${pos + 15}` + (trap ? ", past the end" : ""));
  };
  const say = async () => {
    const trap = pos + 16 > n && auto == null;
    const o = trap
      ? ((await live("search", [T, byte, "" + pos])) ?? REC.trap[pos])
      : ((await live("search", [T, byte])) ?? REC.count[byte]);
    $("#simdsay").innerHTML = trap
      ? stamp("stopped") + esc(o.replace(/^.*?panic: /, "panic: "))
      : stamp("count = " + o) + "four loads of 16 bytes, then the last four one by one.";
  };
  st.fit = () => {
    if (!bs) return;
    c = Math.max(9.5, (box.clientWidth - 14) / (n + 3));
    box.style.setProperty("--c", c + "px");
    end.style.transform = "translateX(-50%)";
    place();
  };
  st.fit();
  box.setAttribute("aria-valuemax", n);
  const move = (p) => {
    auto = null;
    const q = clamp(p, 0, n);
    if (q != pos) {
      pos = q;
      place();
      say();
      touch();
    }
  };
  box.onpointerdown = (e) => {
    drag = { x: e.clientX, p: pos, m: false };
    box.setPointerCapture(e.pointerId);
  };
  box.onpointermove = (e) => {
    if (!drag) return;
    if (Math.abs(e.clientX - drag.x) > 4) drag.m = true;
    if (drag.m) move(drag.p + Math.round((e.clientX - drag.x) / c));
  };
  box.onpointerup = (e) => {
    if (drag && !drag.m) {
      const i = Math.floor((e.clientX - box.getBoundingClientRect().left - x0) / c);
      if (i >= 0 && i < n) {
        byte = T[i];
        $("#key").textContent = byte == " " ? "·" : byte;
        place();
        say();
        touch();
      }
    }
    drag = null;
  };
  box.onpointercancel = () => (drag = null);
  box.onkeydown = (e) => {
    const d = { ArrowRight: 1, ArrowLeft: -1, PageDown: 16, PageUp: -16, Home: -999, End: 999 }[e.key];
    if (d) {
      e.preventDefault();
      move(pos + d);
    } else if (e.key.length == 1 && T.includes(e.key) && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      byte = e.key;
      $("#key").textContent = byte == " " ? "·" : byte;
      place();
      say();
      touch();
    }
  };
  again.simd = () => {
    auto = now();
    pos = 0;
    say();
    touch();
  };
  st.first = again.simd;
  say();
  on.asm = (i) =>
    ($("#asmtry").innerHTML = i
      ? "the loop of <code>count</code> on x86-64. the bounds check is in there, once for every 16 bytes."
      : "<code>load</code> gives 16 bytes or stops the program. there is no third way.");
}

for (const l of $$("[data-tabs]")) if (l.dataset.tabs != "by") l.pick(0);

// Who really lifts the bytes. It starts when it is seen, and again every 13 seconds
{
  const pun = $("#pun");
  let from = 0;
  const s = film(
    $("#lift canvas"),
    "lift",
    () => {
      const t = calm.matches ? 9 : (now() - from) % 13,
        back = 1 - step(12.2, 12.9, t),
        shown = step(3, 4.6, t) * back;
      if (t > 7) pun.classList.remove("wait");
      return [mix(1.5, 1, shown), shown, 1 - step(6.2, 6.8, t) * back, (step(4.8, 5.1, t) - 2 * step(6.9, 7.2, t)) * back + step(12.2, 12.9, t), t > 7.2 && t < 12.2 ? 1 : 0];
    },
    2400,
  );
  s.first = () => {
    from = now();
    if (!calm.matches) pun.classList.add("wait");
  };
}

// The marked words lie under water. It is drawn once, as pictures below each other that the browser plays, and the same for a ring
ready.then(() => {
  const strip = async (pic, wide, h, count, name) => {
    const cv = document.createElement("canvas"),
      done = await art.draw(-1, { pic, w: (cv.width = wide * 2), h: (cv.height = h * 2 * count), wide, t: 0, numbers: [count] });
    if (!done?.pixels) return;
    cv.getContext("2d").putImageData(new ImageData(done.pixels, cv.width, cv.height), 0, 0);
    cv.toBlob((b) => document.documentElement.style.setProperty(name, `url(${URL.createObjectURL(b)})`));
  };
  strip("ripple", 320, 28, 48, "--ripple");
  strip("ring", 88, 88, 20, "--ring");
});
// Under the pointer or the focus, this water moves by itself: `swell` in ripple.water, drawn over the word's own strip while it lasts
{
  const cv = document.createElement("canvas"),
    MORE = 9,
    Z = Math.min(devicePixelRatio, 2);
  cv.className = "swell";
  cv.ariaHidden = "true";
  let on, w, h, began, last, open,
    held = false,
    force = 0,
    from = 0,
    x = 0,
    y = 0,
    to = [0, 0];
  const frame = async () => {
    const t = now(),
      dt = Math.min(0.05, t - last),
      soft = 1 - Math.exp(-12 * dt);
    last = t;
    force = mix(force, +held, 1 - Math.exp(-(held ? 5 : 4) * dt));
    x = mix(x, to[0], soft);
    y = mix(y, to[1], soft);
    if (!held && force < 0.02) {
      on.classList.remove("awake");
      cv.remove();
      on = null;
      return;
    }
    requestAnimationFrame(frame);
    if (open) return;
    open = true;
    const wide = w + 2 * MORE,
      size = [Math.round(wide * Z), Math.round((h + 2 * MORE) * Z)],
      whose = on,
      done = await art.draw(-1, { pic: "swell", w: size[0], h: size[1], wide, t: 0, numbers: [MORE, ((t / 3.6) % 1) * 2 * Math.PI, x, y, force, from, t - began] });
    open = false;
    if (!done?.pixels || on != whose) return;
    if (cv.width != size[0] || cv.height != size[1]) [cv.width, cv.height] = size;
    cv.getContext("2d").putImageData(new ImageData(done.pixels, ...size), 0, 0);
    if (!cv.parentNode) on.append(cv);
    on.classList.add("awake");
  };
  const enter = (m, px, py) => {
    const r = m.getBoundingClientRect(),
      idle = !on;
    if (on != m) {
      on?.classList.remove("awake");
      cv.remove();
      force = 0;
    }
    to = [px - r.left, py - r.top];
    held = true;
    // It was only away for a moment, and is still moving
    if (on == m) return;
    [w, h] = [r.width, r.height];
    [x, y] = to;
    from = x;
    began = now();
    on = m;
    if (idle) {
      last = began;
      requestAnimationFrame(frame);
    }
  };
  const at = (e) => (calm.matches ? null : e.target.closest?.(".stamp,mark,#key"));
  document.addEventListener("pointerover", (e) => {
    const m = at(e);
    if (m && !m.contains(e.relatedTarget)) enter(m, e.clientX, e.clientY);
  });
  document.addEventListener("pointermove", (e) => {
    if (!held || !on.contains(e.target)) return;
    const r = on.getBoundingClientRect();
    to = [e.clientX - r.left, e.clientY - r.top];
  }, { passive: true });
  document.addEventListener("pointerout", (e) => {
    if (on?.contains(e.target) && !on.contains(e.relatedTarget)) held = false;
  });
  document.addEventListener("focusin", (e) => {
    const m = at(e);
    if (!m?.matches(":focus-visible")) return;
    const r = m.getBoundingClientRect();
    enter(m, r.left + r.width / 2, r.top + r.height / 2);
  });
  document.addEventListener("focusout", (e) => {
    if (on?.contains(e.target)) held = false;
  });
}
document.addEventListener("pointerover", (e) => {
  const m = e.target.closest?.(".stamp,mark,#key");
  if (!m || calm.matches || m.contains(e.relatedTarget)) return;
  const r = m.getBoundingClientRect();
  m.style.setProperty("--x", e.clientX - r.left + "px");
  m.style.setProperty("--y", e.clientY - r.top + "px");
  m.classList.remove("hit");
  m.offsetWidth;
  m.classList.add("hit");
});
