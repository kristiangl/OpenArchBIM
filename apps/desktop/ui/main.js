const $ = (s) => document.querySelector(s);

const app = {
  info: null,
  tdimMemory: {}, // element id -> the dimension ends the person chose for it (kept while the project is open)
  doc: "project", // the document showing: "project", "family" (a model family in the family editor) or "annotation" (an annotation family)
  ribbonTab: { project: "Architecture", family: "Create", annotation: "Create" },
  ctxSig: "", // what the Modify tab last drew after its own panels (the active tool, selection or sketch)
  returnTab: { project: null, family: null, annotation: null }, // the tab to go back to when the tool or selection that brought Modify forward ends
  view: { kind: "plan", viewId: null }, // plan | 3d | schedule; viewId is a stored view
  wallTypeId: null,
  locationLine: "wall_centreline", // for walls about to be drawn
  floorTypeId: null,
  roofTypeId: null,
  doorTypeId: null,
  windowTypeId: null,
  height: 2700,
  tabs: [], // open views, in tab order: { kind, viewId }
  cams: {}, // camera of each view, by kind:viewId, kept while it is not showing
  browserSel: null, // a view, family, type, sheet or template picked in the Project Browser (its Properties show)
  wallTop: "auto", // "auto" (the next building storey up), "unconnected", or a level id
  secRef: { on: false, view: null }, // the Section tool's Reference Other View and the view it points at
  selection: [],
  groupEdit: null, // the group open in Edit Group: { id, mode, mark } (groups.js)
  vp: null, // 3D viewport, once WebGPU is up
  sceneRevision: -1,
};

// ---- small helpers ------------------------------------------------------------
function setPrompt(text, isError = false) {
  const el = $("#prompt");
  el.textContent = text;
  el.style.color = isError ? "#c0392b" : "";
}

async function run(method, params) {
  try {
    const result = await Backend.call(method, params);
    if (["new_project", "open", "open_ifc"].includes(method)) AnnModel.resetFiles();
    return result;
  } catch (e) {
    setPrompt(String(e.message || e), true);
    return null;
  }
}

// ---- commands (ribbon buttons) -------------------------------------------------
const COMMANDS = {
  // the Modify tab's Select and Properties, and its two mirror choices
  sel: () => selectTool(),
  props: () => toggleProperties(),
  "mi-pick": () => { Plan.setEditOptions({ mirrorMode: "pick" }); return startEditTool("mirror"); },
  "mi-draw": () => { Plan.setEditOptions({ mirrorMode: "draw" }); return startEditTool("mirror"); },

  "m-revisions": () => Revisions.dialog(),
  "det-revcloud": () => Revisions.start(),
  "tag-revision": () => Revisions.tag(),
  ceiling: () => Ceilings.start(),
  "topo-sketch": () => Topo.startSketch(null),
  "topo-import": () => Topo.importFile(),
  "topo-cad": () => Cad.toToposolid(),
  "topo-label": () => Topo.startLabels(),
  "site-surface": () => Topo.subDivide(),
  grading: () => Topo.grade(),
  cutfill: () => Topo.cutFillReport(),
  "property-line": () => PropLines.start(),
  "tag-propline": () => PropLines.startTag(false),
  "tag-propline-seg": () => PropLines.startTag(true),
  parking: () => Traffic.startParking(),
  linemark: () => Traffic.startSketch("linemark"),
  kerb: () => Traffic.startSketch("kerb"),
  "kerb-ramp": () => Traffic.startKerbRamp(),
  "s-column": () => Structure.startColumn(),
  column: () => Structure.startColumn(),
  "s-beam": () => Structure.startBeam(),
  "s-brace": () => Structure.startBrace(),
  "s-truss": () => Structure.startTruss(),
  "s-bsystem": () => Structure.startSystem(),
  stair: () => Stairs.start(),
  ramp: () => Ramps.start(),
  railing: () => Railings.startSketch(),
  "railing-sketch": () => Railings.startSketch(),
  "railing-stair": () => Railings.placeOnStair(),
  area: () => Areas.start("area"),
  "area-plan": () => Areas.newPlan(),
  "area-boundary": () => Areas.start("areaboundary"),
  "tag-area": () => Areas.start("areatag"),
  "area-schemes": () => ColorFill.schemes(),
  "clip-copy": () => Clip.copy(false),
  "clip-cut": () => Clip.copy(true),
  paste: () => Clip.paste(),
  "paste-levels": () => Clip.pasteLevels(),
  "paste-views": () => Clip.pasteViews(),
  "paste-current": () => Clip.pasteCurrent(),
  "paste-same": () => Clip.pasteSame(),
  "match-type": () => Clip.matchType(),
  "create-similar": () => createSimilar(),
  "temp-hide-el": () => Hide.temp("hide_elements"),
  "temp-iso-el": () => Hide.temp("isolate_elements"),
  "temp-hide-cat": () => Hide.temp("hide_categories"),
  "temp-iso-cat": () => Hide.temp("isolate_categories"),
  "temp-reset": () => Hide.temp("reset"),
  "temp-apply": () => Hide.temp("apply"),
  "hide-el": () => Hide.hideInView(false),
  "hide-cat": () => Hide.hideInView(true),
  reveal: () => Hide.reveal(),
  "override-el": () => Hide.overrides(),
  "override-cat": () => openVG(),
  "color-legend": () => ColorFill.start(),
  "tag-cat": () => Tags.start(false),
  "tag-mat": () => Tags.start(true),
  keynote: () => Tags.startKeynote(),
  "tag-all": () => Tags.tagAll(),
  room: () => Spatial.start(),
  "room-sep": () => Spatial.separators(),
  "tag-room": () => Spatial.start(true),
  "room-settings": () => Spatial.settings(),
  wall: async () => { if (await ensurePlan("A wall")) Plan.setTool("wall"); },
  floor: () => startFloorSketch(null),
  roof: () => startRoofSketch(null),
  "roof-fascia": () => startRoofSweep("fascia"),
  "roof-soffit": () => Soffits.startSketch(null),
  "roof-extrusion": () => startRoofExtrusion(),
  shaft: () => Shafts.startSketch(null),
  "roof-gutter": () => startRoofSweep("gutter"),
  "det-line": () => { app.insulationOn = false; startDetailLines(null, "line"); },
  "ref-plane": () => RefPlanes.start(),
  "m-units": () => ProjUnits.open(),
  "s-strip": () => Foundations.start(),
  "s-isolated": () => Foundations.startIsolated(),
  "s-slab": () => Foundations.startSlabEdge(),
  "model-text": () => ModelText.start(),
  "model-line": () => { app.insulationOn = false; startDetailLines(null, "line", true); },
  // Annotate > Insulation: straight detail lines drawn as batt insulation of the width asked for
  "det-insulation": () => {
    app.insulationWidth ||= 90;
    openModal("Insulation", (body, foot, close) => {
      const w = el("input", { type: "number", min: "5", max: "2000", step: "5", value: app.insulationWidth, style: "width:90px" });
      const msg = el("div", { className: "modal-note" });
      body.append(el("label", { className: "new-row" }, [el("span", { textContent: "Width (mm)" }), w]), msg);
      foot.append(button("Cancel", close), button("OK", async () => {
        const v = Number(w.value);
        if (!(v >= 5 && v <= 2000)) { msg.textContent = "Insulation is 5 to 2000 mm wide."; return; }
        app.insulationWidth = v; app.insulationOn = true; close();
        await startDetailLines(null, "line");
        setPrompt(`Insulation ${v} mm: click the start and end of each run along its middle. Esc finishes.`);
      }, true));
    });
  },
  text: async () => { if (!(await ensureDetailView("Text"))) return; noteView().setTool("text"); renderOptionsBar(); renderProperties(); updateRibbonContext(); },
  "text-lead-l": () => addNoteLeader("left", false),
  "text-lead-r": () => addNoteLeader("right", false),
  "text-arc-l": () => addNoteLeader("left", true),
  "text-arc-r": () => addNoteLeader("right", true),
  "text-lead-rm": async () => {
    const n = selectedNote();
    if (!n || !n.leaders.length) { setPrompt("The text note has no leader to remove.", true); return; }
    await patchNoteLeaders(n, n.leaders.slice(0, -1));
  },
  "det-filled": () => startRegionSketch(false, null),
  "det-masking": () => startRegionSketch(true, null),
  "edit-boundary": () => {
    const t = editBoundaryTarget();
    if (!t) { setPrompt("Select an element with a boundary (a floor or a roof) to edit it.", true); return; }
    t.run();
  },
  "show-wp": () => {
    if (app.view.kind === "elevation") {
      if (!Elev.workPlane()) { setPrompt("This view has no work plane: Set one first.", true); return; }
      Elev.setShowWorkPlane(!Elev.showWorkPlane); setPrompt(Elev.showWorkPlane ? "Work plane shown." : "Work plane hidden.");
      return;
    }
    Plan.setShowWorkGrid(!Plan.showWorkGrid); setPrompt(Plan.showWorkGrid ? "Work plane grid shown." : "Work plane grid hidden.");
  },
  "set-wp": () => setWorkPlane(),
  level: () => startLevelTool(),
  "curtain-grid": () => startCurtainGridTool(),
  "wall-opening": () => startWallOpening(),
  grid: () => startGridTool(),
  "v-elev": () => startElevationTool(),
  "v-section": () => startSectionTool(),
  "v-callout": () => startCalloutTool(),
  "split-segment": () => { const s = selectedSection(); if (s) Plan.startSplitSegment(s.id); },
  door: () => startPlacement("door"),
  component: () => startComponentTool(),
  "site-component": () => startComponentTool(SITE_COMPONENT_CATEGORIES),
  "parking-component": () => startComponentTool(["Parking"]),
  window: () => startPlacement("window"),
  "join-geom": () => startJoinTool("join"),
  "sel-box": () => selectionBox(),
  "join-switch": () => startJoinTool("switch"),
  "unjoin-geom": () => startJoinTool("unjoin"),
  wjoin: async () => { if (await ensurePlan("Wall Joins")) Plan.setTool("joins"); },
  del: () => deleteSelection(),
  mv: () => startEditTool("move"),
  sp: () => startSplitTool("split"),
  "sp-gap": () => startSplitTool("splitgap"),
  cp: () => startEditTool("copy"),
  ro: () => startEditTool("rotate"),
  mi: () => startEditTool("mirror"),
  of: () => startEditTool("offset"),
  tr: () => startEditTool("trim"),
  al: () => startEditTool("align"),
  me: () => startEditTool("measure"),
  ar: () => startEditTool("array"),
  gp: () => createGroup(),
  "export-ifc": () => exportIfc(),
  "open-ifc": () => pickIfc(),
  "import-ifc": () => importIfc(),
  "import-cad": () => Cad.start(false),
  "link-cad": () => Cad.start(true),
  "v-sheet": () => newSheetDialog(),
  "v-sched": () => Sched.newSchedule(),
  "v-sched-qty": () => Sched.newSchedule("schedule"),
  "v-sched-mto": () => Sched.newSchedule("takeoff"),
  "v-sched-sheets": () => Sched.newSchedule("sheets"),
  "v-sched-views": () => Sched.newSchedule("views"),
  export: async () => { await Templates.endAllTemp(); ExportFlow.start(); },
  "project-info": () => projectInfoDialog(),
  "model-group": () => placeGroupCommand("model"),
  "det-group": () => placeGroupCommand("detail"),
  pin: () => pinSelection(true),
  unpin: () => pinSelection(false),
  "v-vg": () => openVG(),
  "v-filters": () => Filters.open(),
  "m-styles": () => openObjectStyles(),
  "m-phases": () => Phases.open(),
  "m-options": () => DesignOpts.open(),
  "m-warnings": () => Warnings.open(),
  "m-purge": () => purgeUnusedDialog(),
  "m-addset": () => DesignOpts.addToSet(),
  "m-pickedit": () => DesignOpts.pickToEdit(),
  demolish: () => Phases.demolish(),
  "m-snaps": () => openSnaps(),
  "m-families": () => FamModel.list(),
  "load-family": () => FamModel.loadFile(),
  "m-tempdim": () => openTempDimSettings(),
  "dim-aligned": () => startDimTool("aligned"),
  "dim-linear": () => startDimTool("linear"),
  "dim-angular": () => startDimTool("angular"),
  "dim-radial": () => startDimTool("radial"),
  "dim-diameter": () => startDimTool("diameter"),
  "dim-arc": () => startDimTool("arclength"),
  "dim-elev": () => startSpotTool("elevation"),
  "dim-coord": () => startSpotTool("coordinate"),
  "dim-slope": () => startSpotTool("slope"),
  "edit-witness": () => {
    const id = app.selection.length === 1 && app.selection[0], V = app.view.kind === "elevation" ? Elev : Plan;
    if (id && V.dimensions().some((d) => d.id === id)) V.startWitness(id);
  },
  "m-materials": () => openMaterials(),
  "m-linestyles": () => openLineStyles(),
  "m-globals": () => openGlobalParams(),
  "m-params": () => ProjParams.open(),
  symbol: () => Symbols.start(false),
  "import-image": () => Images.start(),
  north: () => Symbols.start("north"),
  "scale-bar": () => Symbols.start("scale_bar"),
  // Manage > Shared Parameters: the shared parameter file, the same box as the family editor's
  "m-shared": () => FamModel.sharedParams(),
  "v-draft": () => newDraftingView(),
  "v-legend": () => newDraftingView("legend"),
  "v-keylegend": () => newKeynoteLegend(),
  // Annotate > Component: in a legend, Legend Component (detail components are not built yet)
  "det-comp": () => startLegendComponent(),
  // View > 3D View: the default {3D} view (made again when it has been deleted)
  "v-3d": async () => { const r = await run("default_3d_view", {}); if (!r) return; if (r.made) await refresh(); await openView("3d", r.id); },
  "m-lineweights": () => openLineWeights(),
  "m-linepatterns": () => openPatterns("line"),
  "m-fillpatterns": () => openPatterns("fill"),
  "v-template": () => Templates.manage(),
  "v-shortcuts": () => Shortcuts.open(),
  "v-camera": () => startCamera(),
  "v-scopebox": () => startScopeBox(),
  "v-matchline": () => startMatchline(),
  "v-viewref": () => startViewRef(),
  "v-dup": () => duplicateView(),
  "v-dup-detail": () => duplicateView(curView(), "with_detailing"),
  "v-dup-dep": () => { const v = curView(); if (v && !canHaveDependents(v)) { setPrompt("Only plan views can have dependent views so far.", true); return; } duplicateView(v, "dependent"); },
  "v-floorplan": () => newPlanDialog("floor_plan"),
  "v-ceilingplan": () => newPlanDialog("ceiling_plan"),
  "open-log": async () => {
    if (!Backend.isDesktop) { setPrompt("The log file belongs to the desktop app. A browser keeps page errors in its console.", true); return; }
    const dir = await run("open_log_folder");
    if (dir) setPrompt(`Log folder: ${dir}`);
  },
};

// New Plan (View > Plan Views): pick a view type, the levels and the scale. With "Do not duplicate existing views"
// the list holds only the levels that have no plan of this kind yet.
function newPlanDialog(kind) {
  const types = (app.info.view_types || []).filter((t) => t.view_kind === kind);
  const what = kind === "ceiling_plan" ? "Reflected Ceiling Plan" : "Floor Plan";
  openModal(`New ${what}`, (body, foot, close) => {
    const row = (label, ctl) => { const r = document.createElement("div"); r.className = "new-row"; const l = document.createElement("span"); l.textContent = label; r.append(l, ctl); return r; };
    const ts = document.createElement("select");
    types.forEach((t) => ts.add(new Option(t.name, t.id)));
    const list = document.createElement("div"); list.className = "np-levels";
    const skip = document.createElement("input"); skip.type = "checkbox"; skip.checked = true;
    const skipL = document.createElement("label"); skipL.append(skip, " Do not duplicate existing views");
    const scale = document.createElement("select");
    [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000].forEach((n) => scale.add(new Option(`1 : ${n}`, n, false, n === 100)));
    const msg = document.createElement("div"); msg.className = "modal-msg";
    body.append(row("Type", ts), document.createTextNode("Select one or more levels for new views."), list, skipL, row("Scale", scale), msg);
    const picked = new Set();
    let last = null;
    const levels = [...app.info.levels].sort((a, b) => a.elevation_mm - b.elevation_mm);
    const has = (l) => app.info.views.some((v) => v.view_kind === kind && v.level_id === l.id);
    const draw = () => {
      list.replaceChildren();
      const shown = levels.filter((l) => !skip.checked || !has(l));
      for (const l of shown) {
        const d = document.createElement("div");
        d.textContent = l.name + (has(l) ? "  (has a plan)" : "");
        d.classList.toggle("on", picked.has(l.id)); d.classList.toggle("has", has(l));
        d.onclick = (e) => {
          if (e.shiftKey && last != null) {
            const ids = shown.map((x) => x.id), a = ids.indexOf(last), b = ids.indexOf(l.id);
            ids.slice(Math.min(a, b), Math.max(a, b) + 1).forEach((i) => picked.add(i));
          } else if (e.ctrlKey || e.metaKey) { picked.has(l.id) ? picked.delete(l.id) : picked.add(l.id); }
          else { picked.clear(); picked.add(l.id); }
          last = l.id; draw();
        };
        list.append(d);
      }
      if (!shown.length) { const n = document.createElement("div"); n.textContent = "Every level has a plan of this kind."; n.className = "has"; list.append(n); }
    };
    skip.onchange = () => { if (skip.checked) for (const l of levels) if (has(l)) picked.delete(l.id); draw(); };
    draw();
    const ok = async () => {
      if (!picked.size) { msg.textContent = "Select a level."; return; }
      try {
        const r = await Backend.call("create_plan_views", { view_type: Number(ts.value), levels: [...picked], skip_existing: skip.checked, scale: Number(scale.value) });
        close(); await refresh();
        const id = r.ids[r.ids.length - 1];
        if (id != null) openView("plan", id);
        setPrompt(`Made ${r.ids.length} ${what.toLowerCase()}${r.ids.length === 1 ? "" : "s"}.`);
      } catch (e) { msg.textContent = String(e.message || e); }
    };
    foot.append(button("Cancel", close), button("OK", ok, true));
  });
}

// Elements whose boundary can be edited, by category: the button's name says which. Ceilings and
// openings join this table when they are built on the same sketch session.
const BOUNDARY_EDITORS = {
  Floors: { label: "Edit Floor Boundary", run: (id) => startFloorSketch(id) },
  Roofs: { label: "Edit Roof Footprint", run: (id) => startRoofSketch(id) },
  Ceilings: { label: "Edit Boundary", run: (id) => Ceilings.startSketch(id) },
  Topography: { label: "Edit Boundary", run: (id) => Topo.startSketch(id) },
  "Detail Items": { label: "Edit Boundary", run: (id) => startRegionSketch(null, id) },
};
function editBoundaryTarget() {
  if (app.selection.length !== 1) return null;
  if (app.view.kind === "sheet") {
    const id = app.selection[0];
    return SheetView.regions().some((r) => r.id === id) ? { label: "Edit Boundary", run: () => startRegionSketch(null, id) } : null;
  }
  if (app.view.kind === "elevation") {
    const id = app.selection[0];
    return Elev.regions().some((r) => r.id === id) ? { label: "Edit Boundary", run: () => startRegionSketch(null, id) } : null;
  }
  if (app.view.kind !== "plan") return null;
  const info = Plan.selectionInfo();
  for (const [cat, ed] of Object.entries(BOUNDARY_EDITORS)) {
    // fascias and gutters are in Roofs too but have no footprint
    if (info[cat] && info[cat].length === 1 && !["roofsweep", "soffit"].includes(Plan.kindOf(info[cat][0])) && !(app.info.extruded_roofs || []).includes(info[cat][0])) { const id = info[cat][0]; return { label: ed.label, run: () => ed.run(id) }; }
  }
  return null;
}
// the view text notes are placed and picked in: a plan, or an elevation or section
const noteView = () => (app.view.kind === "elevation" ? Elev : app.view.kind === "plan" ? Plan : app.view.kind === "sheet" ? SheetView : null);
// the text notes selected in the view's Select tool, and the one when it is the whole selection
const selectedNotes = () => { const V = noteView(); return V && V.tool === "select" ? V.textNotes().filter((n) => app.selection.includes(n.id)) : []; };
const selectedNote = () => { const s = selectedNotes(); return s.length === 1 && app.selection.length === 1 ? s[0] : null; };
// the one section selected in a plan, if that is the selection
const selectedSection = () => (app.view.kind === "plan" && app.selection.length === 1 ? Plan.sections().find((s) => s.id === app.selection[0]) : null);

// A Modify button is greyed out when this document or view has nothing for it to do. The button stays in
// place, so the tab keeps the same groups and order in every view.
function modifyEnabled(id) {
  if (!id) return false;
  if (app.doc === "project" && Sketch.active && SKETCH_MODIFY[id]) return true;
  if (!commandFor(id)) return false;
  if (app.doc === "family") {
    const st = FamModel._state && FamModel._state();
    if (!st) return false;
    if (["f-select", "f-props", "f-load", "f-loadclose"].includes(id)) return true;
    // with a sketch open the tab's tools work on the sketch lines
    if (st.sk) return !!FamModel.sketchModify[id];
    if (["f-tr", "f-ts", "f-tm", "f-sp"].includes(id)) return false;
    if (id === "f-del") return !!st.sel || !!st.editing;
    if (st.editing) return id === "f-align";
    // every 2D view takes the Modify tools (they work in the view they are picked in); the 3D view only selects
    return st.view !== "3d";
  }
  if (app.doc === "annotation") {
    const st = AnnModel._state && AnnModel._state();
    if (!st) return false;
    if (["a-select", "a-props", "a-load", "a-loadclose"].includes(id)) return true;
    if (id === "a-del") return !!(st.sel || (AnnModel._sketch && AnnModel._sketch.active));
    // with lines or a boundary being drawn the tab's tools work on them
    if (AnnModel._sketch && AnnModel._sketch.active) return !!AnnModel.sketchModify[id];
    return false;
  }
  if (["sel", "props", "v-vg"].includes(id)) return true;
  if (id === "sel-box") return app.selection.length > 0 && ["plan", "elevation", "3d"].includes(app.view.kind);
  if (["join-geom", "join-switch", "unjoin-geom"].includes(id)) return !Sketch.active && ["plan", "elevation", "3d"].includes(app.view.kind);
  if (id.startsWith("paste") || ["clip-copy", "clip-cut", "match-type"].includes(id)) return !Sketch.active && Clip.enabled(id);
  if (id.startsWith("temp-") || ["hide-el", "hide-cat", "reveal", "override-el", "override-cat"].includes(id)) return !Sketch.active && Hide.enabled(id);
  if (Sketch.active) return id === "sel" || id === "del" || !!SKETCH_MODIFY[id];
  if (id === "gp") return app.selection.length > 0 && !app.groupEdit && app.view.kind !== "schedule";
  if (app.view.kind === "elevation") {
    if (id === "del") return app.selection.length > 0;
    return ["mv", "cp", "al", "ar"].includes(id);
  }
  // the 3D view moves, copies and turns the selection on the level plane
  if (app.view.kind === "3d" && ["mv", "cp", "ro", "mi", "mi-draw", "ar"].includes(id)) return app.selection.length > 0;
  if(app.view.kind==="sheet"&&["mv","cp","ro","mi-draw","pin","unpin"].includes(id))return Revisions.canEditSheet();
  if (app.view.kind !== "plan") return id === "del" && app.selection.length > 0;
  if (id === "del") return app.selection.length > 0;
  // a Modify tool picked while another tool runs takes over from it, as it always has
  return ["mv", "cp", "ro", "mi", "mi-pick", "mi-draw", "of", "tr", "al", "ar", "pin", "unpin", "wjoin", "me"].includes(id);
}

// Recompute the Modify tab's disabled buttons and the suffix on its tab name after a selection or tool changes.
function syncModifyButtons(c = currentContext()) {
  syncTabLabels(c);
  document.querySelectorAll("#ribbon button.cmd[data-mid]").forEach((b) => {
    const subs = b.dataset.subs ? b.dataset.subs.split("|") : null;
    const on = subs ? subs.some((id) => modifyEnabled(id)) : modifyEnabled(b.dataset.mid);
    b.disabled = !on;
    b.title = b.dataset.tip + (on ? "" : b.dataset.why || " (not available here)");
  });
}

// The tab name carries the tool while one is active: Modify | Extrusion, Modify | Place Wall, Modify | Text Notes.
function modifyTabLabel(c = currentContext()) {
  return c && c.title ? `Modify | ${c.title}` : "Modify";
}
function syncTabLabels(c) {
  document.querySelectorAll("#tabs button").forEach((b) => {
    const name = b.dataset.tab;
    const label = name === "Modify" ? modifyTabLabel(c) : name;
    if (b.textContent !== label) b.textContent = label;
  });
}

// The ribbon and its commands belong to the document showing: the project's, the family editor's, or an annotation family's
const ribbonSet = () => (app.doc === "family" ? FAM_RIBBON : app.doc === "annotation" ? ANN_RIBBON : RIBBON);
// In a drafting view only what draws in it, edits it, or manages the project runs; a model tool asks for a plan first
const DRAFTING_OK = new Set(["det-line", "det-insulation", "symbol", "north", "scale-bar", "import-image", "text", "text-lead-l", "text-lead-r", "text-arc-l", "text-arc-r", "text-lead-rm", "det-filled", "det-masking",
  "edit-boundary", "det-revcloud", "tag-revision", "mi-pick", "mi-draw", "del", "mv", "cp", "ro", "mi", "of", "tr", "al", "me", "ar", "gp", "det-group",
  "pin", "unpin", "det-comp", "clip-copy", "clip-cut", "paste", "paste-same", "paste-current", "match-type", "create-similar", "reveal", "show-wp", "export",
  "export-ifc", "open-ifc", "import-ifc", "project-info", "load-family", "open-log"]);
const draftingOk = (id) => DRAFTING_OK.has(id) || (/^(m-|temp-|hide-|override-|v-)/.test(id) && !["v-elev", "v-section", "v-callout", "m-addset", "m-pickedit"].includes(id));
const projectCommand = (id) => {
  const f = COMMANDS[id];
  if (!f || !inDrafting() || draftingOk(id)) return f;
  return async (...a) => { if (await ensurePlan("That tool", {})) f(...a); };
};
const commandFor = (id) => (app.doc === "family" ? FamModel.commands[id] : app.doc === "annotation" ? AnnModel.commands[id] : projectCommand(id));

// The constant Modify tab: every document has one, and whatever the active tool, selection or sketch adds
// is drawn after the tab's own panels on a tinted background. There are no contextual tabs.
function currentContext() {
  if (app.doc === "family") return FamModel.context();
  if (app.doc === "annotation") return AnnModel.context();
  if (Sketch.active) return sketchContext();
  if (app.view.kind === "plan" && Plan.tool === "wall") return wallContext();
  if (app.view.kind === "plan" && (Plan.tool === "component" || Plan.tool === "hosted")) return componentContext();
  if (app.view.kind === "plan" && (Plan.tool === "room" || Plan.tool === "roomtag")) return Spatial.context();
  if (app.view.kind === "plan" && Plan.tool === "ceiling") return Ceilings.context();
  if (app.view.kind === "plan" && Plan.tool === "stair") return Stairs.context();
  if (app.view.kind === "plan" && Plan.tool === "railingstair") return Railings.context();
  if (app.view.kind === "plan" && Plan.tool === "railinghost") return Railings.hostContext();
  if (app.view.kind === "plan" && Plan.tool === "attachtop") return { auto: true, key: "attachtop", title: "Attach Top", groups: [{ label: "Mode", items: [{ label: "Cancel", ico: "\u2715", big: true, onclick: () => { attachFor = null; Plan.setTool("select"); updateRibbonContext(); setPrompt(""); } }] }] };
  if (app.view.kind === "plan" && Plan.tool === "ramp") return Ramps.context();
  if (app.view.kind === "plan" && ["area", "areatag", "areaboundary"].includes(Plan.tool)) return Areas.context();
  if (app.view.kind === "plan" && Plan.tool === "colorlegend") return ColorFill.context();
  if (app.view.kind === "plan" && Plan.tool === "paste") return Clip.context();
  if (app.view.kind === "plan" && Plan.tool === "matchtype") return Clip.matchContext();
  const rh = Hide.context();
  if (rh) return rh;
  const cf = ColorFill.selectionContext();
  if (cf) return cf;
  const ss = Stairs.selectionContext();
  if (ss) return ss;
  const rs = Railings.selectionContext();
  if (rs) return rs;
  const ms = Ramps.selectionContext();
  if (ms) return ms;
  const cs = Ceilings.selectionContext();
  if (cs) return cs;
  const sfs = Soffits.selectionContext();
  if (sfs) return sfs;
  const shs = Shafts.selectionContext();
  if (shs) return shs;
  const ts = Topo.selectionContext();
  if (ts) return ts;
  const pc = PropLines.selectionContext();
  if (pc) return pc;
  const cadc = Cad.selectionContext();
  if (cadc) return cadc;
  const stc = Structure.selectionContext();
  if (stc) return stc;
  const trc = Traffic.selectionContext();
  if (trc) return trc;
  // Tag by Category, and Place Door / Place Window with Tag on Placement, in a plan or an elevation
  const tv = app.view.kind === "plan" ? Plan : app.view.kind === "elevation" ? Elev : null;
  if (tv && tv.tool === "tag") return Tags.context();
  if (tv && (tv.tool === "door" || tv.tool === "window")) return { auto: true, key: `place:${tv.tool}`, title: tv.tool === "door" ? "Place Door" : "Place Window", groups: [
    { label: "Mode", items: [{ label: "Modify", ico: "Se", big: true, onclick: () => tv.setTool("select") }] }, ...Tags.placementGroups()] };
  const cc = curtainContext();
  if (cc) return cc;
  const ac = arrayContext();
  if (ac) return ac;
  const gc = groupContext();
  if (gc) return gc;
  // a selection that can do something of its own adds one panel after the tab's own (a floor or roof boundary,
  // a section's split); the tab keeps the same groups before it
  const fs = FloorShape.selectionContext();
  if (fs) return fs;
  const rfs = RoofShape.selectionContext();
  if (rfs) return rfs;
  // one fascia or gutter selected: Add/Remove Segments picks roof edges onto it or off it
  if (app.view.kind === "plan" && Plan.tool === "select" && app.selection.length === 1 && Plan.kindOf(app.selection[0]) === "roofsweep") {
    const id = app.selection[0];
    return { auto: true, key: `roofsweep:${id}`, title: "Fascias and Gutters", groups: [
      { label: "Profile", items: [{ label: "Add/Remove Segments", icon: "editBoundary", big: true, onclick: () => startRoofSweepSegments(id) }] } ] };
  }
  // a member of a stacked wall selected: Break Up turns its walls into walls of their own
  if (app.view.kind === "plan" && Plan.tool === "select" && app.selection.length === 1 && Plan.stackOf(app.selection[0]) != null) {
    const id = app.selection[0];
    return { auto: true, key: `stack:${id}`, title: "Walls", groups: [
      { label: "Stacked Wall", items: [{ label: "Break Up", icon: "splitSegment", big: true, onclick: () => breakUpStack(id) }] } ] };
  }
  // a roof by extrusion: Edit Profile reopens its profile in a view parallel to it
  const rx = roofExtTarget();
  if (rx != null) return { auto: true, key: `roofext:${rx}`, title: "Roofs", groups: [
    { label: "Mode", items: [{ label: "Edit Profile", icon: "editProfile", big: true, onclick: () => startRoofExtrusionEdit(rx) }] } ] };
  const b = editBoundaryTarget();
  if (b) return { auto: true, key: `boundary:${b.label}:${app.selection[0]}`, title: b.label.replace(/^Edit /, ""), groups: [
    { label: "Mode", items: [{ label: b.label, icon: "editBoundary", onclick: b.run }] } ] };
  // a selected revision cloud: Edit Sketch reopens its boundary
  const cloud = Revisions.selectedCloud();
  if (cloud) return { auto: true, key: `revcloud:${cloud}`, title: "Revision Clouds", groups: [
    { label: "Mode", items: [{ label: "Edit Sketch", icon: "editBoundary", onclick: () => Revisions.start(cloud) }] } ] };
  const pt = profileTarget();
  const at = attachTargets();
  const attachItems = at ? [
    { label: "Attach Top", icon: "attachTop", big: true, onclick: () => startAttachTop(at.ids) },
    ...(at.attached ? [{ label: "Detach Top", icon: "detachTop", big: true, onclick: () => detachTop(at.ids) }] : []),
  ] : [];
  if (pt) return { auto: true, key: `profile:${pt.id}:${pt.profiled}:${at && at.attached}`, title: "Walls", groups: [
    { label: "Mode", items: [
      { label: "Edit Profile", icon: "editProfile", big: true, onclick: () => startProfileSketch(pt.id) },
      ...(pt.profiled ? [{ label: "Reset Profile", icon: "resetProfile", big: true, onclick: () => resetProfile(pt.id) }] : []),
    ] },
    ...(attachItems.length ? [{ label: "Modify Wall", items: attachItems }] : []),
  ] };
  if (at) return { auto: true, key: `attach:${at.ids.join(",")}:${at.attached}`, title: "Walls", groups: [{ label: "Modify Wall", items: attachItems }] };
  const sec = selectedSection();
  if (sec && !sec.pinned) return { auto: true, key: `section:${sec.id}`, title: "Section", groups: [
    { label: "Section", items: [{ label: "Split Segment", ico: "Sl", onclick: () => runCommand("split-segment") }] } ] };
  // a selected dimension adds Edit Witness Lines, and the tab takes its name
  const DV = app.view.kind === "plan" ? Plan : app.view.kind === "elevation" ? Elev : null;
  if (DV && DV.tool === "select" && app.selection.length === 1) {
    const dim = DV.dimensions().find((d) => d.id === app.selection[0] && !d.round);
    if (dim) return { auto: true, key: `dim:${dim.id}`, title: "Dimensions", groups: [
      { label: "Label Dimension", items: [{ label: dim.segments.some((s) => s.param != null) ? "Change Label" : "Label", icon: "label", big: true, onclick: () => labelDimension(dim) }] },
      { label: "Witness Lines", items: [{ label: "Edit Witness Lines", icon: "editWitness", onclick: () => runCommand("edit-witness") }] } ] };
  }
  const tc = textContext();
  if (tc) return tc;
  // anything selected brings the Modify tab forward, with nothing added to it
  if (app.selection.length && !viewerBusy()) return { auto: true, key: "selection", title: "", groups: [] };
  return null;
}

// a tool or sketch is running in the open view
function emptySelectionClick(hadSelection) {
  if (hadSelection) return;
  const first = Object.keys(ribbonSet())[0];
  app.returnTab[app.doc] = null;
  selectTab(first);
}

function viewerBusy() {
  if (Sketch.active) return true;
  if (app.view.kind === "plan") return Plan.tool !== "select";
  if (app.view.kind === "elevation") return Elev.tool !== "select";
  if (app.view.kind === "sheet") return SheetView.tool !== "select";
  return false;
}

// Label Dimension: one segment takes a global parameter here; a chain is labelled segment by segment in Properties
async function labelDimension(dim) {
  if (dim.segments.length > 1) { setPrompt("Label each segment in Properties (Label, segment 1, 2 ...).", false); return; }
  const g = await pickGlobal("Label with Global Parameter", "length", dim.segments[0].param ?? null, true);
  if (g === undefined) return;
  if (await run("label_dimension", { id: dim.id, segment: 0, param: g })) { await refresh(); renderProperties(); }
}

