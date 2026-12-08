// Callouts (View > Callout): a box drawn in a plan, section or elevation that makes a view of what lies inside it.
// The model owns them (crates/openarch-model/src/callout.rs). A view's data brings each callout drawn in it with its
// box in the view's drawing coordinates (plan x and y, or along and up an elevation or section), where its head sits
// and the numbers the head shows (detail number over sheet number, "-" until the view is on a sheet).
//
// Plans and elevations share this drawing, picking and the grips of a selected callout. Each call takes the host: a
// small object with `toScreen({x, y})`, `toWorld(sx, sy)` -> {x, y}, `k` (screen pixels per view mm) and `data`.
const Callouts = (() => {
  const HEAD_MM = 4.5; // radius of the head on paper
  const TEXT_MM = 2.2; // height of its numbers
  const GRIP_PX = 5;
  const ACCENT = "#2e6f9e";
  const scaleOf = (data) => data?.view?.scale || data?.scale || 100;
  let drag = null; // { id, grip: 0..3 (a corner) | "head", at: {x, y} (where it is now) }
  let onOpen = () => {};

  const P = (a) => ({ x: a[0], y: a[1] });
  // the callout as it should be drawn now: a dragged grip shows its change before the model has it
  function shown(c) {
    if (!drag || drag.id !== c.id || !drag.at) return c;
    const p = drag.at;
    if (drag.grip === "head") return { ...c, head: [p.x, p.y] };
    const opp = corners(c)[(drag.grip + 2) % 4];
    return { ...c, min: [Math.min(p.x, opp[0]), Math.min(p.y, opp[1])], max: [Math.max(p.x, opp[0]), Math.max(p.y, opp[1])] };
  }
  const corners = (c) => [[c.min[0], c.min[1]], [c.max[0], c.min[1]], [c.max[0], c.max[1]], [c.min[0], c.max[1]]];
  // where the leader leaves the box: the corner nearest the head
  function leaderStart(c) {
    let best = null, bd = Infinity;
    for (const q of corners(c)) { const d = Math.hypot(q[0] - c.head[0], q[1] - c.head[1]); if (d < bd) { bd = d; best = q; } }
    return best;
  }

  // the box with rounded corners, in screen pixels
  function boxPath(ctx, c, toScreen, r) {
    const a = toScreen(P(c.min)), b = toScreen(P(c.max));
    const x0 = Math.min(a.x, b.x), x1 = Math.max(a.x, b.x), y0 = Math.min(a.y, b.y), y1 = Math.max(a.y, b.y);
    const rr = Math.max(0, Math.min(r, (x1 - x0) / 2, (y1 - y0) / 2));
    ctx.beginPath();
    ctx.moveTo(x0 + rr, y0);
    ctx.arcTo(x1, y0, x1, y1, rr); ctx.arcTo(x1, y1, x0, y1, rr);
    ctx.arcTo(x0, y1, x0, y0, rr); ctx.arcTo(x0, y0, x1, y0, rr);
    ctx.closePath();
  }

  function draw(ctx, host, sel = new Set()) {
    const data = host.data, list = data?.callouts || [];
    if (!list.length) return;
    const k = host.k, paper = k * scaleOf(data); // screen pixels per paper mm
    for (const c0 of list) {
      const c = shown(c0), on = sel.has(c.id);
      const st = c.style?.line || {};
      const col = on ? ACCENT : st.color || "#000";
      const w = Math.max(1, Pen.w(st.width_mm || 0.25, paper));
      ctx.save();
      ctx.strokeStyle = col; ctx.fillStyle = col; ctx.lineWidth = w;
      ctx.setLineDash([]);
      boxPath(ctx, c, host.toScreen, c.corner_radius_mm * paper);
      ctx.stroke();
      // the leader from the nearest corner to the edge of the head, through its elbow
      const h = host.toScreen(P(c.head)), r = HEAD_MM * paper;
      const from = host.toScreen(P(leaderStart(c)));
      const via = c.elbow ? host.toScreen(P(c.elbow)) : from;
      const d = Math.hypot(h.x - via.x, h.y - via.y) || 1;
      if (d > r) {
        ctx.beginPath(); ctx.moveTo(from.x, from.y);
        if (c.elbow) ctx.lineTo(via.x, via.y);
        ctx.lineTo(h.x - ((h.x - via.x) / d) * r, h.y - ((h.y - via.y) / d) * r);
        ctx.stroke();
      }
      // the head: a circle split across, the detail number over the sheet number
      ctx.beginPath(); ctx.arc(h.x, h.y, r, 0, Math.PI * 2);
      ctx.save(); ctx.fillStyle = "#fff"; ctx.fill(); ctx.restore();
      ctx.stroke();
      ctx.beginPath(); ctx.moveTo(h.x - r, h.y); ctx.lineTo(h.x + r, h.y); ctx.stroke();
      ctx.font = `${Math.max(6, TEXT_MM * paper)}px Arial, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(c.number || "-", h.x, h.y - r * 0.45);
      ctx.fillText(c.sheet || "-", h.x, h.y + r * 0.45);
      if (on && !c.pinned && !host.printing) {
        ctx.fillStyle = "#fff"; ctx.strokeStyle = ACCENT; ctx.lineWidth = 1.5;
        for (const q of [...corners(c), c.head]) { const s = host.toScreen(P(q)); ctx.fillRect(s.x - GRIP_PX, s.y - GRIP_PX, GRIP_PX * 2, GRIP_PX * 2); ctx.strokeRect(s.x - GRIP_PX, s.y - GRIP_PX, GRIP_PX * 2, GRIP_PX * 2); }
      }
      ctx.restore();
    }
  }

  // each callout is picked by its edges and its head (not the inside, which is the drawing it calls out)
  function elements(host) {
    const data = host.data, out = [], k = host.k, t = 5 / k, r = (HEAD_MM * scaleOf(data)) * 1.1;
    for (const c of data?.callouts || []) {
      const q = corners(c), rings = [];
      for (let i = 0; i < 4; i++) {
        const [a, b] = [q[i], q[(i + 1) % 4]];
        const x0 = Math.min(a[0], b[0]) - t, x1 = Math.max(a[0], b[0]) + t, y0 = Math.min(a[1], b[1]) - t, y1 = Math.max(a[1], b[1]) + t;
        rings.push([[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
      }
      const [hx, hy] = c.head;
      rings.push([[hx - r, hy - r], [hx + r, hy - r], [hx + r, hy + r], [hx - r, hy + r]]);
      out.push({ id: c.id, kind: "callout", category: "Callouts", ring: rings[4], rings, pinned: c.pinned, display: "normal" });
    }
    return out;
  }

  // the callout whose head is under the cursor (double-click opens its view)
  function headAt(host, sx, sy) {
    const r = HEAD_MM * scaleOf(host.data) * host.k;
    return (host.data?.callouts || []).find((c) => { const h = host.toScreen(P(c.head)); return Math.hypot(sx - h.x, sy - h.y) <= r + 3; }) || null;
  }
  function dblclick(host, sx, sy, sel) {
    const c = headAt(host, sx, sy) || (host.data?.callouts || []).find((x) => sel.has(x.id) && elements({ ...host, data: { ...host.data, callouts: [x] } })[0].rings.some((ring) => inRing(ring, host.toWorld(sx, sy))));
    if (!c || c.view_id == null) return false;
    onOpen(c.view_id);
    return true;
  }
  const inRing = (ring, p) => {
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const [x, y] of ring) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
    return p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1;
  };

  // grips of the selected callout: a corner resizes the box, the head moves the head
  function down(host, sx, sy, sel) {
    for (const c of host.data?.callouts || []) {
      if (!sel.has(c.id) || c.pinned) continue;
      const grips = [...corners(c), c.head];
      for (let i = 0; i < grips.length; i++) {
        const s = host.toScreen(P(grips[i]));
        if (Math.abs(sx - s.x) <= GRIP_PX + 2 && Math.abs(sy - s.y) <= GRIP_PX + 2) { drag = { id: c.id, grip: i === 4 ? "head" : i, at: null }; return true; }
      }
    }
    return false;
  }
  function move(host, sx, sy) { if (!drag) return false; drag.at = host.toWorld(sx, sy); return true; }
  async function up(host) {
    const d = drag; drag = null;
    if (!d || !d.at) return;
    const c = (host.data?.callouts || []).find((x) => x.id === d.id);
    if (!c) return;
    drag = d;
    const s = shown(c);
    drag = null;
    const r3 = (v) => Math.round(v * 1000) / 1000;
    const patch = d.grip === "head" ? { head: s.head.map(r3) } : { min: s.min.map(r3), max: s.max.map(r3) };
    await host.call("patch_callout", { id: c.id, patch });
    await host.refresh();
  }

  // the Callout tool's rubber band: from the first corner to the cursor
  function drawPreview(ctx, host, a, b) {
    if (!a || !b) return;
    const p = host.toScreen(a), q = host.toScreen(b);
    ctx.save(); ctx.strokeStyle = ACCENT; ctx.lineWidth = 1.4; ctx.setLineDash([8, 4]);
    ctx.strokeRect(Math.min(p.x, q.x), Math.min(p.y, q.y), Math.abs(q.x - p.x), Math.abs(q.y - p.y));
    ctx.restore();
  }

  return {
    draw, elements, dblclick, down, move, up, drawPreview, headAt,
    get dragging() { return !!drag; },
    set onOpen(f) { onOpen = f; },
  };
})();
