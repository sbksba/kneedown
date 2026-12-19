(() => {
  "use strict";
  const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const NS = "http://www.w3.org/2000/svg";
  const svgEl = (tag, attrs = {}, parent) => {
    const e = document.createElementNS(NS, tag);
    for (const k in attrs) e.setAttribute(k, attrs[k]);
    if (parent) parent.appendChild(e);
    return e;
  };
  const fmt = (s) => {
    const m = Math.floor(s / 60), r = s - m * 60;
    return (m ? m + "'" + (r < 10 ? "0" : "") : "") + r.toFixed(3);
  };

  /* ---------- app name, kept in one place: <meta name="app-name"> ---------- */
  const APP_NAME = (($('meta[name="app-name"]') || {}).content || "").trim();
  const applyName = () => {
    if (!APP_NAME) return;
    $$("[data-app-name]").forEach((el) => (el.textContent = APP_NAME));
    document.title = document.title.replace(/^[^:]+?(?=\s?:)/, APP_NAME);
  };

  /* ---------- languages: i18n/languages.js lists them, i18n/<code>.js holds each dictionary ---------- */
  const LANGS = window.I18N_LANGS || [["en", "EN", "English"]];
  const CODES = LANGS.map((l) => l[0]);
  const I18N = (window.I18N = window.I18N || {});
  let LANG = "en";
  const t = (k) => (I18N[LANG] && I18N[LANG][k]) ?? (I18N.en && I18N.en[k]) ?? k;
  const langHooks = [];
  const loadLang = (code) => I18N[code] ? Promise.resolve() : new Promise((ok) => {
    const sc = document.createElement("script");
    sc.src = "i18n/" + code + ".js"; sc.onload = ok; sc.onerror = ok;
    document.head.appendChild(sc);
  });
  function pickLang() {
    const q = new URLSearchParams(location.search).get("lang");
    if (q && CODES.includes(q)) return q;
    try { const v = localStorage.getItem("kneedown.lang"); if (v && CODES.includes(v)) return v; } catch (e) {}
    for (const l of navigator.languages || [navigator.language || "en"]) {
      const c = String(l).toLowerCase().split("-")[0];
      if (CODES.includes(c)) return c;
    }
    return "en";
  }
  async function setLang(code, save) {
    await Promise.all([loadLang("en"), loadLang(code)]);
    LANG = I18N[code] ? code : "en";
    document.documentElement.lang = LANG;
    $$("[data-i18n]").forEach((el) => {
      const v = t(el.dataset.i18n);
      if (/[<&]/.test(v)) el.innerHTML = v; else el.textContent = v;
    });
    $$("[data-i18n-attr]").forEach((el) => el.dataset.i18nAttr.split(";").forEach((pair) => {
      const [attr, key] = pair.split(":"); if (attr && key) el.setAttribute(attr, t(key));
    }));
    document.title = document.body.classList.contains("page-eng") ? t("meta.eng") + " · " + APP_NAME : t("meta.title");
    const md = $('meta[name="description"]'); if (md) md.content = t("meta.description");
    applyName();
    $$("#langSel button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.lang === LANG)));
    if (save) { try { localStorage.setItem("kneedown.lang", LANG); } catch (e) {} }
    langHooks.forEach((f) => f());
  }
  (() => {
    const sel = $("#langSel"); if (!sel) return;
    sel.innerHTML = LANGS.map(([c, short, name]) => '<button type="button" data-lang="' + c + '" title="' + name + '" lang="' + c + '">' + short + "</button>").join("");
    sel.addEventListener("click", (e) => { const b = e.target.closest("button[data-lang]"); if (b) setLang(b.dataset.lang, true); });
  })();

  /* ---------- repository link ---------- */
  (() => {
    let url = ($('meta[name="repo-url"]') || {}).content || "";
    const h = location.hostname;
    if (!url && h.endsWith(".github.io")) {
      const user = h.replace(".github.io", "");
      const repo = location.pathname.split("/").filter(Boolean)[0];
      url = "https://github.com/" + user + (repo ? "/" + repo : "");
    }
    $$(".js-repo").forEach((a) => {
      if (url) a.href = url; else { a.removeAttribute("target"); a.href = "#run"; }
    });
  })();

  /* ---------- scroll progress ---------- */
  const bar = $(".progress span");
  const onScroll = () => {
    const max = document.documentElement.scrollHeight - innerHeight;
    bar.style.transform = "scaleX(" + (max > 0 ? scrollY / max : 0) + ")";
  };
  addEventListener("scroll", onScroll, { passive: true });
  onScroll();

  /* ---------- reveal on scroll ---------- */
  const counted = new WeakSet();
  const countUp = (el) => {
    if (counted.has(el)) return;
    counted.add(el);
    const to = +el.dataset.count, suf = el.dataset.suffix || "", pad = +el.dataset.pad || 0;
    const show = (v) => (el.textContent = String(v).padStart(pad, "0") + suf);
    if (reduce) { show(to); return; }
    const t0 = performance.now(), dur = 1400;
    const step = (t) => {
      const k = Math.min(1, (t - t0) / dur), e = 1 - Math.pow(1 - k, 3);
      show(Math.round(to * e));
      if (k < 1) requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  };
  const io = new IntersectionObserver((entries) => {
    for (const en of entries) {
      if (!en.isIntersecting) continue;
      en.target.classList.add("in");
      $$("[data-count]", en.target).forEach(countUp);
      io.unobserve(en.target);
    }
  }, { threshold: 0.18, rootMargin: "0px 0px -6% 0px" });
  // stagger siblings
  $$(".feat-grid, .modes, .steps, .term-grid").forEach((g) =>
    [...g.children].forEach((c, i) => c.style.setProperty("--d", i * 0.08 + "s")));
  $$(".reveal").forEach((el) => io.observe(el));

  /* ---------- spotlight on feature cards ---------- */
  $$(".feat").forEach((card) => card.addEventListener("pointermove", (e) => {
    const r = card.getBoundingClientRect();
    card.style.setProperty("--mx", e.clientX - r.left + "px");
    card.style.setProperty("--my", e.clientY - r.top + "px");
  }));

  /* ---------- visibility helper ---------- */
  const whenVisible = (el, cb) => {
    const o = new IntersectionObserver(([en]) => cb(en.isIntersecting), { threshold: 0.05 });
    o.observe(el);
  };

  /* =========================================================
     HERO: simulated session on a real layout (synthetic data)
     ========================================================= */
  // Real rider names, used for illustration only: every lap time here is simulated, not real timing.
  // All riders get the same base pace, so the order changes from one run to the next.
  const RIDERS = [
    { n: 93, name: "M. Márquez", c: "#ff2a3c" },
    { n: 63, name: "F. Bagnaia", c: "#3da5ff" },
    { n: 73, name: "A. Márquez", c: "#ffc21a" },
    { n: 72, name: "M. Bezzecchi", c: "#ff4fd8" },
    { n: 37, name: "P. Acosta", c: "#ff7a1a" },
    { n: 20, name: "F. Quartararo", c: "#9b6bff" },
  ].map((r) => ({ ...r, base: 113.9 }));
  const rname = (r) => r.name;
  const IDLE = "#3a2347"; // sector with no time yet
  const SPLITS = [0, 0.255, 0.51, 0.765, 1];
  const SHARE = [0.24, 0.27, 0.26, 0.23]; // share of lap time per sector
  const SPEED = 14; // session seconds per real second

  const map = $("#heroMap"), tower = $("#tower"), bests = $("#sectorBests");
  const lapNo = $("#lapNo"), trackName = $("#trackName"), trkLen = $("#trkLen"), bigLap = $("#bigLap"), bigWho = $("#bigWho");
  let T = null, trackIdx = 0, simT = 0, riders = [], best = [], lastFrame = 0, running = true, onScreen = true;
  let sectorPaths = [], sectorLabels = [], riderEls = [];

  function buildTrack(idx) {
    const tr = window.TRACKS[idx % window.TRACKS.length];
    const pts = tr.pts;
    const cum = [0];
    for (let i = 1; i < pts.length; i++) cum.push(cum[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
    const total = cum[cum.length - 1];
    const at = (f) => {
      const d = ((f % 1) + 1) % 1 * total;
      let lo = 0, hi = cum.length - 1;
      while (hi - lo > 1) { const m = (lo + hi) >> 1; if (cum[m] <= d) lo = m; else hi = m; }
      const k = (d - cum[lo]) / (cum[hi] - cum[lo] || 1);
      return [pts[lo][0] + (pts[hi][0] - pts[lo][0]) * k, pts[lo][1] + (pts[hi][1] - pts[lo][1]) * k];
    };
    const slice = (a, b) => {
      const out = [at(a)];
      for (let i = 0; i < pts.length; i++) { const f = cum[i] / total; if (f > a && f < b) out.push(pts[i]); }
      out.push(at(b));
      return out;
    };
    const cx = pts.reduce((s, p) => s + p[0], 0) / pts.length, cy = pts.reduce((s, p) => s + p[1], 0) / pts.length;
    return { ...tr, at, slice, total, cx, cy };
  }
  const d = (ps) => "M" + ps.map((p) => p[0].toFixed(1) + " " + p[1].toFixed(1)).join("L");

  /* view: 2D or isometric, with rotation. iso and rot are animated towards their targets. */
  const VIEW = { iso: 1, isoTo: 1, rot: 0, rotTo: 0 };
  try { const v = localStorage.getItem("kneedown.view"); if (v === "2d") VIEW.iso = VIEW.isoTo = 0; } catch (e) {}
  let P = (p) => p; // raw layout point -> screen point
  function makeProj() {
    const a = (VIEW.rot + VIEW.iso * 45) * Math.PI / 180, ca = Math.cos(a), sa = Math.sin(a), k = 1 - VIEW.iso * 0.45;
    const raw = (p) => [(p[0] - 500) * ca - (p[1] - 500) * sa, ((p[0] - 500) * sa + (p[1] - 500) * ca) * k];
    let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
    for (const p of T.pts) { const [x, y] = raw(p); x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
    const sc = Math.min(860 / (x1 - x0), (860 - VIEW.iso * 120) / (y1 - y0), 1.6);
    const ox = 500 - (x0 + x1) / 2 * sc, oy = 500 - VIEW.iso * 50 - (y0 + y1) / 2 * sc;
    P = (p) => { const [x, y] = raw(p); return [x * sc + ox, y * sc + oy]; };
  }
  let geo = null;
  function drawTrack() {
    map.innerHTML = "";
    makeProj();
    geo = {
      ghost: svgEl("path", { class: "track-ghost" }, map),
      edge: svgEl("path", { class: "track-edge" }, map),
      base: svgEl("path", { class: "track-base" }, map),
      splits: [], finish: null,
    };
    sectorPaths = [];
    for (let s = 0; s < 4; s++) {
      const p = svgEl("path", { class: "sector" + (reduce ? "" : " draw") }, map);
      p.style.stroke = IDLE; p.style.color = "transparent";
      sectorPaths.push(p);
    }
    for (let s = 1; s < 4; s++) geo.splits.push(svgEl("circle", { r: 9, class: "split" }, map));
    geo.finish = svgEl("circle", { r: 13, class: "finish" }, map);
    sectorLabels = [];
    for (let s = 0; s < 4; s++) {
      const t = svgEl("text", { class: "slabel", "text-anchor": "middle", "dominant-baseline": "central" }, map);
      t.textContent = "S" + (s + 1);
      sectorLabels.push(t);
    }
    riderEls = RIDERS.map((r) => {
      const g = svgEl("g", { class: "rider" }, map);
      svgEl("circle", { r: 30, class: "halo", fill: r.c }, g);
      svgEl("circle", { r: 18, fill: r.c }, g);
      svgEl("text", {}, g).textContent = r.n;
      g.style.opacity = 0;
      return g;
    });
    layout();
    sectorPaths.forEach((p, s) => {
      p.style.setProperty("--len", p.getTotalLength());
      p.style.animationDelay = s * 0.25 + "s";
      p.addEventListener("animationend", () => p.classList.remove("draw"), { once: true });
    });
    trackName.textContent = T.name;
    trkLen.innerHTML = (T.length / 1000).toFixed(2) + " <small>km</small>";
  }
  function layout() {
    makeProj();
    const all = d(T.pts.map(P));
    geo.ghost.setAttribute("d", all); geo.edge.setAttribute("d", all); geo.base.setAttribute("d", all);
    geo.ghost.setAttribute("transform", "translate(0 " + (VIEW.iso * 44).toFixed(1) + ")");
    geo.ghost.style.opacity = 0.25 + VIEW.iso * 0.75;
    sectorPaths.forEach((p, s) => p.setAttribute("d", d(T.slice(SPLITS[s], SPLITS[s + 1]).map(P))));
    geo.splits.forEach((c, i) => { const [x, y] = P(T.at(SPLITS[i + 1])); c.setAttribute("cx", x); c.setAttribute("cy", y); });
    const [fx, fy] = P(T.at(0)); geo.finish.setAttribute("cx", fx); geo.finish.setAttribute("cy", fy);
    const [cx, cy] = P([T.cx, T.cy]);
    sectorLabels.forEach((t, s) => {
      const mid = (SPLITS[s] + SPLITS[s + 1]) / 2, [x, y] = P(T.at(mid)), [x2, y2] = P(T.at(mid + 0.003));
      let nx = -(y2 - y), ny = x2 - x; const l = Math.hypot(nx, ny) || 1; nx /= l; ny /= l;
      if ((x + nx * 10 - cx) ** 2 + (y + ny * 10 - cy) ** 2 < (x - cx) ** 2 + (y - cy) ** 2) { nx = -nx; ny = -ny; }
      t.setAttribute("x", Math.min(930, Math.max(70, x + nx * 58)));
      t.setAttribute("y", Math.min(975, Math.max(30, y + ny * 58)));
    });
  }
  function setView(iso) {
    VIEW.isoTo = iso ? 1 : 0;
    $$(".pw-view [data-view]").forEach((b) => b.setAttribute("aria-pressed", String((b.dataset.view === "iso") === !!iso)));
    try { localStorage.setItem("kneedown.view", iso ? "iso" : "2d"); } catch (e) {}
  }
  function animateView(dt) {
    let moved = false;
    for (const [k, to, rate] of [["iso", "isoTo", 3], ["rot", "rotTo", 240]]) {
      const diff = VIEW[to] - VIEW[k];
      if (Math.abs(diff) < 1e-3) { if (VIEW[k] !== VIEW[to]) { VIEW[k] = VIEW[to]; moved = true; } continue; }
      const stepv = reduce ? diff : Math.sign(diff) * Math.min(Math.abs(diff), rate * dt);
      VIEW[k] += stepv; moved = true;
    }
    if (moved) layout();
    return moved;
  }

  function resetSim() {
    simT = 0;
    best = [null, null, null, null];
    riders = RIDERS.map((r, i) => {
      const lapBase = r.base * (T.length / 5245) * (0.985 + Math.random() * 0.03);
      return { ...r, lapBase, lap: 1, sector: 0, start: i * 0.45, dur: 0, dist: 0, laps: 0, curLap: [], lastLap: null };
    });
    riders.forEach((r) => (r.dur = sectorTime(r)));
    // start mid-session so the map is already busy: run the first lap and a bit in one go
    const warm = T.length / 5245 * 113.8 * 1.35;
    while (simT < warm) step(0.05);
    renderBests();
    buildTower();
  }
  function sectorTime(r) {
    const wear = 1 + 0.0006 * r.laps;
    const noise = 1 + (Math.random() - 0.5) * 0.018;
    const mistake = Math.random() < 0.03 ? 1.04 : 1;
    return r.lapBase * SHARE[r.sector] * wear * noise * mistake * (r.laps === 0 && r.sector === 0 ? 1.12 : 1);
  }

  function step(dt) {
    simT += dt * SPEED;
    for (const r of riders) {
      while (simT >= r.start + r.dur) {
        const tm = r.dur;
        r.curLap[r.sector] = tm;
        const s = r.sector;
        if (!best[s] || tm < best[s].t) { best[s] = { t: tm, r }; renderBests(s); }
        r.start += r.dur;
        r.sector = (r.sector + 1) % 4;
        if (r.sector === 0) { r.laps++; r.lastLap = r.curLap.reduce((a, b) => a + b, 0); r.curLap = []; flash(r); }
        r.dur = sectorTime(r);
      }
      const k = Math.max(0, (simT - r.start) / r.dur);
      const f = SPLITS[r.sector] + (SPLITS[r.sector + 1] - SPLITS[r.sector]) * k;
      r.dist = r.laps + f;
    }
  }

  function renderRiders() {
    riders.forEach((r, i) => {
      const g = riderEls[i];
      if (simT < r.start && r.laps === 0 && r.sector === 0) { g.style.opacity = 0; return; }
      const [x, y] = P(T.at(r.dist % 1));
      g.setAttribute("transform", "translate(" + x.toFixed(1) + " " + y.toFixed(1) + ")");
      g.style.opacity = 1;
    });
  }

  function renderBests(changed) {
    bests.innerHTML = "";
    for (let s = 0; s < 4; s++) {
      const b = best[s], div = document.createElement("div");
      div.innerHTML = "<b>S" + (s + 1) + "</b>" + (b ? "#" + b.r.n + " " + b.t.toFixed(3) : "––.–––");
      if (b) div.style.setProperty("--c", b.r.c);
      bests.appendChild(div);
      if (sectorPaths[s]) {
        sectorPaths[s].style.stroke = b ? b.r.c : IDLE;
        sectorPaths[s].style.color = b ? b.r.c : "transparent";
        sectorLabels[s].textContent = "S" + (s + 1) + (b ? " #" + b.r.n : "");
        sectorLabels[s].style.fill = b ? b.r.c : "";
      }
    }
  }

  let rowEls = new Map();
  function buildTower() {
    tower.innerHTML = ""; rowEls.clear();
    tower.style.height = RIDERS.length * 36 + "px";
    riders.forEach((r) => {
      const li = document.createElement("li");
      li.innerHTML = '<span class="pos"></span><span class="sw" style="background:' + r.c + '"></span><span class="nm">#' + r.n + " " + r.name.replace(/^\S+\s/, "") + '</span><span class="gap"></span>';
      tower.appendChild(li);
      rowEls.set(r.n, li);
    });
  }
  function flash(r) {
    const li = rowEls.get(r.n); if (!li) return;
    li.classList.add("flash"); setTimeout(() => li.classList.remove("flash"), 500);
  }
  let towerTick = 0;
  function renderTower() {
    const order = [...riders].sort((a, b) => b.dist - a.dist);
    const lead = order[0];
    order.forEach((r, i) => {
      const li = rowEls.get(r.n);
      li.style.transform = "translateY(" + i * 36 + "px)";
      li.querySelector(".pos").textContent = i + 1;
      const gap = i === 0 ? (r.lastLap ? fmt(r.lastLap) : t("js.lap") + " " + (r.laps + 1)) : "+" + ((lead.dist - r.dist) * lead.lapBase).toFixed(3);
      li.querySelector(".gap").textContent = gap;
    });
    lapNo.textContent = Math.min(lead.laps + 1, 99);
    if (lead.lastLap) {
      const t = fmt(lead.lastLap).replace("'", ":"), i = t.lastIndexOf(".");
      bigLap.innerHTML = t.slice(0, i + 1) + "<em>" + t.slice(i + 1) + "</em>";
      bigWho.innerHTML = '<i style="background:' + lead.c + '"></i>#' + lead.n + " " + rname(lead);
    }
    if (lead.laps >= 5) nextTrack();
  }

  function nextTrack() {
    trackIdx = (trackIdx + 1) % window.TRACKS.length;
    T = buildTrack(trackIdx);
    drawTrack(); resetSim();
  }

  function loop(t) {
    const dt = lastFrame ? Math.min(0.05, (t - lastFrame) / 1000) : 0;
    lastFrame = t;
    const viewMoved = animateView(dt);
    if (viewMoved && !(running && onScreen)) renderRiders();
    if (running && onScreen) {
      step(dt);
      renderRiders();
      if (++towerTick % 6 === 0) renderTower();
    }
    requestAnimationFrame(loop);
  }

  if (window.TRACKS && map) {
    T = buildTrack(0);
    drawTrack(); resetSim();
    $("#trackBtn").addEventListener("click", nextTrack);
    langHooks.push(() => { buildTower(); renderTower(); });
    $$(".pw-view [data-view]").forEach((b) => b.addEventListener("click", () => setView(b.dataset.view === "iso")));
    $("#rotBtn").addEventListener("click", () => { VIEW.rotTo += 90; });
    setView(VIEW.isoTo === 1);
    whenVisible(map, (v) => (onScreen = v));
    document.addEventListener("visibilitychange", () => { running = !document.hidden; lastFrame = 0; });
    // let the track draw itself before the riders start
    setTimeout(() => requestAnimationFrame(loop), reduce ? 0 : 1300);
  }

  /* ---------- drop-off chart ---------- */
  (() => {
    const svg = $("#dropoff"); if (!svg) return;
    const W = 320, H = 150, P = 18, N = 20;
    const y0 = 113.6, slope = 0.045;
    const data = [];
    for (let i = 0; i < N; i++) data.push(y0 + slope * i + Math.sin(i * 2.3) * 0.12 + Math.cos(i * 1.1) * 0.07);
    data[0] = y0 + 1.6; // standing start
    data[11] += 1.1;    // incident lap
    const ymin = 113.3, ymax = 115.0;
    const X = (i) => P + (i / (N - 1)) * (W - 2 * P), Y = (v) => H - P - ((Math.min(v, ymax) - ymin) / (ymax - ymin)) * (H - 2 * P);
    for (let g = 0; g < 4; g++) svgEl("line", { x1: P, x2: W - P, y1: P + g * (H - 2 * P) / 3, y2: P + g * (H - 2 * P) / 3, class: "gl" }, svg);
    svgEl("line", { x1: X(1), x2: X(N - 1), y1: Y(y0 + slope), y2: Y(y0 + slope * (N - 1)), class: "fit" }, svg);
    const g = svgEl("g", { class: "pts" }, svg);
    data.forEach((v, i) => {
      const out = i === 0 || i === 11;
      const c = svgEl("circle", { cx: X(i), cy: Y(v), r: 4, class: out ? "out" : "" }, g);
      c.style.setProperty("--i", i);
    });
    const lab = svgEl("text", { x: W - P, y: H - 4, "text-anchor": "end", class: "lab" }, svg);
    const setLab = () => (lab.textContent = "+" + slope.toFixed(3) + " " + t("js.perlap"));
    setLab(); langHooks.push(setLab);
  })();

  /* ---------- site theme: Aurora and 7 variants. Shared with the app in localStorage "kneedown.theme".
     Unknown or old values show as Aurora. Write the key only on a pick. ---------- */
  (() => {
    const THEMES = ["aurora", "boreale", "crepuscule", "abysses", "aube", "graphite", "volcan", "paddock"];
    const root = document.documentElement, meta = $('meta[name="theme-color"]');
    const apply = (id) => {
      if (id === "aurora") delete root.dataset.theme; else root.dataset.theme = id;
      $$("[data-theme-pick]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.themePick === id)));
      $$(".th-shot img").forEach((img) => {
        img.dataset.screen = "theme-" + id;
        img.onerror = () => { img.onerror = null; img.src = "assets/screens/theme-" + id + "-en.png"; };
        img.src = "assets/screens/theme-" + id + "-" + LANG + ".png";
      });
      if (meta) meta.content = getComputedStyle(root).getPropertyValue("--bg").trim();
    };
    let cur = "aurora";
    try { const v = localStorage.getItem("kneedown.theme"); if (THEMES.includes(v)) cur = v; } catch (e) {}
    apply(cur);
    $$("[data-theme-pick]").forEach((b) => b.addEventListener("click", () => {
      apply(b.dataset.themePick);
      try { localStorage.setItem("kneedown.theme", b.dataset.themePick); } catch (e) {}
    }));
  })();

  /* ---------- roadmap: hover, focus or click a version to show its list ---------- */
  $$(".road-pick").forEach((b) => {
    const show = () => $$(".road-pick").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
    ["click", "mouseenter", "focus"].forEach((ev) => b.addEventListener(ev, show));
  });

  /* ---------- screenshot tabs, 2D/ISO and language variants + tilt ---------- */
  // Screens come from docs/screens/<view>[-iso]-<lang>.png. List here the views that have an -iso variant.
  const ISO_SCREENS = new Set(["replay", "live", "analysis"]);
  let shotIso = VIEW.isoTo === 1, curShot = "replay";
  const updateShots = () => {
    $$("img[data-screen]").forEach((img) => {
      const v = img.dataset.screen, iso = shotIso && ISO_SCREENS.has(v) && !("noIso" in img.dataset);
      const src = "assets/screens/" + v + (iso ? "-iso" : "") + "-" + LANG + ".png";
      if (!img.src.endsWith(src)) { img.onerror = () => { img.onerror = null; img.src = src.replace("-" + LANG + ".png", "-en.png"); }; img.src = src; }
    });
    $$("[data-sview]").forEach((b) => {
      b.setAttribute("aria-pressed", String((b.dataset.sview === "iso") === shotIso));
      b.disabled = !ISO_SCREENS.has(curShot);
    });
  };
  langHooks.push(updateShots);
  $$("[data-sview]").forEach((b) => b.addEventListener("click", () => { shotIso = b.dataset.sview === "iso"; updateShots(); }));
  (() => {
    const tabs = $$(".tabs button"), shots = $$(".shot");
    let auto = true, i = 0;
    const show = (key) => {
      curShot = key;
      tabs.forEach((t) => t.setAttribute("aria-selected", t.dataset.shot === key));
      shots.forEach((s) => s.classList.toggle("is-on", s.dataset.shot === key));
      updateShots();
    };
    tabs.forEach((t) => t.addEventListener("click", () => { auto = false; show(t.dataset.shot); }));
    // Calm by design: no autoplay and no tilt. The visitor picks the tab.
    if (tabs.length) show(tabs[0].dataset.shot);
  })();

  /* ---------- data flow labels: keep every line inside its box ---------- */
  // Translations differ in length: shrink a box's lines until the longest fits,
  // with the same margin on the right as on the left.
  (() => {
    const svg = $("#flow"); if (!svg) return;
    const fit = () => svg.querySelectorAll(".node").forEach((g) => {
      const box = g.querySelector("rect"); if (!box) return;
      const w = +box.getAttribute("width");
      // Lines of the same kind in one box shrink together, so they keep one size.
      const groups = [[...g.querySelectorAll("text:not(.sub)")], [...g.querySelectorAll("text.sub")]];
      groups.forEach((lines) => {
        lines.forEach((tx) => (tx.style.fontSize = ""));
        const k = Math.min(1, ...lines.map((tx) => (w - 2 * (+tx.getAttribute("x") || 0)) / (tx.getComputedTextLength() || 1)));
        if (k < 1) lines.forEach((tx) => (tx.style.fontSize = (parseFloat(getComputedStyle(tx).fontSize) * k).toFixed(2) + "px"));
      });
    });
    langHooks.push(fit);
    addEventListener("resize", fit);
    if (document.fonts) document.fonts.ready.then(fit);
    fit();
  })();

  /* ---------- data flow packets ---------- */
  (() => {
    const svg = $("#flow"); if (!svg) return;
    const layer = $("#packets");
    const ins = ["w1", "w2", "w3"].map((id) => $("#" + id)), outs = ["w4", "w5", "w6"].map((id) => $("#" + id));
    const colours = ["#ff2a3c", "#9b6bff", "#ff7a1a"];
    const packets = [];
    let vis = false, last = 0, acc = 0;
    whenVisible(svg, (v) => { vis = v; svg.querySelectorAll(".wires path").forEach((p) => p.classList.toggle("lit", v)); });
    const spawn = (path, colour, speed, then) => {
      const c = svgEl("circle", { r: 5, fill: colour }, layer);
      c.style.color = colour;
      packets.push({ path, len: path.getTotalLength(), t: 0, speed, c, then });
    };
    const frame = (now) => {
      const dt = last ? Math.min(0.05, (now - last) / 1000) : 0; last = now;
      if (vis) {
        acc += dt;
        if (acc > 0.22) {
          acc = 0;
          const k = Math.floor(Math.random() * 3);
          spawn(ins[k], colours[k], 0.9 + Math.random() * 0.5, () => {
            if (Math.random() < 0.6) outs.forEach((o) => spawn(o, "#f5f1fa", 1.4, null));
          });
        }
        for (let i = packets.length - 1; i >= 0; i--) {
          const p = packets[i];
          p.t += dt * p.speed;
          if (p.t >= 1) { p.c.remove(); packets.splice(i, 1); if (p.then) p.then(); continue; }
          const pt = p.path.getPointAtLength(p.t * p.len);
          p.c.setAttribute("cx", pt.x); p.c.setAttribute("cy", pt.y);
        }
      }
      requestAnimationFrame(frame);
    };
    if (!reduce) requestAnimationFrame(frame);
  })();

  /* ---------- terminal + event stream ---------- */
  (() => {
    const term = $("#term"), list = $("#evlist"); if (!term) return;
    const makeScript = () => [
      { cmd: "docker compose up -d --build" },
      { out: '<span class="ok">✔</span> Container motogp  <span class="ok">Started</span>' },
      { out: '<span class="c">' + t("js.term.c1") + "</span>" },
      { cmd: "docker compose exec motogp motogp-ingest inject \\\n    --session demo-rac --speed 10 --gps-every-ms 500" },
      { out: "replaying 132 laps of 6 riders at DEMO (0:42:01 of session) at x10 to http://localhost:8000" },
      { out: '  <span class="y">0:05:00</span> / 0:42:01 sent' },
      { out: '  <span class="y">0:10:00</span> / 0:42:01 sent' },
      { out: '  <span class="y">0:15:00</span> / 0:42:01 sent' },
      { out: '<span class="c">' + t("js.term.c2") + "</span>" },
      { cmd: "my-logger --ndjson | motogp-ingest inject --stdin" },
      { out: "relaying NDJSON from stdin to http://localhost:8000" },
    ];
    let vis = false, started = false;
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const waitVisible = async () => { while (!vis) await sleep(300); };
    async function run() {
      for (;;) {
        term.innerHTML = "";
        for (const line of makeScript()) {
          await waitVisible();
          if (line.cmd) {
            const p = document.createElement("span");
            p.innerHTML = '<span class="p">$</span> ';
            term.appendChild(p);
            const t = document.createTextNode(""); term.appendChild(t);
            const cur = document.createElement("span"); cur.className = "cursor"; term.appendChild(cur);
            for (const ch of line.cmd) { t.data += ch; await sleep(reduce ? 0 : 22 + Math.random() * 30); }
            await sleep(350); cur.remove(); term.appendChild(document.createTextNode("\n"));
          } else {
            const s = document.createElement("span"); s.innerHTML = line.out + "\n"; term.appendChild(s);
            await sleep(500);
          }
          term.scrollTop = term.scrollHeight;
        }
        const cur = document.createElement("span"); cur.className = "cursor";
        term.appendChild(document.createTextNode("")); term.insertAdjacentHTML("beforeend", '<span class="p">$</span> '); term.appendChild(cur);
        await sleep(6000);
      }
    }
    whenVisible(term, (v) => { vis = v; if (v && !started) { started = true; run(); } });

    // event stream
    const riders = [93, 63, 73, 72, 37, 20]; // simulated events, not real data
    let lap = 3, sector = 1, tms = 412000;
    const make = () => {
      const n = riders[Math.floor(Math.random() * riders.length)];
      tms += 180 + Math.floor(Math.random() * 400);
      const r = Math.random();
      if (r < 0.55) return { c: "#9b6bff", type: "position", body: '"t_ms":' + tms + ',"rider_number":' + n + ',"lat":43.99' + (70 + Math.floor(Math.random() * 29)) + ',"lon":11.37' + (10 + Math.floor(Math.random() * 80)) + ',"speed_kmh":' + (180 + Math.floor(Math.random() * 170)) };
      if (r < 0.92) { sector = sector % 4 + 1; if (sector === 1) lap++; return { c: "#ff7a1a", type: "sector", body: '"t_ms":' + tms + ',"rider_number":' + n + ',"lap":' + lap + ',"sector":' + sector + ',"time_ms":' + (26000 + Math.floor(Math.random() * 5000)) }; }
      if (r < 0.97) return { c: "#ffc21a", type: "tyres", body: '"rider_number":' + n + ',"front":"Medium","rear":"Soft"' };
      return { c: "#ff2a3c", type: "pit", body: '"t_ms":' + tms + ',"rider_number":' + n + ',"in_pit":true' };
    };
    let evVis = false;
    whenVisible(list, (v) => (evVis = v));
    const push = () => {
      if (evVis) {
        const e = make(), li = document.createElement("li");
        li.style.setProperty("--c", e.c);
        li.innerHTML = '{"type":"<b>' + e.type + '</b>",' + e.body + "}";
        list.prepend(li); // column-reverse: the first child shows at the bottom
        while (list.children.length > 9) list.lastElementChild.remove();
      }
      setTimeout(push, reduce ? 2000 : 450 + Math.random() * 500);
    };
    push();
  })();

  /* ---------- pricing: monthly / yearly ---------- */
  (() => {
    let yearly = false;
    const render = () => {
      $$("[data-bill]").forEach((b) => b.setAttribute("aria-pressed", String((b.dataset.bill === "y") === yearly)));
      $$(".js-price").forEach((el) => { el.style.opacity = 0; setTimeout(() => { el.textContent = t(yearly ? el.dataset.y : el.dataset.m); el.style.opacity = 1; }, reduce ? 0 : 160); });
      $$(".js-per").forEach((el) => { el.dataset.i18n = yearly ? "price.pro.peryear" : "price.pro.per"; el.textContent = t(el.dataset.i18n); });
    };
    $$("[data-bill]").forEach((b) => b.addEventListener("click", () => { yearly = b.dataset.bill === "y"; render(); }));
    langHooks.push(render);
  })();

  /* ---------- run: Podman / Docker / source tabs ---------- */
  $$("[data-rt]").forEach((b) => b.addEventListener("click", () => {
    $$("[data-rt]").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
    $$("[data-rtp]").forEach((p) => { p.hidden = p.dataset.rtp !== b.dataset.rt; });
  }));

  /* ---------- copy buttons ---------- */
  $$(".copy").forEach((b) => b.addEventListener("click", async () => {
    const text = b.nextElementSibling.innerText;
    try { await navigator.clipboard.writeText(text); b.textContent = t("js.copied"); b.classList.add("done"); }
    catch { b.textContent = t("js.selectcopy"); }
    setTimeout(() => { b.textContent = t("js.copy"); b.classList.remove("done"); }, 1600);
  }));

  $$(".copy").forEach((b) => b.setAttribute("data-i18n", "js.copy"));
  setLang(pickLang(), false);
})();