// A context appears, changes or goes. One appearing brings the Modify tab forward and remembers the tab the person
// was on; when it goes, that tab comes back (unless the person picked a tab themselves in between). While the Modify
// tab shows, its added panels are drawn again on every call, so they follow the selection and the tool's own state
// (a dimension's lock, Axis Line, the line style of the selected lines).
let ribbonBusy = false;
function updateRibbonContext(activate) {
  // drawing a tab can reach here again (a selection kept in step); one pass is enough
  if (ribbonBusy) return;
  ribbonBusy = true;
  try {
    const c = currentContext();
    const sig = c ? `${app.doc}:${c.key || c.title || "context"}` : "";
    const fresh = sig !== app.ctxSig;
    app.ctxSig = sig;
    // a context that came from a selection: when it goes (Esc, a click on nothing) the Modify tab stays, and a
    // second Esc goes to the first tab
    const wasSel = app.ctxFromSel;
    app.ctxFromSel = !!c && !viewerBusy();
    const doc = app.doc, showing = app.ribbonTab[doc];
    if (c && showing !== "Modify" && (activate || (c.auto && fresh))) { app.returnTab[doc] = showing; selectTab("Modify", c); return; }
    if (!c && fresh && showing === "Modify" && app.returnTab[doc] && !wasSel) { const back = app.returnTab[doc]; app.returnTab[doc] = null; selectTab(back, c); return; }
    if (showing === "Modify") drawTab("Modify", c);
    syncModifyButtons(c);
  } finally {
    ribbonBusy = false;
  }
}
// The family and annotation editors call this after a selection or a tool changes.
const renderFamContext = (activate) => updateRibbonContext(activate);

function renderTabs() {
  const tabs = $("#tabs");
  tabs.replaceChildren();
  Object.keys(ribbonSet()).forEach((name) => {
    const b = document.createElement("button");
    b.dataset.tab = name;
    b.textContent = name === "Modify" ? modifyTabLabel() : name;
    // a tab picked by hand stays: nothing jumps back to an earlier one when the tool ends
    b.onclick = () => { app.returnTab[app.doc] = null; selectTab(name); };
    tabs.appendChild(b);
  });
  selectTab(app.ribbonTab[app.doc]);
}

// One panel of a ribbon tab: base items carry a command id, context items carry their own handlers.
// Tool panels are icon-only (the name is the tooltip), and everything a tool adds goes after the tab's own
// panels, never before them.
function groupNode(g, isContext, isModify) {
  const grp = el("div", { className: "group" + (g.label === "Family Editor" ? " fam-editor" : "") });
  const items = el("div", { className: "items" });
  if (isModify && g.label === "Modify") {
    const primary = el("div", { className: "modify-primary" }), secondary = el("div", { className: "modify-secondary" });
    for (const it of g.items) (it.secondary ? secondary : primary).append(cmdButton(it, !!it.secondary));
    items.append(primary, secondary);
    grp.append(items, el("div", { className: "label", textContent: g.label }));
    return grp;
  }
  let stack = null;
  for (const it of g.items) {
    if (it.node) {
      if (it.big) { stack = null; items.append(it.node); }
      else {
        if (!stack || stack.children.length >= 3 || it.brk) { stack = el("div", { className: "stack" }); items.append(stack); }
        stack.append(it.node);
      }
      continue;
    }
    // `brk` starts a new column of small buttons; `iconOnly` shows the icon with the name as its tooltip
    const extra = [it.iconOnly ? "icon-only" : "", it.cls || ""].filter(Boolean).join(" ");
    if (isContext) {
      // a tool's buttons need no text: the icon and its tooltip carry the name. Big ones (Finish, Cancel, a mode) keep
      // their large icon; the rest stack three to a column. A selected element's panels (`labelled`) name their
      // buttons, as the Modify tab of a selection does; `menu` makes a drop-down of its own buttons.
      const cls = extra + (g.labelled || it.labelled ? "" : " icon-only");
      const node = it.menu ? ctxMenuButton(it, !it.big, cls) : sketchButton(it, !it.big, it.onclick, it.on, cls);
      if (it.disabled) node.disabled = true;
      if (it.big) { stack = null; items.append(node); continue; }
      if (!stack || stack.children.length >= 3 || it.brk) { stack = el("div", { className: "stack" }); items.append(stack); }
      stack.append(node);
    } else {
      if (it.big) { stack = null; items.append(cmdButton(it, false)); continue; }
      if (!stack || stack.children.length >= 3) { stack = el("div", { className: "stack" }); items.append(stack); }
      stack.append(cmdButton(it, true));
    }
  }
  grp.append(items, el("div", { className: "label", textContent: g.label }));
  return grp;
}

// A family document keeps its Family Editor group at the end of every tab, after whatever the tab adds.
const docTailGroup = () => (app.doc === "family" ? FAM_EDITOR_GROUP : app.doc === "annotation" ? ANN_EDITOR_GROUP : null);

// The tab's own panels, then whatever the active tool adds (tinted), then the family document's own group.
function drawTab(name, ctx) {
  const ribbon = $("#ribbon");
  ribbon.replaceChildren();
  for (const g of ribbonSet()[name] || []) ribbon.append(groupNode(g, false, name === "Modify"));
  const c = name !== "Modify" ? null : ctx !== undefined ? ctx : currentContext();
  if (c && c.groups && c.groups.length) {
    const box = el("div", { className: "ctx" });
    for (const g of c.groups) box.append(groupNode(g, true));
    ribbon.append(box);
  }
  const tail = docTailGroup();
  if (tail) ribbon.append(groupNode(tail, false));
  // the family documents mark their running tool and toggles on the new buttons
  if (app.doc === "family") FamModel.syncRibbon(); else if (app.doc === "annotation") AnnModel.syncRibbon();
}

// Switch between the project and the family open in the family editor (each keeps its own ribbon tab)
function setDoc(kind) {
  if (app.doc === kind) return;
  app.doc = kind;
  // model and annotation families share the family document shell; an annotation family has a canvas of its own
  $("#app").classList.toggle("fam", kind !== "project");
  $("#app").classList.toggle("ann", kind === "annotation");
  renderTabs();
  if (kind === "project") { updateTitle(); setPrompt("Ready."); }
  renderDocTabs();
}
function renderDocTabs() {
  const bar = $("#doc-tabs");
  const fam = FamModel.docInfo(), ann = AnnModel.docInfo();
  bar.hidden = !fam && !ann;
  if (!fam && !ann) { bar.replaceChildren(); return; }
  const name = app.info && app.info.path ? app.info.path.split(/[\\/]/).pop() : "Untitled";
  const mk = (label, active, onclick, onclose) => {
    const t = el("div", { className: "dtab" + (active ? " active" : ""), title: label }, [el("span", { textContent: label })]);
    t.onclick = onclick;
    if (onclose) { const x = el("span", { className: "x", textContent: "\u00d7", title: "Close" }); x.onclick = (e) => { e.stopPropagation(); onclose(); }; t.append(x); }
    return t;
  };
  bar.replaceChildren(
    mk(name, app.doc === "project", () => setDoc("project")),
    ...(fam ? [mk(`Family: ${fam.name}${fam.dirty ? " *" : ""}`, app.doc === "family", () => FamModel.activate(), () => FamModel.close())] : []),
    ...(ann ? [mk(`Family: ${ann.name}${ann.dirty ? " *" : ""}`, app.doc === "annotation", () => AnnModel.activate(), () => AnnModel.close())] : []),
  );
}

// While a sketch is open nothing else is editable: the ribbon's Modify tools act on the sketch lines instead,
// and every other command waits for Finish or Cancel.
const SKETCH_MODIFY = { sel: "select", mv: "move", cp: "copy", ro: "rotate", mi: "mirror", "mi-pick": "mirror", "mi-draw": "mirror", of: "offset", tr: "trim_corner", ts: "trim_single", tm: "trim_single", sp: "split", al: "align" };
function runCommand(id, e) {
  // another command ends Join Geometry
  if (JoinTool.active && !["join-geom", "join-switch", "unjoin-geom"].includes(id)) JoinTool.stop();
  if (Sketch.active) {
    if (SKETCH_MODIFY[id]) {
      if (id === "mi-pick" || id === "mi-draw") Sketch.setOpts({ mirrorMode: id === "mi-pick" ? "pick" : "draw" });
      if (id === "ts" || id === "tm") Sketch.setOpts({ multiple: id === "tm" });
      Sketch.setTool(SKETCH_MODIFY[id]); renderSketchRibbon(); return;
    }
    // showing or hiding the Properties palette leaves the sketch as it is
    if (id === "props") { toggleProperties(); return; }
    // Delete takes the selected lines out at once, or with none selected waits for a click on one
    if (id === "del") { if (Sketch.selectedCount) Sketch.key({ key: "Delete", preventDefault() {} }); else { Sketch.setTool("delete"); renderSketchRibbon(); } return; }
    // Detail Line has no Finish: another command leaves it (its lines are already in the model)
    if (Sketch.kind === "detail") {
      if (id === (app.lineSession === "model" ? "model-line" : "det-line")) { Sketch.setTool("line"); return; }
      leaveDetailLines().then(() => { const f = commandFor(id); if (f) f(e); });
      return;
    }
    setPrompt("Finish or cancel the sketch first.", true);
    return;
  }
  const f = commandFor(id);
  return f ? f(e) : undefined;
}

// A ribbon item's command in the document showing: a canonical Modify item names one per document.
const ribbonItemId = (item) => (item.ids ? item.ids[app.doc] || null : item.id);
const commandInDoc = (doc, id) => (doc === "project" ? COMMANDS[id] : doc === "family" ? FamModel.commands[id] : AnnModel.commands[id]);
// Whether the button is built anywhere ("not available here") or has no command yet at all ("not built yet").
const modifyUnavailable = (item) => (item.ids && Object.entries(item.ids).some(([doc, id]) => id && commandInDoc(doc, id)) ? " (not available here)" : " (not built yet)");

// A ribbon drop-down: the button opens a short list of commands under it
function menuButton(item, small) {
  const b = document.createElement("button");
  b.className = "cmd" + (small ? " small" : "") + (item.iconOnly ? " icon-only" : "");
  const subs = (item.menu || []).map(ribbonItemId);
  const first = subs.find(Boolean) || null;
  const canonical = item.ids !== undefined;
  const openable = canonical ? subs.some((id) => modifyEnabled(id)) : true;
  const why = canonical ? modifyUnavailable(item) : "";
  b.dataset.id = first || "";
  if (canonical) { b.dataset.mid = first || ""; b.dataset.subs = subs.map((id) => id || "").join("|"); b.dataset.tip = item.label; b.dataset.why = why; }
  b.disabled = !openable;
  b.title = item.label + (openable ? "" : why);
  const ico = document.createElement("span");
  ico.className = "ico";
  setIcon(ico, item);
  const lab = document.createElement("span");
  lab.textContent = item.label + " \u25BE";
  b.append(ico, lab);
  // an icon-only menu keeps a caret on its corner, since its name is only in the tooltip
  if (item.iconOnly) { const c = document.createElement("span"); c.className = "menu-caret"; c.textContent = "\u25BE"; b.append(c); }
  b.onclick = (e) => {
    if (b.disabled) return;
    e.stopPropagation();
    const open = document.querySelector(".cmd-menu");
    if (open) { const same = open.dataset.for === (b.dataset.id || item.label); open.remove(); if (same) return; }
    const m = document.createElement("div");
    m.className = "cmd-menu";
    m.dataset.for = b.dataset.id || item.label;
    item.menu.forEach((sub, i) => {
      const id = subs[i];
      const it = document.createElement("button");
      it.textContent = sub.label;
      it.disabled = canonical ? !modifyEnabled(id) : !commandFor(id);
      if (!id) it.title = "Not available here";
      it.onclick = (ev) => { ev.stopPropagation(); m.remove(); runCommand(id, ev); };
      m.append(it);
    });
    const r = b.getBoundingClientRect();
    m.style.left = `${r.left}px`;
    m.style.top = `${r.bottom}px`;
    document.body.append(m);
    const away = () => { m.remove(); document.removeEventListener("click", away, true); };
    setTimeout(() => document.addEventListener("click", away, true), 0);
  };
  return b;
}

function cmdButton(item, small) {
  if (item.menu) return menuButton(item, small);
  const b = document.createElement("button");
  b.className = "cmd" + (small ? " small" : "") + (item.iconOnly ? " icon-only" : "");
  const canonical = item.ids !== undefined;
  const id = ribbonItemId(item);
  const on = canonical ? modifyEnabled(id) : !!commandFor(id);
  const why = canonical ? modifyUnavailable(item) : " (not built yet)";
  b.disabled = !on;
  b.title = item.label + (on ? "" : why);
  b.dataset.id = id || "";
  if (canonical) { b.dataset.mid = id || ""; b.dataset.tip = item.label; b.dataset.why = why; }
  const ico = document.createElement("span");
  ico.className = "ico";
  setIcon(ico, item);
  const lab = document.createElement("span");
  lab.textContent = item.label;
  b.append(ico, lab);
  // attached even while disabled: a selection can enable the button later, and disabled blocks the click anyway
  if (id) b.onclick = (e) => runCommand(id, e);
  return b;
}

function selectTab(name, ctx) {
  const set = ribbonSet();
  if (!set[name]) name = Object.keys(set)[0];
  app.ribbonTab[app.doc] = name;
  document.querySelectorAll("#tabs button").forEach((b) => b.classList.toggle("active", b.dataset.tab === name));
  const c = ctx !== undefined ? ctx : currentContext();
  drawTab(name, c);
  syncModifyButtons(c);
}

