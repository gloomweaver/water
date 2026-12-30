// ---- the network: a client for programs that listen, and a table of addresses for programs that ask

const CLIENT = "client", method = $("#method"), path = $("#path"), body = $("#body"), raw = $("#raw"), status = $("#status"), answer = $("#answer");
const limits = {};
let replies, asked = new Map(), listens = false, refused = new Set(), picked = CLIENT, filled, ports = [], number = 0, frame, here = "/";
const table = () => new Map(replies.map((r) => [r.at, r.text]));

function view(what) {
  for (const id of ["#folder", "#network", "#canvas"]) {
    $(id).hidden = id !== what;
    $(`#to-${id.slice(1)}`).setAttribute("aria-pressed", id === what);
  }
  $("#around").dataset.view = what.slice(1);
  $("#around h2 span").innerHTML = limits[what] ?? "";
}
$("#to-folder").addEventListener("click", () => view("#folder"));
$("#to-network").addEventListener("click", () => view("#network"));
$("#to-canvas").addEventListener("click", () => view("#canvas"));

function names() {
  if (picked === CLIENT && !listens) picked = replies[0] ?? null;
  const one = (id, text, mark, name) => {
    const e = document.createElement("button");
    e.type = "button";
    if (name) e.className = name;
    e.setAttribute("aria-pressed", !!id && id === picked);
    e.append(text);
    if (mark) e.append(Object.assign(document.createElement("i"), { textContent: mark }));
    e.addEventListener("click", () => pick(id));
    return e;
  };
  const add = one(null, "+ address", "", "in");
  const client = one(CLIENT, "your requests", ports.length ? `to :${ports[0]}` : "");
  const out = replies.filter((r) => refused.has(r.at)), label = document.createElement("p");
  label.textContent = has("Net") && out.length ? "refused by the limit:" : "";
  $("#hosts").replaceChildren(...(listens ? [client] : []), ...replies.filter((r) => !out.includes(r)).map((r) => one(r, r.at, asked.get(r.at))), add, label, ...out.map((r) => one(r, r.at, "", "refused")));
  $("#client").hidden = picked !== CLIENT;
  $("#reply").hidden = !picked || picked === CLIENT;
  if (filled === picked) return;
  filled = picked;
  $("#address").value = picked?.at ?? "";
  $("#gives").value = picked?.text ?? "";
  $("#client").classList.toggle("off", !ports.length);
}
function pick(r) {
  if (!r) {
    r = { at: "example.com/new", text: "200 text/plain\n\nhello\n" };
    for (let n = 2; replies.some((x) => x.at === r.at); n++) r.at = `example.com/new${n}`;
    replies.push(r);
    told();
    allowed();
  }
  picked = r;
  names();
}
// Asks the compiler which addresses the limit in the text allows
const allowed = () => broken || ask("net", ["check", ...table().keys()], (r) => r.stopped || reach(JSON.parse(r.out)));
const told = () => stage === "running" && runner.postMessage({ table: table() });
$("#address").addEventListener("input", (e) => {
  picked.at = e.target.value.trim().replace(/^https?:\/\//, "");
  told();
  names();
  allowed();
});
$("#gives").addEventListener("input", (e) => {
  picked.text = e.target.value;
  told();
});
$("#drop").addEventListener("click", () => {
  replies = replies.filter((r) => r !== picked);
  told();
  pick(listens ? CLIENT : replies[0] ?? CLIENT);
});

// What the program does with its network
function happened(what) {
  if (what.listens) {
    const first = what.listens.length && !ports.length;
    ports = what.listens;
    if (first) {
      picked = CLIENT;
      status.textContent = `it listens on port ${ports[0]}`;
    }
    names();
    if (first) visit("GET", path.value, ""); // so that there is something to see
  } else if (what.asked) {
    asked.set(what.asked, what.status ? String(what.status) : "");
    names();
  } else if (what.answer === number) answered(what);
}
function closed() {
  ports = [];
  if (replies) names();
  status.textContent = "";
}
function forget() {
  replies = Object.entries(TABLE).map(([at, text]) => ({ at, text }));
  asked = new Map();
  picked = CLIENT;
  method.value = "GET";
  path.value = "/";
  body.value = "";
  body.hidden = true;
  blank();
  names();
}
function blank() {
  frame?.remove();
  frame = null;
  raw.textContent = "";
  raw.hidden = false;
}

// ---- the client

let last_sent = null;
function visit(how, url, text, type, follow) {
  if (!ports.length) return void (status.textContent = "nothing listens. run a program that calls `net.listen`");
  const content = enc.encode(text), target = encodeURI(decodeURI(url.startsWith("/") ? url : "/" + url));
  const head = `${how} ${target} HTTP/1.1\r\nHost: 127.0.0.1:${ports[0]}\r\nAccept: text/html, */*\r\n${text || how !== "GET" ? `Content-Type: ${type ?? (/^\s*[[{]/.test(text) ? "application/json" : "application/x-www-form-urlencoded")}\r\nContent-Length: ${content.length}\r\n` : ""}Connection: close\r\n\r\n`;
  const start = enc.encode(head), bytes = new Uint8Array(start.length + content.length);
  bytes.set(start);
  bytes.set(content, start.length);
  last_sent = { how, target, follow: follow ?? 0 };
  method.value = [...method.options].some((o) => o.value === how) ? how : "GET";
  path.value = target;
  body.hidden = how === "GET";
  status.textContent = "waits for the answer";
  runner.postMessage({ id: ++number, port: ports[0], bytes });
}
function answered({ bytes, ms }) {
  const text = dec.decode(bytes), end = text.indexOf("\r\n\r\n"), m = /^HTTP\/1\.[01] (\d{3}) ?([^\r]*)/.exec(text);
  blank();
  if (!m || end < 0) {
    status.textContent = bytes.length ? "this is not HTTP" : "the program closed the connection without an answer";
    raw.textContent = text;
    return;
  }
  const lines = text.slice(0, end).split("\r\n").slice(1), content = text.slice(end + 4), head = (name) => lines.find((l) => l.toLowerCase().startsWith(name + ":"))?.slice(name.length + 1).trim();
  const to = head("location");
  if (last_sent.follow && /^30[1237]$/.test(m[1]) && to?.startsWith("/") && !to.startsWith("//")) return visit("GET", to, "", "", last_sent.follow - 1);
  here = last_sent.target;
  status.innerHTML = `<b>${esc(m[1])} ${esc(m[2])}</b> after ${ms < 10 ? ms.toFixed(1) : Math.round(ms)} ms`;
  if (/^text\/html/i.test(head("content-type") ?? "") && content) page(content);
  else raw.textContent = lines.join("\n") + "\n\n" + content;
}
// A page from the program, in a frame where no script runs. The policy of this page holds there, too, but a browser may still open a connection
// for a frame, a hint or a click with the middle button. So no element keeps an address: links and forms remember theirs under other names,
// and what they do is to ask the program.
const DROPPED = "script, iframe, frame, frameset, object, embed, portal, link, meta, base, animate, animateMotion, animateTransform, set";
const ADDRESS = /^(href|action|formaction)$/, LOADS = /^(src|srcset|srcdoc|poster|ping|background|target|data|manifest|cite|longdesc|profile|codebase|archive|on.*)$/;
function harmless(content) {
  const doc = new DOMParser().parseFromString(content, "text/html");
  for (const e of doc.querySelectorAll(DROPPED)) e.remove();
  for (const e of doc.querySelectorAll("*")) {
    for (const a of [...e.attributes]) {
      const name = a.localName.toLowerCase();
      if (ADDRESS.test(name)) {
        e.removeAttributeNode(a);
        e.setAttribute(`data-to-${name}`, a.value);
      } else if (LOADS.test(name) && !(name === "src" && /^data:image\//i.test(a.value))) e.removeAttributeNode(a);
    }
  }
  const style = doc.createElement("style");
  style.textContent = "[data-to-href]{color:#0b57d0;text-decoration:underline;cursor:pointer}";
  doc.head.prepend(style);
  return doc.documentElement;
}
function page(content) {
  raw.hidden = true;
  const mine = (frame = document.createElement("iframe"));
  mine.title = "The page that the program sent";
  mine.setAttribute("sandbox", "allow-same-origin allow-forms");
  mine.addEventListener("load", () => {
    const doc = mine.contentDocument;
    if (!doc) return;
    doc.replaceChild(doc.adoptNode(harmless(content)), doc.documentElement);
    let hears = false;
    doc.addEventListener("water", () => (hears = true));
    doc.dispatchEvent(new Event("water"));
    if (!hears && doc.querySelector("form, [data-to-href]")) status.append(". links and forms in the page need another browser, so use the line above");
    doc.addEventListener("click", (e) => {
      const a = e.target.closest?.("[data-to-href]");
      if (a) go_to("GET", a.dataset.toHref, "");
    });
    doc.addEventListener("submit", (e) => {
      e.preventDefault();
      const form = e.target, how = (e.submitter?.getAttribute("formmethod") ?? form.getAttribute("method") ?? "get").toUpperCase(), to = e.submitter?.dataset.toFormaction || form.dataset.toAction || here;
      const fields = new URLSearchParams([...new FormData(form, e.submitter)].filter(([, v]) => typeof v === "string")).toString();
      if (how === "POST") go_to("POST", to, fields);
      else go_to("GET", to.split("?")[0] + "?" + fields, "");
    });
  }, { once: true });
  mine.srcdoc = "<!DOCTYPE html>";
  answer.append(mine);
}
function go_to(how, to, fields) {
  const base = "http://program.invalid", url = URL.canParse(to, base + here) ? new URL(to, base + here) : null;
  if (url?.origin !== base) return void (status.textContent = "this link leads out of the page, so it is not followed");
  if (fields) body.value = fields;
  visit(how, url.pathname + url.search, fields, "application/x-www-form-urlencoded", 5);
}
$("#client").addEventListener("submit", (e) => {
  e.preventDefault();
  visit(method.value, path.value, method.value === "GET" ? "" : body.value);
});
method.addEventListener("change", () => (body.hidden = method.value === "GET"));
