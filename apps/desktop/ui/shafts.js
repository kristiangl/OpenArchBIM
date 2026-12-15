// Shaft openings (Architecture > Opening > Shaft): a boundary sketched in plan, run from a base level to a top
// constraint, cutting the floors and ceilings it passes through. The sketch also takes symbolic lines (the usual
// cross), which plans draw with the outline.
const Shafts = (() => {
  const GREEN = "#1f8a4c";
  let symbolic = false; // new lines are symbolic lines rather than boundary lines

  function begin(o) {
    symbolic = false;
    Plan.startSketch({ ...o, closed: false, attr: (extra) => ({ symbolic, ...(extra || {}) }), ink: (c) => (c.attr && c.attr.symbolic ? GREEN : "#d01aa8") });
    renderSketchUI();
    renderProperties();
  }
  async function startSketch(id) {
    if (Sketch.active) return;
    if (app.view.kind !== "plan") { setPrompt("Open a plan view to sketch a shaft.", true); return; }
    if (id != null) {
      const r = await run("shaft_sketch", { id });
      if (!r) return;
      const curves = [...r.curves.map((c) => ({ ...c, attr: { symbolic: false } })), ...r.symbolic.map((c) => ({ ...c, attr: { symbolic: true } }))];
      begin({ kind: "shaft", id, levelId: r.level_id, curves, tool: "select", title: "Edit Shaft Boundary" });
    } else {
      app.selection = []; Plan.setSelection([]); app.vp?.setSelection([]);
      begin({ kind: "shaft", levelId: curLevelId(), curves: [], tool: "line", title: "Create Shaft Opening Sketch" });
      setPrompt("Sketch the shaft's boundary as a closed loop. Symbolic Line draws lines that only show in plan (a cross, say). Then Finish.");
    }
  }
  async function finish(o) {
    const edges = o.edges || o.curves.map((curve) => ({ curve }));
    const curves = edges.filter((e) => !e.symbolic).map((e) => e.curve), sym = edges.filter((e) => e.symbolic).map((e) => e.curve);
    if (!curves.length) { setPrompt("A shaft needs a closed boundary, not only symbolic lines.", true); return false; }
    const r = o.id
      ? await run("set_shaft_sketch", { id: o.id, curves, symbolic: sym })
      : await run("add_shaft", { level_id: o.levelId, curves, symbolic: sym, top_level_id: app.shaftTopLevel ?? null });
    if (!r) return false;
    const id = o.id || r.id;
    Plan.endSketch(); endSketchUI();
    await refresh();
    app.selection = [id]; Plan.setSelection([id]); app.vp?.setSelection([id]);
    renderProperties();
    setPrompt(o.id ? "Shaft boundary updated." : "Shaft created. Floors and ceilings it passes through are cut.");
    return true;
  }
  // the sketch ribbon's Draw choice: boundary or symbolic lines, for new lines and the selected ones
  function sketchGroup() {
    const set = (v) => { symbolic = v; if (Sketch.selectedAttr()) Sketch.patchSelected({ symbolic: v }); updateRibbonContext(); };
    return { label: "Line Type", items: [
      { label: "Boundary Line", icon: "editBoundary", on: !symbolic, onclick: () => set(false) },
      { label: "Symbolic Line", ico: "Sy", on: symbolic, onclick: () => set(true) },
    ] };
  }
  const isSymbolic = () => symbolic;

  function elements(data) {
    return (data?.shafts || []).filter((s) => s.id !== Sketch.editingId && s.rings.length).map((s) => ({ id: s.id, kind: "shaft", category: "Shaft Openings", ring: s.rings[0], rings: s.rings, pinned: s.pinned, display: "normal" }));
  }
  function draw(ctx, data, toScreen, k, sel = new Set()) {
    const path = (pts, close) => pts.forEach((p, i) => { const q = toScreen({ x: p[0], y: p[1] }); i ? ctx.lineTo(q.x, q.y) : ctx.moveTo(q.x, q.y); if (close && i === pts.length - 1) ctx.closePath(); });
    ctx.save();
    ctx.setLineDash([]);
    for (const s of data?.shafts || []) {
      if (s.id === Sketch.editingId) continue;
      const on = sel.has(s.id);
      ctx.strokeStyle = on ? "#2e6f9e" : "#222";
      ctx.lineWidth = on ? 2 : 1.2;
      ctx.beginPath(); s.rings.forEach((r) => path(r, true)); ctx.stroke();
      ctx.lineWidth = on ? 1.6 : 0.8;
      ctx.beginPath(); s.lines.forEach((l) => path(l, false)); ctx.stroke();
    }
    ctx.restore();
  }
  function selectionContext() {
    if (app.view.kind !== "plan" || Plan.tool !== "select" || app.selection.length !== 1) return null;
    const s = (Plan.viewData()?.shafts || []).find((x) => x.id === app.selection[0]);
    if (!s) return null;
    return { auto: true, key: `shaftsel:${s.id}`, title: "Shaft Openings", groups: [{ label: "Mode", items: [{ label: "Edit Sketch", icon: "editBoundary", big: true, onclick: () => startSketch(s.id) }] }] };
  }
  // Properties while sketching a new shaft: where its top goes
  function placementProperties() {
    const levels = app.info.levels || [];
    const now = levels.find((l) => l.id === app.shaftTopLevel);
    return {
      title: "Create Shaft Opening Sketch",
      groups: [{ name: "Constraints", target: { apply: (patch) => { if ("top" in patch) app.shaftTopLevel = patch.top; renderProperties(); } }, rows: [
        { label: "Base Constraint", value: currentLevel().name, kind: "ro" },
        { label: "Top Constraint", kind: "select", value: now ? `Up to level: ${now.name}` : "Unconnected",
          options: [{ label: "Unconnected", patch: { top: null }, selected: !now }, ...levels.map((l) => ({ label: `Up to level: ${l.name}`, patch: { top: l.id }, selected: now && now.id === l.id }))] },
      ] }],
    };
  }
  return { startSketch, finish, sketchGroup, isSymbolic, elements, draw, selectionContext, placementProperties };
})();