// A ribbon wider than the window fits itself in steps (style.css #ribbon.fit-1 to fit-3) rather than scrolling: it
// is checked whenever its buttons change and whenever the window changes size.
function fitRibbon() {
  const r = $("#ribbon");
  r.classList.remove("fit-1", "fit-2", "fit-3");
  for (const level of ["fit-1", "fit-2", "fit-3"]) {
    if (r.scrollWidth <= r.clientWidth + 1) return;
    r.classList.add(level);
  }
}
{
  let pending = false;
  const soon = () => { if (pending) return; pending = true; requestAnimationFrame(() => { pending = false; fitRibbon(); }); };
  new MutationObserver(soon).observe($("#ribbon"), { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden"] });
  new ResizeObserver(soon).observe($("#ribbon"));
}

// ---- project browser -----------------------------------------------------------
const viewById = (id) => app.info.views.find((v) => v.id === id);
const curView = () => viewById(app.view.viewId);
// Levels above the one being drawn on, lowest first. The default wall top is the lowest building storey among them.
function levelsAbove(levelId) {
  const cur = app.info.levels.find((l) => l.id === levelId);
  if (!cur) return [];
  return app.info.levels.filter((l) => l.elevation_mm > cur.elevation_mm + 1e-6).sort((a, b) => a.elevation_mm - b.elevation_mm);
}
// What a new wall gets for its top: { top_level_id, height_mm }. "Unconnected" and a missing level above both use the typed height.
function wallTopParams(levelId) {
  const above = levelsAbove(levelId);
  let top = null;
  if (app.wallTop === "auto") top = above.find((l) => l.building_story) || null;
  else if (app.wallTop !== "unconnected") top = above.find((l) => l.id === app.wallTop) || null;
  return top ? { top_level_id: top.id, top_offset_mm: 0, height_mm: top.elevation_mm - app.info.levels.find((l) => l.id === levelId).elevation_mm } : { height_mm: app.height };
}
// section views are drawn by the elevation viewer
const viewerOf = (k) => (k === "three_d" ? "3d" : k === "elevation" || k === "section" ? "elevation" : k === "schedule" ? "schedule" : "plan");
const curLevelId = () => (curView() && curView().level_id) || app.info.levels[0].id;

function renderTree() {
  const tree = $("#tree");
  const open = new Set([...tree.querySelectorAll("li.node.open > span")].map((s) => s.textContent));
  if (!tree.children.length) ["Views (all)", "Floor Plans", "3D Views", "Elevations", "Sections", "Schedules / Quantities"].forEach((n) => open.add(n));
  tree.replaceChildren();
  const v = app.view;
  const leaf = (name, active, onopen, viewId) => ({ name, active, onopen, viewId });
  // dependent views are listed under their primary view
  const ofKind = (k) => app.info.views.filter((x) => x.view_kind === k && x.parent == null);
  const viewLeaf = (x) => {
    const deps = app.info.views.filter((d) => d.parent === x.id);
    return { ...leaf(x.name, v.viewId === x.id, () => openView(viewerOf(x.view_kind), x.id), x.id), menu: viewMenu(x), ...(deps.length ? { children: deps.map(viewLeaf) } : {}) };
  };
  // a type of a system family (walls, floors and so on) or a loadable one: picked to show it, Type Properties to edit it
  const typeLeaf = (t) => ({ ...leaf(t.name), pick: t.id, menu: [{ label: "Type Properties...", run: () => openTypeProperties(t.id) }] });
  // a kind's views grouped by type: the default type's under the kind's own heading, every other type's under
  // "Floor Plans (Detail Plan)" and so on
  const byType = (k, heading) => {
    const types = (app.info.view_types || []).filter((t) => t.view_kind === k);
    if (types.length < 2) return [{ name: heading, children: ofKind(k).map(viewLeaf) }];
    return types.map((t) => ({ name: t.default ? heading : `${heading} (${t.name})`, children: ofKind(k).filter((x) => x.type_id === t.id).map(viewLeaf) }));
  };
  const nodes = [
    { name: "Views (all)", children: [
      ...byType("floor_plan", "Floor Plans"),
      ...byType("ceiling_plan", "Ceiling Plans"),
      // area plans by area scheme, "Area Plans (Gross Building)"
      ...(app.info.area_schemes || []).map((s) => ({ name: `Area Plans (${s.name})`, children: ofKind("area_plan").filter((x) => x.area_scheme === s.id).map(viewLeaf) })).filter((n) => n.children.length),
      ...byType("three_d", "3D Views"),
      ...byType("elevation", "Elevations"),
      ...byType("section", "Sections"),
      { name: "Drafting Views", menu: [{ label: "New Drafting View...", run: () => newDraftingView() }], children: ofKind("drafting").map(viewLeaf) },
      { name: "Legends", menu: [{ label: "New Legend...", run: () => newDraftingView("legend") }, { label: "New Keynote Legend...", run: () => newKeynoteLegend() }], children: ofKind("legend").map(viewLeaf) },
      { name: "Schedules / Quantities", menu: newScheduleMenu, children: [
        ...ofKind("schedule").map((x) => ({ ...viewLeaf(x), menu: [
          { label: "Open", run: () => openView("schedule", x.id) },
          { label: "Schedule Properties...", run: () => Sched.edit(x.id, "fields") },
          { label: "Duplicate", run: async () => { const r = await run("duplicate_view", { id: x.id }); if (r) { await refresh(); await openView("schedule", r.id); } } },
          { sep: true },
          ...newScheduleMenu,
          { label: "Delete", run: async () => { if ((await askConfirm(`Delete the schedule ${x.name}?`)) && (await run("delete", { ids: [x.id] }))) { if (app.view.viewId === x.id) await openView("plan", app.lastPlanId); await refresh(); } } },
        ] })),
        leaf("Wall and Floor Quantities", v.kind === "schedule" && v.viewId == null, () => openView("schedule", null)),
      ] },
      { name: "Sheets", menu: sheetsMenu(null), children: (() => {
        // the sheet collections with their sheets, then the sheets in none; a placeholder says so
        const sheetLeaf = (s) => ({
          ...leaf(`${s.number} - ${s.name}${s.placeholder ? " (placeholder)" : ""}`, v.kind === "sheet" && v.viewId === s.id, () => openView("sheet", s.id)), pick: s.id,
          menu: [
            { label: "Open", run: () => openView("sheet", s.id) },
            { sep: true },
            { label: "Duplicate Empty Sheet", run: () => duplicateSheet(s, "empty") },
            { label: "Duplicate with Views", run: () => duplicateSheet(s, "with_views") },
            { label: "Duplicate with Views & Detailing", run: () => duplicateSheet(s, "with_detailing") },
            { sep: true },
            ...sheetsMenu(s.collection),
            { label: "Delete", run: () => deleteSheet(s) },
          ],
        });
        const sheets = app.info.sheets || [];
        return [
          ...(app.info.sheet_collections || []).map((c) => ({
            name: c.name,
            menu: [...sheetsMenu(c.id), { sep: true }, { label: "Properties", run: () => { app.selection = [c.id]; renderProperties(); } }, { label: "Delete Collection", run: () => deleteCollection(c) }],
            children: sheets.filter((s) => s.collection === c.id).map(sheetLeaf),
          })),
          ...sheets.filter((s) => s.collection == null).map(sheetLeaf),
        ];
      })() },
    ] },
    { name: "Families", children: (() => {
      // every category that has a family, in name order, with the system families among them
      const byCat = new Map();
      for (const f of app.info.families) {
        if (!byCat.has(f.category)) byCat.set(f.category, []);
        const types = app.info.family_types.filter((t) => t.family_id === f.id).map((t) => ({ ...typeLeaf(t), onopen: () => openTypeProperties(t.id) }));
        byCat.get(f.category).push({ name: f.name, children: types, menu: familyMenu(f), pick: f.id });
      }
      // level heads, elevation marks and section marks are annotation families: Edit opens them as documents
      if (app.info.annotation_families.length) byCat.set("Annotation Symbols", app.info.annotation_families.map((f) => ({ name: f.name, title: f.category, onopen: () => AnnModel.open(f.id), menu: annotationMenu(f), pick: f.id })));
      byCat.set("Floors", [{ name: "Floor", children: app.info.floor_types.map(typeLeaf) }]);
      if ((app.info.ceiling_types || []).length) byCat.set("Ceilings", [{ name: "Compound Ceiling", children: app.info.ceiling_types.map(typeLeaf) }]);
      if ((app.info.toposolid_types || []).length) byCat.set("Topography", [{ name: "Toposolid", children: app.info.toposolid_types.map(typeLeaf) }]);
      byCat.set("Roofs", [{ name: "Basic Roof", children: app.info.roof_types.map(typeLeaf) }, ...((app.info.soffit_types || []).length ? [{ name: "Roof Soffit", children: app.info.soffit_types.map(typeLeaf) }] : [])]);
      byCat.set("Walls", [{ name: "Basic Wall", children: app.info.wall_types.filter((t) => !t.stacked).map(typeLeaf) }, ...(app.info.wall_types.some((t) => t.stacked) ? [{ name: "Stacked Wall", children: app.info.wall_types.filter((t) => t.stacked).map(typeLeaf) }] : [])]);
      if ((app.info.stair_types || []).length) byCat.set("Stairs", [{ name: "Stair", children: app.info.stair_types.map(typeLeaf) }]);
      if ((app.info.railing_types || []).length) byCat.set("Railings", [{ name: "Railing", children: app.info.railing_types.map(typeLeaf) }]);
      if ((app.info.ramp_types || []).length) byCat.set("Ramps", [{ name: "Ramp", children: app.info.ramp_types.map(typeLeaf) }]);
      return [...byCat.entries()].sort((a, b) => a[0].localeCompare(b[0])).map(([cat, fams]) => ({ name: cat, children: fams.sort((a, b) => a.name.localeCompare(b.name)) }));
    })() },
    { name: "View Templates", children: app.info.view_templates.map((t) => ({ ...leaf(t.name), pick: t.id })) },
    { name: "Groups", children: [] },
    { name: "Links", children: [] },
  ];
  // one click picks a view, sheet, family or type and shows its Properties without opening it; right-click picks it
  // too, then shows its menu
  const pickOf = (n) => (n.pick != null ? n.pick : n.viewId != null ? n.viewId : null);
  const pickIt = (id) => { app.browserSel = id; app.selection = []; Plan.setSelection([]); Elev.setSelection([]); app.vp?.setSelection([]); renderTree(); renderProperties(); updateRibbonContext(); };
  const build = (list, parent) => {
    for (const n of list) {
      const li = document.createElement("li");
      const span = document.createElement("span");
      span.textContent = n.name;
      if (n.title) span.title = n.title;
      const pk = pickOf(n);
      if (pk != null && pk === app.browserSel) li.classList.add("picked");
      span.oncontextmenu = (e) => {
        e.preventDefault();
        if (pk != null && pk !== app.browserSel) pickIt(pk);
        if (n.menu) showMenu(e.clientX, e.clientY, n.menu);
      };
      li.appendChild(span);
      if (n.children) {
        if (n.children.length) {
          li.classList.add("node");
          if (open.has(n.name)) li.classList.add("open");
          span.onclick = () => { li.classList.toggle("open"); if (pk != null) pickIt(pk); };
          // a primary view with dependents under it still opens on a double click
          if (n.onopen) { span.ondblclick = (e) => { e.stopPropagation(); n.onopen(); }; if (n.active) li.classList.add("sel"); }
          const ul = document.createElement("ul");
          build(n.children, ul);
          li.appendChild(ul);
        }
      } else {
        if (n.active) li.classList.add("sel");
        if (n.onopen) span.ondblclick = n.onopen;
        // a view can be dragged onto an open sheet
        if (n.viewId != null) { span.draggable = true; span.ondragstart = (e) => { e.dataTransfer.setData("text/x-openarch-view", String(n.viewId)); e.dataTransfer.effectAllowed = "copy"; }; }
        // one click picks the view and shows its Properties without opening it
        if (pk != null) span.onclick = () => pickIt(pk);
      }
      parent.appendChild(li);
    }
  };
  build(nodes, tree);
}

// ---- right-click in a view: what can be done with the selection, and with the view -------------------------------
// The ids drawn in the open plan or elevation (Select All Instances: Visible in View keeps to these)
function idsInView() {
  // a 3D view shows the elements it has meshes for
  if (app.view.kind === "3d") return new Set(app.sceneIds || []);
  const d = app.view.kind === "elevation" ? Elev.viewData?.() : app.view.kind === "sheet" ? SheetView.sheet : Plan.viewData();
  const out = new Set();
  const walk = (v, depth) => {
    if (!v || depth > 2) return;
    if (Array.isArray(v)) { for (const x of v) if (x && typeof x === "object") { if (typeof x.id === "number") out.add(x.id); walk(x.items, depth + 1); } }
    else if (typeof v === "object") for (const k of Object.keys(v)) if (Array.isArray(v[k])) walk(v[k], depth + 1);
  };
  walk(d, 0);
  return out;
}
// Select Previous (Ctrl+Left): the selection before the current one. Every place that sets app.selection goes
// through this setter, so the previous set is kept however the selection changed (a click, Esc, a delete).
{
  let cur = app.selection || [], prev = [];
  const same = (a, b) => a.length === b.length && a.every((x) => b.includes(x));
  Object.defineProperty(app, "selection", {
    get: () => cur,
    set: (v) => { const n = v || []; if (cur.length && !same(cur, n)) prev = cur; cur = n; },
    configurable: true, enumerable: true,
  });
  app.previousSelection = () => prev;
}
async function selectPrevious() {
  const want = app.previousSelection();
  if (!want.length) { setPrompt("There is no earlier selection.", true); return; }
  // what has been deleted since is left out
  const ok = (await Promise.all(want.map(async (id) => { try { await Backend.call("describe", { id }); return id; } catch { return null; } }))).filter((x) => x !== null);
  if (!ok.length) { setPrompt("The earlier selection has been deleted.", true); return; }
  await selectIds(ok);
}
async function selectIds(ids) {
  app.selection = ids; Plan.setSelection(ids); Elev.setSelection?.(ids); app.vp?.setSelection(ids);
  if (app.view.kind === "sheet") SheetView.setSelection(ids);
  if (app.view.kind === "3d") refreshGrips3D();
  Plan.callbacks.select(ids);
  setPrompt(`${ids.length} element${ids.length === 1 ? "" : "s"} selected.`);
}
// Select All Instances and Select Previous for the 3D and sheet menus (plans and elevations have them in their own
// menu): the items, then a separator
function selectionMenuItems() {
  const one = app.selection.length === 1;
  return [
    { label: "Select All Instances: Visible in View", disabled: !one, title: one ? "" : "Select one element", run: () => selectAllInstances(true) },
    { label: "Select All Instances: In Entire Project", disabled: !one, run: () => selectAllInstances(false) },
    { label: "Select Previous", keys: "Ctrl+Left", disabled: !app.previousSelection().length, run: selectPrevious },
    { sep: true },
  ];
}
async function selectAllInstances(inView) {
  const r = await run("same_type_ids", { id: app.selection[0] });
  if (!r) return;
  const shown = inView ? idsInView() : null;
  selectIds(inView ? r.ids.filter((i) => shown.has(i)) : r.ids);
}
// Create Similar: the tool that made the selected element, set to its type
async function createSimilar() {
  if (app.selection.length !== 1) { setPrompt("Select one element to create another like it.", true); return; }
  const d = await run("describe", { id: app.selection[0] });
  if (!d) return;
  const t = d.type_id, cat = d.category || "";
  const go = (id) => runCommand(id);
  switch (d.kind) {
    case "Wall": if (t != null) app.wallTypeId = t; return go("wall");
    case "Floor": if (t != null) app.floorTypeId = t; return go("floor");
    case "Roof": if (t != null) app.roofTypeId = t; return go("roof");
    case "Ceiling": if (t != null) app.ceilingTypeId = t; return go("ceiling");
    case "Soffit": if (t != null) app.soffitTypeId = t; return go("roof-soffit");
    case "FamilyInstance":
      if (cat === "Doors") { app.doorTypeId = t; return go("door"); }
      if (cat === "Windows") { app.windowTypeId = t; return go("window"); }
      app.componentTypeId = t; return go("component");
    case "StructuralColumn": case "Beam": case "BeamSystem": case "Truss": return Structure.similar(d);
    case "Grid": return go("grid");
    case "Level": return go("level");
    case "Stair": return go("stair");
    case "Ramp": return go("ramp");
    case "Railing": return go("railing");
    case "Room": return go("room");
    case "PropertyLine": return go("property-line");
    case "ParkingRow": return go("parking");
    case "Kerb": return go("kerb");
    case "LineMarking": return go("linemark");
    case "KerbRamp": return go("kerb-ramp");
    default: setPrompt(`Create Similar has no tool for ${cat || "that element"} yet.`, true);
  }
}
async function viewContextMenu(x, y, at = {}) {
  const sel = app.selection, one = sel.length === 1;
  // a right-click on a wall's end: whether that end may join other walls
  let endItems = [];
  if (at.wallEnd) {
    let allowed = true;
    try { const ji = await Backend.call("wall_join_info", { id: at.wallEnd.id, end: at.wallEnd.end }); const own = (ji.walls || []).find((w) => w.id === at.wallEnd.id && w.end === at.wallEnd.end); if (own) allowed = own.allowed !== false; else if (ji.allowed === false) allowed = false; } catch (e) { /* a free end has no join to describe */ }
    endItems = [{ label: allowed ? "Disallow Join" : "Allow Join", run: async () => { if (await run("set_wall_join", { id: at.wallEnd.id, end: at.wallEnd.end, allowed: !allowed })) { await refresh(); setPrompt(allowed ? "That end of the wall no longer joins other walls. Right-click it again to allow joins." : "That end of the wall joins other walls again."); } } }, { sep: true }];
  }
  let typeId = null;
  if (one) { try { typeId = (await Backend.call("describe", { id: sel[0] })).type_id ?? null; } catch (e) { typeId = null; } }
  const cmd = (id) => () => runCommand(id);
  const fit = () => (app.view.kind === "elevation" ? Elev.fit() : Plan.fit());
  const items = sel.length ? [
    ...endItems,
    { label: "Cancel", run: () => selectIds([]) },
    { label: "Create Similar", keys: "CS", disabled: !one, run: cmd("create-similar") },
    { sep: true },
    { label: "Select All Instances: Visible in View", disabled: !one || typeId == null, title: one ? "" : "Select one element", run: () => selectAllInstances(true) },
    { label: "Select All Instances: In Entire Project", disabled: !one || typeId == null, run: () => selectAllInstances(false) },
    { sep: true },
    { label: "Hide in View: Elements", keys: "EH", run: cmd("hide-el") },
    { label: "Hide in View: Category", keys: "VH", run: cmd("hide-cat") },
    { label: "Override Graphics in View: By Element", run: cmd("override-el") },
    { label: "Temporary Isolate Element", keys: "HI", run: cmd("temp-iso-el") },
    { label: "Temporary Hide Element", keys: "HH", run: cmd("temp-hide-el") },
    { sep: true },
    { label: "Edit Type", disabled: typeId == null, run: () => openTypeProperties(typeId) },
    { label: "Delete", keys: "DE", run: cmd("del") },
    { sep: true },
    { label: "Zoom To Fit", keys: "ZF", run: fit },
    { label: "Properties", run: cmd("props") },
  ] : [
    { label: "Select Previous", keys: "Ctrl+Left", disabled: !app.previousSelection().length, run: selectPrevious },
    { sep: true },
    { label: "Zoom To Fit", keys: "ZF", run: fit },
    { label: "Reset Temporary Hide/Isolate", keys: "HR", run: cmd("temp-reset") },
    { label: "Reveal Hidden Elements", keys: "RH", run: cmd("reveal") },
    { sep: true },
    { label: "Properties", run: cmd("props") },
  ];
  showMenu(x, y, items);
}
Plan.callbacks.contextMenu = (x, y, at) => viewContextMenu(x, y, at);
Elev.callbacks.contextMenu = (x, y) => viewContextMenu(x, y);

// Right-click menus of the Project Browser's views
function viewMenu(x) {
  return [
    { label: "Open", run: () => openView(viewerOf(x.view_kind), x.id) },
    { label: "Duplicate", run: () => duplicateView(x, "duplicate", false) },
    { label: "Duplicate with Detailing", run: () => duplicateView(x, "with_detailing", false) },
    { label: "Duplicate as Dependent", disabled: !canHaveDependents(x), run: () => duplicateView(x, "dependent", false) },
    ...(x.parent != null ? [{ label: "Convert to Independent", run: async () => { if (await run("convert_to_independent", { id: x.id })) { await refresh(); setPrompt(`${x.name} is now an independent view.`); } } }] : []),
    { label: "Rename...", run: () => renameView(x) },
    { sep: true },
    { label: "Properties", run: () => { app.browserSel = x.id; app.selection = []; renderTree(); renderProperties(); } },
    { label: "Delete", disabled: app.view.viewId === x.id, title: app.view.viewId === x.id ? "Open another view first" : "", run: async () => { if ((await askConfirm(`Delete the view ${x.name}?`)) && (await run("delete", { ids: [x.id] }))) { await refresh(); } } },
  ];
}
// View > Drafting View: a name and a scale, then the new view opens
function newDraftingView(kind = "drafting") {
  const legend = kind === "legend";
  openModal(legend ? "New Legend" : "New Drafting View", (body, foot, close) => {
    const name = el("input", { type: "text", placeholder: legend ? "Legend 1 (the next free name)" : "Drafting 1 (the next free name)" });
    const scale = el("select", {}, [1, 2, 5, 10, 20, 25, 50, 100, 200].map((n) => new Option(`1 : ${n}`, String(n), false, n === (legend ? 50 : 10))));
    const msg = el("div", { className: "modal-note" });
    body.append(el("label", { className: "new-row" }, [el("span", { textContent: "Name" }), name]), el("label", { className: "new-row" }, [el("span", { textContent: "Scale" }), scale]), msg);
    foot.append(button("Cancel", close), button("OK", async () => {
      try {
        const r = await Backend.call(legend ? "add_legend_view" : "add_drafting_view", { name: name.value.trim() || null, scale: Number(scale.value) });
        close(); await refresh(); await openView("plan", r.id);
        setPrompt(legend ? "Legend: place types with Annotate > Component, and add Text and Detail Lines. A legend can go on any number of sheets." : "Drafting view: draw with Detail Line, Region and Text on the Annotate tab.");
      } catch (e) { msg.textContent = String(e.message || e); }
    }, true));
  });
}
function renameView(x) {
  openModal("Rename View", (body, foot, close) => {
    const inp = el("input", { type: "text", value: x.name });
    inp.style.width = "100%";
    const msg = el("div", { className: "modal-msg" });
    body.append(inp, msg);
    const ok = async () => {
      try { await Backend.call("patch_view", { id: x.id, patch: { name: inp.value.trim() } }); } catch (e) { msg.textContent = String(e.message || e); return; }
      close();
      await refresh();
    };
    inp.onkeydown = (e) => { if (e.key === "Enter") ok(); };
    foot.append(button("OK", ok, true), button("Cancel", close));
    inp.focus(); inp.select();
  });
}

// Right-click menus of the Project Browser's families
function familyMenu(f) {
  return [
    { label: "Edit", run: () => FamModel.open(f.id), disabled: !f.has_body, title: f.has_body ? "" : "Drawn by code, not editable" },
    { label: "Duplicate...", run: () => duplicateTypePrompt(f.id, async () => { await refresh(); }, "duplicate_family") },
    { label: "Save as File...", run: () => FamModel.exportFamily(f.id, f.name) },
  ];
}
// a new generic annotation family (a symbol) to draw, opened in the annotation family editor
function newSymbolFamily() {
  openModal("New Generic Annotation", (body, foot, close) => {
    const name = el("input", { type: "text", value: "Symbol" });
    const msg = el("div", { className: "modal-note" });
    body.append(el("label", { className: "new-row" }, [el("span", { textContent: "Name" }), name]), msg);
    foot.append(button("Cancel", close), button("OK", async () => {
      try { const r = await Backend.call("new_symbol_family", { name: name.value }); close(); await refresh(); AnnModel.open(r.id); }
      catch (e) { msg.textContent = String(e.message || e); }
    }, true));
  });
}
function annotationMenu(f) {
  const open = () => AnnModel.isOpen(f.id) && (setPrompt(`${f.name} is open in the family editor; close it there first.`, true), true);
  return [
    { label: "Edit", run: () => AnnModel.open(f.id) },
    { label: "Duplicate...", run: () => duplicateTypePrompt(f.id, async () => { await refresh(); }, "duplicate_annotation_family") },
    { label: "New Generic Annotation...", run: () => newSymbolFamily() },
    { label: "Rename...", run: () => { if (!open()) renameAnnotationFamily(f); } },
    { label: "Save as File...", run: () => AnnModel.exportFamily(f.id, f.name) },
    { label: "Delete", disabled: f.in_use, title: f.in_use ? "In use by a level type, an elevation mark or a section" : "", run: async () => {
      if (open()) return;
      if (await run("delete_annotation_family", { id: f.id })) { await refresh(); setPrompt(`Deleted ${f.name}.`); }
    } },
  ];
}
function renameAnnotationFamily(f) {
  openModal("Rename", (body, foot, close) => {
    const inp = el("input", { type: "text", value: f.name });
    inp.style.width = "100%";
    const msg = el("div", { className: "modal-msg" });
    body.append(inp, msg);
    const ok = async () => {
      try {
        const fam = await Backend.call("annotation_family", { id: f.id });
        fam.name = inp.value.trim();
        await Backend.call("set_annotation_family", { id: f.id, family: fam });
      } catch (e) { msg.textContent = String(e.message || e); return; }
      close();
      await refresh();
    };
    inp.onkeydown = (e) => { if (e.key === "Enter") ok(); };
    foot.append(button("OK", ok, true), button("Cancel", close));
    inp.focus(); inp.select();
  });
}

// A small menu at the cursor; it goes on a choice, a click elsewhere or Escape
function showMenu(x, y, items) {
  document.querySelectorAll(".ctx-menu").forEach((m) => m.remove());
  const menu = el("div", { className: "ctx-menu" });
  const shut = () => { menu.remove(); document.removeEventListener("mousedown", away, true); document.removeEventListener("keydown", esc, true); };
  const away = (e) => { if (!menu.contains(e.target)) shut(); };
  const esc = (e) => { if (e.key === "Escape") { e.stopPropagation(); shut(); } };
  for (const it of items) {
    if (it.sep) { menu.append(el("hr")); continue; }
    const b = el("button", { textContent: it.label, disabled: !!it.disabled, title: it.title || "" });
    if (it.keys) b.append(el("span", { className: "keys", textContent: it.keys }));
    b.onclick = () => { shut(); it.run(); };
    menu.append(b);
  }
  document.body.append(menu);
  const r = menu.getBoundingClientRect();
  menu.style.left = `${Math.min(x, innerWidth - r.width - 4)}px`;
  menu.style.top = `${Math.min(y, innerHeight - r.height - 4)}px`;
  document.addEventListener("mousedown", away, true);
  document.addEventListener("keydown", esc, true);
}

// ---- views ---------------------------------------------------------------------
function currentLevel() {
  return app.info.levels.find((l) => l.id === curLevelId()) || app.info.levels[0];
}

const newScheduleMenu = [
  { label: "New Schedule/Quantities...", run: () => Sched.newSchedule("schedule") },
  { label: "New Material Takeoff...", run: () => Sched.newSchedule("takeoff") },
  { label: "New Sheet List...", run: () => Sched.newSchedule("sheets") },
  { label: "New View List...", run: () => Sched.newSchedule("views") },
];

async function openView(kind, viewId, opt = {}) {
  // going anywhere else ends Activate View
  if (app.activation && !opt.activation) clearActivation();
  // Detail Line has no Finish: its lines are in the model already, so another view just leaves it
  if (Sketch.active && Sketch.kind === "detail") await leaveDetailLines();
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  // only re-frame the camera when the view actually changes
  const firstOf = (k) => (app.info.views.find((x) => x.view_kind === k) || {}).id;
  const target = kind === "schedule" ? viewId ?? null : kind === "sheet" ? viewId : (viewId ?? (kind === "plan" && curView() && curView().level_id ? app.view.viewId : firstOf(kind === "3d" ? "three_d" : kind === "elevation" ? "elevation" : "floor_plan")));
  const changed = app.view.kind !== kind || target !== app.view.viewId;
  if (changed) saveCamera();
  app.view = { kind, viewId: target };
  Backend.call("active_view", { view_id: target }).catch(() => {});
  if (kind === "plan" && (viewById(target) || {}).view_kind !== "drafting") app.lastPlanId = target;
  if (kind !== "plan" && Plan.tool !== "select") Plan.setTool("select");
  if (kind !== "elevation" && Elev.tool !== "select") Elev.setTool("select");
  if (changed) SheetView.setTool("select");
  $("#viewport-wrap").className = "v-" + kind;
  $("#stress").hidden = kind !== "3d";
  app.browserSel = null;
  if (changed) { app.selection = []; Plan.setSelection([]); Elev.setSelection([]); app.vp?.setSelection([]); }
  await refreshView(changed);
  if (changed) restoreCamera();
  ensureTab();
  renderOptionsBar();
  await renderProperties();
  renderTree();
  updateTitle();
  syncViewBar();
  await Hide.load();
}

// ---- tabs of the open views, and the camera each view keeps --------------------------
const viewKey = (v) => `${v.kind}:${v.viewId}`;
function saveCamera() {
  const k = app.view.kind;
  const c = k === "plan" ? Plan.getCamera() : k === "elevation" ? Elev.getCamera() : k === "3d" ? app.vp?.getCamera() : k === "sheet" ? SheetView.getCamera() : null;
  if (c) app.cams[viewKey(app.view)] = c;
  if (k === "3d" && c) saveOrbit(app.view.viewId, c);
}
// a 3D view's camera goes into the model when it is left, so the view opens and prints on sheets that way
function saveOrbit(viewId, c) {
  const v = viewById(viewId);
  if (!v || viewId == null) return;
  const orbit = [c.az, c.el, c.dist, ...c.target].map((x) => Math.round(x * 1e4) / 1e4);
  if (v.orbit && v.orbit.every((x, i) => Math.abs(x - orbit[i]) < 1e-3)) return;
  v.orbit = orbit;
  Backend.call("patch_view", { id: viewId, patch: { orbit } }).catch(() => {});
}
const orbitCamera = (o) => ({ az: o[0], el: o[1], dist: o[2], target: [o[3], o[4], o[5]] });
function restoreCamera() {
  const c = app.cams[viewKey(app.view)], k = app.view.kind;
  if (!c) return;
  if (k === "plan") Plan.setCamera(c.x, c.y, c.s);
  else if (k === "elevation") Elev.setCameraState(c);
  else if (k === "3d") app.vp?.setCameraState(c);
  else if (k === "sheet") SheetView.setCamera(c);
}
function ensureTab() {
  if (app.activation) { renderViewTabs(); return; } // an activated view works in its sheet's tab
  const key = viewKey(app.view);
  if (!app.tabs.some((t) => viewKey(t) === key)) app.tabs.push({ kind: app.view.kind, viewId: app.view.viewId });
  renderViewTabs();
}
const sheetById = (id) => (app.info.sheets || []).find((s) => s.id === id);
function tabName(t) {
  if (t.kind === "schedule" && t.viewId == null) return "Wall and Floor Quantities";
  if (t.kind === "sheet") { const s = sheetById(t.viewId); return s ? `${s.number} - ${s.name}` : ""; }
  const v = viewById(t.viewId);
  return v ? v.name : "";
}
function renderViewTabs() {
  // views that no longer exist lose their tab
  app.tabs = app.tabs.filter((t) => (t.kind === "schedule" && t.viewId == null) || (t.kind === "sheet" ? sheetById(t.viewId) : viewById(t.viewId)));
  const bar = $("#view-tabs");
  if (!bar) return;
  const here = app.activation ? `sheet:${app.activation.sheet}` : viewKey(app.view);
  bar.replaceChildren(...app.tabs.map((t) => {
    const x = el("span", { className: "x", textContent: "\u00d7", title: "Close (middle-click also closes)" });
    const tab = el("div", { className: "vtab" + (viewKey(t) === here ? " active" : "") + (app.tabs.length === 1 ? " only" : ""), title: tabName(t) }, [el("span", { textContent: tabName(t) }), x]);
    tab.onclick = () => { if (viewKey(t) !== here) openView(t.kind, t.viewId); };
    tab.onauxclick = (e) => { if (e.button === 1) { e.preventDefault(); closeTab(t); } };
    x.onclick = (e) => { e.stopPropagation(); closeTab(t); };
    return tab;
  }));
}
async function closeTab(t) {
  if (app.tabs.length <= 1) return;
  const i = app.tabs.findIndex((x) => viewKey(x) === viewKey(t));
  if (i < 0) return;
  const wasActive = viewKey(t) === viewKey(app.view);
  app.tabs.splice(i, 1);
  delete app.cams[viewKey(t)];
  if (wasActive) { const n = app.tabs[Math.min(i, app.tabs.length - 1)]; await openView(n.kind, n.viewId); }
  else renderViewTabs();
}

// Tools that only work in a plan view ask where to go instead of switching on their own (the Go To View).
// Returns true when a plan is showing, false when the person cancelled and the view stays as it was.
function planViews() {
  return app.info.views.filter((x) => x.view_kind === "floor_plan" || x.view_kind === "ceiling_plan" || x.view_kind === "structural_plan" || x.view_kind === "area_plan");
}
// the open view is a drafting view: the plan canvas, but nothing of the model goes in it
function inDrafting() { return !!app.view && app.view.kind === "plan" && !!app.info && (app.info.views || []).some((v) => v.id === app.view.viewId && (v.view_kind === "drafting" || v.view_kind === "legend")); }
const inLegend = () => app.view.kind === "plan" && (viewById(app.view.viewId) || {}).view_kind === "legend";
// Legend Component: the type to show and its Host Length in the options bar, a click places it
async function startLegendComponent() {
  if (!inLegend()) { setPrompt("Legend components go in a legend (View > Legend). Detail components are not built yet.", true); return; }
  const r = await run("legend_types", {});
  if (!r || !r.types.length) return;
  app.legendTypes = r.types;
  if (!app.legendType || !r.types.some((t) => t.id === app.legendType)) app.legendType = r.types[0].id;
  app.legendLength = app.legendLength || 1000;
  Plan.setTool("legendcomp");
  renderOptionsBar();
}
Plan.callbacks.legendPlace = async (p) => {
  const t = (app.legendTypes || []).find((x) => x.id === app.legendType);
  const r = await run("add_legend_component", { view_id: app.view.viewId, type_id: app.legendType, point: [Math.round(p.x), Math.round(p.y)], length_mm: t && t.kind !== "Family" ? app.legendLength : null });
  if (r) { await refresh(); setPrompt(`Placed ${t ? t.label : "the component"}. Click to place another, Esc finishes.`); }
};
async function ensurePlan(what, opts = {}) {
  if (app.view.kind === "plan" && (!inDrafting() || opts.drafting)) return true;
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return false; }
  const plans = planViews();
  if (!plans.length) { setPrompt(`${what} needs a plan view, and this project has none.`, true); return false; }
  const last = plans.find((x) => x.id === app.lastPlanId) || plans.find((x) => x.view_kind === "floor_plan") || plans[0];
  const picked = await new Promise((resolve) => {
    openModal("Go To View", (body, foot, close) => {
      const msg = document.createElement("div");
      msg.className = "modal-msg";
      msg.textContent = inDrafting() ? "A drafting view does not show the model. Open a plan to use that tool:" : `${what} is placed in a plan view. Open one:`;
      const sel = document.createElement("select");
      sel.size = Math.min(8, plans.length + 1);
      sel.style.width = "100%";
      for (const x of plans) { const o = document.createElement("option"); o.value = x.id; o.textContent = x.name; o.selected = x.id === last.id; sel.append(o); }
      body.append(msg, sel);
      let done = false;
      const finish = (v) => { if (done) return; done = true; close(); resolve(v); };
      sel.ondblclick = () => finish(Number(sel.value));
      foot.append(button("Open View", () => finish(Number(sel.value)), true), button("Cancel", () => finish(null)));
      const back = body.closest(".modal-back");
      back.addEventListener("keydown", (e) => { if (e.key === "Escape") finish(null); });
      new MutationObserver(() => { if (!back.isConnected) finish(null); }).observe(document.body, { childList: true });
      sel.focus();
    });
  });
  if (picked === null) { setPrompt("Cancelled. The view stays as it is."); return false; }
  await openView("plan", picked);
  return true;
}


// The maps Realistic draws materials with: fetched again only for a material whose appearance changed (its key), and
// dropped for materials the scene no longer uses. A material that fails to load draws in its flat colour.
const appearanceLoads = new Map();
function loadAppearances(vp, appearances) {
  vp.keepMaterials(Object.keys(appearances));
  for (const [name, key] of Object.entries(appearances)) {
    if (vp.materialKey(name) === key || appearanceLoads.get(name) === key) continue;
    appearanceLoads.set(name, key);
    Backend.call("material_textures", { name })
      .then((t) => Viewport.prepareMaterial(t))
      .then((m) => { if (appearanceLoads.get(name) === key && app.vp === vp) vp.setMaterial(name, m); })
      .catch((e) => Backend.log("warn", `material ${name}: ${e.message || e}`))
      .finally(() => { if (appearanceLoads.get(name) === key) appearanceLoads.delete(name); });
  }
}

async function refreshView(force) {
  const k = app.view.kind;
  // a study playing in one view stops when another is shown
  if (k !== "3d") { SunUI.stop(); SunUI.load(); }
  if (k === "plan") {
    const data = await run("plan", { view_id: app.view.viewId });
    if (data) { Plan.setData(data); if (force) Plan.fit(); await refreshTempDims(); }
  } else if (k === "elevation") {
    const data = await run("elevation", { view_id: app.view.viewId });
    if (data) Elev.setData(data, force);
  } else if (k === "sheet") {
    try { await SheetView.load(app.view.viewId, force); } catch (e) { setPrompt(String(e.message || e), true); }
  } else if (k === "3d") {
    if (!app.vp) return;
    if (force || app.sceneRevision !== app.info.revision) {
      const scene = await run("scene", { view_id: app.view.viewId });
      if (!scene) return;
      app.sceneRevision = scene.revision;
      app.sceneStyle = scene.visual_style || "shaded";
      app.sceneGraphics = scene.graphics || {};
      app.vp.setMeshes(scene.meshes, app.selection, scene.patterns || {});
      SectionBoxUI.set(scene.section_box);
      app.vp.setFarClip?.(scene.far_clip ?? null);
      draw3DEdit();
      app.sceneIds = new Set(scene.meshes.map((m) => m.id).filter((i) => typeof i === "number"));
      loadAppearances(app.vp, scene.appearances || {});
      // imported CAD drawings, as lines at their levels
      // and model lines, in their line styles' colours
      Cad.lines3D(scene.cad_imports).then((lines) => { if (app.view.kind === "3d" && app.vp) app.vp.setLines(withModelLines(lines, scene.model_lines)); });
      snapGeometry3D(scene.meshes);
      if (force) { const o = (viewById(app.view.viewId) || {}).orbit; if (o && !app.cams[viewKey(app.view)]) app.vp.setCameraState(orbitCamera(o)); else if (!app.cams[viewKey(app.view)]) app.vp.fit(); }
    }
    app.vp.setStyle(app.sceneStyle || "shaded");
    app.vp.setGraphics(app.sceneGraphics);
    // the view's sun: its light, shadows and sun path
    await SunUI.load();
    app.vp.poke();
  } else if (k === "schedule") {
    if (app.view.viewId != null) await Sched.render(app.view.viewId);
    else await renderSchedule();
  }
}

const rates = { wall: 180, floor: 220 };

async function renderSchedule() {
  const r = await run("schedule", { wall_rate: rates.wall, floor_rate: rates.floor });
  if (!r) return;
  const table = (t, rateKey, rateLabel) => {
    const head = t.columns.map((c, i) => `<th class="${t.calculated[i] ? "calc" : ""}">${c}</th>`).join("");
    const body = t.rows.map((row) => `<tr>${row.map((v, i) => `<td class="${t.calculated[i] ? "calc" : ""} ${/^[\d.-]+$/.test(v) ? "num" : ""}">${v}</td>`).join("")}</tr>`).join("");
    const foot = `<tr class="total">${t.totals.map((v, i) => `<td class="${/^[\d.-]+$/.test(v) ? "num" : ""}">${i === 0 ? "Total" : v}</td>`).join("")}</tr>`;
    return `<h3>${t.name} <label class="rate">${rateLabel} <input type="number" min="0" step="1" data-rate="${rateKey}" value="${rates[rateKey]}"></label></h3>
      <table class="sched"><thead><tr>${head}</tr></thead><tbody>${body || `<tr><td colspan="${t.columns.length}" class="empty">No ${t.name.toLowerCase()} yet</td></tr>`}</tbody><tfoot>${foot}</tfoot></table>`;
  };
  const plain = (t) => `<h3>${t.name} <span class="rate">${t.count} placed</span></h3>
    <table class="sched"><thead><tr>${t.columns.map((c) => `<th>${c}</th>`).join("")}</tr></thead><tbody>${t.rows.map((row) => `<tr>${row.map((v, i) => `<td class="${i >= 3 && i <= 5 ? "num" : ""}">${v}</td>`).join("")}</tr>`).join("") || `<tr><td colspan="${t.columns.length}" class="empty">No ${t.name.toLowerCase()} yet</td></tr>`}</tbody></table>`;
  const curtain = (t, note, nums) => `<h3>${t.name} <span class="rate">${note}</span></h3>
    <table class="sched"><thead><tr>${t.columns.map((c) => `<th>${c}</th>`).join("")}</tr></thead><tbody>${t.rows.map((row) => `<tr>${row.map((v, i) => `<td class="${nums.includes(i) ? "num" : ""}">${v}</td>`).join("")}</tr>`).join("") || `<tr><td colspan="${t.columns.length}" class="empty">No ${t.name.toLowerCase()} yet</td></tr>`}</tbody></table>`;
  const host = $("#schedule-view");
  const focused = document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.rate : null;
  host.innerHTML = `<div class="sched-wrap">
    <h2>Wall and Floor Quantities</h2>
    <p class="note">Cost is a calculated column: <code>Area x Rate</code>. Totals feed the project total below, using the same formula engine that will drive families and project parameters.</p>
    ${table(r.walls, "wall", "Wall rate $/m&sup2;")}
    ${table(r.floors, "floor", "Floor rate $/m&sup2;")}
    ${plain(r.doors)}
    ${plain(r.windows)}
    ${curtain(r.curtain_panels, `${r.curtain_panels.count} panels, ${r.curtain_panels.area} m&sup2;`, [2, 3, 4, 6])}
    ${curtain(r.curtain_mullions, `${r.curtain_mullions.count} mullions`, [2])}
    ${r.curtain_mullions.by_type.length ? `<table class="sched"><thead><tr><th>Mullion Type</th><th>Count</th><th>Total Run (m)</th></tr></thead><tbody>${r.curtain_mullions.by_type.map((t) => `<tr><td>${t.type}</td><td class="num">${t.count}</td><td class="num">${t.length}</td></tr>`).join("")}</tbody></table>` : ""}
    <div class="grand">Total cost (formula: <code>[Walls.Cost.Sum] + [Floors.Cost.Sum]</code>): <b id="total-cost">${r.total_cost}</b></div>
  </div>`;
  host.querySelectorAll("input[data-rate]").forEach((inp) => {
    inp.oninput = () => { rates[inp.dataset.rate] = parseFloat(inp.value) || 0; renderSchedule(); };
    if (focused === inp.dataset.rate) inp.focus();
  });
}

// ---- document refresh ---------------------------------------------------------
function updateTitle() {
  if (app.doc !== "project") return;
  const name = app.info.path ? app.info.path.split(/[\\/]/).pop() : "Untitled";
  const v = curView();
  if (app.activation) { const s = sheetById(app.activation.sheet); $("#doc-title").textContent = `${name}${app.info.dirty ? " *" : ""} - Sheet: ${s ? `${s.number} - ${s.name}` : ""} (${v ? v.name : "view"} activated)`; updateUndoButtons(); return; }
  const planKind = (x) => x.view_kind === "drafting" ? "Drafting View" : x.view_kind === "legend" ? "Legend" : x.view_kind === "ceiling_plan" ? "Reflected Ceiling Plan" : x.view_kind === "area_plan" ? `Area Plan (${(app.info.area_schemes || []).find((s) => s.id === x.area_scheme)?.name || ""})` : "Floor Plan";
  const vn = app.view.kind === "plan" && v ? `${planKind(v)}: ${v.name}` : app.view.kind === "elevation" && v ? `${v.view_kind === "section" ? "Section" : "Elevation"}: ${v.name}` : app.view.kind === "3d" && v ? `3D View: ${v.name}` : app.view.kind === "sheet" ? `Sheet: ${tabName(app.view)}` : `Schedule: ${tabName(app.view)}`;
  $("#doc-title").textContent = `${name}${app.info.dirty ? " *" : ""} - ${vn}`;
  document.querySelector("#browser .panel-title").textContent = `Project Browser - ${name}`;
  updateUndoButtons();
}

async function refresh(force = false) {
  // new elements are built in the active view's phase (phasing.rs)
  if (app.view && app.view.viewId != null) Backend.call("active_view", { view_id: app.view.viewId }).catch(() => {});
  const info = await run("doc_info", {});
  if (!info) return;
  app.info = info;
  await DesignOpts.load();
  await Clip.load(false);
  await Hide.load();
  syncGroups();
  const pick = (cur, cat, label) => (cur && info.family_types.some((t) => t.id === cur) ? cur : (info.family_types.find((t) => t.label === label) || info.family_types.find((t) => t.category === cat) || {}).id || null);
  app.doorTypeId = pick(app.doorTypeId, "Doors", "Single Flush Door - Metal Frame: 820 x 2040");
  app.windowTypeId = pick(app.windowTypeId, "Windows", "Fixed Window: 1210 x 1200");
  if (!app.wallTypeId || !info.wall_types.some((t) => t.id === app.wallTypeId)) app.wallTypeId = (info.wall_types.find((t) => t.name === "Brick Veneer") || info.wall_types[0]).id;
  if (!app.floorTypeId || !info.floor_types.some((t) => t.id === app.floorTypeId)) app.floorTypeId = info.floor_types[0].id;
  if (!app.roofTypeId || !info.roof_types.some((t) => t.id === app.roofTypeId)) app.roofTypeId = info.roof_types[0].id;
  if (!(app.view.kind === "schedule" && app.view.viewId == null) && !(app.view.kind === "sheet" ? sheetById(app.view.viewId) : viewById(app.view.viewId))) {
    const first = info.views.find((x) => x.view_kind === "floor_plan") || info.views[0];
    app.view = { kind: viewerOf(first.view_kind), viewId: first.id };
    $("#viewport-wrap").className = "v-" + app.view.kind;
    force = true;
  }
  updatePlanExtents();
  await refreshView(force);
  // an activated view: the sheet behind it too (its box can move when the view's crop changes)
  if (app.activation) await SheetView.load(app.activation.sheet);
  ensureTab();
  await renderProperties();
  renderTree();
  updateTitle();
  syncViewBar();
  if (Plan.tool === "joins") renderOptionsBar();
}

function updatePlanExtents() {
  const t = app.info.wall_types.find((x) => x.id === app.wallTypeId);
  const e = t && t.extents[app.locationLine];
  const [l, r] = e ? e : [100, 100];
  // a flipped wall puts the exterior side on the right
  if (app.flipped) Plan.setExtents(r, l); else Plan.setExtents(l, r);
}

// view control bar: scale, detail level and style edit the current view
function syncViewBar() {
  const bar = $("#viewbar");
  const v = curView();
  const sc = $("#vb-scale"), dl = $("#vb-detail"), st = $("#vb-style");
  if (!sc.options.length) {
    for (const n of [1, 2, 5, 10, 20, 25, 50, 75, 100, 125, 150, 200, 250, 300, 400, 500, 1000, 2000, 5000]) sc.add(new Option(`1 : ${n}`, n));
    for (const [v2, l] of [["coarse", "Coarse"], ["medium", "Medium"], ["fine", "Fine"]]) dl.add(new Option(l, v2));
    for (const [v2, l] of [["wireframe", "Wireframe"], ["hidden_line", "Hidden Line"], ["shaded", "Shaded"], ["consistent_colors", "Consistent Colors"], ["realistic", "Realistic"]]) st.add(new Option(l, v2));
    const send = (path, value) => async () => {
      const cur = curView(); if (!cur) return;
      if (await run("patch_view", { id: cur.id, patch: nestPatch(path, value()) })) await refresh();
    };
    sc.onchange = send("settings", () => ({ scale: Number(sc.value), custom_scale: false }));
    dl.onchange = send("settings", () => ({ detail_level: dl.value }));
    st.onchange = send("settings", () => ({ visual_style: st.value }));
    // the sun of a 3D view (sunview.js)
    $("#vb-sunpath").onclick = async () => { const r = await SunUI.set({ sun_path: !$("#vb-sunpath").classList.contains("on") }); if (r) { renderProperties(); if (r.sun_path && r.settings.mode === "lighting") setPrompt("The sun path shows for a moment or a study: choose one in Sun Settings (Sun… on the view bar)."); } };
    $("#vb-shadows").onclick = async () => { if (await SunUI.set({ cast_shadows: !$("#vb-shadows").classList.contains("on") })) renderProperties(); };
    $("#vb-sunset").onclick = () => SunUI.open();
    const tl = $("#vb-thin");
    // Thin Lines is one setting for every view: the open one draws again
    tl.onclick = () => {
      Plan.setThinLines(!Plan.thinLines); tl.classList.toggle("on", Plan.thinLines);
      if (app.view.kind === "elevation") Elev.render(); else if (app.view.kind === "sheet") SheetView.render();
    };
  }
  bar.classList.toggle("no-view", app.view.kind === "schedule" || !v);
  const on = app.view.kind !== "schedule" && !!v;
  [sc, dl, st].forEach((e) => (e.disabled = !on));
  if (app.settings) {
    sc.value = app.settings.scale; dl.value = app.settings.detail_level; st.value = app.settings.visual_style;
  }
}

const nestPatch = (path, value) => path.split(".").reverse().reduce((v, k) => ({ [k]: v }), value);

// ---- plan callbacks -------------------------------------------------------------
Plan.callbacks.addWall = async (a, b) => {
  const r = await run("add_wall", { type_id: app.wallTypeId, level_id: curLevelId(), start: a, end: b, ...wallTopParams(curLevelId()), location_line: app.locationLine, flipped: !!app.flipped });
  if (r) { await refresh(); if (r.warning) setPrompt(r.warning, true); }
};
Plan.callbacks.moveWallEnd = async (id, end, point) => {
  const r = await run("move_wall_end", { id, end, point });
  if (r) { await refresh(); renderProperties(); if (r.warning) setPrompt(r.warning, true); }
};
Plan.callbacks.moveWallEnds = async (ends, point) => {
  const r = await run("move_wall_ends", { ends, point });
  if (r) { await refresh(); renderProperties(); if (r.warning) setPrompt(r.warning, true); }
};
Plan.callbacks.reshapeWall = async (id, k, point) => {
  const r = await run("reshape_wall", { id, k, point });
  if (r) { await refresh(); renderProperties(); }
};
Plan.callbacks.reshapePreview = async (id, k, point) => {
  try { const r = await Backend.call("reshape_wall", { id, k, point, preview: true }); return r.poly; } catch { return null; }
};
Plan.callbacks.addWalls = async (segments) => {
  // a segment is two points, or { curve } for a curved wall (a closed circle goes round in two)
  const r = await run("add_walls", { type_id: app.wallTypeId, level_id: curLevelId(), segments, ...wallTopParams(curLevelId()), location_line: app.locationLine, flipped: !!app.flipped });
  if (r) { await refresh(); if (r.warning) setPrompt(r.warning, true); }
};
Plan.callbacks.editFloor = (id) => { app.selection = [id]; Plan.setSelection([id]); startFloorSketch(id); };
Plan.callbacks.editRoof = (id) => { app.selection = [id]; Plan.setSelection([id]); startRoofSketch(id); };
Plan.callbacks.select = (ids) => { if (JoinTool.onSelect(ids)) return; if (DesignOpts.onSelect(ids)) return; app.browserSel = null; app.selection = ids; app.tdimRefs = {}; app.tdimPins = (ids.length === 1 && app.tdimMemory[ids[0]]) || {}; app.vp?.setSelection(ids); renderProperties(); refreshTempDims(); updateRibbonContext(); refreshGrips3D(); };

// ---- temporary dimensions ---------------------------------------------------------
// The model works out the dimensions and what editing each one does (claude/interaction-tools.md, item 7).
// Where they measure from is a per-user setting, kept in the browser per user.
const TDIM_DEFAULT = { wall_ref: "faces", opening_ref: "opening" };
function tdimSettings() {
  try { return { ...TDIM_DEFAULT, ...JSON.parse(localStorage.getItem("openarch.tempdim") || "{}") }; } catch { return { ...TDIM_DEFAULT }; }
}
async function refreshTempDims() {
  const id = app.selection.length === 1 ? app.selection[0] : null;
  if (app.view.kind !== "plan" || id === null || Plan.tool !== "select") { Plan.setTempDims([]); return; }
  try {
    const r = await Backend.call("temp_dimensions", { id, settings: tdimSettings(), refs: app.tdimRefs || {}, pins: app.tdimPins || {} });
    if (app.selection.length === 1 && app.selection[0] === id) Plan.setTempDims(r.dims);
  } catch { Plan.setTempDims([]); }
}
Plan.callbacks.tempEdit = async (dim, value) => {
  const r = await run("set_temp_dimension", { edit: dim.edit, current: dim.value, value });
  if (!r) { await refreshTempDims(); return; } // run() has already put the reason in the status bar
  await refresh();
  renderProperties();
  setPrompt("Dimension changed.");
};
// the lines the selected element's dimensions can be dragged to (faces, layers, opening and frame edges)
Plan.callbacks.tempLines = async (key) => {
  try { return await Backend.call("temp_dim_lines", { id: app.selection[0], key }); } catch { return null; }
};
// an end of a dimension dropped on a line (or on nothing, which puts it back)
Plan.callbacks.tempPin = (key, role, spec) => {
  const pins = { ...(app.tdimPins || {}) };
  const pin = { ...(pins[key] || {}) };
  if (spec) pin[role] = spec; else delete pin[role];
  if (pin.own || pin.target) pins[key] = pin; else delete pins[key];
  app.tdimPins = pins;
  if (app.selection.length === 1) app.tdimMemory[app.selection[0]] = pins; // the choice is kept for that element
  refreshTempDims();
  setPrompt(spec ? "Dimension re-pointed." : "Dimension back to its default.");
};
// ---- permanent dimensions ---------------------------------------------------------------
// The tools and drawing are in dims.js; the model does the measuring and keeps the constraints.
async function startDimTool(kind) {
  // elevations and sections take the chain kinds, measured across the view and up
  if (app.view.kind === "elevation") {
    if (kind === "aligned" || kind === "linear") { Elev.startDim(kind); return; }
    setPrompt("Radial, diameter, angular and arc length dimensions are placed in plan views.", true);
    return;
  }
  if (!(await ensurePlan("A dimension"))) return;
  Plan.startDim(kind);
}
async function startSpotTool(kind) {
  // an elevation or section takes spot elevations on the lines it names
  if (app.view.kind === "elevation") {
    if (kind === "elevation") { Elev.startSpot(kind); return; }
    setPrompt("Spot coordinates and spot slopes are placed in plan views.", true);
    return;
  }
  if (!(await ensurePlan("A spot dimension"))) return;
  Plan.startSpot(kind);
}
Plan.callbacks.dimCall = (method, params) => run(method, params);
Plan.callbacks.dimRefresh = async () => { await refresh(); renderProperties(); };
Plan.callbacks.dimSettings = () => tdimSettings();
// the glyph beside a temporary dimension makes it a permanent one, a little further out than the temporary line
Plan.callbacks.tempPromote = async (dim, offsetMM) => {
  if (app.selection.length !== 1) return;
  const r = await run("promote_temp_dimension", { view_id: app.view.viewId, id: app.selection[0], key: dim.key, settings: tdimSettings(), refs: app.tdimRefs || {}, pins: app.tdimPins || {}, offset_mm: Math.round(offsetMM) });
  if (r) { await refresh(); setPrompt("Permanent dimension created. Select it to lock, equalise or edit its text."); }
};
// text of a dimension segment: prefix, suffix, above, below, or words in place of the number
function openDimText(d, seg) {
  openModal("Dimension Text", (body, foot, close) => {
    const field = (label, value, hint) => {
      const l = document.createElement("label"); l.style.cssText = "display:block;margin:6px 0";
      const i = document.createElement("input"); i.type = "text"; i.value = value || ""; i.style.cssText = "width:100%;box-sizing:border-box";
      l.append(label, document.createElement("br"), i);
      if (hint) { const h = document.createElement("small"); h.textContent = hint; l.append(document.createElement("br"), h); }
      return [l, i];
    };
    const [l1, prefix] = field("Prefix", seg.prefix), [l2, suffix] = field("Suffix", seg.suffix);
    const [l3, above] = field("Text above dimension line", seg.above), [l4, below] = field("Text below dimension line", seg.below);
    const [l5, words] = field("Replace with text", seg.replaced ? seg.text : "", "Words only (V.I.F., EXISTING). A number cannot stand in for the measured value.");
    const val = document.createElement("div"); val.textContent = `Value: ${seg.text && !seg.replaced ? seg.text : Math.round(seg.value_mm * 10) / 10 + " mm"}`; val.style.marginBottom = "6px";
    body.append(val, l1, l2, l3, l4, l5);
    const reset = button("Reset Text Position", async () => {
      if (await run("patch_dimension", { id: d.id, patch: { segments: [{ index: seg.index, text_shift: [0, 0] }] } })) { close(); await refresh(); }
    });
    reset.disabled = !seg.moved;
    foot.append(reset, button("Cancel", close), button("OK", async () => {
      const r = await run("patch_dimension", { id: d.id, patch: { segments: [{ index: seg.index, prefix: prefix.value, suffix: suffix.value, above: above.value, below: below.value, value_text: words.value }] } });
      if (r) { close(); await refresh(); renderProperties(); }
    }, true));
    prefix.focus();
  });
}
Plan.callbacks.dimText = openDimText;
Elev.callbacks.dimCall = (method, params) => run(method, params);
Elev.callbacks.dimRefresh = async () => { await refresh(); renderProperties(); };
Elev.callbacks.dimText = openDimText;
Plan.callbacks.placeDims = async (wallId, point) => {
  try {
    const r = await Backend.call("temp_dimensions", { type_id: placeTypeId(Plan.tool), host_id: wallId, point: [point.x, point.y], settings: tdimSettings() });
    return r.dims;
  } catch { return []; }
};
function openTempDimSettings() {
  openModal("Temporary Dimension Properties", (body, foot, close) => {
    const cur = tdimSettings();
    const group = (title, key, opts) => {
      const fs = document.createElement("fieldset");
      const lg = document.createElement("legend"); lg.textContent = title; fs.append(lg);
      for (const [v, label] of opts) {
        const l = document.createElement("label"); l.style.display = "block";
        const i = document.createElement("input"); i.type = "radio"; i.name = key; i.checked = cur[key] === v; i.onchange = () => { cur[key] = v; };
        l.append(i, ` ${label}`); fs.append(l);
      }
      return fs;
    };
    const note = document.createElement("p"); note.className = "note";
    note.textContent = "Where temporary dimensions measure from. This is kept for you in this browser, not in the project.";
    body.append(
      group("Walls", "wall_ref", [["centreline", "Centrelines"], ["faces", "Faces"], ["core_centre", "Centre of core"], ["core_faces", "Faces of core"]]),
      group("Doors and Windows", "opening_ref", [["centreline", "Centrelines"], ["opening", "Openings"]]),
      note,
    );
    foot.append(button("Cancel", close), button("OK", () => {
      try { localStorage.setItem("openarch.tempdim", JSON.stringify(cur)); } catch {}
      close();
      refreshTempDims();
      if (app.view.kind === "elevation") Elev.render();
    }, true));
  });
}


// ---- selection options and Filter (status bar) -----------------------------------
// Kept per user in the browser, not in the project.
const SEL_ICONS = {
  links: ["Select Links", "M6.5 9.5l3-3M5 8L3.8 9.2a2.4 2.4 0 003.4 3.4L8.4 11.4M11 8l1.2-1.2a2.4 2.4 0 00-3.4-3.4L7.6 4.6"],
  underlay: ["Select Underlay Elements", "M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3"],
  pinned: ["Select Pinned Elements", "M9.5 2.5l4 4-1.6.5-2.4 2.4.4 2.6-1 1-2.6-2.6L3 14M7 6.6l2.4-2.4"],
  face: ["Select Elements by Face", "M3 3h10v10H3zM3 3l10 10M3 8l5-5M8 13l5-5"],
  dragOnSel: ["Drag Elements on Selection", "M8 2v12M2 8h12M8 2L6 4M8 2l2 2M8 14l-2-2M8 14l2-2M2 8l2-2M2 8l2 2M14 8l-2-2M14 8l-2 2"],
};
function loadSelOpts() {
  try { return { ...Plan.selectOptions(), ...JSON.parse(localStorage.getItem("openarch.select") || "{}") }; } catch { return Plan.selectOptions(); }
}
function renderSelOpts() {
  const o = Plan.selectOptions();
  const box = $("#selopts");
  box.replaceChildren(...Object.entries(SEL_ICONS).map(([k, [title, path]]) => {
    const b = el("button", { title: `${title}: ${o[k] ? "on" : "off"}${k === "links" ? " (no linked models yet)" : k === "dragOnSel" ? " (applies once Move arrives)" : ""}` });
    b.innerHTML = `<svg viewBox="0 0 16 16"><path d="${path}"/></svg>`;
    b.classList.toggle("on", !!o[k]);
    b.onclick = () => {
      const n = { ...Plan.selectOptions(), [k]: !o[k] };
      Plan.setSelectOptions(n);
      app.vp?.setPickByFace(n.face);
      try { localStorage.setItem("openarch.select", JSON.stringify(n)); } catch {}
      renderSelOpts();
    };
    return b;
  }));
}
function renderFilterCount() { $("#filter-btn").textContent = `Filter: ${app.selection.length}`; }
function openFilter() {
  const groups = Plan.selectionInfo();
  const cats = Object.keys(groups).sort();
  if (!cats.length) { setPrompt("Select elements first, then use Filter to choose which categories to keep."); return; }
  openModal("Filter", (body, foot, close) => {
    const on = Object.fromEntries(cats.map((c) => [c, true]));
    const rows = cats.map((c) => {
      const i = el("input", { type: "checkbox", checked: true, onchange: () => { on[c] = i.checked; } });
      return el("label", { className: "snap-row" }, [i, ` ${c} `, el("span", { className: "snap-code", textContent: `(${groups[c].length})` })]);
    });
    const boxes = () => body.querySelectorAll("input");
    body.append(el("div", { className: "snap-grid" }, rows));
    foot.append(
      button("Check All", () => boxes().forEach((b) => { b.checked = true; b.onchange(); })),
      button("Check None", () => boxes().forEach((b) => { b.checked = false; b.onchange(); })),
      button("Cancel", close),
      button("OK", () => {
        const keep = cats.filter((c) => on[c]).flatMap((c) => groups[c]);
        Plan.setSelection(keep);
        app.selection = keep; app.vp?.setSelection(keep);
        renderProperties(); close();
      }, true),
    );
  });
}
$("#filter-btn").onclick = openFilter;

async function pinSelection(pinned) {
  if (!app.selection.length) { setPrompt(`Select elements to ${pinned ? "pin" : "unpin"} first.`); return; }
  if (await run("pin", { ids: app.selection, pinned })) { await refresh(); setPrompt(pinned ? "Pinned. Pinned elements cannot be moved, deleted or flipped." : "Unpinned."); }
}
Plan.callbacks.cursor = (p) => { $("#cursor-pos").textContent = `X: ${Math.round(p.x)}  Y: ${Math.round(p.y)}`; };
// Choosing a build tool drops the selection, so the palette shows what is about to be placed
const BUILD_TOOLS = new Set(["wall", "door", "window", "grid", "level", "elevation", "section", "dimension", "spot"]);
function clearSelectionForTool(t) {
  if (!BUILD_TOOLS.has(t) || !app.selection.length) return;
  app.selection = []; app.tdimRefs = {}; app.tdimPins = {};
  Plan.setSelection([]); Elev.setSelection([]); app.vp?.setSelection([]);
}
Plan.callbacks.tool = (t) => { if (t !== "select") app.browserSel = null; clearSelectionForTool(t); renderProperties(); renderOptionsBar(); refreshTempDims(); updateRibbonContext(); };
Plan.callbacks.prompt = (t) => setPrompt(t);

// ---- doors and windows -----------------------------------------------------------
// doors and windows are the wall-hosted families of their category: the panels they nest are left out
const familyTypes = (category) => {
  const fams = new Map((app.info.families || []).map((f) => [f.id, f]));
  return app.info.family_types.filter((t) => t.category === category && (!["Doors", "Windows"].includes(category) || fams.get(t.family_id)?.host === "wall"));
};
const placeCategory = (tool) => (tool === "door" ? "Doors" : "Windows");
const placeTypeId = (tool) => (tool === "door" ? app.doorTypeId : tool === "hosted" || tool === "component" ? app.componentTypeId : app.windowTypeId);

// ---- Component: place any loaded family that is not a door or window ----------------------
// Free standing and work-plane-based families follow the cursor and drop on the view's level; wall-hosted ones are
// placed by clicking a wall, as doors are. The type selector lists every such family and type, searchable.
// Site Component and Parking Component keep to their categories (`app.componentFilter`); they stand on the ground
const componentTypes = () => {
  const fams = new Map((app.info.families || []).map((f) => [f.id, f]));
  const only = app.componentFilter;
  return app.info.family_types.filter((t) => { const f = fams.get(t.family_id); return f && !["Doors", "Windows"].includes(f.category) && (f.has_body || f.host === "wall") && (!only || only.includes(f.category)); });
};
const SITE_COMPONENT_CATEGORIES = ["Site", "Planting", "Entourage", "Hardscape"];
const familyOfType = (tid) => { const t = (app.info.family_types || []).find((x) => x.id === tid); return t ? (app.info.families || []).find((f) => f.id === t.family_id) : null; };
app.componentOffset = 0;
async function startComponentTool(filter = null) {
  app.componentFilter = filter;
  const types = componentTypes();
  if (!types.length) {
    openModal("No Component Families", (body, foot, close) => {
      const m = document.createElement("div"); m.className = "modal-msg";
      m.textContent = filter
        ? `No ${filter.join(", ").toLowerCase()} families are loaded in the project. Load one from a family file, or make a new family in one of those categories: placed over a toposolid or floor, it stands on the ground there.`
        : "No component families are loaded in the project. Load one from a family file, or make a new family.";
      body.append(m);
      const b = (t, fn, primary) => { const x = document.createElement("button"); x.textContent = t; if (primary) x.className = "primary"; x.onclick = () => { close(); fn && fn(); }; return x; };
      foot.append(b("Cancel"), b("New Family...", () => FamModel.newFamily()), b("Load Family...", () => FamModel.loadFile(async () => { await refresh(); startComponentTool(filter); }), true));
    });
    return;
  }
  if (!(await ensurePlan("A component"))) return;
  if (!types.some((t) => t.id === app.componentTypeId)) app.componentTypeId = (mruTypes().find((id) => types.some((t) => t.id === id))) ?? types[0].id;
  await useComponentType(app.componentTypeId);
  renderProperties();
}
// Wall Opening: a rectangular hole through a wall, placed by clicking the wall like a door; its width, height and
// sill are its own (Properties)
async function startWallOpening() {
  const r = await run("wall_opening_type", {});
  if (!r) return;
  if (!app.info.family_types.some((t) => t.id === r.type_id)) await refresh();
  if (!(await ensurePlan("A wall opening"))) return;
  app.componentTypeId = r.type_id;
  Plan.setTool("hosted");
  Plan.setPlacement(900, "Wall Opening");
  renderProperties();
  setPrompt("Wall Opening: click a wall to cut a 900 x 2100 opening; change its size in Properties. Esc to finish.");
}
async function useComponentType(tid) {
  app.componentTypeId = tid;
  const f = familyOfType(tid), t = app.info.family_types.find((x) => x.id === tid);
  if (f && f.host === "wall") {
    Plan.setTool("hosted");
    Plan.setPlacement(t && t.width > 0 ? t.width : 600, f.name);
    return;
  }
  // ceiling-hosted families are placed where the ceilings are seen: the level's reflected ceiling plan
  if (f && f.host === "ceiling" && !Ceilings.isCeilingPlan()) {
    if (!(await Ceilings.ensureCeilingPlan())) return;
    setPrompt(`${f.name} is hosted by ceilings: click a ceiling to place it. Space turns it, Esc stops.`);
  }
  if (Plan.tool !== "component") Plan.setTool("component");
  const pv = await run("type_plan_preview", { type_id: tid, detail: (app.settings && app.settings.detail_level) || "medium" });
  Plan.setComponent(pv || { parts: [], footprint: [] });
}
Plan.callbacks.placeComponent = async (point, rot) => {
  // a ceiling-hosted family (a light, a diffuser, a detector) goes on the ceiling under the click
  const onCeiling = familyOfType(app.componentTypeId)?.host === "ceiling";
  const r = onCeiling
    ? await run("place_on_ceiling", { type_id: app.componentTypeId, level_id: curLevelId(), point: [point.x, point.y], rotation: rot })
    : await run("place_free_instance", { type_id: app.componentTypeId, level_id: curLevelId(), point: [point.x, point.y], rotation: rot, offset: app.componentOffset || 0 });
  if (r) { noteTypeUsed(app.componentTypeId); await refresh(); const f = familyOfType(app.componentTypeId); setPrompt(`Placed ${f ? f.name : "a component"}. Click to place another, Space turns it, Esc stops.`); }
};

// Most Recently Used Types: kept per user in the browser, by type id within the open project
function mruTypes() { try { return JSON.parse(localStorage.getItem("openarch.mruTypes") || "[]"); } catch { return []; } }
function noteTypeUsed(id) {
  if (id == null) return;
  const list = [id, ...mruTypes().filter((x) => x !== id)].slice(0, 10);
  try { localStorage.setItem("openarch.mruTypes", JSON.stringify(list)); } catch { /* storage off: not kept */ }
}

function syncPlacement(tool) {
  const t = app.info.family_types.find((x) => x.id === placeTypeId(tool));
  Plan.setPlacement(t ? t.width : 900, tool);
}

async function startPlacement(tool) {
  // doors and windows go into the walls an elevation or section shows, too
  if (app.view.kind === "elevation" && (tool === "door" || tool === "window")) { Elev.startPlace(tool); syncPlacement(tool); updateRibbonContext(true); return; }
  if (!(await ensurePlan(tool === "door" ? "A door" : "A window"))) return;
  Plan.setTool(tool);
  syncPlacement(tool);
  if (tool === "door" || tool === "window") updateRibbonContext(true);
}

Plan.callbacks.placeInstance = async (wallId, point) => {
  const tool = Plan.tool;
  const [flip_hand, flip_facing] = [[false, false], [true, false], [true, true], [false, true]][app.placeFlip || 0];
  const r = await run("place_instance", { type_id: placeTypeId(tool), host_id: wallId, point: [point.x, point.y], flip_hand, flip_facing });
  const what = tool === "hosted" ? "component" : tool;
  if (r && (tool === "door" || tool === "window")) await Tags.placed(r.id);
  if (r) { noteTypeUsed(placeTypeId(tool)); await refresh(); setPrompt(r.warning ? `Placed a ${what}. ${r.warning}` : `Placed a ${what}. Click another wall or press Esc.`); }
};

// options bar: wall options while the wall tool is active, join options for the Wall Joins tool
function renderOptionsBar() {
  const bar = $("#optionsbar");
  const inPlan = app.view.kind === "plan";
  const wallTool = inPlan && Plan.tool === "wall", joinTool = inPlan && Plan.tool === "joins", editTool = inPlan && (Plan.isEditTool() || Plan.tool === "split" || Plan.tool === "splitgap" || Plan.tool === "legendcomp"), sketchTool = Sketch.active;
  const levelTool = app.view.kind === "elevation" && Elev.tool === "level", elevTool = inPlan && Plan.tool === "elevation", gridTool = inPlan && Plan.tool === "grid";
  const secTool = inPlan && Plan.tool === "section";
  // Place Wall and Place Component add their panels to the Modify tab (one pass covers both)
  updateRibbonContext();
  const geomJoin = JoinTool.active && JoinTool.op === "join";
  bar.hidden = !(wallTool || joinTool || editTool || sketchTool || levelTool || elevTool || gridTool || secTool || geomJoin);
  // Join Geometry's one option, in any view it runs in
  let gj = $("#ob-geomjoin");
  if (!gj) { gj = document.createElement("span"); gj.id = "ob-geomjoin"; bar.append(gj); }
  gj.hidden = !geomJoin;
  $("#ob-section").hidden = !secTool;
  $("#ob-grid").hidden = !gridTool;
  $("#ob-level").hidden = !levelTool;
  $("#ob-elev").hidden = !elevTool;
  $("#ob-wall").hidden = !wallTool;
  $("#ob-joins").hidden = !joinTool;
  $("#ob-edit").hidden = !editTool;
  $("#ob-sketch").hidden = !sketchTool;
  if (geomJoin) {
    const c = el("input", { type: "checkbox", id: "ob-multiple-join", checked: JoinTool.multiple, onchange: () => { JoinTool.multiple = c.checked; } });
    gj.replaceChildren(el("label", { title: "Keep the first element and join each element picked after it to it" }, [c, " Multiple Join"]));
    return;
  }
  if (secTool) { renderSectionBar(); return; }
  if (gridTool) {
    const go = Plan.gridOptions(), sh = $("#ob-grid-shape"), off = $("#ob-grid-offset");
    sh.value = go.shape; off.value = go.offset;
    $("#ob-grid-offset-label").hidden = go.shape !== "pick";
    sh.onchange = () => { Plan.setGridOptions({ shape: sh.value }); renderOptionsBar(); };
    off.onchange = () => Plan.setGridOptions({ offset: parseFloat(off.value) || 0 });
    return;
  }
  if (levelTool || elevTool) return;
  if (sketchTool) { renderSketchBar(); return; }
  if (joinTool) { renderJoinBar(); return; }
  if (editTool) { renderEditBar(); return; }
  if (bar.hidden) return;
  const sel = $("#ob-location");
  sel.replaceChildren(...app.info.location_lines.map((l) => { const o = new Option(l.label, l.value); o.selected = l.value === app.locationLine; return o; }));
  sel.onchange = () => { app.locationLine = sel.value; updatePlanExtents(); renderProperties(); };
  const fl = $("#ob-flip");
  fl.checked = !!app.flipped;
  fl.onchange = () => { app.flipped = fl.checked; updatePlanExtents(); };
  const h = $("#ob-height");
  h.value = app.height;
  h.onchange = () => { const v = parseFloat(h.value); if (v > 0) { app.height = v; renderProperties(); } };
  // Height: up to a level above, or unconnected at a typed height. The default is the next building storey up.
  const topSel = $("#ob-top");
  const above = levelsAbove(curLevelId());
  const auto = above.find((l) => l.building_story);
  topSel.replaceChildren(
    new Option(auto ? `Up to level: ${auto.name} (next storey)` : "Unconnected", "auto"),
    new Option("Unconnected", "unconnected"),
    ...above.map((l) => new Option(`Up to level: ${l.name}`, String(l.id))),
  );
  topSel.value = app.wallTop === "auto" || app.wallTop === "unconnected" ? app.wallTop : String(app.wallTop);
  if (topSel.value !== String(app.wallTop)) topSel.value = "auto";
  topSel.onchange = () => { app.wallTop = topSel.value === "auto" || topSel.value === "unconnected" ? topSel.value : Number(topSel.value); renderOptionsBar(); renderProperties(); };
  const unconnected = app.wallTop === "unconnected" || (app.wallTop === "auto" && !auto) || (app.wallTop !== "auto" && !above.some((l) => l.id === app.wallTop));
  $("#ob-height-label").hidden = !unconnected;
  // the draw shapes are a palette in the ribbon (Modify | Place Wall); only Sides stays in the options bar
  if (!$("#ob-sides")) {
    const sl = document.createElement("label"); sl.id = "ob-sides-label"; sl.append("Sides ");
    const sides = document.createElement("input"); sides.id = "ob-sides"; sides.type = "number"; sides.min = "3"; sides.max = "64"; sides.style.width = "52px";
    sl.append(sides);
    $("#ob-wall").prepend(sl);
  }
  const wo = Plan.wallOptions();
  const sd = $("#ob-sides");
  sd.value = wo.sides;
  sd.onchange = () => { const v = parseInt(sd.value, 10); if (v >= 3) Plan.setWallOptions({ sides: v }); };
  $("#ob-sides-label").hidden = !(wo.shape === "polygon_in" || wo.shape === "polygon_out");
}

// ---- Array: its options, appended to the Modify tab (Modify | Array) ---------------
// Linear or Radial, Group and Associate (on: the members are instances of one group, kept as an array), Number,
// Move To, and Constrain for a linear array or the angle and centre for a radial one.
function arrayContext() {
  const kindOfView = app.view.kind;
  const on = (kindOfView === "plan" && Plan.tool === "array" && !Sketch.active) || (kindOfView === "elevation" && Elev.tool === "array") || (kindOfView === "3d" && ed3 && ed3.tool === "array");
  if (!on) return null;
  // an elevation repeats along the view only (nothing turns about a level line)
  const o = Plan.editOptions(), radial = o.arrayKind === "radial" && kindOfView !== "elevation";
  const set = (patch) => { Plan.setEditOptions(patch); try { localStorage.setItem("openarch.edit", JSON.stringify(Plan.editOptions())); } catch {} updateRibbonContext(); };
  const kind = (k, label, icon) => {
    const b = sketchButton({ label, icon }, true, () => { set({ arrayKind: k }); if (ed3 && ed3.tool === "array") { ed3.pts = []; setPrompt(ed3Prompt()); draw3DEdit(); } }, (k === "radial") === radial);
    if (k === "radial" && kindOfView === "elevation") { b.disabled = true; b.title = "Radial: works in plan and 3D views"; }
    return b;
  };
  const ga = sketchButton({ label: "Group and Associate", icon: "groupAssociate" }, false, () => set({ arrayAssociate: !o.arrayAssociate }), o.arrayAssociate !== false);
  ga.title = "Group and Associate: the members are instances of one group, kept as an array whose number and spacing can change later. Off: separate copies.";
  const field = (label, input, title) => { const f = el("label", { className: "rb-field", title }, [el("span", { textContent: label }), input]); return f; };
  const num = el("input", { type: "number", min: radial ? "3" : "2", max: "200", step: "1", value: o.arrayCount, id: "rb-array-number" });
  num.onchange = () => { const v = Math.round(parseFloat(num.value)); const min = radial ? 3 : 2; if (v >= min && v <= 200) set({ arrayCount: v }); else { setPrompt(`The number must be from ${min} to 200.`, true); num.value = o.arrayCount; } };
  const to = el("select", { id: "rb-array-moveto" }, [new Option("2nd", "second", false, o.arrayMoveTo === "second"), new Option("Last", "last", false, o.arrayMoveTo === "last")]);
  to.onchange = () => set({ arrayMoveTo: to.value });
  const items = [
    { node: kind("linear", "Linear", "arrayLinear") }, { node: kind("radial", "Radial", "arrayRadial") },
    { big: true, node: ga },
    { node: field("Number", num, "How many members, the original included"), brk: true }, { node: field("Move To", to, "2nd: the second member is placed and the rest follow at that spacing. Last: the last member is placed and the rest are spaced evenly between.") },
  ];
  if (radial && kindOfView === "3d") {
    // in 3D the centre is the first click
  } else if (radial) {
    const ang = el("input", { type: "number", step: "any", value: o.angle, id: "rb-array-angle", title: "Type an angle and press Enter to make the array now" });
    ang.onkeydown = (e) => { if (e.key !== "Enter") return; const v = parseFloat(ang.value); if (!isNaN(v)) { Plan.setEditOptions({ angle: ang.value }); Plan.arrayByAngle(v); } };
    items.push({ node: field("Angle", ang), brk: true },
      { node: sketchButton({ label: "Place Centre", icon: "rotate" }, true, () => set({ centrePlace: true }), o.centrePlace) },
      { node: sketchButton({ label: "Default Centre", icon: "rotate" }, true, () => Plan.resetEditCentre(), false) });
  } else {
    items.push({ big: true, node: sketchButton({ label: "Constrain", icon: "constrain" }, false, () => set({ arrayConstrain: !o.arrayConstrain }), o.arrayConstrain) });
  }
  return { auto: true, key: `array:${o.arrayKind}`, title: "Array", groups: [{ label: "Array", items }] };
}
Elev.callbacks.arrayOptions = () => Plan.editOptions();
// an elevation's array: model elements across the view and up (levels up only), the view's own lines in its plane
Elev.callbacks.array = async (ids, du, dz) => {
  const f = Elev.data.frame, d = Elev.data, o = Plan.editOptions();
  const own = new Set([...(d.detail_lines || []), ...(d.regions || []), ...(d.text_notes || [])].map((x) => x.id));
  const det = ids.filter((i) => own.has(i)), model = ids.filter((i) => !own.has(i));
  // an array going up is made of separate copies (Group and Associate goes across only)
  const associate = o.arrayAssociate !== false && Math.abs(dz) < 1;
  const count = Math.max(2, o.arrayCount | 0), base = { kind: "linear", count, move_to: o.arrayMoveTo, associate };
  let ok = false;
  if (model.length) ok = !!(await run("array", { ...base, ids: model, dx: f.right[0] * du, dy: f.right[1] * du, dz })) || ok;
  if (det.length) ok = !!(await run("array", { ...base, ids: det, dx: du, dy: dz })) || ok;
  await refresh();
  if (ok) setPrompt(`Arrayed: ${count} members${associate ? ", grouped and associated" : Math.abs(dz) >= 1 && o.arrayAssociate !== false ? " as separate copies (Group and Associate goes across, not up)" : ""}.`);
};
Plan.callbacks.array = async (p) => {
  const r = await run("array", p);
  if (!r) return; // run() has already put the reason in the status bar
  await refresh();
  setPrompt(`Arrayed: ${p.count} members${r.array != null ? ", grouped and associated. Select a member to change the number" : ""}.`);
};

// ---- Place Wall: the draw palette, appended to the Modify tab ---------------
const WALL_SHAPES = ["pick_lines", "line", "rectangle", "polygon_in", "polygon_out", "circle", "arc_3pt", "arc_centre", "ellipse", "partial_ellipse", "spline"];
function wallContext() {
  if (app.view.kind !== "plan" || Plan.tool !== "wall" || Sketch.active) return null;
  const cur = Plan.wallOptions().shape;
  const draws = WALL_SHAPES.map((id) => ({ ...Sketch.TOOLS[id], onclick: () => { Plan.setWallOptions({ shape: id }); renderOptionsBar(); }, on: cur === id }));
  return { auto: true, key: `wall:${cur}`, title: "Place Wall", groups: [
    { label: "Mode", items: [{ label: "Modify", ico: "Se", big: true, onclick: () => Plan.setTool("select") }] },
    { label: "Draw", items: draws },
  ] };
}
const renderWallRibbon = () => updateRibbonContext();

// ---- Place Component: Load Family and the placement choice, appended to the Modify tab ----
function componentContext() {
  if (app.view.kind !== "plan" || (Plan.tool !== "component" && Plan.tool !== "hosted") || Sketch.active) return null;
  const hosted = Plan.tool === "hosted";
  const face = sketchButton({ label: "Place on Face", icon: "pickFaces" }, false, () => {}, false);
  face.disabled = true; face.title = "Place on Face: not built yet";
  const load = sketchButton({ label: "Load Family", icon: "loadFamily" }, false, () => FamModel.loadFile(async () => { await refresh(); renderProperties(); }), false);
  return { auto: true, key: `component:${hosted}`, title: hosted ? "Place on Face" : "Place Component", groups: [
    { label: "Mode", items: [{ label: "Modify", ico: "Se", big: true, onclick: () => Plan.setTool("select") }, { big: true, node: load }] },
    { label: "Placement", items: hosted
      ? [{ node: sketchButton({ label: "Place on Wall", icon: "wall" }, false, () => {}, true) }]
      : [{ node: sketchButton({ label: "Place on Work Plane", icon: "setWp" }, false, () => {}, true) }, { node: face }] },
  ] };
}
const renderComponentRibbon = () => updateRibbonContext();

// ---- Modify tools ---------------------------------------------------------------------
// Select leaves whatever tool is running; the family and annotation editors have their own Select commands.
function selectTool() {
  if (Sketch.active) { Sketch.setTool("select"); renderSketchRibbon(); return; }
  if (app.view.kind === "plan") Plan.setTool("select");
  else if (app.view.kind === "elevation") Elev.setTool("select");
  else if (app.view.kind === "sheet") SheetView.setTool("select");
  else setPrompt("Click in the view to select, or pick a view in the Project Browser.");
  updateRibbonContext();
}
// Properties in the Modify tab shows or hides the Properties palette; the Project Browser stays and takes the column.
function toggleProperties() {
  const hidden = $("#workspace").classList.toggle("no-props");
  setPrompt(hidden ? "Properties palette hidden. Properties shows it again." : "Properties palette shown.");
}

const ELEV_EDIT = new Set(["move", "copy", "align", "array", "measure"]);
// Move, Copy and Rotate in the 3D view. Points are picked where the line of sight meets the plane of the current
// level; the selection moves in plan (heights stay). Move and Copy: a base point, then where it goes. Rotate: the
// centre, a point that gives the start direction, then the end direction. Esc cancels.
let ed3 = null; // { tool, pts: [[x, y] mm], z: metres, hover: { x, y, snap } }
function start3DEdit(name) {
  if (!app.selection.length) { setPrompt(`Select what to ${name}, then pick ${EDIT_PROMPT[name]}.`, true); return; }
  ed3 = { tool: name, pts: [], z: (currentLevel().elevation_mm || 0) / 1000 };
  $("#viewport").style.cursor = "crosshair";
  setPrompt(ed3Prompt());
}
function ed3Prompt() {
  if (!ed3) return "";
  const n = ed3.pts.length, name = EDIT_PROMPT[ed3.tool];
  if (ed3.tool === "mirror") return n ? `${name}: click the second point of the mirror axis.` : `${name}: click the first point of the mirror axis (a copy is mirrored; the original stays). Esc cancels.`;
  if (ed3.tool === "array") {
    const o = Plan.editOptions(), last = o.arrayMoveTo === "last";
    if (o.arrayKind === "radial") return [`${name}: click the centre of the array (on the level plane). Esc cancels.`, `${name}: click to set the start direction.`, `${name}: click to set the ${last ? "last" : "second"} member's direction.`][n];
    return n ? `${name}: click where the ${last ? "last member goes (the rest spaced evenly between)" : "second member goes (the spacing)"}.` : `${name}: click the start point (on the level plane). Esc cancels.`;
  }
  if (ed3.tool === "rotate") return [`${name}: click the centre of rotation (on the level plane). Esc cancels.`, `${name}: click to set the start direction.`, `${name}: click to set the end direction.`][n];
  return n ? `${name}: click where the base point goes.` : `${name}: click the base point (on the level plane). Esc cancels.`;
}
function end3DEdit(msg) { const was = ed3 && ed3.tool; ed3 = null; $("#viewport").style.cursor = ""; draw3DEdit(); if (msg) setPrompt(msg); if (was === "array") updateRibbonContext(); }
// a radial array in 3D picks its points as Rotate does
const ed3Turns = () => ed3 && (ed3.tool === "rotate" || (ed3.tool === "array" && Plan.editOptions().arrayKind === "radial"));
// What the 3D Modify tools snap to: the corners of the model (app.scenePts) and its edges (app.sceneEdges, both ends
// of each, x y z in metres). An edge is where two faces meet at an angle or where a face ends; the diagonals that
// split a flat face into triangles are left out. Points are counted once per mm.
function snapGeometry3D(meshes) {
  const key = (v, i) => `${Math.round(v[i] * 1000)},${Math.round(v[i + 1] * 1000)},${Math.round(v[i + 2] * 1000)}`;
  const seen = new Set(), pts = [], edges = new Map();
  for (const m of meshes) {
    const v = m.verts;
    for (let t = 0; t + 17 < v.length && pts.length < 60000; t += 18) {
      const ks = [key(v, t), key(v, t + 6), key(v, t + 12)];
      // the face normal from the corners (the stored normals may be smoothed)
      const ax = v[t + 6] - v[t], ay = v[t + 7] - v[t + 1], az = v[t + 8] - v[t + 2], bx = v[t + 12] - v[t], by = v[t + 13] - v[t + 1], bz = v[t + 14] - v[t + 2];
      let n = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
      const nl = Math.hypot(n[0], n[1], n[2]);
      if (nl < 1e-12) continue;
      n = n.map((c) => c / nl);
      for (let j = 0; j < 3; j++) {
        if (!seen.has(ks[j])) { seen.add(ks[j]); pts.push(v[t + j * 6], v[t + j * 6 + 1], v[t + j * 6 + 2]); }
        const a = j, b = (j + 1) % 3, ek = ks[a] < ks[b] ? `${m.id}|${ks[a]}|${ks[b]}` : `${m.id}|${ks[b]}|${ks[a]}`;
        const e = edges.get(ek);
        if (e) e.n.push(n);
        else edges.set(ek, { p: [v[t + a * 6], v[t + a * 6 + 1], v[t + a * 6 + 2], v[t + b * 6], v[t + b * 6 + 1], v[t + b * 6 + 2]], n: [n] });
      }
    }
  }
  const E = [];
  for (const e of edges.values()) {
    const flat = e.n.length === 2 && e.n[0][0] * e.n[1][0] + e.n[0][1] * e.n[1][1] + e.n[0][2] * e.n[1][2] > 0.999;
    if (!flat && E.length < 120000) E.push(...e.p);
  }
  app.scenePts = pts;
  app.sceneEdges = E;
}
// The point a 3D pick lands on, in this order: a corner of the model within 10 pixels, the middle of an edge within
// 10 pixels, the nearest point of an edge within 6 pixels, else the level plane. A snap gives its plan position.
function point3D(sx, sy) {
  const vp = app.vp, P = app.scenePts || [], E = app.sceneEdges || [], pr = vp.projector();
  const hit = (snap, q) => ({ x: Math.round(q[0] * 1000), y: Math.round(q[1] * 1000), z: q[2], snap });
  let best = null, bd = 10;
  for (let i = 0; i + 2 < P.length; i += 3) {
    const q = pr(P[i], P[i + 1], P[i + 2]);
    if (!q) continue;
    const d = Math.hypot(q.x - sx, q.y - sy);
    if (d < bd) { bd = d; best = [P[i], P[i + 1], P[i + 2]]; }
  }
  if (best) return hit("end", best);
  bd = 10;
  for (let i = 0; i + 5 < E.length; i += 6) {
    const m = [(E[i] + E[i + 3]) / 2, (E[i + 1] + E[i + 4]) / 2, (E[i + 2] + E[i + 5]) / 2], q = pr(m[0], m[1], m[2]);
    if (!q) continue;
    const d = Math.hypot(q.x - sx, q.y - sy);
    if (d < bd) { bd = d; best = m; }
  }
  if (best) return hit("mid", best);
  // nearest: the closest edge on screen, then the point along it whose pixel is closest (a line stays a line on
  // screen, so the distance has one minimum and a ternary search finds it)
  bd = 6;
  let edge = -1;
  for (let i = 0; i + 5 < E.length; i += 6) {
    const a = pr(E[i], E[i + 1], E[i + 2]), b = pr(E[i + 3], E[i + 4], E[i + 5]);
    if (!a || !b) continue;
    const dx = b.x - a.x, dy = b.y - a.y, l2 = dx * dx + dy * dy;
    const t = l2 ? Math.max(0, Math.min(1, ((sx - a.x) * dx + (sy - a.y) * dy) / l2)) : 0;
    const d = Math.hypot(a.x + dx * t - sx, a.y + dy * t - sy);
    if (d < bd) { bd = d; edge = i; }
  }
  if (edge >= 0) {
    const at = (t) => [0, 1, 2].map((k) => E[edge + k] + (E[edge + 3 + k] - E[edge + k]) * t);
    const dist = (t) => { const p = at(t), q = pr(p[0], p[1], p[2]); return q ? Math.hypot(q.x - sx, q.y - sy) : 1e9; };
    let lo = 0, hi = 1;
    for (let k = 0; k < 40; k++) { const m1 = lo + (hi - lo) / 3, m2 = hi - (hi - lo) / 3; if (dist(m1) < dist(m2)) hi = m2; else lo = m1; }
    return hit("near", at((lo + hi) / 2));
  }
  const g = vp.groundAt(sx, sy, ed3.z);
  return g ? { x: Math.round(g[0] * 1000), y: Math.round(g[1] * 1000), snap: false, z: ed3.z } : null;
}
// the rubber band from the last point to the cursor on the level plane, the snap mark, and the distance or angle
// ---- wall end grips in 3D: at the ends of each selected wall's location line, on its base (the work plane it is
// drawn on); dragging one moves that end across that plane, as in plan
let grips3 = [], grip3 = null; // [{ id, end, x, y, z }] in mm; the one dragged: { g, at: [x, y] }
async function refreshGrips3D() {
  const ids = app.view.kind === "3d" ? app.selection : [];
  const r = ids.length ? await run("wall_ends", { ids }) : null;
  grips3 = r ? r.walls.flatMap((w) => [0, 1].map((end) => ({ id: w.id, end, x: (end ? w.end : w.start)[0], y: (end ? w.end : w.start)[1], z: w.z_mm }))) : [];
  // one toposolid or floor selected: its points (and bare boundary corners) drag up and down
  if (ids.length === 1) {
    const s = await Backend.call("shape_points", { id: ids[0] }).catch(() => null);
    if (s && s.kind) {
      grips3.push(...s.points.map((q, i) => ({ id: ids[0], shape: s, i, x: q[0], y: q[1], z: s.base + q[2], rel: q[2] })));
      grips3.push(...s.corners.map((q) => ({ id: ids[0], shape: s, i: null, x: q[0], y: q[1], z: s.base, rel: 0 })));
    }
  }
  draw3DEdit();
}
// a shape point dragged in 3D: how far up (mm) the cursor has gone, by how long a metre up looks there on screen
function shapeLift(g, sy0, sy) {
  const a = app.vp.project([g.x / 1000, g.y / 1000, g.z / 1000]), b = app.vp.project([g.x / 1000, g.y / 1000, g.z / 1000 + 1]);
  if (!a || !b || Math.abs(a.y - b.y) < 2) return 0;
  return Math.round(((sy0 - sy) / (a.y - b.y)) * 1000);
}
async function commitShapeLift(g, dz) {
  const s = g.shape, pts = s.points.map((q) => q.slice());
  if (g.i != null) pts[g.i][2] += dz; else pts.push([g.x, g.y, dz]);
  const ok = await run(s.kind === "floor" ? "set_floor_points" : s.kind === "roof" ? "set_roof_points" : "set_toposolid_points", { id: g.id, points: pts, lines: null });
  if (ok) { await refresh(); renderProperties(); setPrompt(`Point ${dz > 0 ? "raised" : "lowered"} ${Math.abs(dz)} mm.`); }
}
const grip3At = (sx, sy) => grips3.find((g) => { const s = app.vp.project([g.x / 1000, g.y / 1000, g.z / 1000]); return s && Math.abs(s.x - sx) <= 7 && Math.abs(s.y - sy) <= 7; });
function drawGrips3D(c) {
  const acc = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#1d6fb8";
  for (const g of grips3) {
    if (g.shape) {
      // a shape point: a small square, lifted while dragged, with a dashed line from where it was
      const dz = grip3 && grip3.g === g ? grip3.dz || 0 : 0;
      const o = app.vp.project([g.x / 1000, g.y / 1000, g.z / 1000]), s = app.vp.project([g.x / 1000, g.y / 1000, (g.z + dz) / 1000]);
      if (!o || !s) continue;
      if (dz) { c.strokeStyle = acc; c.setLineDash([5, 4]); c.beginPath(); c.moveTo(o.x, o.y); c.lineTo(s.x, s.y); c.stroke(); c.setLineDash([]); c.fillStyle = acc; c.font = "11px system-ui"; c.fillText(`${dz > 0 ? "+" : ""}${dz}`, s.x + 8, s.y - 6); }
      c.fillStyle = g.i == null ? "#fff" : acc; c.strokeStyle = acc; c.lineWidth = 1.5;
      c.fillRect(s.x - 4, s.y - 4, 8, 8); c.strokeRect(s.x - 4, s.y - 4, 8, 8);
      continue;
    }
    const at = grip3 && grip3.g === g && grip3.at ? grip3.at : [g.x, g.y];
    const s = app.vp.project([at[0] / 1000, at[1] / 1000, g.z / 1000]);
    if (!s) continue;
    if (grip3 && grip3.g === g) { const o = app.vp.project([g.x / 1000, g.y / 1000, g.z / 1000]); c.strokeStyle = acc; c.setLineDash([5, 4]); c.beginPath(); c.moveTo(o.x, o.y); c.lineTo(s.x, s.y); c.stroke(); c.setLineDash([]); }
    c.fillStyle = "#fff"; c.strokeStyle = acc; c.lineWidth = 1.5;
    c.beginPath(); c.arc(s.x, s.y, 5, 0, Math.PI * 2); c.fill(); c.stroke();
  }
}
// the section box's face grips take a press before anything else in the 3D view
$("#viewport").addEventListener("pointerdown", (e) => {
  if (ed3 || e.button !== 0 || app.view.kind !== "3d" || !SectionBoxUI.down(e.offsetX, e.offsetY)) return;
  e.stopImmediatePropagation();
  $("#viewport").setPointerCapture(e.pointerId);
}, true);
$("#viewport").addEventListener("pointermove", (e) => { if (SectionBoxUI.move(e.offsetX, e.offsetY)) { e.stopImmediatePropagation(); draw3DEdit(); } }, true);
$("#viewport").addEventListener("pointerup", (e) => { if (SectionBoxUI.dragging) { e.stopImmediatePropagation(); SectionBoxUI.up(); } }, true);
$("#viewport").addEventListener("pointerdown", (e) => {
  if (ed3 || e.button !== 0 || !grips3.length) return;
  const g = grip3At(e.offsetX, e.offsetY);
  if (!g) return;
  // the grip takes the press: the view neither selects nor orbits
  e.stopImmediatePropagation();
  $("#viewport").setPointerCapture(e.pointerId);
  grip3 = g.shape ? { g, sy0: e.offsetY, dz: 0 } : { g, at: null };
}, true);
$("#viewport").addEventListener("pointermove", (e) => {
  if (!grip3) return;
  e.stopImmediatePropagation();
  if (grip3.g.shape) { grip3.dz = shapeLift(grip3.g, grip3.sy0, e.offsetY); draw3DEdit(); return; }
  const p = app.vp.groundAt(e.offsetX, e.offsetY, grip3.g.z / 1000);
  if (p) grip3.at = [Math.round(p[0] * 1000), Math.round(p[1] * 1000)];
  draw3DEdit();
}, true);
$("#viewport").addEventListener("pointerup", async (e) => {
  if (!grip3) return;
  e.stopImmediatePropagation();
  const { g, at, dz } = grip3; grip3 = null;
  if (g.shape) { if (dz) await commitShapeLift(g, dz); refreshGrips3D(); return; }
  if (at && Math.hypot(at[0] - g.x, at[1] - g.y) > 1) { if (await run("move_wall_end", { id: g.id, end: g.end, point: at })) { await refresh(); renderProperties(); } }
  refreshGrips3D();
}, true);

function draw3DEdit() {
  const cv = $("#viewport"), ov = $("#vp-over");
  const showGrips = !ed3 && (grips3.length || SectionBoxUI.box) && app.view.kind === "3d";
  ov.classList.toggle("on", !!ed3 || !!showGrips);
  if (!app.vp) return;
  if (showGrips) {
    ov.width = cv.clientWidth; ov.height = cv.clientHeight;
    const c = ov.getContext("2d");
    c.clearRect(0, 0, ov.width, ov.height);
    SectionBoxUI.draw(c);
    drawGrips3D(c);
    return;
  }
  if (!ed3) return;
  ov.width = cv.clientWidth; ov.height = cv.clientHeight;
  const c = ov.getContext("2d"), acc = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#1d6fb8";
  const S = (p) => app.vp.project([p[0] / 1000, p[1] / 1000, ed3.z]);
  c.clearRect(0, 0, ov.width, ov.height);
  const h = ed3.hover, P = ed3.pts;
  c.strokeStyle = acc; c.fillStyle = acc; c.lineWidth = 1.5;
  for (const p of P) { const s = S(p); c.beginPath(); c.arc(s.x, s.y, 3.5, 0, Math.PI * 2); c.fill(); }
  if (h) {
    const s = h.snap ? app.vp.project([h.x / 1000, h.y / 1000, h.z]) : S([h.x, h.y]);
    // the snap's mark: a square on a corner, a triangle on the middle of an edge, an X on an edge, a cross on the plane
    c.beginPath();
    if (h.snap === "end") c.rect(s.x - 5, s.y - 5, 10, 10);
    else if (h.snap === "mid") { c.moveTo(s.x, s.y - 6); c.lineTo(s.x + 6, s.y + 5); c.lineTo(s.x - 6, s.y + 5); c.closePath(); }
    else if (h.snap === "near") { c.moveTo(s.x - 5, s.y - 5); c.lineTo(s.x + 5, s.y + 5); c.moveTo(s.x + 5, s.y - 5); c.lineTo(s.x - 5, s.y + 5); }
    else { c.moveTo(s.x - 6, s.y); c.lineTo(s.x + 6, s.y); c.moveTo(s.x, s.y - 6); c.lineTo(s.x, s.y + 6); }
    c.stroke();
    const from = ed3Turns() && P.length ? P[0] : P[P.length - 1];
    if (from) {
      const a = S(from), b = S([h.x, h.y]);
      c.setLineDash([6, 4]); c.beginPath(); c.moveTo(a.x, a.y); c.lineTo(b.x, b.y); c.stroke(); c.setLineDash([]);
      let txt = `${Math.round(Math.hypot(h.x - from[0], h.y - from[1]))}`;
      if (ed3Turns() && P.length === 2) {
        const a0 = Math.atan2(P[1][1] - P[0][1], P[1][0] - P[0][0]), a1 = Math.atan2(h.y - P[0][1], h.x - P[0][0]);
        txt = `${Math.round(((a1 - a0) * 180) / Math.PI * 10) / 10}\u00B0`;
      }
      c.font = "12px system-ui, sans-serif"; c.fillStyle = "#fffbe6"; const tw = c.measureText(txt).width;
      c.fillRect(b.x + 10, b.y + 8, tw + 8, 17); c.fillStyle = "#222"; c.fillText(txt, b.x + 14, b.y + 21);
    }
  }
}
async function click3DEdit(sx, sy) {
  const g = point3D(sx, sy);
  if (!g) { setPrompt("Click on the model or the ground in front of the camera.", true); return; }
  ed3.pts.push([g.x, g.y]);
  draw3DEdit();
  const P = ed3.pts, ids = [...app.selection];
  if ((ed3.tool === "move" || ed3.tool === "copy") && P.length === 2) {
    const r = await run("transform", { kind: "move", ids, dx: P[1][0] - P[0][0], dy: P[1][1] - P[0][1], copy: ed3.tool === "copy", disjoin: false });
    const done = ed3.tool;
    end3DEdit();
    if (r) { await refresh(); if (done === "copy" && r.ids) { app.selection = r.ids; app.vp?.setSelection(r.ids); renderProperties(); } setPrompt(`${EDIT_PROMPT[done]} done.`); }
    return;
  }
  if (ed3.tool === "array" && P.length === (ed3Turns() ? 3 : 2)) {
    const o = Plan.editOptions(), count = Math.max(ed3Turns() ? 3 : 2, o.arrayCount | 0);
    let p;
    if (ed3Turns()) {
      const a0 = Math.atan2(P[1][1] - P[0][1], P[1][0] - P[0][0]), a1 = Math.atan2(P[2][1] - P[0][1], P[2][0] - P[0][0]);
      p = { kind: "radial", ids, cx: P[0][0], cy: P[0][1], angle_deg: Math.round(((a1 - a0) * 180) / Math.PI * 100) / 100, count, move_to: o.arrayMoveTo };
    } else p = { kind: "linear", ids, dx: P[1][0] - P[0][0], dy: P[1][1] - P[0][1], count, move_to: o.arrayMoveTo };
    p.associate = o.arrayAssociate !== false;
    const r = await run("array", p);
    end3DEdit();
    if (r) { await refresh(); setPrompt(`Arrayed: ${count} members.`); }
    return;
  }
  if (ed3.tool === "mirror" && P.length === 2) {
    const r = await run("transform", { kind: "mirror", ids, a: P[0], b: P[1], copy: true, disjoin: false });
    end3DEdit();
    if (r) { await refresh(); if (r.ids) { app.selection = r.ids; app.vp?.setSelection(r.ids); renderProperties(); } setPrompt("Mirrored."); }
    return;
  }
  if (ed3.tool === "rotate" && P.length === 3) {
    const a0 = Math.atan2(P[1][1] - P[0][1], P[1][0] - P[0][0]), a1 = Math.atan2(P[2][1] - P[0][1], P[2][0] - P[0][0]);
    const deg = Math.round(((a1 - a0) * 180) / Math.PI * 100) / 100;
    const r = await run("transform", { kind: "rotate", ids, cx: P[0][0], cy: P[0][1], angle_deg: deg, copy: false, disjoin: false });
    end3DEdit();
    if (r) { await refresh(); setPrompt(`Rotated ${deg}\u00B0.`); }
    return;
  }
  setPrompt(ed3Prompt());
}
// the rubber band follows the pointer while a 3D Modify tool picks points
$("#viewport").addEventListener("pointermove", (e) => { if (!ed3 || e.buttons) return; ed3.hover = point3D(e.offsetX, e.offsetY); draw3DEdit(); });
// Esc leaves a 3D Modify tool before anything else sees the key
document.addEventListener("keydown", (e) => { if (ed3 && e.key === "Escape") { e.stopPropagation(); end3DEdit("Cancelled."); } }, true);

// Split Element and Split with Gap: walls in a plan
async function startSplitTool(name) {
  if (!(await ensurePlan(name === "split" ? "Split" : "Split with Gap"))) return;
  Plan.setTool(name);
  renderOptionsBar();
}
Plan.callbacks.splitWall = async (id, point, gap) => {
  const r = await run("split_wall", { id, point: [Math.round(point.x * 1000) / 1000, Math.round(point.y * 1000) / 1000], gap_mm: gap });
  if (r) { await refresh(); setPrompt(gap ? `Split with a ${gap} mm gap. Click another wall or press Esc.` : "Split. Click another wall or press Esc."); }
};

async function startEditTool(name) {
  if(app.view.kind==="sheet"&&["move","copy","rotate","mirror"].includes(name)){Revisions.startSheetEdit(name);return;}
  if (app.view.kind === "3d") {
    if (["move", "copy", "rotate", "mirror", "array"].includes(name)) { start3DEdit(name); updateRibbonContext(); }
    else setPrompt(`${EDIT_PROMPT[name] || name} works in plan views; Move, Copy, Rotate, Mirror and Array work here.`, true);
    return;
  }
  // Modify tools work where the person is: in an elevation Move, Copy and Align run in the view
  if (app.view.kind === "elevation") {
    if (ELEV_EDIT.has(name)) { Elev.setSelection(app.selection); Elev.setTool(name); }
    else setPrompt(`${EDIT_PROMPT[name] || name} works in plan views only.`, true);
    return;
  }
  if (!(await ensurePlan(EDIT_PROMPT[name] || name, { drafting: true }))) return;
  Plan.setSelection(app.selection);
  Plan.setTool(name);
}

const EDIT_PROMPT = { legendcomp: "Legend Component", split: "Split", splitgap: "Split with Gap", move: "Move", copy: "Copy", rotate: "Rotate", mirror: "Mirror", offset: "Offset", trim: "Trim/Extend", align: "Align", array: "Array", measure: "Measure" };

function renderEditBar() {
  const box = $("#ob-edit");
  const t = Plan.tool, o = Plan.editOptions();
  const save = () => { try { localStorage.setItem("openarch.edit", JSON.stringify(Plan.editOptions())); } catch {} };
  const set = (patch) => { Plan.setEditOptions(patch); save(); renderEditBar(); };
  const check = (label, key, title) => el("label", { title: title || "" }, [el("input", { type: "checkbox", checked: !!o[key], onchange: (e) => set({ [key]: e.target.checked }) }), ` ${label}`]);
  const radios = (key, items) => items.map(([v, l]) => el("label", {}, [el("input", { type: "radio", name: "ob-" + key, checked: o[key] === v, onchange: () => set({ [key]: v }) }), ` ${l}`]));
  const kids = [el("b", { textContent: EDIT_PROMPT[t] })];
  if (t === "move") kids.push(check("Constrain", "constrain", "Keep to the element's own direction or its perpendicular (Shift does the same for one move)"), check("Disjoin", "disjoin", "Break joins first: joined walls stay where they are, and a door or window may move to another wall"));
  if (t === "copy") kids.push(check("Constrain", "constrain"), check("Multiple", "multiple", "Keep placing copies from the same start point"));
  if (t === "legendcomp") {
    const types = app.legendTypes || [];
    const sel = el("select", { onchange: () => { app.legendType = Number(sel.value); renderEditBar(); } }, types.map((x) => new Option(x.label, String(x.id), false, x.id === app.legendType)));
    kids.push(el("label", {}, [" Family: ", sel]));
    const cur = types.find((x) => x.id === app.legendType);
    if (cur && cur.kind !== "Family") {
      const len = el("input", { type: "number", min: "10", step: "10", value: app.legendLength, style: "width:80px" });
      len.onchange = () => { const v = parseFloat(len.value); if (v >= 10) app.legendLength = v; else len.value = app.legendLength; };
      kids.push(el("label", {}, [` ${cur.kind === "Wall" ? "Host Length" : "Host Length (section)"} `, len, " mm"]));
    }
  }
  if (t === "splitgap") {
    const g = el("input", { type: "number", min: "1", max: "5000", step: "1", value: o.splitGap, style: "width:70px", title: "The gap left between the two pieces, mm" });
    g.onchange = () => { const v = parseFloat(g.value); if (v > 0 && v <= 5000) set({ splitGap: v }); else g.value = o.splitGap; };
    kids.push(el("label", {}, [" Joint Gap ", g, " mm"]));
  }
  if (t === "rotate") {
    const ang = el("input", { type: "number", step: "any", value: o.angle, style: "width:70px", title: "Type an angle and press Enter to rotate now" });
    ang.onkeydown = async (e) => {
      if (e.key !== "Enter") return;
      const v = parseFloat(ang.value);
      if (isNaN(v) || !app.selection.length) return;
      const c = Plan.editCentre();
      await Plan.callbacks.edit({ kind: "rotate", ids: app.selection, cx: c.x, cy: c.y, angle_deg: v, copy: o.copy, disjoin: o.disjoin });
      Plan.setTool("select");
    };
    kids.push(check("Disjoin", "disjoin"), check("Copy", "copy"), el("label", {}, ["Angle ", ang]),
      el("button", { textContent: "Place centre", onclick: () => set({ centrePlace: true }) }), el("button", { textContent: "Default centre", onclick: () => { Plan.resetEditCentre(); } }));
  }
  if (t === "array") kids.push(el("span", { textContent: " Number, Move To and the rest are in the ribbon (Modify | Array)." }));
  if (t === "mirror") kids.push(...radios("mirrorMode", [["pick", "Pick axis"], ["draw", "Draw axis"]]), check("Copy", "mirrorCopy"));
  if (t === "offset") {
    const d = el("input", { type: "number", step: "any", min: "1", value: o.offsetDist, style: "width:80px", onchange: () => set({ offsetDist: parseFloat(d.value) || 0 }) });
    kids.push(...radios("offsetMode", [["graphical", "Graphical"], ["numerical", "Numerical"]]), el("label", {}, ["Offset ", d, " mm"]), check("Copy", "offsetCopy", "Keep the original (Ctrl does the same for one pick)"), el("span", { textContent: "Tab: whole chain" }));
  }
  if (t === "trim") kids.push(...radios("trimMode", [["corner", "To corner"], ["single", "Single element"], ["multiple", "Multiple elements"]]));
  if (t === "measure") {
    kids.push(...radios("measureMode", [["points", "Between points"], ["element", "Along an element"]]));
    if (o.measureMode !== "element") kids.push(check("Chain", "measureChain", "Keep clicking: each segment is measured and the total shown in the status bar"));
  }
  if (t === "align") {
    const pf = el("select", { onchange: () => set({ prefer: pf.value }) });
    for (const [v, l] of [["all", "Any line"], ["face", "Wall faces"], ["centre", "Wall centrelines"], ["core", "Faces of core"]]) { const op = new Option(l, v); op.selected = o.prefer === v; pf.add(op); }
    kids.push(check("Multiple Alignment", "multiple", "Keep the same reference for several elements (Ctrl does the same for one pick)"), el("label", {}, ["Prefer ", pf]));
  }
  box.replaceChildren(...kids);
}

Plan.callbacks.options = () => renderEditBar();
Plan.callbacks.edit = async (p) => {
  const r = await run("transform", p);
  if (!r) return; // run() has already put the reason in the status bar
  app.selection = r.ids;
  Plan.setSelection(r.ids);
  app.vp?.setSelection(r.ids);
  await refresh();
  setPrompt(r.warning ? `${p.copy ? "Copied." : "Done."} ${r.warning}` : (p.copy ? "Copied." : "Done."), !!r.warning);
};
Plan.callbacks.offset = async (p) => {
  const r = await run("offset", p);
  if (!r) return;
  if (p.copy) { app.selection = r.ids; Plan.setSelection(r.ids); }
  await refresh();
};
Plan.callbacks.trim = async (p) => { if (await run("trim", p)) await refresh(); };
Plan.callbacks.align = async (p) => { if (await run("align", p)) await refresh(); };
try { Plan.setEditOptions(JSON.parse(localStorage.getItem("openarch.edit") || "{}")); } catch {}

// ---- Wall Joins tool ---------------------------------------------------------------
function el(tag, props = {}, kids = []) {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids);
  return e;
}
const JOIN_LABEL = { butt: "Butt", miter: "Miter", square_off: "Square off" };
const CLEANUP_LABEL = [["use_view", "Use view setting"], ["clean", "Clean join"], ["dont_clean", "Don't clean join"]];

