// Fenêtre de réglage de Volt. Chargée en module : aucune variable globale, mode strict.
const MARK = document.querySelector(".tb .mark").outerHTML;
const I = {
  master: '<path d="M11 5 6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/>',
  games:
    '<rect x="2" y="7" width="20" height="11" rx="5"/><path d="M7 11v3M5.5 12.5h3"/><circle cx="16" cy="11.5" r=".8"/><circle cx="18" cy="13.5" r=".8"/>',
  music: '<path d="M5 5v14l9-7z"/><path d="M17 5v14M21 5v14"/>',
  discord: '<path d="M4 5h16v11H9l-5 4z"/><path d="M9 10h.01M15 10h.01"/>',
  head: '<path d="M3 15v-3a9 9 0 0 1 18 0v3"/><rect x="2" y="14" width="5" height="7" rx="2"/><rect x="17" y="14" width="5" height="7" rx="2"/>',
  spk: '<rect x="5" y="2" width="14" height="20" rx="2"/><circle cx="12" cy="14" r="4"/><circle cx="12" cy="6.5" r="1"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  back: '<path d="M15 6l-6 6 6 6"/>',
  snd: '<path d="M11 5 6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/>',
  muted: '<path d="M11 5 6 9H3v6h3l5 4z"/><path d="M16 9l6 6M22 9l-6 6"/>',
  dial: '<rect x="8" y="3" width="8" height="18" rx="4"/><path d="M10 8h4M10 12h4M10 16h4"/>',
  eye: '<rect x="3" y="5" width="18" height="12" rx="2"/><path d="M8 21h8M12 17v4"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5v.01"/>',
  kb: '<rect x="2" y="6" width="20" height="12" rx="2"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/>',
  power: '<path d="M12 3v9"/><path d="M6.4 6.4a8 8 0 1 0 11.2 0"/>',
  palette:
    '<circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 0 0 18c1 0 1.5-.8 1.5-1.6 0-1.4 1.1-2.4 2.5-2.4H18a3 3 0 0 0 3-3"/><circle cx="8" cy="10" r="1"/><circle cx="12" cy="7" r="1"/><circle cx="16" cy="10" r="1"/>',
  tracks:
    '<path d="M5 4v16M12 4v16M19 4v16"/><rect x="3" y="12" width="4" height="3" rx="1"/><rect x="10" y="7" width="4" height="3" rx="1"/><rect x="17" y="14" width="4" height="3" rx="1"/>',
};
I.win = '<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8"/>';
const svg = (k) => `<svg class="i" viewBox="0 0 24 24" aria-hidden="true">${I[k] || I.master}</svg>`;
const esc = (s) =>
  String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const $ = (id) => document.getElementById(id);
let S = null,
  openId = null,
  busy = false,
  updating = false,
  q = "",
  act = -1,
  tab = "audio",
  quitAsk = false;

