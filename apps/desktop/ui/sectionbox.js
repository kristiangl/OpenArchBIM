// The 3D view's section box: its edges and a grip on each face, drawn over the view. Dragging a grip moves that
// face in or out along the box's own axis; the rest of the box stays put. The box itself and its clipping come
// from the scene (section_box), so the view redraws cut once the face is let go.
const SectionBoxUI = (() => {
  let box = null; // { corners: [[x, y, z] x 8] mm, min, max, rotation_deg }
  let drag = null; // { face, sy0, sx0, d }
  const EDGES = [[0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4], [0, 4], [1, 5], [2, 6], [3, 7]];
  // each face: its axis (0 x, 1 y, 2 z), side, and the corners round it
  const FACES = [[0, -1, [0, 3, 7, 4]], [0, 1, [1, 2, 6, 5]], [1, -1, [0, 1, 5, 4]], [1, 1, [3, 2, 6, 7]], [2, -1, [0, 1, 2, 3]], [2, 1, [4, 5, 6, 7]]];
  const P = (p) => app.vp && app.vp.project([p[0] / 1000, p[1] / 1000, p[2] / 1000]);
  const axisDir = (i) => {
    const t = (box.rotation_deg * Math.PI) / 180;
    return i === 0 ? [Math.cos(t), Math.sin(t), 0] : i === 1 ? [-Math.sin(t), Math.cos(t), 0] : [0, 0, 1];
  };
  const centreOf = (f) => {
    const cs = FACES[f][2].map((k) => box.corners[k]);
    return [0, 1, 2].map((i) => cs.reduce((s, c) => s + c[i], 0) / 4);
  };
  // how far (mm) the face has gone out, from how far the cursor went along the axis's direction on screen
  const along = (f, sx, sy) => {
    const [i, sg] = FACES[f], c = centreOf(f), a = axisDir(i);
    const o = P(c), q = P([c[0] + a[0] * sg * 1000, c[1] + a[1] * sg * 1000, c[2] + a[2] * sg * 1000]);
    if (!o || !q) return 0;
    const dx = q.x - o.x, dy = q.y - o.y, l2 = dx * dx + dy * dy;
    if (l2 < 4) return 0;
    return Math.round((((sx - drag.sx0) * dx + (sy - drag.sy0) * dy) / l2) * 1000);
  };
  const gripAt = (sx, sy) => {
    if (!box) return -1;
    for (let f = 0; f < 6; f++) { const s = P(centreOf(f)); if (s && Math.hypot(s.x - sx, s.y - sy) <= 9) return f; }
    return -1;
  };
  // the box with one face moved out by d mm, in its own frame (min and max about a centre turned with it)
  function moved(f, d) {
    const [i, sg] = FACES[f];
    const lo = [box.min.x, box.min.y, box.min.z], hi = [box.max.x, box.max.y, box.max.z];
    const c = [0, 1, 2].map((k) => (lo[k] + hi[k]) / 2), h = [0, 1, 2].map((k) => (hi[k] - lo[k]) / 2);
    const nh = h.slice(); nh[i] = Math.max(0.5, h[i] + d / 2);
    const shift = (nh[i] - h[i]) * sg, a = axisDir(i);
    const nc = [c[0] + a[0] * shift, c[1] + a[1] * shift, c[2] + a[2] * shift];
    const xyz = (v) => ({ x: Math.round(v[0] * 10) / 10, y: Math.round(v[1] * 10) / 10, z: Math.round(v[2] * 10) / 10 });
    return { min: xyz(nc.map((v, k) => v - nh[k])), max: xyz(nc.map((v, k) => v + nh[k])) };
  }
  function draw(c) {
    if (!box) return;
    const acc = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#1d6fb8";
    let corners = box.corners;
    if (drag && drag.d) {
      // the dragged face shown where it is going
      const [i, sg, ks] = FACES[drag.face], a = axisDir(i), dd = drag.d;
      corners = corners.map((p, k) => (ks.includes(k) ? [p[0] + a[0] * sg * dd, p[1] + a[1] * sg * dd, p[2] + a[2] * sg * dd] : p));
    }
    c.save();
    c.strokeStyle = acc; c.lineWidth = 1.2; c.setLineDash([]);
    c.beginPath();
    for (const [a, b] of EDGES) { const p = P(corners[a]), q = P(corners[b]); if (p && q) { c.moveTo(p.x, p.y); c.lineTo(q.x, q.y); } }
    c.stroke();
    for (let f = 0; f < 6; f++) {
      const [i, sg] = FACES[f], ks = FACES[f][2];
      const cs = ks.map((k) => corners[k]);
      const m = [0, 1, 2].map((k) => cs.reduce((s, p) => s + p[k], 0) / 4), a = axisDir(i);
      const s = P(m), t = P([m[0] + a[0] * sg * 400, m[1] + a[1] * sg * 400, m[2] + a[2] * sg * 400]);
      if (!s) continue;
      // an arrow out of the face
      c.fillStyle = drag && drag.face === f ? acc : "#fff";
      c.beginPath(); c.arc(s.x, s.y, 6, 0, Math.PI * 2); c.fill(); c.stroke();
      if (t && Math.hypot(t.x - s.x, t.y - s.y) > 8) {
        const ux = (t.x - s.x), uy = (t.y - s.y), l = Math.hypot(ux, uy), nx = ux / l, ny = uy / l, e = Math.min(l, 22);
        c.beginPath(); c.moveTo(s.x + nx * 6, s.y + ny * 6); c.lineTo(s.x + nx * e, s.y + ny * e); c.stroke();
        c.beginPath(); c.moveTo(s.x + nx * (e + 6), s.y + ny * (e + 6)); c.lineTo(s.x + nx * e - ny * 4, s.y + ny * e + nx * 4); c.lineTo(s.x + nx * e + ny * 4, s.y + ny * e - nx * 4); c.closePath(); c.fillStyle = acc; c.fill();
      }
    }
    if (drag && drag.d) { const s = P(centreOf(drag.face)); if (s) { c.fillStyle = acc; c.font = "11px system-ui"; c.fillText(`${drag.d > 0 ? "+" : ""}${drag.d}`, s.x + 10, s.y - 8); } }
    c.restore();
  }
  return {
    get box() { return box; },
    get dragging() { return !!drag; },
    set(b) { box = b || null; drag = null; },
    draw,
    down(sx, sy) { const f = gripAt(sx, sy); if (f < 0) return false; drag = { face: f, sx0: sx, sy0: sy, d: 0 }; return true; },
    move(sx, sy) { if (!drag) return false; drag.d = along(drag.face, sx, sy); return true; },
    async up() {
      if (!drag) return false;
      const { face, d } = drag;
      if (Math.abs(d) >= 1) {
        const ok = await run("patch_view", { id: app.view.viewId, patch: { section_box: moved(face, d) } });
        if (ok !== undefined && ok !== null) { await refresh(); renderProperties(); setPrompt(`Section box face moved ${d > 0 ? "out" : "in"} ${Math.abs(d)} mm.`); }
      }
      drag = null;
      return true;
    },
  };
})();