async function renderJoinBar() {
  const box = $("#ob-joins");
  const ends = app.joinEnd || [];
  if (!ends.length) { box.replaceChildren(el("span", { textContent: "Click a wall end to edit its join. Ctrl-click adds more ends." })); return; }
  const primary = ends[ends.length - 1];
  const info = await run("wall_join_info", primary);
  if (!info) { box.replaceChildren(); return; }
  const many = ends.length > 1;
  // a change applies to the whole join, so any wall in it can carry the request
  const apply = async (extra, list = ends) => {
    let ok = false;
    for (const e of list) ok = (await run("set_wall_join", { ...e, ...extra })) || ok;
    if (ok) await refresh();
  };
  const kids = [];
  if (info.too_complex) kids.push(el("span", { textContent: "Four or more walls meet here, so only allow and disallow apply." }));
  else {
    // Configuration: Butt, Miter, Square off. A wall meeting the body of another is always a butt.
    const kindSel = el("select", { onchange: () => apply({ kind: kindSel.value }) });
    for (const k of info.kinds) {
      const op = new Option(JOIN_LABEL[k.kind], k.kind);
      op.disabled = !many && !k.enabled;
      op.selected = k.kind === info.kind;
      kindSel.add(op);
    }
    if (!info.kind) kindSel.add(new Option("-", "", true, true), 0);
    kindSel.disabled = !many && !info.kinds.some((k) => k.enabled);
    kids.push(el("label", {}, ["Configuration ", kindSel]));
    // Previous / Next step through the walls that can run through (Butt and Square off only)
    const mine = info.options.filter((o) => o.kind === info.kind);
    const stepTo = (d) => () => {
      const at = Math.max(0, mine.findIndex((o) => o.through === info.options[info.current]?.through));
      const n = mine[(at + d + mine.length) % mine.length];
      return apply({ kind: n.kind, through: n.through }, [primary]);
    };
    const can = !many && info.steps > 0 && mine.length > 1;
    kids.push(el("button", { textContent: "Previous", disabled: !can, onclick: stepTo(-1) }));
    if (can && info.current != null) kids.push(el("b", { textContent: `wall ${info.options[info.current].through} runs through` }));
    kids.push(el("button", { textContent: "Next", disabled: !can, onclick: stepTo(1) }));
    if (info.mid != null && !many) kids.push(el("span", { textContent: `Wall ${primary.id} butts into wall ${info.mid}.` }));
    else if (!info.editable && !many) kids.push(el("span", { textContent: "Configuration needs exactly two joined walls." }));
    const cleanSel = el("select", { onchange: () => apply({ cleanup: cleanSel.value }) });
    const cu = info.walls.find((w) => w.allowed)?.cleanup || "use_view";
    for (const [v, l] of CLEANUP_LABEL) { const op = new Option(l, v); op.selected = v === cu; cleanSel.add(op); }
    kids.push(el("label", {}, ["Display ", cleanSel]));
  }
  if (many) kids.push(el("span", { textContent: `${ends.length} ends selected` }));
  else for (const w of info.walls) {
    kids.push(el("button", { textContent: `${w.allowed ? "Disallow" : "Allow"} join: wall ${w.id}`, onclick: async () => {
      if (await run("set_wall_join", { id: w.id, end: w.end, allowed: !w.allowed })) await refresh();
    } }));
  }
  box.replaceChildren(...kids);
}

