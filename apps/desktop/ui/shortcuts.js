// Keyboard Shortcuts (View > User Interface > Keyboard Shortcuts, KS).
//
// A shortcut is one to five letters or digits typed in a row with no modifier: WA for Wall, MV for Move. Each
// command can have several and the user's own replace the defaults for that command. They are kept per user in
// local storage, not in the project, and can be exported and imported as a JSON file to share an office set.
// When a shortcut is also the start of a longer one, it runs after a short pause unless the longer one is typed.
const Shortcuts = (() => {
  const KEY = "openarch.shortcuts";
  const DEFAULTS = {
    grid: ["GR"], level: ["LL"], wall: ["WA"], "create-similar": ["CS"], del: ["DE"], door: ["DR"], window: ["WN"],
    mv: ["MV"], cp: ["CO"], ro: ["RO"], mi: ["MM"], of: ["OF"], tr: ["TR"], al: ["AL"], me: ["ME"], pin: ["PN"], unpin: ["UP"],
    "temp-hide-el": ["HH"], "temp-iso-el": ["HI"], "temp-hide-cat": ["HC"], "temp-iso-cat": ["IC"], "temp-reset": ["HR"],
    "hide-el": ["EH"], "hide-cat": ["VH"], reveal: ["RH"], "sel-box": ["BX"], "v-shortcuts": ["KS"],
  };
  const okKey = (s) => /^[A-Z0-9]{1,5}$/.test(s);

  function user() {
    try { const u = JSON.parse(localStorage.getItem(KEY) || "null"); return u && typeof u === "object" ? u : {}; } catch (e) { return {}; }
  }
  // command -> shortcuts, the user's replacing the defaults command by command
  function assigned() { return { ...DEFAULTS, ...user() }; }
  // shortcut -> command
  function table() {
    const t = new Map();
    for (const [cmd, keys] of Object.entries(assigned())) for (const k of keys || []) if (okKey(k) && !t.has(k)) t.set(k, cmd);
    return t;
  }

  // ---- typing ----
  let buf = "", timer = null, pending = null;
  const reset = () => { buf = ""; clearTimeout(timer); timer = null; pending = null; };
  // A letter or digit typed with no modifier. `run(cmd)` runs a command. Returns the last two characters when no
  // shortcut matched (for snap overrides), else null.
  function key(ch, run) {
    buf = (buf + ch.toUpperCase()).slice(-5);
    clearTimeout(timer);
    const t = table();
    let exact = null;
    for (let n = Math.min(5, buf.length); n >= 1 && !exact; n--) if (t.has(buf.slice(-n))) exact = buf.slice(-n);
    if (exact) {
      const longer = [...t.keys()].some((k) => k.length > exact.length && k.startsWith(exact));
      if (!longer) { const c = t.get(exact); reset(); run(c); return null; }
      pending = t.get(exact);
      timer = setTimeout(() => { const c = pending; reset(); if (c) run(c); }, 700);
      return null;
    }
    timer = setTimeout(reset, 900);
    return buf.slice(-2);
  }

  // ---- the dialog ----
  // every command on the project ribbon, with where it is
  function commands() {
    const out = [], seen = new Set();
    const add = (id, label, path) => { if (id && !seen.has(id)) { seen.add(id); out.push({ id, label, path }); } };
    for (const [tab, panels] of Object.entries(RIBBON)) {
      for (const p of panels) {
        const walk = (items) => { for (const it of items || []) { add(it.id, it.label, `${tab} > ${p.label}`); walk(it.menu); } };
        walk(p.items);
      }
    }
    for (const p of MODIFY_TAB) {
      const walk = (items) => { for (const it of items || []) { add(it.ids && it.ids.project, it.label, `Modify > ${p.label}`); walk(it.menu); } };
      walk(p.items);
    }
    const extra = { "temp-hide-el": "Temporary Hide Element", "temp-iso-el": "Temporary Isolate Element", "temp-hide-cat": "Temporary Hide Category", "temp-iso-cat": "Temporary Isolate Category", "temp-reset": "Reset Temporary Hide/Isolate", "hide-el": "Hide in View: Elements", "hide-cat": "Hide in View: Category", reveal: "Reveal Hidden Elements", "create-similar": "Create Similar", del: "Delete" };
    for (const [id, label] of Object.entries(extra)) add(id, label, "View Control Bar");
    return out;
  }

  function open() {
    const cur = assigned();
    const rows = commands().map((c) => ({ ...c, keys: (cur[c.id] || []).join(", ") }));
    openModal("Keyboard Shortcuts", (body, foot, close) => {
      const search = document.createElement("input");
      search.type = "text"; search.placeholder = "Search commands or shortcuts"; search.id = "ks-search"; search.style.width = "100%";
      const wrap = document.createElement("div");
      wrap.style.cssText = "max-height:55vh;overflow:auto;margin-top:6px";
      const table = document.createElement("table");
      table.className = "asm-layers"; table.id = "ks-table";
      wrap.append(table);
      const msg = document.createElement("div");
      msg.className = "modal-msg";
      const render = () => {
        const q = search.value.trim().toLowerCase();
        table.replaceChildren();
        const hr = table.insertRow(); hr.className = "head";
        for (const h of ["Command", "Shortcuts", "Paths"]) { const c = document.createElement("th"); c.textContent = h; hr.append(c); }
        for (const r of rows) {
          if (q && !(`${r.label} ${r.keys} ${r.path}`.toLowerCase().includes(q))) continue;
          const tr = table.insertRow();
          tr.insertCell().textContent = r.label;
          const inp = document.createElement("input");
          inp.type = "text"; inp.value = r.keys; inp.dataset.cmd = r.id; inp.style.width = "110px";
          inp.oninput = () => { r.keys = inp.value; };
          tr.insertCell().append(inp);
          tr.insertCell().textContent = r.path;
        }
      };
      search.oninput = render;
      body.append(search, wrap, msg);
      render();
      // the assignments as typed, checked: letters and digits, one to five, each used once
      const collect = () => {
        const out = {}, used = new Map();
        for (const r of rows) {
          const keys = r.keys.split(/[,\s]+/).map((k) => k.trim().toUpperCase()).filter(Boolean);
          for (const k of keys) {
            if (!okKey(k)) throw new Error(`${r.label}: "${k}" is not a shortcut. Use one to five letters or digits.`);
            if (used.has(k)) throw new Error(`${k} is given to both ${used.get(k)} and ${r.label}.`);
            used.set(k, r.label);
          }
          const def = (DEFAULTS[r.id] || []).join(",");
          if (keys.join(",") !== def) out[r.id] = keys;
        }
        return out;
      };
      const exp = button("Export...", () => {
        let data;
        try { data = collect(); } catch (e) { msg.textContent = e.message; return; }
        const a = document.createElement("a");
        a.href = URL.createObjectURL(new Blob([JSON.stringify({ shortcuts: { ...DEFAULTS, ...data } }, null, 2)], { type: "application/json" }));
        a.download = "KeyboardShortcuts.json"; a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      });
      const imp = button("Import...", () => {
        const f = document.createElement("input");
        f.type = "file"; f.accept = ".json,application/json";
        f.onchange = async () => {
          try {
            const j = JSON.parse(await f.files[0].text());
            const map = j.shortcuts || j;
            for (const r of rows) if (Array.isArray(map[r.id])) r.keys = map[r.id].join(", ");
            render(); msg.textContent = "";
          } catch (e) { msg.textContent = "That file is not a shortcuts file."; }
        };
        f.click();
      });
      const def = button("Reset to Defaults", () => { for (const r of rows) r.keys = (DEFAULTS[r.id] || []).join(", "); render(); });
      const ok = button("OK", () => {
        let data;
        try { data = collect(); } catch (e) { msg.textContent = e.message; return; }
        localStorage.setItem(KEY, JSON.stringify(data));
        reset();
        close();
        setPrompt("Keyboard shortcuts saved.");
      }, true);
      ok.id = "ks-ok";
      foot.append(imp, exp, def, ok, button("Cancel", close));
      search.focus();
    }, { wide: true });
  }

  return { key, open, table, assigned, DEFAULTS };
})();