async function api(p, body) {
  const r = await fetch(p, {
    method: body ? "POST" : "GET",
    headers: { "Content-Type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
  });
  return r.json();
}
// Toute action qui échoue le dit, avec quoi faire.
async function act_(p, body) {
  try {
    await api(p, body);
    S = await api("/api/state");
    render();
  } catch {
    toast("Action impossible.", "Volt ne répond pas : relance-le depuis son raccourci.");
  }
}
const plural = (n) => `${n} appli${n > 1 ? "s" : ""}`;
const nm = (a) => (S && S.names && S.names[a]) || a.replace(/\.exe$/i, "");
// Couleur de l'appli : lue dans son icône par Volt, sinon une couleur fixe tirée de son nom.
const PAL = ["#7C5CFF", "#D63A5E", "#1E9E57", "#D9730D", "#2F6FDB", "#B7791F", "#5865F2", "#0F8F87"];
const col = (a) => {
  const c = S && S.colors && S.colors[a];
  if (/^#[0-9a-f]{6}$/i.test(c || "")) return c;
  let h = 0;
  for (const ch of a) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return PAL[h % PAL.length];
};
// Lettre sombre sur les couleurs claires, claire sur les foncées.
const lum = (h) => {
  const n = parseInt(h.slice(1), 16),
    f = (c) => {
      c /= 255;
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    };
  return 0.2126 * f(n >> 16) + 0.7152 * f((n >> 8) & 255) + 0.0722 * f(n & 255);
};
const av = (a) => {
  const c = col(a);
  return `<span class="av" data-app="${esc(a)}" style="background:${c};color:${lum(c) > 0.35 ? "#110F18" : "#FBFAFE"}" aria-hidden="true">${esc(nm(a).trim().charAt(0).toUpperCase() || "?")}</span>`;
};

// ----- erreurs : visibles, annoncées, effacées seules après 5 s
let tt;
function toast(msg, fix) {
  $("toast").innerHTML = `<b>${esc(msg)}</b>${fix ? `<br>${esc(fix)}` : ""}`;
  $("toast").hidden = false;
  clearTimeout(tt);
  tt = setTimeout(() => {
    $("toast").hidden = true;
  }, 5000);
}

// ----- rendu ciblé : une zone n'est remplacée que si son contenu a changé, et le focus est remis
// sur le même élément (sinon la fenêtre, rafraîchie toutes les 1,5 s, perdait le focus clavier).
const last = {};
const keyOf = (el) => {
  if (!el || el === document.body) return null;
  if (el.id) return "#" + CSS.escape(el.id);
  const d = Object.entries(el.dataset);
  return d.length
    ? d.map(([k, v]) => `[data-${k.replace(/[A-Z]/g, (m) => "-" + m.toLowerCase())}="${CSS.escape(v)}"]`).join("")
    : null;
};
function swap(el, html, outer) {
  const a = document.activeElement,
    inside = a && el.contains(a) && a !== el,
    k = inside ? keyOf(a) : null;
  if (outer) el.outerHTML = html;
  else el.innerHTML = html;
  if (k) {
    const n = document.querySelector(k);
    if (n) n.focus({ preventScroll: true });
  }
}
function put(id, html) {
  if (last[id] === html) return;
  last[id] = html;
  swap($(id), html);
}

function applyTheme() {
  const t = S && S.settings.theme;
  if (t == "sombre") document.documentElement.dataset.theme = "dark";
  else if (t == "clair") document.documentElement.dataset.theme = "light";
  else delete document.documentElement.dataset.theme;
}

// ----- écran principal
const devName = (id) => {
  const d = S.available.find((x) => x.id == id);
  return d ? d.name : "Débranché";
};
function outLine(t) {
  if (t.kind == "master") return "<span></span>";
  if (!t.output)
    return `<div class="out1" title="Suit la sortie de Windows">${svg("win")}<span>Sortie Windows</span></div>`;
  const n = devName(t.output),
    hd = S.outputs[0] && S.outputs[0].id == t.output;
  return `<div class="out1" title="${esc(n)}">${svg(hd ? "head" : "spk")}<span>${esc(n)}</span></div>`;
}
// Ce que les deux présentations ont en commun : état affiché, curseur, couper le son, applis.
const pct = (t) => (t.muted ? "coupé" : t.volume == null ? "muet" : Math.round(t.volume * 100) + " %");
const cls = (t) => `${t.index == S.selected ? "sel" : ""} ${t.muted ? "muted" : ""} ${t.volume == null ? "novol" : ""}`;
const lvl = (t) => `style="--v:${t.volume == null ? 0 : t.volume.toFixed(2)}"`;
const range = (t) =>
  `<input type="range" min="0" max="100" value="${t.volume == null ? 0 : Math.round(t.volume * 100)}" ${t.volume == null ? "disabled" : ""} data-i="${t.index}" aria-label="Volume ${esc(t.name)}" aria-valuetext="${pct(t)}">`;
const muteBtn = (t) =>
  `<button class="mute ${t.muted ? "on" : ""}" data-mute="${t.index}" ${t.volume == null && !t.muted ? "disabled" : ""} aria-pressed="${!!t.muted}" aria-label="Couper ${esc(t.name)}">${svg(t.muted ? "muted" : "snd")}${t.muted ? "Coupé" : "Couper"}</button>`;
const appsBtn = (t) =>
  t.kind == "master"
    ? "<span></span>"
    : `<button class="sapps" data-open="${esc(t.id)}" aria-expanded="${openId == t.id}">${plural((t.apps || []).length)}</button>`;

// Table de mixage : une tranche par piste, avec son curseur vertical.
const strip = (t, id) => `<div class="strip ${cls(t)}" id="${id}" ${lvl(t)}>
  <button class="pick" data-sel="${t.index}" aria-label="Choisir ${esc(t.name)}" aria-pressed="${t.index == S.selected}" title="${esc(t.name)}">${svg(t.id)}<span>${esc(t.name)}</span></button>
  <div class="fader"><i class="rail" aria-hidden="true"></i><i class="cap" aria-hidden="true"></i>${range(t)}</div>
  <div class="spct">${pct(t)}</div>
  ${outLine(t)}
  ${muteBtn(t)}
  ${appsBtn(t)}
 </div>`;

// Molette : la piste choisie en grand cadran, les autres à côté (un clic les met dans le cadran).
const dial = (t, id) => `<div class="strip dial ${cls(t)}" id="${id}" ${lvl(t)}>
  <div class="knob"><i class="arc" aria-hidden="true"></i><i class="face" aria-hidden="true"></i><i class="dot" aria-hidden="true"></i>${range(t)}
   <div class="read"><div class="spct">${pct(t)}</div><div class="dname">${esc(t.name)}</div></div></div>
  ${outLine(t)}
  <div class="dacts">${muteBtn(t)}${appsBtn(t)}</div>
 </div>`;
const side = (t, id) =>
  `<button class="side ${cls(t)}" id="${id}" ${lvl(t)} data-sel="${t.index}" aria-label="Choisir ${esc(t.name)}, ${pct(t)}"><span>${esc(t.name)}</span><b>${pct(t)}</b><i aria-hidden="true"></i></button>`;

function renderStrips() {
  const box = $("strips"),
    look = S.settings.look == "molette" ? "molette" : "mixage",
    cur = S.tracks[S.selected] || S.tracks[0];
  const zones =
    look == "molette"
      ? [[cur, dial], ...S.tracks.filter((t) => t != cur).map((t) => [t, side])]
      : S.tracks.map((t) => [t, strip]);
  if (document.documentElement.dataset.look != look || box.children.length != zones.length) {
    document.documentElement.dataset.look = look;
    box.innerHTML = "";
    for (const k in last) if (k.startsWith("strip-")) delete last[k];
  }
  zones.forEach(([t, draw], k) => {
    const id = "strip-" + k,
      h = draw(t, id);
    if (last[id] === h) return;
    // pendant qu'on tire un curseur, sa tranche n'est pas redessinée
    if (busy && document.activeElement && document.activeElement.dataset.i == String(t.index)) return;
    last[id] = h;
    const el = $(id);
    if (el) swap(el, h, true);
    else box.insertAdjacentHTML("beforeend", h);
  });
}
function renderDrawer() {
  const d = $("drawer"),
    t = S.tracks.find((x) => x.id == openId);
  d.hidden = !t;
  if (!t) {
    if (last.drawer) {
      last.drawer = "";
      d.innerHTML = "";
    }
    return;
  }
  if (t.kind == "others") {
    put(
      "drawer",
      `<div class="dh"><h2>${esc(t.name)}</h2><span>tout ce qui n'est dans aucune autre piste</span></div><div class="chips">${t.apps.length ? t.apps.map((a) => `<span class="chip ro" title="${esc(a)}">${av(a)}${esc(nm(a))}</span>`).join("") : '<span class="empty">Aucune appli ne joue de son.</span>'}</div>`,
    );
    return;
  }
  const i = t.index;
  put(
    "drawer",
    `<div class="dh"><h2>${esc(t.name)}</h2><span>${plural(t.apps.length)}</span></div>
  <div class="chips">${t.apps.map((a) => `<span class="chip" title="${esc(a)}">${av(a)}${esc(nm(a))}<button class="x" data-rm="${i}" data-a="${esc(a)}" aria-label="Retirer ${esc(nm(a))}">${svg("x")}</button></span>`).join("") || '<span class="empty">Aucune appli.</span>'}</div>
  <form class="add" data-form="${i}"><label class="addf" id="addf">${svg("plus")}<input name="n" id="q" placeholder="WhatsApp, OBS…" aria-label="Ajouter une appli à ${esc(t.name)}" autocomplete="off" spellcheck="false" role="combobox" aria-expanded="false" aria-controls="ql" aria-autocomplete="list"><ul class="ql" id="ql" role="listbox" aria-label="Applis proposées" hidden></ul></label></form>`,
  );
  if ($("q") && $("q").value !== q) $("q").value = q;
  renderList();
}
function candidates() {
  const c = new Set(S.claimed),
    live = new Set(S.running);
  const all = [...new Set([...S.running, ...(S.open || [])])].filter((a) => !c.has(a));
  const s = q.trim().toLowerCase();
  const l = all.filter((a) => a.includes(s) || nm(a).toLowerCase().includes(s));
  l.sort((a, b) => live.has(b) - live.has(a) || nm(a).localeCompare(nm(b)));
  return l.slice(0, 12);
}
function options() {
  const s = q.trim().toLowerCase();
  if (!s) return [];
  const l = candidates();
  if (l.length) return l;
  return [s.endsWith(".exe") ? s : s + ".exe"];
}
function renderList() {
  const ul = $("ql"),
    inp = $("q");
  if (!ul || !inp) return;
  const l = options(),
    live = new Set(S.running),
    known = new Set([...S.running, ...(S.open || [])]);
  if (act >= l.length) act = l.length - 1;
  ul.innerHTML = l
    .map(
      (a, k) =>
        `<li role="option" id="opt-${k}" data-pick="${esc(a)}" aria-selected="${k == act}">${known.has(a) ? av(a) + `<span>${esc(nm(a))}</span>` : `<span>Ajouter « ${esc(a)} »</span>`}${live.has(a) ? '<span class="tag">joue du son</span>' : ""}</li>`,
    )
    .join("");
  ul.hidden = !l.length;
  inp.setAttribute("aria-expanded", String(!!l.length));
  if (act >= 0 && l.length) inp.setAttribute("aria-activedescendant", "opt-" + act);
  else inp.removeAttribute("aria-activedescendant");
}
function renderOuts() {
  put(
    "outs",
    S.outputs
      .map(
        (o, i) =>
          `<button class="out ${o.current ? "on" : ""}" role="radio" aria-checked="${o.current}" data-out="${i}" ${o.id ? "" : "disabled"}>${svg(i ? "spk" : "head")}<span><b>${esc(o.label)}</b><small>${o.id ? esc(o.name) : "À choisir dans les réglages"}</small></span></button>`,
      )
      .join(""),
  );
}
function renderTop() {
  const ok = S.serial.startsWith("Connecté"),
    st = $("st"),
    txt = ok ? "Clavier connecté" : S.serial;
  if (st.textContent !== txt) {
    st.textContent = txt;
    st.className = "state" + (ok ? "" : " off");
  }
  if (!updating) {
    const u = $("upd");
    u.hidden = !S.update;
    if (S.update)
      put(
        "upd",
        `<span>La version ${esc(S.update)} est disponible.</span><button class="pri" data-act="update">Mettre à jour</button>`,
      );
  }
}

// ----- réglages (onglets)
const T = [
  ["audio", "head", "Audio"],
  ["molette", "dial", "Molette"],
  ["aff", "eye", "Affichage"],
  ["about", "info", "À propos"],
];
const sg = (k, lab, opts, cur) =>
  `<div class="sg" role="group" aria-label="${lab}">${opts.map(([v, l]) => `<button data-set="${k}" data-v="${v}" aria-pressed="${String(cur) == String(v)}">${l}</button>`).join("")}</div>`;
const sw = (k, lab, on, hint) =>
  `<div class="row"><span id="lb-${k}">${lab}${hint ? `<small>${hint}</small>` : ""}</span><button class="sw" role="switch" data-sw="${k}" aria-checked="${!!on}" aria-labelledby="lb-${k}"></button></div>`;
const row = (l, c, h) => `<div class="row"><span>${l}${h ? `<small>${h}</small>` : ""}</span>${c}</div>`;
const lrow = (id, l, c) => `<div class="row"><label for="${id}">${l}</label>${c}</div>`;
const sec = (ic, t, body) => `<section class="sec"><h3>${svg(ic)}${t}</h3>${body}</section>`;
function renderSettings() {
  if ($("settings").hidden) return;
  const st = S.settings;
  let h = `<div class="sh"><button class="ib" data-act="back" aria-label="Retour">${svg("back")}</button><h2>Réglages</h2></div>
  <div class="tabs" role="tablist" aria-label="Réglages">${T.map(([k, ic, l]) => `<button role="tab" id="tab-${k}" aria-controls="panel" data-tab="${k}" aria-selected="${tab == k}" tabindex="${tab == k ? 0 : -1}">${svg(ic)}${l}</button>`).join("")}</div>
  <div role="tabpanel" id="panel" aria-labelledby="tab-${tab}">`;
  if (tab == "audio") {
    h +=
      sec(
        "head",
        "Sorties audio",
        S.outputs
          .map((o, i) =>
            lrow(
              `slot${i}`,
              esc(o.label),
              `<select id="slot${i}" data-slot="${i}"><option value="">Choisir…</option>${S.available.map((d) => `<option value="${esc(d.id)}" ${d.id == o.id ? "selected" : ""}>${esc(d.name)}</option>`).join("")}</select>`,
            ),
          )
          .join(""),
      ) +
      sec(
        "spk",
        "Sortie de chaque piste",
        S.tracks
          .filter((t) => t.kind != "master")
          .map((t) =>
            lrow(
              `tout${t.index}`,
              esc(t.name),
              `<select id="tout${t.index}" data-tout="${t.index}"><option value="">Sortie de Windows</option>${S.available.map((d) => `<option value="${esc(d.id)}" ${d.id == t.output ? "selected" : ""}>${esc(d.name)}</option>`).join("")}${t.output && !S.available.some((d) => d.id == t.output) ? `<option value="${esc(t.output)}" selected disabled>Périphérique débranché</option>` : ""}</select>`,
            ),
          )
          .join("") +
          `<p class="hint">Exemple : Musique sur les haut-parleurs, Discord dans le casque. « Sortie de Windows » suit le casque ou les haut-parleurs choisis au double appui.</p>`,
      ) +
      sec(
        "tracks",
        "Noms des pistes",
        S.tracks
          .map((t) =>
            lrow(
              `name${t.index}`,
              `Piste ${t.index + 1}`,
              `<input type="text" id="name${t.index}" maxlength="20" value="${esc(t.name)}" data-name="${t.index}" autocomplete="off" spellcheck="false">`,
            ),
          )
          .join(""),
      );
  }
  if (tab == "molette") {
    h +=
      sec(
        "dial",
        "Molette",
        row(
          "Pas par cran",
          sg(
            "step",
            "Pas par cran",
            [
              ["1", "1 %"],
              ["2", "2 %"],
              ["5", "5 %"],
            ],
            st.step,
          ),
        ) +
          sw("invert", "Inverser le sens", st.invert) +
          sw("accel", "Accélération", st.accel, "Tourner vite fait des pas plus grands"),
      ) +
      sec(
        "kb",
        "Raccourcis",
        `<div class="keys"><kbd>Molette</kbd><span>volume de la piste choisie</span><kbd>1 appui</kbd><span>piste suivante</span><kbd>2 appuis</kbd><span>casque ou haut-parleurs</span><kbd>3 appuis</kbd><span>ouvrir Volt</span><kbd>Ctrl Alt 1-4</kbd><span>choisir une piste</span><kbd>Ctrl Alt 5</kbd><span>changer de sortie</span></div>`,
      );
  }
  if (tab == "aff") {
    h +=
      sec(
        "eye",
        "Surimpression",
        row(
          "Durée à l'écran",
          sg(
            "dur",
            "Durée à l'écran",
            [
              ["1", "1 s"],
              ["1.5", "1,5 s"],
              ["3", "3 s"],
            ],
            st.overlay_ms / 1000,
          ),
        ) +
          row(
            "Position",
            sg(
              "pos",
              "Position",
              [
                ["haut", "En haut"],
                ["bas", "En bas"],
              ],
              st.overlay_bottom ? "bas" : "haut",
            ),
          ) +
          `<div class="screen" aria-hidden="true"><i style="${st.overlay_bottom ? "bottom:16px" : "top:8px"}"></i><em></em></div>` +
          row(
            `<small>Volt l'affiche à chaque cran de molette</small>`,
            `<button class="ghost" data-act="preview">Aperçu</button>`,
          ),
      ) +
      sec(
        "palette",
        "Apparence",
        row(
          "Pistes",
          sg(
            "look",
            "Pistes",
            [
              ["mixage", "Table de mixage"],
              ["molette", "Molette"],
            ],
            st.look,
          ),
        ) +
          row(
            "Thème",
            sg(
              "theme",
              "Thème",
              [
                ["auto", "Auto"],
                ["sombre", "Sombre"],
                ["clair", "Clair"],
              ],
              st.theme,
            ),
          ),
      );
  }
  if (tab == "about") {
    h +=
      `<div class="vcard">${MARK}<span><b>Volt ${esc(S.version)}</b><small id="verline">${S.update ? `La version ${esc(S.update)} est disponible` : "À jour"}</small></span>${S.update ? '<button class="pri" data-act="update">Mettre à jour</button>' : '<button class="lk" data-act="check">Vérifier</button>'}</div>` +
      sec(
        "power",
        "Démarrage et mises à jour",
        sw("autostart", "Lancer avec Windows", st.autostart) +
          sw("auto_update", "Mises à jour automatiques", st.auto_update, "Installer sans demander"),
      ) +
      `<div class="foot">${quitAsk ? `<div class="confirm" role="group" aria-label="Confirmer l'arrêt"><span>Les touches reprendront leur rôle Windows.</span><button class="ghost" data-act="nq">Annuler</button><button class="ghost danger" data-act="yq">Quitter</button></div>` : `<small>Code sur GitHub : XebecheWasHere/volt</small><button class="ghost danger" data-act="quit">Quitter Volt</button>`}</div>`;
  }
  h += "</div>";
  put("settings", h);
}
function render() {
  if (!S) return;
  applyTheme();
  renderTop();
  renderStrips();
  renderDrawer();
  renderOuts();
  renderSettings();
}

async function poll() {
  if (!busy && !updating && !document.hidden) {
    try {
      S = await api("/api/state");
      render();
    } catch {
      $("st").textContent = "Volt est arrêté";
      $("st").className = "state off";
    }
  }
  setTimeout(poll, 1500);
}
const showSettings = (on) => {
  $("settings").hidden = !on;
  $("mainView").hidden = on;
  $("setBtn").setAttribute("aria-expanded", on);
  quitAsk = false;
  if (on) {
    delete last.settings;
    renderSettings();
  }
};

// ----- cadre dynamique autour des applis du panneau ouvert
const disp = {};
async function levels() {
  const open = S && openId && !document.hidden && !$("mainView").hidden && document.querySelector("#drawer [data-app]");
  if (open) {
    try {
      const L = await api("/api/levels");
      document.querySelectorAll("#drawer [data-app]").forEach((el) => {
        const a = el.dataset.app,
          p = L[a] || 0;
        const v = p > 0.001 ? Math.max(0, Math.min(1, (20 * Math.log10(p) + 50) / 50)) : 0;
        const d = Math.max(v, (disp[a] || 0) - 0.12);
        disp[a] = d;
        el.style.setProperty("--l", d.toFixed(2));
        el.classList.toggle("sat", p > 0.89);
      });
    } catch {
      // Relevé suivant dans un instant.
    }
  }
  setTimeout(levels, open ? 120 : 500);
}

// Fenêtre Volt (WebView2) : la barre du haut sert à déplacer la fenêtre, avec réduire et fermer.
const IPC = window.ipc && window.ipc.postMessage ? (m) => window.ipc.postMessage(m) : null;
if (IPC) {
  $("minBtn").hidden = false;
  $("closeBtn").hidden = false;
  document.querySelector(".tb").addEventListener("mousedown", (e) => {
    if (e.button == 0 && !e.target.closest("button")) IPC("drag");
  });
}

function addApp(i, a) {
  q = "";
  act = -1;
  delete last.drawer;
  act_("/api/apps", { track: i, add: a }).then(() => {
    $("q") && $("q").focus();
  });
}
const win = $("win");
win.addEventListener("click", async (e) => {
  const li = e.target.closest("[data-pick]");
  if (li) {
    const t = S.tracks.find((x) => x.id == openId);
    if (t) addApp(t.index, li.dataset.pick);
    return;
  }
  const b = e.target.closest("button");
  if (!b || b.disabled) return;
  const d = b.dataset;
  if (b.id == "minBtn" && IPC) IPC("min");
  if (b.id == "closeBtn" && IPC) IPC("close");
  if (b.id == "setBtn") showSettings($("settings").hidden);
  if (d.act == "back") {
    showSettings(false);
    $("setBtn").focus();
  }
  if (d.tab) {
    tab = d.tab;
    quitAsk = false;
    renderSettings();
    $("tab-" + tab).focus();
  }
  if (d.sel != null) {
    await act_("/api/select", { track: +d.sel });
    // Molette : la piste cliquée est passée dans le cadran, le focus la suit.
    if (b.classList.contains("side")) document.querySelector(".dial input").focus();
  }
  if (d.mute != null) {
    const t = S.tracks[+d.mute];
    await act_("/api/mute", { track: +d.mute, muted: !t.muted });
  }
  if (d.open) {
    openId = openId == d.open ? null : d.open;
    q = "";
    act = -1;
    render();
    if (openId && $("q")) $("q").focus();
  }
  if (d.rm != null) await act_("/api/apps", { track: +d.rm, remove: d.a });
  if (d.out != null) await act_("/api/output-switch", { slot: +d.out });
  if (d.set) {
    const v = d.v,
      body =
        d.set == "step"
          ? { step: +v }
          : d.set == "dur"
            ? { overlay_ms: Math.round(+v * 1000) }
            : d.set == "pos"
              ? { overlay_bottom: v == "bas" }
              : { [d.set]: v };
    await act_("/api/settings", body);
  }
  if (d.sw) {
    await act_("/api/settings", { [d.sw]: !S.settings[d.sw] });
  }
  if (d.act == "preview")
    try {
      await api("/api/preview", {});
    } catch {
      toast("Aperçu impossible.", "Volt ne répond pas : relance-le depuis son raccourci.");
    }
  if (d.act == "check") {
    b.disabled = true;
    b.textContent = "Vérification…";
    try {
      S = await api("/api/check", {});
      render();
      if (!S.update && $("verline")) $("verline").textContent = "À jour (vérifié)";
    } catch {
      toast("Vérification impossible.", "Vérifie la connexion, puis réessaie.");
    }
  }
  if (d.act == "update") {
    b.disabled = true;
    b.textContent = "Téléchargement et vérification…";
    let r;
    try {
      r = await api("/api/update", {});
    } catch {
      r = { error: "Mise à jour impossible. Réessaie dans un moment." };
    }
    if (r.error) {
      b.disabled = false;
      b.textContent = "Réessayer";
      toast(r.error);
      return;
    }
    updating = true;
    const u = $("upd");
    u.hidden = false;
    u.innerHTML = `<span>Volt redémarre en version ${esc(r.version)}…</span>`;
    if ($("verline")) $("verline").textContent = `Volt redémarre en version ${r.version}…`;
  }
  if (d.act == "quit") {
    quitAsk = true;
    renderSettings();
    const n = win.querySelector('[data-act="nq"]');
    n && n.focus();
  }
  if (d.act == "nq") {
    quitAsk = false;
    renderSettings();
    const n = win.querySelector('[data-act="quit"]');
    n && n.focus();
  }
  if (d.act == "yq") {
    b.disabled = true;
    try {
      await api("/api/quit", {});
    } catch {
      // Volt s'arrête : la réponse peut ne jamais arriver.
    }
    document.body.innerHTML =
      '<p class="stop">Volt est arrêté. Relance-le depuis son raccourci pour retrouver la molette.</p>';
  }
});
win.addEventListener("submit", (e) => {
  e.preventDefault();
  const li = $("ql") && $("ql").children[act < 0 ? 0 : act];
  if (li) li.click();
});
let tm;
win.addEventListener("input", (e) => {
  if (e.target.id == "q") {
    q = e.target.value;
    act = q.trim() ? 0 : -1;
    renderList();
    return;
  }
  const i = e.target.dataset.i;
  if (i == null) return;
  busy = true;
  const st = e.target.closest(".strip"),
    v = e.target.value / 100;
  st.querySelector(".spct").textContent = e.target.value + " %";
  st.style.setProperty("--v", v);
  e.target.setAttribute("aria-valuetext", e.target.value + " %");
  clearTimeout(tm);
  tm = setTimeout(() => api("/api/volume", { track: +i, value: v }).catch(() => {}), 40);
});
// Grand cadran : on tire autour du centre ou on tourne la molette de la souris ; le curseur caché fait le reste.
const turn = (inp, v) => {
  inp.value = Math.max(0, Math.min(100, Math.round(v)));
  inp.dispatchEvent(new Event("input", { bubbles: true }));
};
const aim = (e) => {
  const k = document.querySelector(".knob"),
    r = k.getBoundingClientRect(),
    x = e.clientX - r.left - r.width / 2,
    y = e.clientY - r.top - r.height / 2;
  // 0 en bas à gauche, 270 en bas à droite ; dans le vide du bas, on reste au bout le plus proche.
  const a = ((Math.atan2(x, -y) * 180) / Math.PI + 495) % 360;
  turn(k.querySelector("input"), a <= 270 ? a / 2.7 : a < 315 ? 100 : 0);
};
win.addEventListener("pointerdown", (e) => {
  const k = e.target.closest(".knob"),
    inp = k && k.querySelector("input");
  if (!inp || inp.disabled || e.button != 0) return;
  e.preventDefault();
  inp.focus();
  k.setPointerCapture(e.pointerId);
  aim(e);
});
win.addEventListener("pointermove", (e) => {
  if (e.target.classList.contains("knob") && e.target.hasPointerCapture(e.pointerId)) aim(e);
});
let wt;
win.addEventListener(
  "wheel",
  (e) => {
    const k = e.target.closest(".knob"),
      inp = k && k.querySelector("input");
    if (!inp || inp.disabled || !e.deltaY) return;
    e.preventDefault();
    inp.focus();
    turn(inp, +inp.value - Math.sign(e.deltaY) * S.settings.step);
    clearTimeout(wt);
    wt = setTimeout(() => {
      busy = false;
    }, 300);
  },
  { passive: false },
);
win.addEventListener("change", async (e) => {
  const t = e.target;
  if (t.dataset.i != null) busy = false;
  if (t.dataset.tout != null) {
    busy = false;
    await act_("/api/track-output", { track: +t.dataset.tout, id: t.value });
  }
  if (t.dataset.slot != null) {
    busy = false;
    await act_("/api/output-device", { slot: +t.dataset.slot, id: t.value });
  }
  if (t.dataset.name != null) {
    busy = false;
    await act_("/api/track-name", { track: +t.dataset.name, name: t.value });
  }
});
win.addEventListener("focusin", (e) => {
  if (e.target.tagName == "SELECT" || e.target.dataset.name != null) busy = true;
});
win.addEventListener("focusout", (e) => {
  if (e.target.tagName == "SELECT" || e.target.dataset.name != null) busy = false;
});
win.addEventListener("keydown", (e) => {
  const t = e.target;
  // onglets : flèches, Début et Fin
  if (t.getAttribute("role") == "tab" && ["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) {
    e.preventDefault();
    const k = T.findIndex((x) => x[0] == tab);
    const n =
      e.key == "Home"
        ? 0
        : e.key == "End"
          ? T.length - 1
          : (k + (e.key == "ArrowRight" ? 1 : -1) + T.length) % T.length;
    tab = T[n][0];
    quitAsk = false;
    renderSettings();
    $("tab-" + tab).focus();
  }
  // liste d'ajout : flèches, Entrée, Échap
  if (t.id == "q") {
    const n = options().length;
    if (e.key == "ArrowDown" && n) {
      e.preventDefault();
      act = (act + 1) % n;
      renderList();
    }
    if (e.key == "ArrowUp" && n) {
      e.preventDefault();
      act = (act - 1 + n) % n;
      renderList();
    }
    if (e.key == "Escape") {
      q = "";
      t.value = "";
      act = -1;
      renderList();
    }
  }
  if (t.dataset.name != null && e.key == "Enter") t.blur();
});
win.addEventListener("pointerup", () => {
  if (document.activeElement.type == "range")
    setTimeout(() => {
      busy = false;
    }, 300);
});
document.addEventListener("pointerdown", (e) => {
  const ul = $("ql");
  if (ul && !ul.hidden && !e.target.closest("#addf")) {
    ul.hidden = true;
    $("q").setAttribute("aria-expanded", "false");
  }
});
poll();
levels();
