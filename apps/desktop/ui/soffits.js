// Roof soffits (Roof > Roof: Soffit): a sketched lining under the eaves at a height above the level, Edit Boundary,
// and how plans draw them: overhead (dashed) in a floor plan, as seen from below in a reflected ceiling plan.
const Soffits = (() => {
  const typeId = () => {
    const ts = app.info.soffit_types || [];
    if (!ts.some((t) => t.id === app.soffitTypeId)) app.soffitTypeId = ts[0]?.id;
    return app.soffitTypeId;
  };
  const offset = () => (Number.isFinite(app.soffitOffset) ? app.soffitOffset : 2550);

  async function startSketch(id) {
    if (Sketch.active) return;
    if (id != null) {
      const r = await run("soffit_sketch", { id });
      if (!r) return;
      Plan.startSketch({ kind: "soffit", id, levelId: r.level_id, typeId: r.type_id, curves: r.curves, slope: r.slope, tool: "select", title: "Edit Soffit Boundary" });
    } else {
      if (app.view.kind !== "plan") { setPrompt("Open a plan view to sketch a soffit.", true); return; }
      if (!(app.info.soffit_types || []).length) { if (!(await run("ensure_soffit_types", {}))) return; await refresh(); }
      typeId();
      app.selection = []; Plan.setSelection([]); app.vp?.setSelection([]);
      Plan.startSketch({ kind: "soffit", levelId: curLevelId(), typeId: typeId(), curves: [], tool: "line", title: "Create Soffit Boundary" });
      setPrompt("Sketch the soffit's boundary as a closed loop (Pick Walls helps along the eaves), then Finish.");
    }
    renderSketchUI();
    renderProperties();
  }

  async function finish(o) {
    const r = o.id
      ? await run("set_soffit_sketch", { id: o.id, curves: o.curves, slope: o.slope })
      : await run("add_soffit", { type_id: typeId(), level_id: o.levelId, offset_mm: offset(), curves: o.curves, slope: o.slope });
    if (!r) return false;
    const id = o.id || r.id;
    Plan.endSketch(); endSketchUI();
    await refresh();
    app.selection = [id]; Plan.setSelection([id]); app.vp?.setSelection([id]);
    renderProperties();
    setPrompt(o.id ? "Soffit boundary updated." : "Soffit created.");
    return true;
  }

  function elements(data) {
    return (data?.soffits || []).filter((s) => s.id !== Sketch.editingId && s.rings.length).map((s) => ({ id: s.id, kind: "soffit", category: "Roofs", ring: s.rings[0], rings: s.rings, pinned: s.pinned, display: "normal" }));
  }

  function draw(ctx, data, toScreen, k, sel = new Set()) {
    const ring = (r) => r.forEach((p, i) => { const q = toScreen({ x: p[0], y: p[1] }); i ? ctx.lineTo(q.x, q.y) : ctx.moveTo(q.x, q.y); });
    ctx.save();
    for (const s of data?.soffits || []) {
      if (s.id === Sketch.editingId) continue;
      ctx.beginPath(); s.rings.forEach((r) => { ring(r); ctx.closePath(); });
      const on = sel.has(s.id);
      ctx.fillStyle = "rgba(214,212,204,0.25)"; ctx.fill("evenodd");
      ctx.strokeStyle = on ? "#2e6f9e" : "#555"; ctx.lineWidth = on ? 2 : 1;
      ctx.setLineDash(s.overhead ? [8, 4] : []);
      ctx.stroke();
    }
    ctx.restore();
  }

  function selected() {
    if (app.view.kind !== "plan" || app.selection.length !== 1) return null;
    return (Plan.viewData()?.soffits || []).find((s) => s.id === app.selection[0]) || null;
  }
  function selectionContext() {
    const s = selected();
    if (!s || Plan.tool !== "select") return null;
    return { auto: true, key: `soffitsel:${s.id}`, title: "Roof Soffits", groups: [{ label: "Mode", items: [{ label: "Edit Boundary", icon: "editBoundary", big: true, onclick: () => startSketch(s.id) }] }] };
  }

  // Properties while sketching a new soffit: its type and its height above the level
  function placementProperties() {
    return {
      types: app.info.soffit_types || [], current: typeId(),
      onType: (id) => { app.soffitTypeId = id; renderProperties(); },
      title: "Create Soffit Boundary",
      groups: [{ name: "Constraints", target: { apply: (patch) => { if (Number.isFinite(patch.offset)) app.soffitOffset = patch.offset; renderProperties(); } }, rows: [
        { label: "Level", value: currentLevel().name, kind: "ro" },
        { label: "Height Offset From Level", kind: "number", raw: offset(), value: String(offset()), path: "offset" },
      ] }],
    };
  }

  return { startSketch, finish, elements, draw, selectionContext, placementProperties, typeId, offset };
})();