Plan.callbacks.joinEnd = (list) => { app.joinEnd = list; renderJoinBar(); };

// ---- Spacebar flip ---------------------------------------------------------------
// Walls: while the wall tool is active it flips the walls about to be drawn, otherwise the
// selected walls (the layers swap sides across the location line). Doors and windows: while
// placing, it steps the swing through facing and hand; on a selection it flips the swing.
async function flipAction() {
  if (app.view.kind === "plan" && Plan.isEditTool()) return false; // Space is not a flip while a Modify tool is running
  const tool = app.view.kind === "plan" ? Plan.tool : "select";
  // selected tags turn between horizontal and vertical
  if (tool === "select" && (await Tags.flipSelected())) return true;
  if (tool === "wall") {
    app.flipped = !app.flipped;
    updatePlanExtents();
    renderOptionsBar();
    setPrompt(app.flipped ? "Wall flipped: the exterior side is on the right of the drawing direction. Space flips it back." : "Wall exterior side is on the left of the drawing direction. Space flips it.");
    return true;
  }
  if (tool === "component") { Plan.rotateComponent(); return true; }
  if (tool === "door" || tool === "window" || tool === "hosted") {
    app.placeFlip = ((app.placeFlip || 0) + 1) % 4;
    const [h, f] = [[false, false], [true, false], [true, true], [false, true]][app.placeFlip];
    setPrompt(`Swing: ${h ? "hand flipped" : "normal hand"}, ${f ? "facing flipped" : "normal facing"}. Space steps through the options.`);
    return true;
  }
  if (!app.selection.length) return false;
  const kinds = await Promise.all(app.selection.map(async (id) => ({ id, d: await run("describe", { id }) })));
  const walls = kinds.filter((k) => k.d && k.d.kind === "Wall").map((k) => k.id);
  const inst = kinds.filter((k) => k.d && k.d.kind === "FamilyInstance" && ["Doors", "Windows"].includes(k.d.category)).map((k) => k.id);
  if (!walls.length && !inst.length) return false;
  if (walls.length && !(await run("flip_walls", { ids: walls }))) return true;
  if (inst.length) await run("flip_instances", { ids: inst });
  await refresh();
  return true;
}

// ---- levels, elevation markers and the project points ---------------------------------------
// Levels are drawn in an elevation (elevation.js); markers are placed in a plan. The model checks every
// change (names, pins, doors that would stop fitting) and the status bar shows why one is refused.
// Curtain Grid places grid lines on a curtain wall seen face on, so it works in an elevation or section view
function startCurtainGridTool() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind !== "elevation") { setPrompt("Curtain Grid works in an elevation or section view: open one that looks at the curtain wall.", true); return; }
  Elev.startCurtainGrid();
  updateRibbonContext(true);
}

// The Modify tab's panels for curtain walls: Placement while Curtain Grid is on, and Add/Remove Segments for a selected
// grid line (also while it runs)
function curtainContext() {
  if (app.view.kind !== "elevation") return null;
  if (Elev.tool === "curtaingrid") {
    const m = Elev.curtainMode;
    const opt = (id, label, icon) => ({ label, icon, on: m === id, onclick: () => { Elev.setCurtainMode(id); updateRibbonContext(); } });
    return { auto: true, key: "curtaingrid", title: "Place Curtain Grid", groups: [
      { label: "Mode", items: [{ label: "Modify", ico: "Se", big: true, onclick: () => Elev.setTool("select") }] },
      { label: "Placement", items: [opt("all", "All Segments", "gridAll"), opt("one", "One Segment", "gridOne"), opt("except", "All Except Picked", "gridExcept")] } ] };
  }
  if (Elev.tool === "cgsegments") return { auto: true, key: "cgsegments", title: "Curtain Wall Grids", groups: [
    { label: "Curtain Grid", items: [{ label: "Add/Remove Segments", icon: "segments", big: true, on: true, onclick: () => Elev.finishSegments() }] } ] };
  if (Elev.tool === "select" && app.selection.length === 1) {
    const g = Elev.gridLineInfo(app.selection[0]);
    if (g && !g.edge) return { auto: true, key: `cgrid:${g.id}`, title: "Curtain Wall Grids", groups: [
      { label: "Curtain Grid", items: [{ label: "Add/Remove Segments", icon: "segments", big: true, onclick: () => Elev.startSegments(g.id) }] } ] };
    const m = Elev.mullionInfo(app.selection[0]);
    const join = (continuous) => async () => { await Elev.callbacks.curtainCall("set_mullion_continuous", { id: m.id, continuous }); };
    if (m && m.joins) return { auto: true, key: `mullion:${m.id}`, title: "Curtain Wall Mullions", groups: [
      { label: "Mullion", items: [{ label: "Make Continuous", icon: "joinMullion", big: true, onclick: join(true) }, { label: "Break at Join", icon: "breakMullion", big: true, onclick: join(false) }] } ] };
  }
  return null;
}

async function startLevelTool() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind !== "elevation") {
    const ev = app.info.views.find((x) => x.view_kind === "elevation");
    if (!ev) { setPrompt("Levels are drawn in an elevation view, and this project has none.", true); return; }
    await openView("elevation", ev.id);
  }
  Elev.setTool("level");
}
async function startElevationTool() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (!(await ensurePlan("An elevation marker"))) return;
  Plan.setTool("elevation");
}
async function startSectionTool() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  // in an elevation or a section, a section is drawn across the view
  if (app.view.kind === "elevation") { Elev.setTool("section"); return; }
  if (!(await ensurePlan("A section"))) return;
  Plan.startSection();
}
// The Section tool's options: Reference Other View places a marker that points at an existing section, callout or
// drafting view instead of making a new view.
async function renderSectionBar() {
  const on = $("#ob-sec-ref"), pick = $("#ob-sec-view");
  const targets = (await run("reference_targets", {})) || [];
  if (!targets.some((t) => t.id === app.secRef.view)) app.secRef.view = targets.length ? targets[0].id : null;
  if (!targets.length) app.secRef.on = false;
  on.checked = app.secRef.on; on.disabled = !targets.length;
  on.parentElement.title = targets.length ? "Place a section marker that points at an existing view instead of making a new one" : "There is no section, callout or drafting view to point at yet";
  pick.replaceChildren(...targets.map((t) => { const o = new Option(t.name, String(t.id)); o.selected = t.id === app.secRef.view; return o; }));
  pick.disabled = !app.secRef.on;
  on.onchange = () => { app.secRef.on = on.checked; pick.disabled = !on.checked; };
  pick.onchange = () => { app.secRef.view = Number(pick.value); };
}
Plan.callbacks.openView = (viewId) => openView("elevation", viewId);
// Callout: a box drawn in a plan, section or elevation makes a view of what is inside it (callouts.js)
// Selection Box: a 3D view (this one, or the default 3D view) boxed round what is selected
async function selectionBox() {
  const ids = [...app.selection];
  if (!ids.length) { setPrompt("Select the elements to box first.", true); return; }
  let v = app.view.kind === "3d" ? viewById(app.view.viewId) : (app.info.views || []).find((x) => x.view_kind === "three_d" || x.view_kind === "3d");
  if (!v) { setPrompt("There is no 3D view to box them in.", true); return; }
  const ok = await run("section_box_selection", { view_id: v.id, ids });
  if (ok === undefined || ok === null) return;
  if (app.view.kind !== "3d") await openView(viewerOf(v.view_kind), v.id);
  await refresh(true);
  renderProperties();
  setPrompt("Section box drawn round the selection. Drag its face arrows to adjust it, or untick Section Box in Properties.");
}

// Join Geometry and its kin: the views keep selecting as usual and the tool takes each pick
function startJoinTool(kind) {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind === "plan") Plan.setTool("select");
  if (app.view.kind === "elevation") Elev.setTool("select");
  JoinTool.start(kind);
}

