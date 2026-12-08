// Join Geometry, Unjoin Geometry and Switch Join Order (Modify > Geometry). Each picks two elements, one click
// each, in a plan, section, elevation or 3D view. The first element picked for a join cuts the second; with
// Multiple Join ticked the first stays picked and each further click joins another element to it. Escape ends
// the tool.
const JoinTool = (() => {
  let op = null, first = null, multiple = false;
  const NAMES = { join: "Join Geometry", unjoin: "Unjoin Geometry", switch: "Switch Join Order" };
  const METHOD = { join: "join_geometry", unjoin: "unjoin_geometry", switch: "switch_join_order" };
  const say = () => {
    if (!op) return;
    if (first == null) setPrompt(`${NAMES[op]}: ${op === "join" ? "pick the element that cuts (the first element)." : "pick one of the joined elements."}`);
    else setPrompt(`${NAMES[op]}: pick the ${op === "join" ? "element to join to it" : "other element"}. Escape to finish.`);
  };
  const clearSel = () => { app.selection = []; Plan.setSelection([]); if (typeof Elev !== "undefined") Elev.setSelection?.([]); app.vp?.setSelection([]); };
  const esc = (e) => { if (e.key === "Escape" && op) { e.stopPropagation(); stop("Finished."); } };

  function start(kind) {
    op = kind; first = null;
    clearSel();
    document.addEventListener("keydown", esc, true);
    renderOptionsBar();
    say();
  }
  function stop(msg) {
    op = null; first = null;
    document.removeEventListener("keydown", esc, true);
    renderOptionsBar();
    if (msg) setPrompt(msg);
  }
  // a pick while the tool runs: the views' selection callbacks hand it here first
  function onSelect(ids) {
    if (!op) return false;
    if (ids.length !== 1) return true;
    const id = ids[0];
    if (first == null) { first = id; say(); return true; }
    if (id === first) return true;
    const a = first;
    if (!(op === "join" && multiple)) first = null;
    (async () => {
      const r = await run(METHOD[op], { a, b: id });
      if (r !== undefined && r !== null) await refresh();
      clearSel();
      say();
    })();
    return true;
  }
  return {
    start, stop, onSelect,
    get active() { return !!op; },
    get op() { return op; },
    get multiple() { return multiple; },
    set multiple(v) { multiple = !!v; },
  };
})();