async function startCalloutTool() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind === "elevation") { Elev.setTool("callout"); setPrompt("Callout: click one corner of the box to call out."); return; }
  if (app.view.kind === "plan" && !(app.info.views || []).some((v) => v.id === app.view.viewId && ["drafting", "legend"].includes(v.view_kind))) { Plan.setTool("callout"); setPrompt("Callout: click one corner of the box to call out."); return; }
  setPrompt("A callout is drawn in a plan, section or elevation view: open one first.", true);
}
Callouts.onOpen = (viewId) => { const v = (app.info.views || []).find((x) => x.id === viewId); if (v) openView(viewerOf(v.view_kind), viewId); };
const calloutMade = async (r, host) => {
  if (!r) return;
  host.setTool("select");
  await refresh();
  app.selection = [r.id]; host.setSelection([r.id]);
  await renderProperties();
  updateRibbonContext();
  setPrompt("Callout created. Double-click its head or open it in the Project Browser to see the view. Drag the corner grips to change what it takes in.");
};
// Roof > Fascia and Gutter: each eave picked in a plan is added to the one being made (the first makes it); one
// picked again comes off. Esc finishes.
let roofSweepTool = null; // { kind, id }
async function startRoofSweep(kind) {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind !== "plan") { setPrompt("Fascias and gutters are picked along roof edges in a plan view: open one first.", true); return; }
  roofSweepTool = { kind, id: null };
  Plan.setTool("roofedge");
  setPrompt(`Roof: ${kind === "fascia" ? "Fascia" : "Gutter"}: pick the roof edges it runs along. Esc finishes.`);
}
// Manage > Purge Unused: what nothing in the project uses, grouped, all ticked; OK removes the ticked ones (one undo
// step). A family's types are listed under it, and ticking the family ticks them all.
async function purgeUnusedDialog() {
  const r = await run("purgeable", {});
  if (!r) return;
  const items = r.items;
  const fams = new Map(items.filter((i) => i.group === "Families" && i.family == null).map((i) => [i.id, i]));
  openModal("Purge Unused", (body, foot, close) => {
    const tree = document.createElement("div");
    tree.id = "purge-tree";
    tree.style.cssText = "max-height:60vh;overflow:auto;min-width:420px";
    const boxes = [];
    const row = (item, depth) => {
      const l = document.createElement("label");
      l.style.cssText = `display:block;padding-left:${depth * 18}px`;
      const c = document.createElement("input");
      c.type = "checkbox"; c.checked = true; c.dataset.id = item.id;
      boxes.push(c);
      // a type listed on its own (its family stays) says which family it is of
      const fam = item.family != null && depth === 1 ? (app.info.families || []).find((f) => f.id === item.family) : null;
      l.append(c, " ", (fam ? `${fam.name}: ` : "") + (item.name || "(unnamed)"));
      return [l, c];
    };
    const groups = new Map();
    for (const i of items) {
      if (i.group === "Families" && i.family != null && fams.has(i.family)) continue; // under its family
      if (!groups.has(i.group)) groups.set(i.group, []);
      groups.get(i.group).push(i);
    }
    if (!items.length) tree.textContent = "Nothing in the project is unused.";
    for (const [g, list] of [...groups].sort((a, b) => a[0].localeCompare(b[0]))) {
      const d = document.createElement("details");
      const s = document.createElement("summary");
      s.textContent = `${g} (${list.length})`;
      d.append(s);
      for (const i of list) {
        const [l, c] = row(i, 1);
        d.append(l);
        if (fams.has(i.id)) {
          const kids = items.filter((k) => k.family === i.id).map((k) => { const [kl, kc] = row(k, 2); d.append(kl); return kc; });
          c.onchange = () => kids.forEach((k) => { k.checked = c.checked; });
        }
      }
      tree.append(d);
    }
    const msg = document.createElement("div");
    msg.className = "modal-msg";
    const note = document.createElement("div");
    note.style.margin = "6px 0";
    note.textContent = "Purging can leave more unused (a material only a purged type used, say): run it again to find those.";
    body.append(tree, note, msg);
    const all = button("Check All", () => boxes.forEach((b) => { b.checked = true; }));
    const none = button("Check None", () => boxes.forEach((b) => { b.checked = false; }));
    const ok = button("OK", async () => {
      const ids = boxes.filter((b) => b.checked).map((b) => Number(b.dataset.id));
      if (!ids.length) { close(); return; }
      const res = await run("purge", { ids });
      if (!res) return;
      close();
      await refresh();
      setPrompt(`Purged ${res.count} unused item${res.count === 1 ? "" : "s"}. Undo brings them back.`);
    }, true);
    ok.id = "purge-ok";
    foot.append(all, none, ok, button("Cancel", close));
  });
}
// View > 3D View > Camera: click where the eye stands in a plan, then what it looks at. The view opens at eye
// height above the plan's level; Properties sets the eye and target heights.
async function startCamera() {
  if (!(await ensurePlan("A camera"))) return;
  Plan.setTool("camera");
}
// View > Scope Box: two corners in a plan. A plan view's Scope Box parameter then crops it to the box.
async function startScopeBox() {
  if (!(await ensurePlan("A scope box"))) return;
  Plan.setTool("scopebox");
}
// View > Matchline: click its points in a plan, Enter finishes. It shows in every plan its height takes in.
async function startMatchline() {
  if (!(await ensurePlan("A matchline"))) return;
  Plan.setTool("matchline");
}
Plan.callbacks.addMatchline = async (points) => {
  const r = await run("add_matchline", { points });
  if (!r) return;
  Plan.setTool("select");
  await refresh();
  app.selection = [r.id]; Plan.setSelection([r.id]); renderProperties(); updateRibbonContext();
  setPrompt("Matchline made. Place a View Reference beside it to name the view that carries on.");
};
// View > View Reference: one click in a plan. Its target starts as another part of the same plan (a dependent of the
// same primary) when there is one, else another plan; Properties changes it.
async function startViewRef() {
  if (!(await ensurePlan("A view reference"))) return;
  Plan.setTool("viewref");
}
Plan.callbacks.addViewRef = async (at) => {
  const here = curView();
  const views = app.info.views.filter((x) => x.id !== here?.id && x.view_kind === here?.view_kind);
  const root = here?.parent ?? here?.id;
  const target = views.find((x) => x.parent === root || x.id === root) || views[0];
  if (!target) { setPrompt("A view reference needs another plan view to name.", true); return; }
  const r = await run("add_view_reference", { view_id: here.id, target: target.id, at });
  if (!r) return;
  Plan.setTool("select");
  await refresh();
  app.selection = [r.id]; Plan.setSelection([r.id]); renderProperties(); updateRibbonContext();
  setPrompt(`View reference to ${target.name}. Change its Target View in Properties.`);
};
Plan.callbacks.addScopeBox = async (a, b) => {
  const r = await run("add_scope_box", { a, b });
  if (!r) return;
  Plan.setTool("select");
  await refresh();
  app.selection = [r.id]; Plan.setSelection([r.id]); renderProperties(); updateRibbonContext();
  setPrompt("Scope box made. Set a plan's Scope Box in its Properties to crop it to the box.");
};
Plan.callbacks.addCamera = async (eye, target) => {
  const r = await run("add_camera_view", { level_id: curLevelId(), eye, target });
  if (!r) return;
  Plan.setTool("select");
  await refresh();
  await openView("3d", r.id);
  setPrompt("Camera view made. Orbit it to look round; Properties sets the eye and target heights.");
};
async function breakUpStack(id) {
  const r = await run("break_up_stack", { id });
  if (!r) return;
  await refresh();
  app.selection = [id]; Plan.setSelection([id]); renderProperties(); updateRibbonContext();
  setPrompt(`Broken up into ${r.ids.length} walls of their own.`);
}
function startRoofSweepSegments(id) {
  roofSweepTool = { kind: null, id };
  Plan.setTool("roofedge");
  updateRibbonContext();
  setPrompt("Add/Remove Segments: pick roof edges to add, or picked edges to take off. Esc finishes.");
}
Plan.callbacks.roofEdge = async (point, tol) => {
  if (!roofSweepTool) return;
  const e = await run("roof_edge_at", { point, tol: Math.max(tol, 100) });
  if (!e) { setPrompt("No roof eave there: pick an edge of a roof that slopes up from it (or of a flat roof).", true); return; }
  const edge = { roof: e.roof, edge: e.edge };
  let ok;
  if (roofSweepTool.id == null) {
    const r = await run("add_roof_sweep", { kind: roofSweepTool.kind, edges: [edge] });
    if (r) roofSweepTool.id = r.id;
    ok = !!r;
  } else {
    ok = (await run("toggle_roof_sweep_edge", { id: roofSweepTool.id, edge })) != null;
  }
  if (!ok) return;
  await refresh();
  app.selection = [roofSweepTool.id]; Plan.setSelection([roofSweepTool.id]); renderProperties();
  setPrompt("Edge picked. Pick more edges (one picked again comes off), or Esc to finish.");
};
Plan.callbacks.addCallout = async (a, b) => calloutMade(await run("add_callout", { view_id: app.view.viewId, a, b }), Plan);
Elev.callbacks.addCallout = async (a, b) => calloutMade(await run("add_callout", { view_id: app.view.viewId, a, b }), Elev);
Plan.callbacks.addSection = async (start, end) => {
  const ref = app.secRef.on && app.secRef.view != null ? { reference: app.secRef.view } : {};
  const r = await run("add_section", { level_id: curLevelId(), start, end, ...ref });
  if (!r) return;
  Plan.setTool("select");
  await refresh();
  app.selection = [r.id]; Plan.setSelection([r.id]);
  await renderProperties();
  updateRibbonContext();
  setPrompt(ref.reference != null
    ? "Reference section created. It points at an existing view and makes none of its own; double-click the head to open that view."
    : "Section created. Double-click the head or open it in the Project Browser to see the view. Drag the grips to move the ends, the cut depth or flip the side it looks at. Modify > Split Segment jogs the line; the zigzag control breaks it in this plan.");
};
async function startGridTool() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind === "elevation") { Elev.setTool("grid"); return; }
  if (!(await ensurePlan("A grid"))) return;
  Plan.setTool("grid");
}
const gridResult = async (r, msg) => {
  if (!r) return;
  await refresh();
  setPrompt(msg);
};
Plan.callbacks.addGrid = async (curves, locks = []) => {
  const r = await run("add_grid", { curves });
  // ends that lined up with another grid's end are locked to it
  if (r) for (const l of locks) { try { await Backend.call("lock_ends", { a: { id: r.id, end: l.end }, b: { id: l.id, end: l.otherEnd } }); } catch { /* not parallel after all */ } }
  if (r) { const g = await run("describe", { id: r.id }); await gridResult(r, `Grid ${g ? g.title.replace("Grid: ", "") : ""} created.`); }
};
Plan.callbacks.gridFromLine = async (source, offset, point) => {
  const r = await run("grid_from_line", { source, offset, point: [point.x, point.y] });
  if (r) await gridResult(r, "Grid created.");
};
// the crop region dragged: its corners, or how far the annotation crop lies outside it
Plan.callbacks.crop = async (patch) => {
  if (await run("patch_view", { id: app.view.viewId, patch: { crop: patch } })) await refresh();
};
Plan.callbacks.patchGrid = async (id, patch) => {
  await run("patch_grid", { id, patch });
  await refresh();
  Plan.callbacks.select(Plan.selection());
};
Plan.callbacks.moveGridEnd = async (id, end, point, lock) => {
  if (await run("set_grid_end", { id, end, point }) && lock) {
    try { await Backend.call("lock_ends", { a: { id: lock.id, end: lock.otherEnd }, b: { id, end } }); } catch { /* not parallel */ }
  }
  await refresh();
  renderProperties();
};
// the padlock between two aligned ends: closed unlocks, open locks
Plan.callbacks.toggleGridLock = async (pin) => {
  const a = { id: pin.id, end: pin.end }, b = { id: pin.other, end: pin.otherEnd };
  await run(pin.locked ? "unlock_ends" : "lock_ends", { a, b });
  await refresh();
  Plan.callbacks.select(Plan.selection());
};
// a grid placed in an elevation runs away from the viewer at the picked position
// A section drawn in an elevation or section view: a line up or down the view makes a section through that place,
// running back through the view's depth and looking along the view; its height is the line's.
Elev.callbacks.addSection = async (a, b) => {
  const f = Elev.data.frame, r3 = (v) => Math.round(v * 1000) / 1000;
  if (Math.abs(b.u - a.u) > Math.abs(b.z - a.z)) { setPrompt("Draw the section line up or down the view: a horizontal section is a plan view.", true); return; }
  if (Math.abs(b.z - a.z) < 100) { setPrompt("The section line is too short.", true); return; }
  const u = (a.u + b.u) / 2;
  const start = [r3(f.origin[0] + f.right[0] * u), r3(f.origin[1] + f.right[1] * u)];
  const end = [r3(start[0] + f.look[0] * f.depth_mm), r3(start[1] + f.look[1] * f.depth_mm)];
  const [z0, z1] = [Math.min(a.z, b.z), Math.max(a.z, b.z)];
  // the level the section is drawn on in plans: the highest at or below its bottom
  const lv = [...app.info.levels].sort((x, y) => x.elevation_mm - y.elevation_mm), level = lv.filter((l) => l.elevation_mm <= z0 + 1).pop() || lv[0];
  const r = await run("add_section", { level_id: level.id, start, end });
  if (!r) return;
  await run("patch_section", { id: r.id, patch: { z_range: [z0, z1] } });
  Elev.setTool("select");
  await refresh();
  setPrompt("Section made. It is in the Project Browser under Sections; its line shows in plans at its level.");
};
Elev.callbacks.addGrid = async (u) => {
  const f = Elev.data.frame, r3 = (v) => Math.round(v * 1000) / 1000;
  const a = { x: r3(f.origin[0] + f.right[0] * u), y: r3(f.origin[1] + f.right[1] * u) };
  const b = { x: r3(a.x + f.look[0] * f.depth_mm), y: r3(a.y + f.look[1] * f.depth_mm) };
  await Plan.callbacks.addGrid([{ type: "line", a, b }]);
};
// Move, Copy and Align in an elevation: sideways along the view's right axis and up or down
// (detail lines, regions and text notes belong to the view and move in its own frame, across and up)
Elev.callbacks.moveBy = async (ids, du, dz, copy) => {
  const f = Elev.data.frame, d = Elev.data;
  // detail groups drawn here move as detail items do; a model group only moves across
  const grp = (i) => (app.info.groups || []).find((g) => g.id === i);
  const own = new Set([...(d.detail_lines || []), ...(d.regions || []), ...(d.text_notes || []),...(d.revision_clouds||[]),...(d.revision_tags||[]),...(d.element_tags||[]), ...(app.info.groups || []).filter((g) => g.kind === "detail" && g.view_id === app.view.viewId)].map((x) => x.id));
  const mg = ids.filter((i) => grp(i) && grp(i).kind === "model");
  const det = ids.filter((i) => own.has(i)), model = ids.filter((i) => !own.has(i) && !mg.includes(i));
  let out = [];
  if (mg.length) {
    if (Math.abs(dz) > 0.5) setPrompt("A model group moves across in an elevation; to raise one, place it on another level.", true);
    else { const r = await run("transform", { kind: "move", ids: mg, dx: f.right[0] * du, dy: f.right[1] * du, copy: !!copy, disjoin: false }); if (r) out.push(...r.ids); }
  }
  if (model.length) { const r = await run("move_vertical", { ids: model, dz, dx: f.right[0] * du, dy: f.right[1] * du, copy: !!copy }); if (r) out.push(...r.ids); }
  if (det.length) { const r = await run("transform", { kind: "move", ids: det, dx: du, dy: dz, copy: !!copy, disjoin: false }); if (r) out.push(...r.ids); }
  await refresh();
  if (!out.length) return;
  if (copy || ids.length === 1 || !model.length) { app.selection = out; Elev.setSelection(out); app.vp?.setSelection(out); }
  renderProperties();
};
Elev.callbacks.place = async (tool, u, z) => {
  const r = await run("place_in_elevation", { view_id: app.view.viewId, type_id: placeTypeId(tool), u, z, flip_hand: [false, true, true, false][app.placeFlip || 0] });
  if (r) await Tags.placed(r.id);
  if (r) { noteTypeUsed(placeTypeId(tool)); await refresh(); setPrompt(r.warning ? `Placed a ${tool}. ${r.warning}` : `Placed a ${tool}. Click another wall or press Esc.`); }
};
// the width and height of the door or window about to be placed, for the elevation's preview
Elev.callbacks.placeSize = (tool) => { const t = app.info.family_types.find((x) => x.id === placeTypeId(tool)); return t ? { w: t.width || 900, h: t.height || 2100 } : null; };
Elev.callbacks.leaveDetail = () => leaveDetailLines();
Elev.callbacks.editDetail = (id) => startDetailLines(id, "select");
Elev.callbacks.editRegion = (id) => startRegionSketch(null, id);
Elev.callbacks.editNote = (id) => DetailCallbacks.editNote(id);
Elev.callbacks.tempSettings = () => tdimSettings();
Elev.callbacks.tool = (t) => { clearSelectionForTool(t); renderOptionsBar(); renderProperties(); };
// a change to a curtain wall's own grid (Curtain Grid, Add/Remove Segments, dragging a line placed by hand)
Elev.callbacks.curtainCall = async (method, params) => {
  const r = await run(method, params);
  if (r) { await refresh(); renderProperties(); updateRibbonContext(); }
  return r;
};
Elev.callbacks.prompt = (t) => setPrompt(t);
Elev.callbacks.cursor = (t) => { $("#cursor-pos").textContent = `Elev: ${t}`; };
Elev.callbacks.select = (ids) => Plan.callbacks.select(ids);
Elev.callbacks.cropSection = async (side, v) => {
  const d = Elev.data, f = d.frame, s = d.section;
  if (!s) return;
  let patch;
  if (side === "left" || side === "right") {
    // the left and right edges are the ends of the section line
    const p = [Math.round((f.origin[0] + f.right[0] * v) * 1000) / 1000, Math.round((f.origin[1] + f.right[1] * v) * 1000) / 1000];
    const leftKey = s.flipped ? "end" : "start", rightKey = s.flipped ? "start" : "end";
    patch = { [side === "left" ? leftKey : rightKey]: p };
  } else {
    patch = { z_range: side === "bottom" ? [v, f.z_max] : [f.z_min, v] };
  }
  if (!(await run("patch_section", { id: s.id, patch }))) return;
  await refresh();
  Elev.fit();
};
Elev.callbacks.addLevel = async (elevation) => {
  const r = await run("add_level", { elevation, make_plan: $("#ob-level-plan").checked });
  if (!r) return;
  await refresh();
  const l = app.info.levels.find((x) => x.id === r.id);
  setPrompt(`Level created: ${l ? l.name : ""}. Keep clicking for more, Esc to finish.`);
};
const levelPatch = async (id, patch) => { if (await run("patch_level", { id, patch })) { await refresh(); renderProperties(); } else await refresh(); };
Elev.callbacks.moveLevel = (id, elev) => levelPatch(id, { display_elevation_mm: elev });
Elev.callbacks.editElevation = (id, elev) => levelPatch(id, { display_elevation_mm: elev });
Elev.callbacks.renameLevel = (id, name) => levelPatch(id, { name });
Elev.callbacks.toggleBubble = (id, end, bubbles) => { const b = bubbles.slice(); b[end] = !b[end]; return levelPatch(id, { bubbles: b }); };
Elev.callbacks.levelElbow = (id, offsets) => levelPatch(id, { head_offsets: offsets });
// a grid's elbow in this elevation or section (null takes it off); each view keeps its own
Elev.callbacks.gridElbow = async (id, off) => { await run("patch_grid", { id, patch: { view_head_offsets: { [app.view.viewId]: off } } }); await refresh(); };
// Dragging the end of a level. `end` is the side in this view (0 left, 1 right); a level that fitted the view gets an
// extent of its own from the view's ends, and an end that lined up with another level's end is locked to it.
Elev.callbacks.setExtent = async (id, end, u, l, align) => {
  const f = Elev.data.frame, at = (v) => [Math.round((f.origin[0] + f.right[0] * v) * 1000) / 1000, Math.round((f.origin[1] + f.right[1] * v) * 1000) / 1000];
  const mEnd = end === 0 ? l.end_left : 1 - l.end_left;
  const r = await run("set_level_end", { id, end: mEnd, point: at(u), extent: [at(l.u0), at(l.u1)] });
  if (r && align) {
    // the level it lined up with needs an extent of its own before it can hold a lock
    if (!align.level.custom_extent) await run("patch_level", { id: align.id, patch: { extent: [at(align.level.u0), at(align.level.u1)].map(([x, y]) => ({ x, y })) } });
    try { await Backend.call("lock_ends", { a: { id: align.id, end: align.end }, b: { id, end: mEnd } }); } catch { /* not parallel */ }
  }
  await refresh(); renderProperties();
};
// the padlock between two aligned level ends: closed unlocks, open locks (an open one may need the extents first)
Elev.callbacks.toggleLevelLock = async (pin) => {
  const a = { id: pin.id, end: pin.end }, b = { id: pin.other, end: pin.otherEnd };
  const f = Elev.data.frame, at = (v) => ({ x: Math.round((f.origin[0] + f.right[0] * v) * 1000) / 1000, y: Math.round((f.origin[1] + f.right[1] * v) * 1000) / 1000 });
  if (!pin.locked) for (const id of [pin.id, pin.other]) { const lv = Elev.data.levels.find((x) => x.id === id); if (lv && !lv.custom_extent) await run("patch_level", { id, patch: { extent: [at(lv.u0), at(lv.u1)] } }); }
  await run(pin.locked ? "unlock_ends" : "lock_ends", { a, b });
  await refresh(); renderProperties();
};
Plan.callbacks.markerSlots = () => [...document.querySelectorAll(".ob-slot")].map((c) => c.checked);
Plan.callbacks.placeMarker = async (p, rotation_deg) => {
  const slots = Plan.callbacks.markerSlots();
  if (!slots.some(Boolean)) { setPrompt("Tick at least one pointer for the new marker.", true); return; }
  const r = await run("add_elevation_marker", { level_id: curLevelId(), point: [p.x, p.y], rotation_deg, slots });
  if (!r) return;
  await refresh();
  setPrompt("Elevation marker placed. Pick it to tick more pointers. Esc to stop.");
};
// a flip control of a selected door or window: facing or hand, one undo step
Plan.callbacks.flipInstance = async (id, which, on) => {
  if (await run("patch_instance", { id, patch: { [which === "hand" ? "flip_hand" : "flip_facing"]: on } })) await refresh();
  Plan.callbacks.select(Plan.selection());
  setPrompt(which === "hand" ? "Hand flipped." : "Facing flipped.");
};
Plan.callbacks.markerSlot = async (id, slot, on) => {
  await run("patch_marker", { id, patch: { slot_on: { [slot]: on } } });
  await refresh();
  Plan.callbacks.select(Plan.selection());
};

// ---- actions --------------------------------------------------------------------
async function deleteSelection() {
  if (!app.selection.length) return;
  const ids = app.selection;
  if (await excludeSelected()) return;
  // keep the selection when the delete is refused (pinned elements, for one); a room deleted in a model view stays
  // in the project, unplaced
  const r = await run("delete", { ids, unplace_rooms: ["plan", "elevation", "3d"].includes(app.view.kind) });
  if (!r) return;
  if (r.unplaced) setPrompt(`${r.unplaced === 1 ? "The room is no longer placed but stays" : `${r.unplaced} rooms are no longer placed but stay`} in the project. Delete its row in a room schedule to remove it for good.`);
  app.selection = [];
  Plan.setSelection([]);
  Elev.setSelection([]);
  app.vp?.setSelection([]);
  await refresh();
}

// Undo steps back through the sketch first. With no sketch steps left it leaves the sketch (nothing to lose) and carries on into the model.
async function undo() {
  if (app.doc === "family") { await FamModel.undo(); updateUndoButtons(); return; }
  if (app.doc === "annotation") { AnnModel.undo(); updateUndoButtons(); return; }
  // Detail Line's changes are in the model already: undo them there and pick the lines up again
  if (Sketch.active && Sketch.kind === "detail") { await syncDetailLines(); if (app.info.undo) { await run("undo", {}); await refresh(); restartDetailLines(); } return; }
  if (Sketch.active) { if (Sketch.undoOrLeave() === "left") setPrompt("Left the sketch. Undo again to undo the last change to the model."); return; }
  if (app.info.undo) { await run("undo", {}); await refresh(); }
  updateUndoButtons();
}
async function redo() {
  if (app.doc === "family") { await FamModel.redo(); updateUndoButtons(); return; }
  if (app.doc === "annotation") { AnnModel.redo(); updateUndoButtons(); return; }
  if (Sketch.active && Sketch.kind === "detail") { if (app.info.redo) { await run("redo", {}); await refresh(); restartDetailLines(); } return; }
  if (Sketch.active) { Sketch.redo(); return; }
  if (app.info.redo) { await run("redo", {}); await refresh(); }
}
function updateUndoButtons() {
  if (!app.info) return;
  const u = $("#qa-undo"), r = $("#qa-redo");
  const fs = (app.doc === "family" && FamModel.undoState()) || (app.doc === "annotation" && AnnModel.undoState());
  if (fs) { u.disabled = !fs.undo; r.disabled = !fs.redo; u.title = fs.undo ? "Undo (Ctrl+Z)" : "Nothing to undo"; r.title = fs.redo ? "Redo (Ctrl+Y)" : "Nothing to redo"; return; }
  const sk = Sketch.active && Sketch.kind !== "detail";
  u.disabled = !(app.info.undo || (sk && Sketch.canUndo));
  u.title = sk && Sketch.canUndo ? "Undo sketch step (Ctrl+Z)" : app.info.undo ? `Undo ${app.info.undo} (Ctrl+Z)` : "Nothing to undo";
  r.disabled = sk ? !Sketch.canRedo : !app.info.redo;
  r.title = sk ? (Sketch.canRedo ? "Redo sketch step (Ctrl+Y)" : "Nothing to redo") : app.info.redo ? `Redo ${app.info.redo} (Ctrl+Y)` : "Nothing to redo";
}

// Insert > Export IFC: the model as an IFC4 file, named after the project file
async function exportIfc() {
  const base = (app.info.path || "Project.oab").replace(/\.[^./\\]+$/, "");
  const path = await Backend.pickSaveIfc(`${base}.ifc`);
  if (!path) return;
  const r = await run("export_ifc", { path });
  if (r) setPrompt(`Exported IFC4 to ${r.path} (${Math.max(1, Math.round(r.bytes / 1024))} KB).`);
}

async function save(asNew) {
  if (app.doc === "family") { await FamModel.save(!!asNew); return; }
  // an annotation family lives in the project: saving it loads it into the project
  if (app.doc === "annotation") { await AnnModel.save(!!asNew); return; }
  let path = app.info.path;
  if (!path || asNew) path = await Backend.pickSavePath(path);
  if (!path) return;
  const saved = await run("save", { path });
  if (!saved) return;
  // the file as it was is kept as a numbered backup (File > Options sets how many)
  const file = (p) => p.split(/[\\/]/).pop();
  if (saved.backup_error) setPrompt(`Saved ${path}, but the backup could not be made (${saved.backup_error}).`, true);
  else setPrompt(saved.backup ? `Saved ${path}. The file as it was is kept as ${file(saved.backup)}.` : `Saved ${path}`);
  await refresh();
}

// The 3D view's mouse buttons: which one selects, orbits and pans
function mouseButtonsDialog(vp) {
  openModal("3D Mouse Buttons", (body, foot, close) => {
    const b = vp.buttons, names = [[0, "Left"], [1, "Wheel (middle)"], [2, "Right"]];
    const pick = (key) => { const s = el("select", {}, names.map(([v, l]) => new Option(l, v, false, b[key] === v))); s.onchange = () => { b[key] = Number(s.value); }; return s; };
    const msg = el("div", { className: "modal-msg" });
    body.append(
      el("label", { className: "new-row" }, [el("span", { textContent: "Select" }), pick("select")]),
      el("label", { className: "new-row" }, [el("span", { textContent: "Orbit" }), pick("orbit")]),
      el("label", { className: "new-row" }, [el("span", { textContent: "Pan" }), pick("pan")]),
      el("div", { className: "modal-note", textContent: "Shift with the pan button orbits. A right click that doesn't move opens the view's menu." }), msg);
    foot.append(button("Cancel", close), button("OK", () => {
      if (new Set([b.select, b.orbit, b.pan]).size < 3) { msg.textContent = "Give each a different button."; return; }
      vp.setButtons(b); close();
    }, true));
  });
}

// ---- closing the program: each open family is offered its own save first, then the project (Yes, No or Cancel)
let exiting = false;
function askYesNoCancel(title, text) {
  return new Promise((resolve) => {
    openModal(title, (body, foot, close) => {
      const done = (v) => { close(); resolve(v); };
      body.append(el("div", { className: "modal-msg", textContent: text }));
      body.closest(".modal-back").onEscape = () => done("cancel");
      foot.append(button("Yes", () => done("yes"), true), button("No", () => done("no")), button("Cancel", () => done("cancel")));
    });
  });
}
async function confirmExit() {
  if (!(await FamModel.closeForExit())) return false;
  if (!(await AnnModel.closeForExit())) return false;
  await refresh();
  if (!app.info.dirty) return true;
  const name = app.info.path ? app.info.path.split(/[\\/]/).pop() : "Untitled";
  const a = await askYesNoCancel("OpenArch BIM", `Save changes to ${name}?`);
  if (a === "cancel") return false;
  if (a === "no") return true;
  await save(false);
  await refresh();
  return !app.info.dirty;
}
async function exitRequested() {
  if (exiting) return; // already asking
  exiting = true;
  try { if (await confirmExit()) await window.__TAURI__.core.invoke("quit"); }
  finally { exiting = false; }
}
if (Backend.isDesktop && window.__TAURI__.event) {
  // the desktop shell holds the window open and asks here first; answering says the page is listening
  window.__TAURI__.event.listen("close-requested", () => { window.__TAURI__.core.invoke("close_ack").catch(() => {}); exitRequested(); });
} else {
  // in a browser, leaving the page with unsaved work asks first
  window.addEventListener("beforeunload", (e) => {
    const fam = FamModel.docInfo(), ann = AnnModel.docInfo();
    if ((app.info && app.info.dirty) || (fam && fam.dirty) || (ann && ann.dirty)) { e.preventDefault(); e.returnValue = ""; }
  });
}

async function openProject() {
  const path = await Backend.pickOpenPath();
  if (!path) return;
  if (/\.ifc$/i.test(path)) { await openIfc(path); return; }
  if (await run("open", { path })) { app.selection = []; app.tdimMemory = {}; Plan.setSelection([]); await refresh(true); setPrompt(`Opened ${path}`); }
}

// File > Open IFC: pick an .ifc file only
async function pickIfc() {
  const path = await Backend.pickOpenIfc();
  if (path) await openIfc(path);
}

// Open IFC: the file becomes a new, unsaved project; a report says what came in and what was left out
// ---- sheets ------------------------------------------------------------------------------------------------------------
// The Project Browser's sheet commands, for the sheets in a collection (or in none)
const sheetsMenu = (collection) => [
  { label: "New Sheet...", run: () => newSheetDialog({ collection }) },
  { label: "New Placeholder Sheet...", run: () => newSheetDialog({ collection, placeholder: true }) },
  { label: "New Sheet Collection...", run: () => newCollectionDialog() },
];
// New Sheet: a title block, a collection, a number (the next free one there) and a name; a placeholder or a sheet to
// draw on, which opens.
function newSheetDialog(opt = {}) {
  openModal(opt.placeholder ? "New Placeholder Sheet" : "New Sheet", (body, foot, close) => {
    const tbs = app.info.title_blocks || [];
    const tb = el("select", {}, tbs.map((t) => new Option(`${t.name}${t.paper ? ` (${t.paper[0]} x ${t.paper[1]})` : ""}`, t.id)));
    const cols = app.info.sheet_collections || [];
    const col = el("select", {}, [new Option("<None>", ""), ...cols.map((c) => new Option(c.name, c.id, false, c.id === opt.collection))]);
    const num = el("input", { type: "text", value: "" });
    const name = el("input", { type: "text", value: "Unnamed" });
    const ph = el("input", { type: "checkbox", checked: !!opt.placeholder });
    const msg = el("div", { className: "modal-msg" });
    const row = (l, c) => el("label", { className: "new-row" }, [el("span", { textContent: l }), c]);
    body.append(row("Title Block", tb), row("Sheet Collection", col), row("Sheet Number", num), row("Sheet Name", name), row("Placeholder", ph), msg);
    const hint = async () => { try { num.placeholder = (await Backend.call("next_sheet_number", { collection: Number(col.value) || null })).number; } catch { num.placeholder = "next free number"; } };
    col.onchange = hint; hint();
    const ok = async () => {
      try {
        const r = await Backend.call("add_sheet", { ...(num.value.trim() ? { number: num.value.trim() } : {}), name: name.value.trim() || "Unnamed", title_block: Number(tb.value) || null, collection: Number(col.value) || null, placeholder: ph.checked });
        close(); await refresh();
        if (ph.checked) { setPrompt("Placeholder sheet added to the register. Clear Placeholder in its properties to draw on it."); return; }
        await openView("sheet", r.id);
        setPrompt("Drag views from the Project Browser onto the sheet to place them.");
      } catch (e) { msg.textContent = String(e.message || e); }
    };
    foot.append(button("Cancel", close), button("OK", ok, true));
    name.focus(); name.select();
  });
}
function newCollectionDialog() {
  openModal("New Sheet Collection", (body, foot, close) => {
    const name = el("input", { type: "text", value: "" });
    const msg = el("div", { className: "modal-msg" });
    body.append(el("label", { className: "new-row" }, [el("span", { textContent: "Name" }), name]), el("div", { className: "modal-note", textContent: "Sheet numbers need only be unique inside a collection." }), msg);
    const ok = async () => {
      try { await Backend.call("add_sheet_collection", { name: name.value.trim() }); close(); await refresh(); } catch (e) { msg.textContent = String(e.message || e); }
    };
    foot.append(button("Cancel", close), button("OK", ok, true));
    name.focus();
  });
}
async function deleteCollection(c) {
  if (!(await askConfirm(`Delete the sheet collection ${c.name}? Its sheets stay in the project, in no collection.`))) return;
  if (await run("delete", { ids: [c.id] })) await refresh();
}
// Duplicate Sheet: the sheet only, its views as new views, or the views with their detailing; the copy opens
async function duplicateSheet(s, how) {
  const r = await run("duplicate_sheet", { id: s.id, how });
  if (!r) return;
  await refresh(); await openView("sheet", r.id);
  const t = sheetById(r.id);
  setPrompt(`Duplicated ${s.number} as ${t ? `${t.number} - ${t.name}` : "a new sheet"}.`);
}
async function deleteSheet(s) {
  if (!(await askConfirm(`Delete sheet ${s.number} - ${s.name}? The views on it stay in the project.`))) return;
  if (await run("delete", { ids: [s.id] })) { if (app.view.kind === "sheet" && app.view.viewId === s.id) await openView("plan", app.lastPlanId); await refresh(); }
}
SheetView.callbacks.select = (ids) => { app.selection = ids; renderProperties(); updateRibbonContext(); };
SheetView.callbacks.moveDetails = async (ids, delta) => {
  const details = new Set([...SheetView.detailLines(), ...SheetView.regions(), ...SheetView.textNotes(),...(SheetView.sheet?.revision_clouds||[]),...(SheetView.sheet?.revision_tags||[])].map((e) => e.id));
  const picked = ids.filter((id) => details.has(id));
  if (picked.length && await run("transform", { ids: picked, kind: "move", ...delta })) await refresh();
};
SheetView.callbacks.tool = () => { renderOptionsBar(); renderProperties(); updateRibbonContext(); };
SheetView.callbacks.leaveDetail = () => leaveDetailLines();
SheetView.callbacks.editDetail = (id) => startDetailLines(id, "select");
SheetView.callbacks.editRegion = (id) => startRegionSketch(null, id);
// ---- schedules on a sheet: segments moved, split at a row, joined -------------------------------------------------
const patchSegments = async (p, segments) => { if (await run("patch_sheet_schedule", { id: p.id, patch: { segments } })) await refresh(); };
SheetView.callbacks.moveSegment = (p, i, at) => patchSegments(p, p.segments.map((g, k) => (k === i ? { ...g, at } : g)));
SheetView.callbacks.openSchedule = (id) => openView("schedule", id);
// a double-click on a title block's label edits the value it shows: the sheet's own, or the project's
const SHEET_PARAM = { "Sheet Number": "number", "Sheet Name": "name", "Drawn By": "drawn_by", "Checked By": "checked_by", "Designed By": "designed_by", "Approved By": "approved_by", "Sheet Issue Date": "issue_date", "Current Revision": "current_revision" };
const PROJECT_PARAM = { "Project Name": "name", "Project Number": "number", "Client Name": "client", "Project Address": "address", "Project Status": "status", "Author": "author" };
SheetView.callbacks.editLabel = async (params) => {
  const p = params.find((x) => SHEET_PARAM[x] || PROJECT_PARAM[x]);
  if (!p) { setPrompt(`${params.join(", ")} is worked out, not typed.`, true); return; }
  const sheetId = app.view.viewId;
  if (SHEET_PARAM[p]) {
    const d = await run("describe", { id: sheetId });
    const row = d && d.groups.flatMap((g) => g.rows).find((r) => r.label === p);
    namePrompt(p, row ? row.value : "", async (v) => { await Backend.call("patch_sheet", { id: sheetId, patch: { [SHEET_PARAM[p]]: v } }); await refresh(); });
  } else {
    const info = { ...(app.info.project || {}) };
    namePrompt(p, info[PROJECT_PARAM[p]] || "", async (v) => { await Backend.call("set_project_info", { info: { ...info, [PROJECT_PARAM[p]]: v } }); await refresh(); });
  }
};
SheetView.callbacks.scheduleMenu = (hit, x, y) => {
  const p = hit.p, L = hit.layout, g = L.segs[hit.seg];
  // split: this segment ends before the row; the rest go to a new segment beside it
  const split = () => {
    const take = hit.row - g.start;
    const segs = p.segments.map((s) => ({ ...s }));
    const was = hit.seg < segs.length - 1 ? segs[hit.seg].rows : null;
    segs[hit.seg].rows = take;
    segs.splice(hit.seg + 1, 0, { at: [Math.round((g.x + g.w + 10) * 10) / 10, g.top], rows: was != null ? was - take : null });
    patchSegments(p, segs);
  };
  // join: this segment takes the next one's rows
  const join = () => {
    const segs = p.segments.map((s) => ({ ...s }));
    const next = segs[hit.seg + 1];
    segs[hit.seg].rows = next.rows != null ? (segs[hit.seg].rows || 0) + next.rows : null;
    segs.splice(hit.seg + 1, 1);
    patchSegments(p, segs);
  };
  showMenu(x, y, [
    { label: "Split Schedule Here", run: split, disabled: hit.row == null || hit.row <= g.start },
    { label: "Join with Next Segment", run: join, disabled: hit.seg >= p.segments.length - 1 },
    { label: "Join All Segments", run: () => patchSegments(p, [{ at: p.segments[0].at, rows: null }]), disabled: p.segments.length < 2 },
    { sep: true },
    { label: "Open Schedule", run: () => openView("schedule", p.schedule) },
    { label: "Delete", run: async () => { if (await run("delete", { ids: [p.id] })) await refresh(); } },
  ]);
};
// ---- Activate View: the view's own viewer over its viewport, at the sheet's zoom; the sheet dims behind it -------
SheetView.callbacks.activate = (id) => activateViewport(id);
SheetView.callbacks.deactivate = () => deactivateViewport();
SheetView.callbacks.menu = (v, x, y) => showMenu(x, y, [
  { label: "Activate View", run: () => activateViewport(v.id) },
  { label: "Open View", run: () => SheetView.callbacks.openView(v.view) },
  { sep: true },
  ...selectionMenuItems(),
  { label: "Delete", run: async () => { if (await run("delete", { ids: [v.id] })) await refresh(); } },
]);
SheetView.callbacks.activeBox = (b) => {
  if (!app.activation) return;
  const cv = app.activation.kind === "plan" ? $("#plan") : $("#elev");
  Object.assign(cv.style, { left: `${b.x}px`, top: `${b.y}px`, width: `${b.w}px`, height: `${b.h}px`, right: "auto", bottom: "auto" });
};
async function activateViewport(id) {
  const v = SheetView.placed(id), view = v && viewById(v.view);
  if (!view) return;
  if (v.rotation) { setPrompt("A turned viewport can't be activated yet: set its Rotation on Sheet to None first.", true); return; }
  const kind = viewerOf(view.view_kind);
  app.activation = { sheet: app.view.viewId, vp: id, view: v.view, kind };
  await openView(kind, v.view, { activation: true });
  $("#viewport-wrap").classList.add("activated");
  SheetView.setActive(id);
  // the view at the sheet's zoom, its crop where the viewport shows it
  const s = SheetView.getCamera().s / v.scale;
  if (kind === "plan") Plan.setCamera(v.view_centre[0], v.view_centre[1], s);
  else Elev.setCameraState({ ...Elev.getCamera(), u: v.view_centre[0], z: v.view_centre[1], s });
  const bar = $("#activation-bar");
  bar.querySelector("span").textContent = `${view.name} activated`;
  bar.hidden = false;
  setPrompt("Editing the view on its sheet. Double-click the sheet outside it, or Deactivate View, to return.");
}
function clearActivation() {
  if (!app.activation) return;
  app.activation = null;
  for (const c of [$("#plan"), $("#elev")]) for (const k of ["left", "top", "width", "height", "right", "bottom"]) c.style[k] = "";
  $("#viewport-wrap").classList.remove("activated");
  $("#activation-bar").hidden = true;
  SheetView.setActive(null);
}
async function deactivateViewport() {
  const a = app.activation;
  if (!a) return;
  clearActivation();
  await openView("sheet", a.sheet);
  setPrompt("");
}
$("#activation-bar button").onclick = () => deactivateViewport();
SheetView.callbacks.openView = (viewId) => { const v = viewById(viewId); if (v) openView(viewerOf(v.view_kind), viewId); };
SheetView.callbacks.moveViewport = async (id, centre) => { if (await run("patch_viewport", { id, patch: { centre } })) await refresh(); };
// several views moved together: one undo step
SheetView.callbacks.moveViewports = async (moves) => {
  const mark = (await run("edit_begin", {}) || {}).mark;
  try { for (const [id, centre] of moves) await Backend.call("patch_viewport", { id, patch: { centre } }); } catch (e) { setPrompt(String(e.message || e), true); }
  if (mark != null) await run("edit_commit", { mark, name: "Move Viewports" });
  await refresh();
};
SheetView.callbacks.titleLine = async (id, len) => { if (await run("patch_viewport", { id, patch: { title_line_mm: len } })) { await refresh(); renderProperties(); } };
SheetView.callbacks.placeView = async (sheet, view, centre) => {
  // a schedule goes with its top left corner where it is dropped
  if ((viewById(view) || {}).view_kind === "schedule") {
    const r = await run("place_schedule", { sheet, schedule: view, at: centre });
    if (r) { await refresh(); app.selection = [r.id]; SheetView.setSelection([r.id]); renderProperties(); setPrompt("Schedule placed. Right-click a row to split it into another segment there."); }
    return;
  }
  const r = await run("place_view", { sheet, view, centre });
  if (r) { await refresh(); app.selection = [r.id]; SheetView.setSelection([r.id]); renderProperties(); setPrompt("View placed. Drag it to move it; double-click opens the view."); }
};

// Project Information: the project's name, number, client, address and status, which every title block reads
function projectInfoDialog() {
  openModal("Project Information", (body, foot, close) => {
    const p = app.info.project || {};
    const fields = [["Project Name", "name"], ["Project Number", "number"], ["Client Name", "client"], ["Project Address", "address"], ["Project Status", "status"], ["Author", "author"]];
    const inputs = {};
    for (const [label, key] of fields) { inputs[key] = el("input", { type: "text", value: p[key] || "" }); body.append(el("label", { className: "new-row" }, [el("span", { textContent: label }), inputs[key]])); }
    const ok = async () => {
      const info = Object.fromEntries(fields.map(([, k]) => [k, inputs[k].value]));
      if (await run("set_project_info", { info })) { close(); await refresh(); }
    };
    foot.append(button("Cancel", close), button("OK", ok, true));
    inputs.name.focus();
  });
}

async function openIfc(path) {
  if (app.info.dirty && !(await askConfirm("Discard unsaved changes?"))) return;
  setPrompt(`Reading ${path}...`);
  const r = await run("open_ifc", { path });
  if (!r) return;
  app.selection = []; app.tdimMemory = {}; Plan.setSelection([]);
  await refresh(true);
  ifcReport(r, "Opened", " Save it as a project to keep it.");
}

// Insert > Import IFC: the file's elements added to the open project (one undo step)
async function importIfc() {
  const path = await Backend.pickOpenIfc();
  if (!path) return;
  setPrompt(`Reading ${path}...`);
  const r = await run("import_ifc", { path });
  if (!r) return;
  app.selection = []; Plan.setSelection([]);
  await refresh(true);
  ifcReport(r, "Imported", " Undo takes it back out.");
}

// what an IFC open or import brought in and left out: on the prompt bar and in a report
function ifcReport(r, verb, tail) {
  const c = r.counts, n = (k, one) => `${c[k] || 0} ${one}${c[k] === 1 ? "" : "s"}`;
  const brought = `${n("levels", "level")}${c.new_levels != null ? ` (${c.new_levels} new)` : ""}, ${n("walls", "wall")}, ${c.curtain_walls ? `${n("curtain_walls", "curtain wall")}, ` : ""}${n("floors", "floor")}, ${n("doors", "door")}, ${n("windows", "window")}`;
  setPrompt(`${verb} ${r.project} (${r.schema}): ${brought}.${r.skipped.length ? ` ${r.skipped.length} left out.` : ""}${tail}`);
  openModal("IFC Import", (body, foot, close) => {
    body.append(el("div", { id: "ifc-report", textContent: `${r.project}, ${r.schema}: ${brought} came in.${r.moved ? ` The model was moved ${Math.round(r.moved[0] / 1000)} m east and ${Math.round(r.moved[1] / 1000)} m north back to the origin.` : ""}` }));
    if (r.skipped.length) {
      body.append(el("div", { textContent: "Left out:", style: "margin-top:8px" }));
      const ul = el("ul", { style: "max-height:240px;overflow:auto;margin:4px 0;padding-left:18px" });
      for (const s of r.skipped.slice(0, 200)) ul.append(el("li", { textContent: s }));
      body.append(ul);
    }
    foot.append(button("OK", close, true));
  });
}

async function newProject(confirmed) {
  if (!confirmed && app.info.dirty && !(await askConfirm("Discard unsaved changes?"))) return;
  await run("new_project", {});
  app.selection = []; app.tdimMemory = {}; Plan.setSelection([]);
  await refresh(true);
}

// New: a project, or a family from a template. A family needs a project behind it, so it is made in the open one.
const FAMILY_TEMPLATES = [
  ["Generic Model", "generic_models", "none"], ["Generic Model face based", "generic_models", "face"], ["Furniture", "furniture", "none"],
  ["Casework", "casework", "none"], ["Specialty Equipment", "specialty_equipment", "none"], ["Plumbing Fixture", "plumbing_fixtures", "none"],
  ["Lighting Fixture", "lighting_fixtures", "face"], ["Electrical Fixture", "electrical_fixtures", "face"], ["Mechanical Equipment", "mechanical_equipment", "none"],
  ["Planting", "planting", "none"], ["Entourage", "entourage", "none"], ["Signage", "signage", "none"], ["Door", "doors", "wall"], ["Window", "windows", "wall"],
];
function newDocument() {
  openModal("New", (body, foot, close) => {
    let kind = "project";
    const choice = document.createElement("div"); choice.className = "new-choice";
    const pick = (k, label, icon) => {
      const b = document.createElement("button"); b.type = "button"; b.dataset.kind = k;
      const ic = document.createElement("span"); ic.className = "ico"; setIcon(ic, { id: icon });
      const t = document.createElement("span"); t.textContent = label;
      b.append(ic, t);
      b.onclick = () => { kind = k; draw(); };
      return b;
    };
    const bp = pick("project", "Project", "planView"), bf = pick("family", "Family", "component");
    choice.append(bp, bf);
    const opts = document.createElement("div");
    const msg = document.createElement("div"); msg.className = "modal-msg";
    body.append(choice, opts, msg);
    const row = (label, ctl) => { const r = document.createElement("div"); r.className = "new-row"; const l = document.createElement("span"); l.textContent = label; r.append(l, ctl); return r; };
    const tplP = document.createElement("select"); tplP.add(new Option("Australian (metric)", "au"));
    const tplF = document.createElement("select");
    FAMILY_TEMPLATES.forEach(([label, cat, host], i) => tplF.add(new Option(label + (host === "wall" ? " (hosted in a wall)" : host === "face" ? " (work plane based)" : ""), i)));
    const name = document.createElement("input"); name.type = "text"; name.value = "New Family";
    tplF.onchange = () => { const t = FAMILY_TEMPLATES[Number(tplF.value)]; if (/^New /.test(name.value) || !name.value.trim()) name.value = `New ${t[0]}`; };
    const draw = () => {
      bp.classList.toggle("on", kind === "project"); bf.classList.toggle("on", kind === "family");
      opts.replaceChildren(...(kind === "project" ? [row("Template", tplP)] : [row("Template", tplF), row("Name", name)]));
      msg.textContent = kind === "project" ? (app.info.dirty ? "The open project has unsaved changes; they will be lost." : "") : "The family opens in the family editor. Load into Project puts it in this project.";
    };
    draw();
    const go = async () => {
      if (kind === "project") { close(); app.info.dirty = false; await newProject(true); return; }
      const [, category, host] = FAMILY_TEMPLATES[Number(tplF.value)];
      try {
        const r = await Backend.call("new_family", { name: name.value.trim() || "New Family", category, host });
        close(); await refresh(); FamModel.open(r.id);
      } catch (e) { msg.textContent = String(e.message || e); }
    };
    const b = (t, fn, primary) => { const x = document.createElement("button"); x.textContent = t; if (primary) x.className = "primary"; x.onclick = fn; return x; };
    foot.append(b("Cancel", close), b("OK", go, true));
  });
}
$("#qa-new").onclick = newDocument;
$("#qa-open").onclick = openProject;
$("#qa-save").onclick = () => save(false);
$("#qa-save-as").onclick = () => save(true);
$("#qa-undo").onclick = undo;
$("#qa-redo").onclick = redo;
$("#qa-export").onclick = () => runCommand("export");
// Measure on the top bar: the same tool as Modify > Measure, in a project's plan views
$("#qa-measure").onclick = () => {
  if (app.doc !== "project") { setPrompt("Measure works in a project's plan, elevation and section views.", true); return; }
  runCommand("me");
};
$("#props-help").onclick = (e) => { e.preventDefault(); Help.guide(); };
// Help is a drop-down on the top bar, not a ribbon tab
$("#qa-help").onclick = async (e) => {
  const r = e.currentTarget.getBoundingClientRect();
  const v = await Updates.version();
  showMenu(r.left, r.bottom, [
    { label: "Check for Updates...", title: v ? `This is version ${v.version}` : "For the installed desktop program", run: () => Updates.check(true) },
    { label: "Open Log Folder", run: () => runCommand("open-log") },
    { label: "User Guide", title: "Getting started, on the project's GitHub pages", run: () => Help.guide() },
    { label: "Report a Problem...", title: "Opens a new GitHub issue with the version filled in", run: () => Help.report() },
    { label: "About OpenArch BIM", run: () => Help.about() },
  ]);
};

// The File menu: under the File button at the left of the top bar
$("#file-btn").onclick = () => {
  const b = $("#file-btn"), r = b.getBoundingClientRect();
  b.classList.add("open");
  showMenu(r.left, r.bottom + 2, [
    { label: "New...", run: newDocument },
    { label: "Open...", keys: "Ctrl+O", run: openProject },
    { label: "Open IFC...", title: "An IFC file as a new, unsaved project", run: () => runCommand("open-ifc") },
    { label: "Save", keys: "Ctrl+S", run: () => save(false) },
    { label: "Save As...", keys: "Ctrl+Shift+S", run: () => save(true) },
    { sep: true },
    { label: "Export...", title: "Sheets and views to PDF, DWG/DXF and IFC", run: () => runCommand("export") },
    { label: "Export IFC...", run: () => runCommand("export-ifc") },
    { sep: true },
    { label: "Project Information...", run: () => runCommand("project-info") },
    { label: "Options...", title: "Save reminders, backups and updates", run: () => SaveOptions.open() },
    { sep: true },
    { label: "Close", run: () => closeWindow() },
  ]);
  const unmark = () => { if (!document.querySelector(".ctx-menu")) { b.classList.remove("open"); document.removeEventListener("mouseup", unmark, true); } };
  document.addEventListener("mouseup", unmark, true);
};

// The window's own buttons, in the top bar (the desktop app draws no title bar of its own). macOS keeps its native
// buttons over the bar's left end; a browser shows none.
const appWindow = window.__TAURI__ && window.__TAURI__.window && window.__TAURI__.window.getCurrentWindow ? window.__TAURI__.window.getCurrentWindow() : null;
function closeWindow() { if (appWindow) appWindow.close(); else window.close(); }
if (appWindow) {
  if (/Mac/.test(navigator.platform)) $("#titlebar").classList.add("mac");
  else {
    $("#win-ctl").hidden = false;
    $("#win-min").onclick = () => appWindow.minimize();
    $("#win-max").onclick = () => appWindow.toggleMaximize();
    $("#win-close").onclick = () => appWindow.close();
    const syncMax = async () => {
      const max = await appWindow.isMaximized();
      $("#win-max").title = max ? "Restore" : "Maximise";
      $("#win-max").innerHTML = max ? '<svg viewBox="0 0 10 10"><rect x="0.5" y="2.5" width="7" height="7"/><path d="M2.5 2.5v-2h7v7h-2"/></svg>' : '<svg viewBox="0 0 10 10"><rect x="0.5" y="0.5" width="9" height="9"/></svg>';
    };
    appWindow.onResized(syncMax);
    syncMax();
  }
}

// no browser right-click menu anywhere (the views and the browser have their own); text boxes keep theirs for cut,
// copy and paste
document.addEventListener("contextmenu", (e) => {
  const t = e.target;
  if (t && (t.tagName === "TEXTAREA" || (t.tagName === "INPUT" && /^(text|search|number|)$/.test(t.type)) || t.isContentEditable)) return;
  e.preventDefault();
});

// A two-letter shortcut's command in the document showing: a project's own, or in a sketch only the Modify tools
// (they act on the sketch's lines) and Delete; in a family or annotation family editor, the Modify tab's command
// for that document (Move is f-mv there, and so on). Null when it has none.
function shortcutCommand(projectId) {
  if (!projectId) return null;
  if (app.doc === "project") {
    if (Sketch.active) return SKETCH_MODIFY[projectId] || projectId === "del" ? () => runCommand(projectId) : null;
    const f = projectCommand(projectId);
    return f ? () => f() : null;
  }
  const alias = { mi: "mi-pick" };
  const want = [projectId, alias[projectId]].filter(Boolean);
  let id = null;
  const walk = (items) => { for (const it of items || []) { if (it.ids && want.includes(it.ids.project) && it.ids[app.doc]) { id = it.ids[app.doc]; return; } walk(it.menu); } };
  for (const g of MODIFY_TAB) { walk(g.items); if (id) break; }
  const f = id && commandInDoc(app.doc, id);
  return f ? () => f() : null;
}
// a temporary snap override for the next pick, typed (SE, SM ...) or from the right-click menu
function snapOverride(code) {
  Snap.setOverride(code);
  const name = code === "SS" ? "off" : code === "SO" ? "Snaps off for the next pick" : `${Snap.LABEL[Snap.override] || ""} only for the next pick`;
  setPrompt(`Snap override: ${name}.`);
  Plan.refreshSnap();
}
Plan.callbacks.drawMenu = (x, y, cancel) => {
  const ov = (code, label) => ({ label: `   ${label}`, keys: code, run: () => snapOverride(code) });
  showMenu(x, y, [
    { label: "Cancel", run: cancel },
    { sep: true },
    { label: "Snap Overrides", disabled: true },
    ov("SE", "Endpoints"), ov("SM", "Midpoints"), ov("SI", "Intersections"), ov("SC", "Centers"),
    ov("SP", "Perpendicular"), ov("SN", "Nearest"), ov("SW", "Work Plane Grid"),
    { sep: true },
    ov("SO", "Snaps Off"), ov("SS", "Override Off"),
  ]);
};
document.addEventListener("keydown", (e) => {
  const typing = e.target && (e.target.isContentEditable || ["INPUT", "SELECT", "TEXTAREA"].includes(e.target.tagName));
  const mod = e.ctrlKey || e.metaKey;
  if (mod && !typing) {
    const k = e.key.toLowerCase();
    if (k === "z" && !e.shiftKey) { e.preventDefault(); undo(); return; }
    if (k === "y" || (k === "z" && e.shiftKey)) { e.preventDefault(); redo(); return; }
    if (k === "s") { e.preventDefault(); save(e.shiftKey); return; }
    if (k === "o") { e.preventDefault(); openProject(); return; }
    if (e.key === "ArrowLeft" && app.doc === "project" && !Sketch.active) { e.preventDefault(); selectPrevious(); return; }
    // the clipboard, in a project's model views
    if (app.doc === "project" && !Sketch.active && ["c", "x", "v"].includes(k) && !e.shiftKey) {
      e.preventDefault();
      if (k === "v") Clip.paste(); else if (app.selection.length) Clip.copy(k === "x");
      return;
    }
  }
  if (typing) return;
  // Esc with nothing selected and no tool running goes to the first tab (Architecture in a project)
  if (e.key === "Escape" && !mod && !app.selection.length && !viewerBusy()) {
    const first = Object.keys(ribbonSet())[0];
    if (app.ribbonTab[app.doc] !== first) { app.returnTab[app.doc] = null; selectTab(first); }
  }
  if (app.view.kind === "sheet" && SheetView.key(e)) { e.preventDefault(); return; }
  if (app.view.kind === "elevation" && Elev.key(e)) { e.preventDefault(); return; }
  if (e.key === " " && !mod && !e.repeat && !Sketch.active && Plan.tool !== "elevation" && !(app.view.kind === "plan" && Plan.tool === "text")) { flipAction().then((used) => { if (used) renderProperties(); }); e.preventDefault(); return; }
  if (app.view.kind === "plan" && Plan.key(e)) { e.preventDefault(); return; }
  if (app.view.kind === "3d" && e.key === "Escape" && app.selection.length) { app.selection = []; app.vp?.setSelection([]); Plan.setSelection([]); renderProperties(); updateRibbonContext(); refreshGrips3D(); return; }
  if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); deleteSelection(); return; }
  // keyboard shortcuts (shortcuts.js), then snap overrides while drawing
  if (/^[a-z0-9]$/i.test(e.key) && !mod) {
    // the key is the shortcut's, not the dialog's a shortcut may open
    e.preventDefault();
    const last = Shortcuts.key(e.key, (cmd) => { const run = shortcutCommand(cmd); if (run) run(); return !!run; });
    if (last && app.view.kind === "plan" && Snap.isOverride(last) && (["wall", "sketch"].includes(Plan.tool) || Plan.isEditTool())) snapOverride(last);
  }
});

// ---- Sketch mode (floors and roofs now; ceilings and openings reuse it) -----------------------------
// The sketch lives in sketch.js. Here: its panels on the Modify tab, the options bar, the slope arrow
// dialog and what Finish and Cancel do to the model. claude/interaction-tools.md, item 2.
async function startFloorSketch(existingId) {
  if (Sketch.active) return;
  if (!(await ensurePlan("A floor sketch"))) return;
  if (existingId) {
    const r = await run("floor_sketch", { id: existingId });
    if (!r) return;
    Plan.startSketch({ kind: "floor", id: existingId, levelId: r.level_id, typeId: r.type_id, curves: r.curves, slope: r.slope, span: r.span, tool: "select", title: "Edit Boundary" });
  } else {
    app.selection = []; Plan.setSelection([]); app.vp?.setSelection([]);
    Plan.startSketch({ kind: "floor", levelId: curLevelId(), typeId: app.floorTypeId, curves: [], tool: "line", title: "Create Floor Boundary" });
  }
  renderSketchUI();
}

async function startRoofSketch(existingId) {
  if (Sketch.active) return;
  if (!(await ensurePlan("A roof sketch"))) return;
  if (existingId) {
    const r = await run("roof_sketch", { id: existingId });
    if (!r) return;
    Plan.startSketch({ kind: "roof", id: existingId, levelId: r.level_id, typeId: r.type_id, curves: r.curves, tool: "select", title: "Edit Roof Footprint" });
  } else {
    app.selection = []; Plan.setSelection([]); app.vp?.setSelection([]);
    Plan.startSketch({ kind: "roof", levelId: curLevelId(), typeId: app.roofTypeId, curves: [], tool: "line", title: "Create Roof Footprint" });
  }
  renderSketchUI();
}

function sketchButton(item, small, onclick, on, extra = "") {
  const b = document.createElement("button");
  b.className = "cmd" + (small ? " small" : "") + (on ? " on" : "") + (extra ? " " + extra : "");
  b.title = item.title || item.label;
  const ico = document.createElement("span");
  ico.className = "ico"; setIcon(ico, item);
  const lab = document.createElement("span");
  lab.textContent = item.label;
  b.append(ico, lab);
  b.onclick = onclick;
  return b;
}

// A drop-down among a tool's or a selection's buttons: the first of its items, and the list under the caret
function ctxMenuButton(item, small, extra = "") {
  const first = item.menu.find((m) => !m.disabled) || item.menu[0];
  const b = sketchButton({ ...item, icon: item.icon || first.icon, ico: item.ico || first.ico }, small, null, item.on, extra);
  b.querySelector("span:last-child").textContent = item.label + " \u25BE";
  if (extra.includes("icon-only")) { const c = document.createElement("span"); c.className = "menu-caret"; c.textContent = "\u25BE"; b.append(c); }
  b.onclick = (e) => {
    e.stopPropagation();
    const open = document.querySelector(".cmd-menu");
    if (open) { const same = open.dataset.for === item.label; open.remove(); if (same) return; }
    const m = el("div", { className: "cmd-menu" });
    m.dataset.for = item.label;
    for (const sub of item.menu) {
      const it = el("button", { disabled: !!sub.disabled, title: sub.title || "" });
      const ico = el("span", { className: "ico" });
      setIcon(ico, sub);
      it.append(ico, el("span", { textContent: sub.label }));
      it.onclick = (ev) => { ev.stopPropagation(); m.remove(); sub.onclick?.(); };
      m.append(it);
    }
    const r = b.getBoundingClientRect();
    m.style.left = `${r.left}px`;
    m.style.top = `${r.bottom}px`;
    document.body.append(m);
    const away = () => { m.remove(); document.removeEventListener("click", away, true); };
    setTimeout(() => document.addEventListener("click", away, true), 0);
  };
  return b;
}

// The sketch's own panels (Mode, Draw, its tools) go after the constant Modify tab's own tools.
function sketchContext() {
  if (!Sketch.active) return null;
  const cur = Sketch.tool;
  const modes = Sketch.kind === "detail"
    ? [{ label: "Modify", ico: "Se", big: true, onclick: () => Sketch.setTool("select"), on: cur === "select" }]
    : [
      { label: "Finish Edit Mode", ico: "✓", big: true, onclick: () => Sketch.finish(), cls: "finish" },
      { label: "Cancel Edit Mode", ico: "✕", big: true, onclick: () => Sketch.cancel(), cls: "cancel" },
      { label: "Check Sketch", ico: "Ck", onclick: async () => { const r = await Sketch.check(); if (r && r.ok) setPrompt(`The sketch is good: ${r.loops} loop${r.loops === 1 ? "" : "s"}.`); } },
      { label: "Modify", ico: "Se", onclick: () => Sketch.setTool("select"), on: cur === "select" },
    ];
  const detail = Sketch.kind === "detail" || Sketch.kind === "region";
  // annotation-like sketches (a revision cloud, room separation lines) draw lines only: no walls to pick, no slope
  const plain = Sketch.kind === "revisioncloud" || Sketch.kind === "roomseparation" || Sketch.kind === "areaboundary" || Sketch.kind === "shaft";
  const draw = Sketch.DRAW.filter((t) => !(detail || plain) || t.id !== "pick_walls").map((t) => ({ ...t, onclick: () => Sketch.setTool(t.id), on: cur === t.id }));
  const groups = [{ label: "Mode", items: modes }, { label: "Draw", items: draw }];
  if (Sketch.kind === "revisioncloud") groups.push(...Revisions.sketchGroups());
  if (Sketch.kind === "shaft") groups.push(Shafts.sketchGroup());

  // Detail Line and the regions: no slope or span; a line style for new lines and the selected ones
  if (detail) {
    const a = Sketch.selectedAttr();
    const styles = [...(app.info.line_styles || []), ...(Sketch.kind === "detail" ? [] : ["<Invisible lines>"])];
    const now = a ? a.style : Sketch.kind === "detail" ? app.lineStyle : app.edgeStyle;
    const s = el("select", { title: Sketch.kind === "detail" ? "The line style of new lines, and of the selected ones" : "The line style of new boundary lines, and of the selected ones" }, styles.map((n) => new Option(n, n, false, n === now)));
    if (a && a.style === null) s.add(new Option("<varies>", "*", false, true));
    s.onchange = () => {
      if (s.value === "*") return;
      if (Sketch.kind === "detail") app.lineStyle = s.value; else app.edgeStyle = s.value;
      if (Sketch.selectedAttr()) Sketch.patchSelected({ style: s.value });
    };
    groups.push({ label: "Line Style", items: [{ big: true, node: el("div", { className: "rb-select" }, [s]) }] });
  } else if (!Sketch.isRoof && !plain && Sketch.kind !== "toposolid") {
    // a ceiling slopes like a floor; it has no span direction
    groups.push({ label: ["ceiling", "soffit"].includes(Sketch.kind) ? "Slope" : "Slope and Span", items: Sketch.ANNOTATE.filter((t) => !["ceiling", "soffit"].includes(Sketch.kind) || !/span/i.test(t.id + t.label)).map((t) => ({ ...t, onclick: () => Sketch.setTool(t.id), on: cur === t.id })) });
  }
  if (Sketch.kind === "stairrun") groups.push(Stairs.roleGroup());
  return { auto: true, key: `sketch:${Sketch.kind}:${Sketch.tool}:${Stairs.role()}:${Sketch.kind === "shaft" && Shafts.isSymbolic()}`, title: Sketch.title || "Sketch", groups };
}
const renderSketchRibbon = () => updateRibbonContext();

function renderSketchBar() {
  const box = $("#ob-sketch");
  if (!Sketch.active) { box.replaceChildren(); return; }
  box.replaceChildren(...sketchBarKids(Sketch));
}

// The options bar of a sketch session's tool (the project's sketch, or a family form's)
function sketchBarKids(sk) {
  const t = sk.tool, o = sk.opts;
  const set = (p) => sk.setOpts(p);
  const check = (label, key, title) => el("label", { title: title || "" }, [el("input", { type: "checkbox", checked: !!o[key], onchange: (e) => set({ [key]: e.target.checked }) }), ` ${label}`]);
  const num = (label, key, unit = " mm", min = "0") => el("label", {}, [`${label} `, el("input", { type: "number", step: "any", min, value: o[key], onchange: (e) => set({ [key]: parseFloat(e.target.value) || 0 }) }), unit]);
  const radios = (key, items) => items.map(([v, l]) => el("label", {}, [el("input", { type: "radio", name: "sk-" + key, checked: o[key] === v, onchange: () => set({ [key]: v }) }), ` ${l}`]));
  const kids = [el("b", { textContent: sk.TOOLS[t].label })];
  if (t === "line") kids.push(check("Chain", "chain", "Keep drawing from the end of each line. Esc ends the chain."));
  if (t === "rectangle") kids.push(num("Radius", "cornerRadius"));
  if (t === "polygon_in" || t === "polygon_out") kids.push(num("Sides", "sides", "", "3"), num("Radius", "cornerRadius"));
  if (t === "arc_3pt") kids.push(check("Radius", "radiusOn", "Fix the radius instead of picking a point on the arc"), num("", "radius"));
  if (t === "arc_centre") kids.push(check("Counter-clockwise", "ccw"));
  if (t === "fillet") kids.push(num("Radius", "filletRadius", " mm", "1"));
  if (sk.isRoof) {
    // The options bar for a roof footprint: Defines slope, then the overhang for picked walls
    const sel = sk.selectedAttr();
    if (sel && t === "select") {
      kids.push(
        el("label", { title: "Selected edges: whether the roof slopes up from them. Off makes a gable end." }, [el("input", { type: "checkbox", checked: sel.defines_slope === true, onchange: (e) => sk.patchSelected({ defines_slope: e.target.checked }) }), ` Defines Slope (${sel.count} selected)`]),
        el("label", {}, ["Slope ", el("input", { type: "number", step: "any", min: "0", max: "89", value: sel.slope_deg ?? "", placeholder: "varies", onchange: (e) => { const v = parseFloat(e.target.value); if (v >= 0 && v < 90) sk.patchSelected({ slope_deg: v }); } }), "\u00b0"]),
        el("label", { title: "How far the selected edges stand out from the wall below. The slope passes through the base height at the wall, so a deeper overhang hangs lower." }, ["Overhang ", el("input", { type: "number", step: "any", value: sel.overhang_mm ?? "", placeholder: "varies", onchange: (e) => { const v = parseFloat(e.target.value); if (Number.isFinite(v)) sk.patchSelected({ overhang_mm: v }); } }), " mm"]),
      );
    } else if (sk.DRAW.some((d) => d.id === t)) {
      kids.push(check("Defines Slope", "definesSlope", "New edges slope up from this line. Off makes a gable end."), num("Slope", "slopeDeg", "\u00b0", "0"));
    }
  }
  if (t === "pick_walls") kids.push(...radios("wallFace", [["exterior", "Exterior face"], ["interior", "Interior face"], ["centre", "Centreline"]]), num(sk.isRoof ? "Overhang" : "Offset", "wallOffset", " mm", "-100000"), check("Extend into wall (to core)", "toCore", sk.isRoof ? "Measure the overhang from the wall's core face instead of its finish face" : "Measure the offset from the wall's core face instead of its finish face"), el("span", { textContent: "Tab: whole run of walls" }));
  if (t === "offset") kids.push(num("Offset", "offsetDist", " mm", "1"), check("Copy", "copy", "Keep the original"), check("Chain", "offsetChain", "Offset the whole run of connected lines (Tab turns this on and off)"));
  if (t === "align") kids.push(check("Multiple Alignment", "multiple", "Keep the same reference for several lines (Ctrl does the same for one pick)"));
  if (t === "copy") kids.push(check("Multiple", "multiple"));
  if (t === "rotate") kids.push(check("Copy", "copy"));
  if (t === "mirror") kids.push(...radios("mirrorMode", [["draw", "Draw axis"], ["pick", "Pick axis"]]), check("Copy", "mirrorCopy"));
  if (t === "trim_single") kids.push(check("Multiple", "multiple", "Keep trimming against the same boundary"));
  if (sk.slope) kids.push(el("button", { textContent: "Slope Arrow...", title: "Edit the slope", onclick: openSlopeDialog }), el("button", { textContent: "Remove Slope", onclick: () => sk.removeSlope() }));
  if (sk.span) kids.push(el("button", { textContent: "Remove Span", onclick: () => sk.removeSpan() }));
  return kids;
}

function renderSketchUI() {
  if (!Sketch.active) return;
  // the Modify tab shows the sketch's own panels while it is open
  renderSketchRibbon();
  renderSketchBar();
  renderSketchToolbar();
  updateUndoButtons();
  $("#optionsbar").hidden = false;
}

// Finish and Cancel always reachable, whatever ribbon tab is showing
function renderSketchToolbar() {
  let bar = $("#sketch-toolbar");
  if (!Sketch.active || Sketch.kind === "detail") { if (bar) bar.remove(); return; }
  if (!bar) {
    bar = el("div", { id: "sketch-toolbar" });
    $("#viewport-wrap").append(bar);
  }
  bar.replaceChildren(
    el("span", { className: "st-title", textContent: Sketch.title }),
    el("button", { className: "st-finish", title: "Finish Edit Mode", textContent: "\u2713 Finish", onclick: () => Sketch.finish() }),
    el("button", { className: "st-cancel", title: "Cancel Edit Mode", textContent: "\u2715 Cancel", onclick: () => Sketch.cancel() }),
  );
}

function endSketchUI() {
  renderSketchToolbar();
  updateUndoButtons();
  updateRibbonContext();
  renderOptionsBar();
}

function openSlopeDialog() {
  const sp = Sketch.slope;
  if (!sp) return;
  openModal("Slope Arrow", (body, foot, close) => {
    const spec = { ...sp.spec };
    const by = el("select", {}, [new Option("Slope", "slope", false, spec.by === "slope"), new Option("Height at Tail", "height_at_tail", false, spec.by === "height_at_tail")]);
    const tail = el("input", { type: "number", step: "any", value: spec.tail_offset_mm ?? 0 });
    const pct = el("input", { type: "number", step: "any", value: spec.percent ?? 2 });
    const head = el("input", { type: "number", step: "any", value: spec.head_offset_mm ?? 150 });
    // the level each height is measured from: the floor's own unless one is chosen
    const levelPick = (cur) => el("select", {}, [new Option("Default (the floor's level)", ""), ...((app.info && app.info.levels) || []).map((l) => new Option(l.name, String(l.id), false, cur === l.id))]);
    const tailLevel = levelPick(sp.tail_level), headLevel = levelPick(sp.head_level);
    const rows = el("div", { className: "dlg-rows" });
    const draw = () => {
      rows.replaceChildren(
        el("label", {}, ["Specify ", by]),
        el("label", {}, ["Level at Tail ", tailLevel]),
        el("label", {}, ["Height Offset at Tail (mm) ", tail]),
        ...(by.value === "slope" ? [el("label", {}, ["Slope (%) ", pct])] : [el("label", {}, ["Level at Head ", headLevel]), el("label", {}, ["Height Offset at Head (mm) ", head])]),
        el("p", { className: "note", textContent: "Heights are measured from the level chosen (the floor's own by default). The top of the floor rises along the arrow from the tail to the head." }),
      );
    };
    by.onchange = draw;
    draw();
    body.append(rows);
    foot.append(button("Cancel", close), button("OK", () => {
      const t = parseFloat(tail.value) || 0;
      const lv = (s) => (s.value ? Number(s.value) : null);
      Sketch.setSlope(by.value === "slope" ? { by: "slope", tail_offset_mm: t, percent: parseFloat(pct.value) || 0 } : { by: "height_at_tail", tail_offset_mm: t, head_offset_mm: parseFloat(head.value) || 0 },
        { tail_level: lv(tailLevel), head_level: by.value === "slope" ? null : lv(headLevel) });
      close();
    }, true));
  });
}

// the view hosting the sketch: an elevation or section while one is open and sketching, else the plan
const sketchView = () => (SheetView.sketching ? SheetView : Elev.sketching ? Elev : Plan);
Sketch.callbacks.change = () => { if (Sketch.kind === "detail") syncDetailLines(); renderSketchUI(); };
Sketch.callbacks.prompt = (t, isError) => setPrompt(t, !!isError);
Sketch.callbacks.flip = () => Revisions.flip();
Sketch.callbacks.slope = () => openSlopeDialog();
Sketch.callbacks.finish = async (o) => {
  if (o.kind === "revisioncloud") return Revisions.finish(o);
  if (o.kind === "roomseparation") return Spatial.finish(o);
  if (o.kind === "ceiling") return Ceilings.finish(o);
  if (o.kind === "soffit") return Soffits.finish(o);
  if (o.kind === "shaft") return Shafts.finish(o);
  if (o.kind === "toposolid") return Topo.finish(o);
  if (o.kind === "propline") return PropLines.finish(o);
  if (o.kind === "linemark" || o.kind === "kerb") return Traffic.finish(o);
  if (o.kind === "railing") return Railings.finish(o);
  if (o.kind === "stairrun" || o.kind === "stairlanding") return Stairs.sketchFinished(o);
  if (o.kind === "areaboundary") return Areas.finish(o);
  if (o.kind === "region") return finishRegion(o);
  if (o.kind === "profile") return finishProfile(o);
  if (o.kind === "roofext") return finishRoofExtrusion(o);
  const roof = o.kind === "roof";
  const r = roof
    ? (o.id ? await run("set_roof_sketch", { id: o.id, edges: o.edges }) : await run("add_roof_sketch", { type_id: app.roofTypeId, level_id: o.levelId, edges: o.edges }))
    : o.id
      ? await run("set_floor_sketch", { id: o.id, curves: o.curves, slope: o.slope, span: o.span })
      : await run("add_floor_sketch", { type_id: app.floorTypeId, level_id: o.levelId, curves: o.curves, slope: o.slope, span: o.span });
  if (!r) return false; // run() has put the reason in the status bar
  const id = o.id || r.id;
  Plan.endSketch();
  endSketchUI();
  await refresh();
  app.selection = [id]; Plan.setSelection([id]); app.vp?.setSelection([id]);
  renderProperties();
  setPrompt(roof ? (o.id ? "Roof footprint updated." : "Roof created.") : o.id ? "Floor boundary updated." : "Floor created.");
  return true;
};
Sketch.callbacks.cancel = () => {
  // a stair's sketched run or landing goes back to the stair being drawn
  if (Sketch.kind === "stairrun" || Sketch.kind === "stairlanding") { Stairs.sketchCancelled(); return; }
  if (Sketch.kind === "toposolid") Topo.cancelSketch();
  sketchView().endSketch();
  endSketchUI();
  renderProperties();
  setPrompt("Sketch cancelled.");
};

// ---- Detail Line and the regions (private notes: annotate-tools.md) ----------------------------------
// They are drawn in the view that is open: a plan, an elevation or a section. The view hosts the sketch while it lasts.
// Detail Line works on the view's detail lines themselves: the sketch session holds them all, every Draw tool places
// lines and the Modify tools change them, and each change goes into the model at once (one undo step). It has no
// Finish: Esc in its select tool, or another command, leaves it. Filled Region and Masking Region sketch closed loops
// with Finish and Cancel; each edge has its own line style.
let detailSync = Promise.resolve(), detailKey = "";
const detailPayload = (curves) => curves.map((c) => ({ id: c.attr.id ?? null, curve: c.curve, style: c.attr.style || app.lineStyle, insulation: c.attr.insulation ?? null }));

// Model Line (Architecture > Model Line) is the same session on the plan's model lines (modelline.rs): they belong to
// the plan's level, so every floor plan of it and 3D views show them. `app.lineSession` says which.
// Work Plane > Set: a plan draws on its level; an elevation or section on a reference plane parallel to it, named
// here (the core: workplane.rs). `then` starts Model Line once one is set.
async function setWorkPlane(then = false) {
  if (!["plan", "elevation"].includes(app.view.kind)) { setPrompt("Work planes are set in plans, elevations and sections.", true); return; }
  const r = await run("work_plane", { view_id: app.view.viewId });
  if (!r) return;
  openModal("Work Plane", (body, foot, close) => {
    body.append(el("p", { textContent: `Current: ${r.current ? r.current.name : "<none>"}` }));
    if (app.view.kind === "plan") {
      body.append(el("p", { className: "muted", textContent: "A plan draws model lines on its own level. To draw on a reference plane, open an elevation or section that looks square at it and Set it there." }));
      foot.append(button("Close", close, true));
      return;
    }
    if (!r.choices.length) {
      body.append(el("p", { className: "muted", textContent: "No reference plane is parallel to this view. Draw one in a plan (Architecture > Ref Plane) square to the way this view looks, and give it a name." }));
      foot.append(button("Close", close, true));
      return;
    }
    const s = el("select", { style: "width:100%" }, r.choices.map((c, i) => new Option(c.name, String(i), false, r.current && JSON.stringify(c.plane) === JSON.stringify(r.current.plane))));
    body.append(el("label", { className: "new-row" }, [el("span", { textContent: "Name" }), s]));
    foot.append(button("Cancel", close), button("OK", async () => {
      const c = r.choices[Number(s.value)];
      if (!(await run("set_work_plane", { view_id: app.view.viewId, plane: c.plane }))) return;
      close();
      await refresh();
      setPrompt(`Work plane: ${c.name}.`);
      if (then) startDetailLines(null, "line", true);
    }, true));
  });
}

// View > Legend > Keynote Legend: a schedule of the keynotes placed, opened at once (the core: schedule.rs)
async function newKeynoteLegend() {
  const taken = new Set((app.info.views || []).map((v) => v.name));
  let name = "Keynote Legend", n = 1;
  while (taken.has(name)) name = `Keynote Legend ${++n}`;
  const r = await run("add_keynote_legend", { name });
  if (!r) return;
  await refresh();
  await openView("schedule", r.id);
  setPrompt("Keynote legend made: it lists the keynotes placed, a row per key. Put it on a sheet and tick Filter by Sheet to list only that sheet's.");
}

async function startDetailLines(selectId, tool, model = false) {
  if (Sketch.active) {
    if (Sketch.kind === "detail" && (app.lineSession === "model") === model) { if (tool) Sketch.setTool(tool); return; }
    if (Sketch.kind === "detail") await leaveDetailLines();
    else { setPrompt("Finish or cancel the sketch first.", true); return; }
  }
  // Model Line draws in a floor or structural plan on its level, or in an elevation or section on its work plane
  if (model && app.view.kind === "elevation") {
    if (!Elev.workPlane()) { setPrompt("Set a work plane first: a reference plane parallel to this view.", true); await setWorkPlane(true); return; }
  } else {
    if (model ? !(await ensurePlan("A model line")) : !(await ensureDetailView("A detail line"))) return;
    if (model && !["floor_plan", "structural_plan"].includes((app.info.views || []).find((v) => v.id === app.view.viewId)?.view_kind)) { setPrompt("Model lines are drawn in a floor or structural plan, or in an elevation or section on a work plane.", true); return; }
  }
  app.lineSession = model ? "model" : "detail";
  app.lineStyle ||= "Thin Lines";
  app.selection = []; Plan.setSelection([]); Elev.setSelection([]); app.vp?.setSelection([]);
  beginDetailSession(selectId, tool || "line");
  setPrompt(Sketch.promptText());
}
function beginDetailSession(selectId, tool) {
  // a group's lines stay out of the sketch, except the group's own in Edit Group
  const model = app.lineSession === "model";
  const V = noteView(), lines = (model ? V.modelLines() : V.detailLines()).filter((l) => { const g = Plan.groupOf(l.id); return g == null || (app.groupEdit && app.groupEdit.id === g); });
  V.startSketch({
    kind: "detail", title: model ? "Model Lines" : "Detail Lines", tool, fade: false, ink: getComputedStyle(document.documentElement).getPropertyValue("--text").trim(),
    curves: lines.map((l) => ({ ...l.entry, attr: { id: l.id, style: l.style, insulation: l.insulation ?? null } })),
    // Insulation draws straight lines that carry its width; Detail Line plain ones
    attr: (extra) => ({ style: app.lineStyle, insulation: app.insulationOn && !model ? app.insulationWidth : null, ...(extra || {}) }),
  });
  const st = Sketch.state();
  if (selectId) { const c = st.curves.find((x) => x.attr.id === selectId); if (c) st.sel = new Set([c.uid]); }
  detailKey = JSON.stringify(detailPayload(st.curves));
  renderSketchUI();
}
// after an undo or redo of the model: the view's lines as they are now, the same tool on
function restartDetailLines() {
  const t = Sketch.tool;
  Sketch.end();
  beginDetailSession(null, t);
}
// the session's lines into the model, one change at a time; each line learns the element it is
function syncDetailLines() {
  detailSync = detailSync.then(async () => {
    if (!Sketch.active || Sketch.kind !== "detail") return;
    const entries = Sketch.state().curves.slice(), payload = detailPayload(entries), key = JSON.stringify(payload);
    if (key === detailKey) return;
    const r = await run(app.lineSession === "model" ? "set_model_lines" : "set_detail_lines", { view_id: sketchView().viewId(), lines: payload });
    if (!r) { detailKey = key; return; } // run() put the reason in the status bar
    entries.forEach((c, i) => { if (r.ids[i] != null) c.attr.id = r.ids[i]; });
    if (Sketch.active) detailKey = JSON.stringify(detailPayload(Sketch.state().curves));
    await refresh();
  });
  return detailSync;
}
// the 3D view's lines: the CAD lines (x y z r g b per end, metres) with each model line's segments after them
function withModelLines(lines, model) {
  const segs = [];
  for (const l of model || []) {
    const [r, g, b] = (l.color || [0, 0, 0]).map((c) => c / 255);
    for (let i = 1; i < l.pts.length; i++) for (const q of [l.pts[i - 1], l.pts[i]]) segs.push(q[0] / 1000, q[1] / 1000, q[2] / 1000, r, g, b);
  }
  if (!segs.length) return lines;
  const out = new Float32Array((lines ? lines.length : 0) + segs.length);
  if (lines) out.set(lines);
  out.set(segs, lines ? lines.length : 0);
  return out;
}
async function leaveDetailLines() {
  if (!Sketch.active || Sketch.kind !== "detail") return;
  await syncDetailLines();
  sketchView().endSketch();
  endSketchUI();
  await refresh();
  renderProperties();
  setPrompt("Ready.");
}

// ---- Edit Profile: a selected straight wall's outline, sketched in an elevation or section square to it ----
// The sketch starts from the wall as it is: its bottom on the base constraint, its top on the top constraint. A curtain
// wall's grid, panels and mullions are cut to the outline, its edges taking the border mullions.
function profileTarget() {
  if (app.selection.length !== 1 || Sketch.active) return null;
  const id = app.selection[0];
  let wall = false;
  if (app.view.kind === "plan" && Plan.tool === "select") wall = (Plan.selectionInfo().Walls || []).includes(id);
  else if (app.view.kind === "elevation" && Elev.tool === "select" && Elev.data) {
    wall = Elev.data.items.some((i) => i.id === id && i.category === "Walls" && i.part == null) || (Elev.data.curtains || []).some((c) => c.wall === id);
  }
  return wall ? { id, profiled: (app.info.profiled_walls || []).includes(id) } : null;
}
async function startProfileSketch(id) {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  const tryView = async (vid) => { try { return await Backend.call("wall_profile_sketch", { id, view_id: vid }); } catch (e) { return { err: String(e.message || e) }; } };
  // this view when it looks square at the wall, else the first elevation or section that does
  let vid = app.view.kind === "elevation" ? app.view.viewId : null;
  let r = vid != null ? await tryView(vid) : null;
  if (!r || r.err) {
    for (const v of app.info.views.filter((x) => x.view_kind === "elevation" || x.view_kind === "section")) {
      const t = await tryView(v.id);
      if (!t.err) { vid = v.id; r = t; break; }
      if (!r) r = t;
    }
  }
  if (!r || r.err) { setPrompt(r && r.err ? r.err.replace(/^Error: /, "") : "Edit Profile needs an elevation or section view that looks square at the wall.", true); return; }
  if (app.view.kind !== "elevation" || app.view.viewId !== vid) await openView("elevation", vid);
  app.selection = []; Plan.setSelection([]); Elev.setSelection([]);
  Elev.startSketch({ kind: "profile", id, curves: r.curves, tool: "select", title: "Edit Profile" });
  renderSketchUI();
  renderProperties();
  setPrompt("Edit Profile: change the wall's outline; loops inside it become openings. Finish when done.");
}
async function finishProfile(o) {
  const r = await run("set_wall_profile", { id: o.id, view_id: Elev.viewId(), curves: o.curves });
  if (!r) return false;
  Elev.endSketch();
  endSketchUI();
  await refresh();
  app.selection = [o.id]; Elev.setSelection([o.id]);
  renderProperties();
  updateRibbonContext();
  setPrompt("Profile updated.");
  return true;
}
// ---- Roof by Extrusion: an open profile sketched in an elevation or section, run into the view ----
// The reference level defaults to the highest level, as is usual; the profile's heights are kept relative to it.
function roofExtLevel() {
  const ls = app.info.levels || [];
  if (!ls.some((l) => l.id === app.roofExtLevelId)) app.roofExtLevelId = [...ls].sort((a, b) => b.elevation_mm - a.elevation_mm)[0]?.id;
  return app.roofExtLevelId;
}
function startRoofExtrusion() {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  if (app.view.kind !== "elevation") { setPrompt("Roof by Extrusion: open an elevation or section view, then pick it again. The profile is sketched on that view's plane.", true); return; }
  roofExtLevel();
  if (!Number.isFinite(app.roofExtOffset)) app.roofExtOffset = 0;
  app.selection = []; Elev.setSelection([]);
  Elev.startSketch({ kind: "roofext", curves: [], tool: "line", title: "Create Extrusion Roof Profile", closed: false });
  renderSketchUI();
  renderProperties();
  setPrompt("Sketch the roof's profile as an open chain of lines (the top of the roof), then Finish. It runs into the view over the building.");
}
function roofExtTarget() {
  if (app.selection.length !== 1 || Sketch.active) return null;
  const id = app.selection[0];
  if (!(app.info.extruded_roofs || []).includes(id)) return null;
  const tool = app.view.kind === "elevation" ? Elev.tool : app.view.kind === "plan" ? Plan.tool : null;
  return tool === "select" ? id : null;
}
async function startRoofExtrusionEdit(id) {
  if (Sketch.active) { setPrompt("Finish or cancel the sketch first.", true); return; }
  const tryView = async (vid) => { try { return await Backend.call("roof_extrusion_sketch", { id, view_id: vid }); } catch (e) { return { err: String(e.message || e) }; } };
  // this view when it is parallel to the profile, else the first elevation or section that is
  let vid = app.view.kind === "elevation" ? app.view.viewId : null;
  let r = vid != null ? await tryView(vid) : null;
  if (!r || r.err) {
    for (const v of app.info.views.filter((x) => x.view_kind === "elevation" || x.view_kind === "section")) {
      const t = await tryView(v.id);
      if (!t.err) { vid = v.id; r = t; break; }
      if (!r) r = t;
    }
  }
  if (!r || r.err) { setPrompt(r && r.err ? r.err.replace(/^Error: /, "") : "Edit Profile needs an elevation or section parallel to the roof's profile.", true); return; }
  if (app.view.kind !== "elevation" || app.view.viewId !== vid) await openView("elevation", vid);
  app.selection = []; Plan.setSelection([]); Elev.setSelection([]);
  Elev.startSketch({ kind: "roofext", id, curves: r.curves, tool: "select", title: "Edit Extrusion Roof Profile", closed: false });
  renderSketchUI();
  renderProperties();
  setPrompt("Edit Profile: change the roof's profile, then Finish.");
}
async function finishRoofExtrusion(o) {
  const r = o.id
    ? await run("set_roof_extrusion_sketch", { id: o.id, view_id: Elev.viewId(), curves: o.curves })
    : await run("add_roof_extrusion", { type_id: app.roofTypeId, level_id: roofExtLevel(), offset_mm: app.roofExtOffset || 0, view_id: Elev.viewId(), curves: o.curves });
  if (!r) return false;
  const id = o.id || r.id;
  Elev.endSketch();
  endSketchUI();
  await refresh();
  app.selection = [id]; Elev.setSelection([id]);
  renderProperties();
  updateRibbonContext();
  setPrompt(o.id ? "Roof profile updated." : "Roof created.");
  return true;
}
// ---- Attach Top / Detach Top: selected walls' tops follow a roof's underside ----
let attachFor = null;
function attachTargets() {
  if (!app.selection.length || Sketch.active || app.view.kind !== "plan" || Plan.tool !== "select") return null;
  const walls = new Set(Plan.selectionInfo().Walls || []);
  if (!app.selection.every((id) => walls.has(id))) return null;
  const attached = app.selection.some((id) => (app.info.attached_walls || []).includes(id));
  return { ids: [...app.selection], attached };
}
function startAttachTop(ids) {
  attachFor = ids;
  Plan.setTool("attachtop");
  updateRibbonContext(true);
  setPrompt("Attach Top: click the roof the walls' tops should follow. Esc cancels.");
}
async function attachTopClick(p) {
  const ids = attachFor;
  if (!ids) return;
  const r = await run("attach_top", { ids, point: [p.x, p.y] });
  if (!r) return;
  attachFor = null;
  Plan.setTool("select");
  await refresh();
  app.selection = ids; Plan.setSelection(ids);
  updateRibbonContext(); renderProperties();
  setPrompt(`${ids.length === 1 ? "The wall follows" : `${ids.length} walls follow`} the roof's underside.`);
}
async function detachTop(ids) {
  if (!(await run("detach_top", { ids }))) return;
  await refresh();
  updateRibbonContext();
  setPrompt("Detached: the walls go back to their top constraint.");
}

async function resetProfile(id) {
  if (!(await run("reset_wall_profile", { id }))) return;
  await refresh();
  updateRibbonContext();
  setPrompt("Profile reset.");
}

async function startRegionSketch(masking, editId) {
  if (Sketch.active) {
    if (Sketch.kind === "detail") await leaveDetailLines();
    else { setPrompt("Finish or cancel the sketch first.", true); return; }
  }
  if (!(await ensureDetailView(masking ? "A masking region" : "A region"))) return;
  let curves = [];
  if (editId) {
    const r = await run("detail_region_sketch", { id: editId });
    if (!r) return;
    masking = r.masking;
    curves = r.edges.map((e) => ({ ...e, attr: { style: e.style } }));
  }
  app.lineStyle ||= "Thin Lines";
  app.regionMasking = !!masking;
  // a masking region's edges start invisible, so it hides what is behind it without an outline
  app.edgeStyle = masking ? "<Invisible lines>" : app.lineStyle;
  if (app.regionTypeId == null || !(app.info.filled_region_types || []).some((t) => t.id === app.regionTypeId)) app.regionTypeId = ((app.info.filled_region_types || [])[0] || {}).id;
  app.selection = []; Plan.setSelection([]); Elev.setSelection([]); app.vp?.setSelection([]);
  const noun = masking ? "Masking Region" : "Filled Region";
  noteView().startSketch({ kind: "region", id: editId || null, title: editId ? "Edit Boundary" : `Create ${noun} Boundary`, curves, tool: editId ? "select" : "line", attr: (extra) => ({ style: app.edgeStyle, ...(extra || {}) }) });
  renderSketchUI();
  renderProperties();
}
async function finishRegion(o) {
  const edges = (o.edges || []).map((e) => ({ curve: e.curve, subcategory: e.style || app.edgeStyle }));
  const r = o.id
    ? await run("set_detail_region_edges", { id: o.id, edges })
    : await run("add_detail_region", { view_id: sketchView().viewId(), edges, type_id: app.regionMasking ? null : app.regionTypeId });
  if (!r) return false;
  const id = o.id || r.id;
  const V = sketchView();
  V.endSketch();
  endSketchUI();
  await refresh();
  app.selection = [id]; V.setSelection([id]); app.vp?.setSelection([id]);
  renderProperties();
  setPrompt(o.id ? "Boundary updated." : app.regionMasking ? "Masking region created." : "Filled region created.");
  return true;
}
Plan.callbacks.leaveDetail = () => leaveDetailLines();

// ---- Text notes (details.js draws and picks them) -------------------------------------------------------------------
// Placed with the Text tool in a plan, elevation or section: no leader, one or two segments, or curved. With a leader
// the last click is where it meets the text, and the note goes where its attachment point lands there. Typed in place,
// edited by a double-click. Modify | Place Text sets the leader, its attachments and the alignment of the next notes;
// Modify | Text Notes changes the selected ones, and adds and removes leaders.
app.noteOpts = { leader: "none", left_attach: "top", right_attach: "bottom", halign: "left", valign: "top" };
DetailCallbacks.options = () => app.noteOpts;
const notePt = (q) => ({ x: Math.round(q.x * 1000) / 1000, y: Math.round(q.y * 1000) / 1000 });
// a view that can hold text notes and detail items: the current one when it is a plan, elevation or section
async function ensureDetailView(what) {
  if (["plan", "elevation", "sheet"].includes(app.view.kind)) return true;
  return ensurePlan(what);
}
async function patchNoteLeaders(n, leaders) {
  const ds = noteView().viewScale();
  const pt = (q) => ({ x: q[0] * ds, y: q[1] * ds });
  await run("patch_text_note", { id: n.id, patch: { leaders: leaders.map((l) => ({ side: l.side, end: l.end.x !== undefined ? l.end : pt(l.end), elbow: l.elbow ? (l.elbow.x !== undefined ? l.elbow : pt(l.elbow)) : null, arc: !!l.arc })) } });
  await refresh();
}
// A box over the view to type the text in: click outside it or press Esc to finish; Ctrl+Enter too. With a leader on the
// right the text goes to the left of the click.
function noteEditor(at, sizeMm, value, onDone, o = {}) {
  const V = noteView(), c = V.canvasRect(), paperPx = V.paperPx(), ds = V.viewScale();
  const st = o.style || noteType()?.style || { size_mm: sizeMm, font: "Arial", color: [0, 0, 0] };
  const ta = el("div", { className: "ann-text-edit" });
  ta.contentEditable = "plaintext-only"; ta.setAttribute("role", "textbox"); ta.setAttribute("aria-label", "Text note");
  ta.textContent = value || "";
  const wf = st.width_factor || 1, width = o.note?.text.width_mm || 0;
  Object.assign(ta.style, {
    // the text box shows while editing (dashed), so its width and the text's extent are visible
    position: "fixed", zIndex: "60", margin: "0", padding: "0", border: "0", outline: "1px dashed #1d6fb8", outlineOffset: "3px",
    fontFamily: st.font || "Arial", fontSize: st.size_mm * paperPx + "px",
    fontWeight: st.bold ? "600" : "400", fontStyle: st.italic ? "italic" : "normal",
    textDecoration: st.underline ? "underline" : "none", lineHeight: "1.2",
    color: Ann.rgb(st.color || [0, 0, 0]), background: st.opaque ? (app.view.kind === "sheet" ? "#ffffff" : getComputedStyle(document.documentElement).getPropertyValue("--view-bg")) : "transparent",
    width: width > 0 ? width * paperPx / wf + "px" : "max-content", minWidth: "1ch",
    whiteSpace: width > 0 ? "pre-wrap" : "pre", textAlign: o.note?.text.halign || o.halign || "left",
    transformOrigin: "0 0", caretColor: "currentColor",
  });
  const textValue = () => ta.innerText.replace(/\r/g, "").replace(/\n$/, "");
  const position = () => {
    const text = { ...(o.note?.text || { x: at.x / ds, y: at.y / ds, halign: o.halign || "left", valign: o.valign || "top", width_mm: 0, wrap: "words" }), style: st, lines: textValue().split("\n").map((l) => [l]) };
    if (o.lead) {
      const originText = { ...text, x: 0, y: 0 };
      const start = NoteGeom.leaderStart({ text: originText, left_attach: o.left_attach, right_attach: o.right_attach }, Ann.layout(originText), o.right ? "right" : "left");
      text.x -= start[0]; text.y -= start[1];
    }
    const n = { ...(o.note || {}), text }, L = Ann.layout(text), tl = NoteGeom.corners(n, L)[0];
    const q = V.screenOf(tl[0] * ds, tl[1] * ds);
    ta.style.left = c.left + q.x + "px"; ta.style.top = c.top + q.y + st.size_mm * 0.1 * paperPx + "px";
    ta.style.transform = "rotate(" + (-(n.rotation_deg || 0) + (V.turnDeg ? V.turnDeg() : 0)) + "deg) scaleX(" + wf + ")";
  };
  document.body.append(ta); position(); ta.oninput = position;
  let done = false;
  const finish = () => { if (done) return; done = true; const v = textValue().replace(/\s+$/, ""); ta.remove(); onDone(v); };
  ta.onkeydown = (e) => { e.stopPropagation(); if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey))) { e.preventDefault(); finish(); } };
  ta.onblur = finish;
  setTimeout(() => { ta.focus(); const r = document.createRange(); r.selectNodeContents(ta); r.collapse(false); const sel = window.getSelection(); sel.removeAllRanges(); sel.addRange(r); }, 0);
}
const noteType = () => {
  const types = app.info.text_note_types || [];
  if (app.textTypeId == null || !types.some((t) => t.id === app.textTypeId)) app.textTypeId = (types[0] || {}).id;
  return types.find((t) => t.id === app.textTypeId);
};
DetailCallbacks.placeNote = (pts, o) => {
  const V = noteView();
  if (!V) return;
  const type = noteType(), at = notePt(pts[pts.length - 1]), lead = pts.length > 1;
  const side = lead && pts[0].x > at.x ? "right" : "left";
  // a curved leader flipped with Space keeps its bend; one that was not bends the usual way, wherever the text goes
  const arc = o.leader === "arc", flipBend = arc && o.arc_flip ? NoteGeom.arcBend([at.x, at.y], [pts[0].x, pts[0].y], true) : null;
  const leaders = lead ? [{ side, end: notePt(pts[0]), elbow: pts.length === 3 ? notePt(pts[1]) : flipBend ? notePt({ x: flipBend[0], y: flipBend[1] }) : null, arc }] : [];
  noteEditor(at, type && type.style ? type.style.size_mm : 2.5, "", async (text) => {
    if (!text && !leaders.length) return;
    const note = { view: V.viewId(), at, text, text_type: app.textTypeId, halign: o.halign, valign: o.valign, width_mm: 0, leaders, left_attach: o.left_attach, right_attach: o.right_attach };
    if (lead && type && type.style) {
      // lay the text out as the view will, then move it so the leader's attachment point is the click
      const ds = V.viewScale(), t = { x: 0, y: 0, halign: o.halign, valign: o.valign, width_mm: 0, lines: text.split("\n").map((l) => [l]), wrap: "words", style: type.style };
      const s0 = NoteGeom.leaderStart({ text: t, left_attach: o.left_attach, right_attach: o.right_attach }, Ann.layout(t), side);
      note.at = notePt({ x: at.x - s0[0] * ds, y: at.y - s0[1] * ds });
    }
    const r = await run("add_text_note", { note });
    await refresh();
    if (r) { app.selection = [r.id]; V.setSelection([r.id]); renderProperties(); updateRibbonContext(); }
  }, { right: side === "right" && lead, lead, style: type?.style, halign: o.halign, valign: o.valign, left_attach: o.left_attach, right_attach: o.right_attach });
};
DetailCallbacks.editNote = (id) => {
  const V = noteView(), n = V && V.textNotes().find((x) => x.id === id);
  if (!n) return;
  const ds = V.viewScale(), L = Ann.layout(n.text), tl = NoteGeom.corners(n, L)[0];
  V.setEditingNote(id);
  noteEditor({ x: tl[0] * ds, y: tl[1] * ds }, n.text.style.size_mm, n.text.lines.map((l) => l.join("")).join("\n"), async (text) => {
    V.setEditingNote(null);
    if (!text && !n.leaders.length) { await run("delete", { ids: [id] }); app.selection = []; V.setSelection([]); }
    else await run("patch_text_note", { id, patch: { text } });
    await refresh();
  }, { note: n, style: n.text.style });
};
DetailCallbacks.patchNote = async (id, patch) => { await run("patch_text_note", { id, patch }); await refresh(); };
// the ends of selected detail lines dragged by their grips: the view's lines go back with those ends moved (one undo step)
DetailCallbacks.moveLineEnds = async (changes) => {
  const V = noteView();
  if (!V) return;
  const lines = V.detailLines().map((l) => {
    const c = { ...l.entry.curve };
    for (const ch of changes) if (ch.id === l.id) c[ch.end] = notePt(ch.to);
    return { id: l.id, curve: c, style: l.style, insulation: l.insulation ?? null };
  });
  if (lines.some((l) => l.curve.type === "line" && Math.hypot(l.curve.a.x - l.curve.b.x, l.curve.a.y - l.curve.b.y) < 1)) { setPrompt("That would leave a line with no length.", true); V.render(); return; }
  await run("set_detail_lines", { view_id: V.viewId(), lines });
  await refresh();
};
DetailCallbacks.addLeader = async (id, side, p, arc) => {
  const n = noteView().textNotes().find((x) => x.id === id);
  if (!n) return;
  await patchNoteLeaders(n, [...n.leaders, { side, end: notePt(p), elbow: null, arc: !!arc }]);
};
Plan.callbacks.editNote = (id) => DetailCallbacks.editNote(id);
// Add Left or Right Leader (straight or arc) on the one selected note: click where each new leader points, Esc ends
function addNoteLeader(side, arc) {
  const n = selectedNote();
  if (!n) { setPrompt("Select one text note to add a leader to.", true); return; }
  noteView().startNoteLeader(n.id, side, arc);
  updateRibbonContext();
}
// Change the selected notes. A new alignment keeps each box where it is: the point the note hangs from moves to the
// box's side, middle or other side, and its top, middle or bottom.
async function patchNotes(list, patch) {
  const V = noteView(), ds = V.viewScale();
  for (const n of list) {
    const p = { ...patch };
    if (patch.halign || patch.valign) {
      const L = Ann.layout(n.text), ha = patch.halign || n.text.halign, va = patch.valign || n.text.valign;
      const x = ha === "right" ? L.x0 + L.w : ha === "center" ? L.x0 + L.w / 2 : L.x0, y = va === "top" ? L.top : va === "bottom" ? L.top - L.h : L.top - L.h / 2;
      const q = NoteGeom.turn(n, [x, y]); // where that point is with the note turned
      p.at = notePt({ x: q[0] * ds, y: q[1] * ds });
    }
    await run("patch_text_note", { id: n.id, patch: p });
  }
  await refresh();
  renderProperties();
  updateRibbonContext();
}
// Modify | Place Text while the Text tool is on (its options for the next notes), Modify | Text Notes while text notes
// are selected (for them, with Add and Remove Leader)
const NOTE_LEADERS = [["none", "No Leader", "leaderNone"], ["one", "One Segment", "leaderOne"], ["two", "Two Segments", "leaderTwo"], ["arc", "Curved", "leaderArc"]];
const NOTE_ATTACH = [["top", "Top"], ["middle", "Middle"], ["bottom", "Bottom"]];
function textContext() {
  const V = noteView();
  if (!V || Sketch.active) return null;
  const placing = V.tool === "text" || V.tool === "noteleader", sel = placing ? [] : selectedNotes();
  if (!placing && !sel.length) return null;
  const o = app.noteOpts, f = sel[0];
  // what the buttons show: the Text tool's options, or the first selected note's
  const cur = placing ? o : { left_attach: f.left_attach, right_attach: f.right_attach, halign: f.text.halign, valign: f.text.valign };
  const set = (k, v) => {
    if (placing) { app.noteOpts = { ...app.noteOpts, [k]: v }; V.noteOptionsChanged(); renderFamContext(true); return; }
    patchNotes(sel, { [k]: v });
  };
  const attach = [];
  for (const [side, key] of [["L", "left_attach"], ["R", "right_attach"]]) {
    for (const [v, label] of NOTE_ATTACH) attach.push({ label: `${side === "L" ? "Leader Left" : "Leader Right"} ${label}`, icon: `attach${side}${label[0]}`, on: cur[key] === v, onclick: () => set(key, v), iconOnly: true, brk: v === "top" });
  }
  const align = [
    ...[["top", "Top"], ["middle", "Middle"], ["bottom", "Bottom"]].map(([v, l]) => ({ label: `Align ${l}`, icon: `align${l}`, on: cur.valign === v, onclick: () => set("valign", v), iconOnly: true, brk: v === "top" })),
    ...[["left", "Left"], ["center", "Center"], ["right", "Right"]].map(([v, l]) => ({ label: `Align ${l}`, icon: `align${l}`, on: cur.halign === v, onclick: () => set("halign", v), iconOnly: true, brk: v === "left" })),
  ];
  const mode = { label: "Mode", items: [{ label: "Modify", ico: "Se", big: true, onclick: () => { V.setTool("select"); updateRibbonContext(); } }] };
  if (placing) {
    // the leader kinds two by two, as the Leader panel has them
    const leaders = NOTE_LEADERS.map(([v, label, icon], i) => ({ label, icon, on: o.leader === v, onclick: () => set("leader", v), iconOnly: true, brk: i % 2 === 0 }));
    return { auto: true, key: `place:${JSON.stringify(o)}`, title: "Place Text", groups: [mode, { label: "Leader", items: [...leaders, ...attach] }, { label: "Paragraph", items: align }] };
  }
  const one = sel.length === 1 && app.selection.length === 1;
  // straight leaders over arc leaders, left and right, then Remove Last Leader
  const adds = one ? [
    { label: "Add Left Side Straight Leader", icon: "leaderAddL", onclick: () => addNoteLeader("left", false), brk: true },
    { label: "Add Left Side Arc Leader", icon: "leaderAddArcL", onclick: () => addNoteLeader("left", true) },
    { label: "Add Right Side Straight Leader", icon: "leaderAddR", onclick: () => addNoteLeader("right", false), brk: true },
    { label: "Add Right Side Arc Leader", icon: "leaderAddArcR", onclick: () => addNoteLeader("right", true) },
    { label: "Remove Last Leader", icon: "leaderRemove", onclick: () => runCommand("text-lead-rm"), brk: true },
  ].map((x) => ({ ...x, iconOnly: true })) : [];
  return { auto: true, key: `notes:${sel.map((n) => n.id).join(",")}:${JSON.stringify(cur)}`, title: "Text Notes", groups: [{ label: "Leader", items: [...adds, ...attach] }, { label: "Paragraph", items: align }] };
}
Plan.callbacks.editDetail = (id) => startDetailLines(id, "select");
Plan.callbacks.editModelLine = (id) => startDetailLines(id, "select", true);
Plan.callbacks.editRegion = (id) => startRegionSketch(null, id);

// ---- viewport -------------------------------------------------------------------
async function initViewport() {
  const pill = $("#gpu-status"), msg = $("#gpu-msg");
  try {
    const vp = await Viewport.init($("#viewport"), (fps, ms) => { $("#fps").textContent = app.vp && app.vp.backend === "WebGL2" ? `${fps.toFixed(0)} fps (WebGL2)` : `${fps.toFixed(0)} fps, GPU ${ms.toFixed(1)} ms/frame`; });
    app.vp = window.__vp = vp;
    // clicking in the 3D view selects like the plan does: Shift or Ctrl adds, empty space clears
    vp.onClick((x, y) => { if (!ed3) return false; click3DEdit(x, y); return true; });
    vp.onPick((id, additive) => {
      // design options: what is locked cannot be picked here either
      if (id !== null && DesignOpts.locked(id)) id = null;
      if (id !== null && JoinTool.onSelect([id])) return;
      const hadSelection = app.selection.length > 0;
      let ids = additive ? [...app.selection] : [];
      if (id !== null) ids = ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id];
      app.selection = ids; vp.setSelection(ids); Plan.setSelection(ids); renderProperties(); updateRibbonContext(); refreshGrips3D();
      if (id === null && !additive) emptySelectionClick(hadSelection);
    });
    // a box dragged with the select button
    vp.setPickByFace(Plan.selectOptions().face);
    vp.onBand((picked, additive) => {
      picked = picked.filter((i) => !DesignOpts.locked(i));
      const ids = additive ? [...new Set([...app.selection, ...picked])] : picked;
      app.selection = ids; vp.setSelection(ids); Plan.setSelection(ids); renderProperties(); updateRibbonContext(); refreshGrips3D();
    });
    vp.onMenu((x, y) => showMenu(x, y, [...selectionMenuItems(), { label: "Mouse Buttons...", run: () => mouseButtonsDialog(vp) }]));
    // what is drawn over the view follows the camera
    vp.onRender(() => { if (ed3 || grips3.length || SectionBoxUI.box) draw3DEdit(); SunUI.draw(); });
    pill.textContent = `GPU: ${vp.info}`;
    pill.classList.add("ok");
    const btn = $("#stress");
    let on = false;
    btn.onclick = () => {
      on = !on;
      vp.setStress(on);
      btn.classList.toggle("on", on);
      $("#inst").textContent = on ? "1200 instances, 1 draw call" : "";
      $("#fps").textContent = "";
    };
    if (app.view.kind === "3d") refreshView(true);
  } catch (e) {
    pill.textContent = "GPU: unavailable";
    pill.classList.add("bad");
    msg.hidden = false;
    msg.textContent = `The 3D view could not start: ${e.message}. It needs WebGPU or WebGL2 in the webview.`;
    $("#stress").disabled = true;
  }
}

async function initCore() {
  const pill = $("#core-status");
  try {
    await refresh(true);
    pill.textContent = "core: ok";
    pill.classList.add("ok");
  } catch (e) {
    pill.textContent = "core: error";
    pill.classList.add("bad");
    setPrompt(String(e), true);
  }
}

Plan.setSelectOptions(loadSelOpts());
renderSelOpts();
window.__app = app; // test hook
window.__refresh = refresh; // test hook
renderTabs();
$("#viewport-wrap").className = "v-plan";
$("#stress").hidden = true;
initCore().then(() => { setPrompt("Ready. Wall tool: WA, or use the Architecture tab."); });
initViewport();

// After a value is entered in the options bar or the palette, give focus back to the view so the shortcuts (Ctrl+Z and the rest) work
for (const id of ["optionsbar", "properties"]) {
  const box = document.getElementById(id);
  if (box) box.addEventListener("change", (e) => { if (e.target && e.target.matches("input[type=number], input[type=text], select")) setTimeout(() => e.target.blur(), 0); });
}
