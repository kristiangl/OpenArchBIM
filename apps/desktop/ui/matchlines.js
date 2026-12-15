// Matchlines and view references in plan views. A matchline is a heavy dash-dot run of lines (View > Matchline: click
// its points, Enter finishes); a view reference is a small box beside it reading the detail and sheet number of the
// view that carries on past the line (View > View Reference: one click, then pick the Target View in Properties).
// Both are drawn at their paper size whatever the view's scale, and both print.
const Matchlines = (() => {
  const scaleOf = (data) => data?.view?.scale || 100;
  function segDist(p, a, b) {
    const dx = b[0] - a[0], dy = b[1] - a[1], l = dx * dx + dy * dy;
    const t = l ? Math.max(0, Math.min(1, ((p.x - a[0]) * dx + (p.y - a[1]) * dy) / l)) : 0;
    return Math.hypot(p.x - a[0] - t * dx, p.y - a[1] - t * dy);
  }
  // what a view reference reads, as one or two lines
  function lines(r) {
    const nums = `${r.number}/${r.sheet}`;
    if (r.label === "name") return [r.name || "-"];
    if (r.label === "numbers_and_name") return [nums, r.name || ""];
    return [nums];
  }
  // the box round a view reference, in paper mm about its point
  function box(r) {
    const ls = lines(r), w = Math.max(10, ...ls.map((l) => l.length * 1.6 + 3)), h = 4.5 * ls.length + 1;
    return { w, h };
  }
  function elements(data) {
    const s = scaleOf(data), out = [];
    for (const m of data?.matchlines || []) {
      out.push({ id: m.id, kind: "matchline", category: "Matchline", pinned: m.pinned, display: "normal",
        ring: m.points, hit: (p, tol) => { let d = Infinity; for (let i = 1; i < m.points.length; i++) d = Math.min(d, segDist(p, m.points[i - 1], m.points[i])); return d <= tol ? d : Infinity; } });
    }
    for (const r of data?.view_references || []) {
      const { w, h } = box(r), a = (r.rotation_deg * Math.PI) / 180, c = Math.cos(a), sn = Math.sin(a);
      const ring = [[-w / 2, -h / 2], [w / 2, -h / 2], [w / 2, h / 2], [-w / 2, h / 2]].map(([x, y]) => [r.at[0] + (x * c - y * sn) * s, r.at[1] + (x * sn + y * c) * s]);
      out.push({ id: r.id, kind: "viewref", category: "View References", ring, pinned: r.pinned, display: "normal" });
    }
    return out;
  }
  function draw(ctx, data, toScreen, k, sel = new Set(), printing = false) {
    const s = scaleOf(data), px = s * k; // screen px per paper mm
    ctx.save();
    for (const m of data?.matchlines || []) {
      const on = sel.has(m.id) && !printing, pts = m.points.map((c) => toScreen({ x: c[0], y: c[1] }));
      ctx.strokeStyle = on ? "#2e6f9e" : "#000"; ctx.lineWidth = Math.max(1, Pen.w(0.5, px));
      ctx.setLineDash([12, 2, 2, 2].map((v) => Math.max(1, v * px)));
      ctx.beginPath(); pts.forEach((q, i) => (i ? ctx.lineTo(q.x, q.y) : ctx.moveTo(q.x, q.y))); ctx.stroke();
    }
    ctx.setLineDash([]);
    for (const r of data?.view_references || []) {
      const on = sel.has(r.id) && !printing, p = toScreen({ x: r.at[0], y: r.at[1] }), ls = lines(r), { w, h } = box(r);
      ctx.save(); ctx.translate(p.x, p.y); ctx.rotate(-(r.rotation_deg * Math.PI) / 180);
      const col = on ? "#2e6f9e" : "#000";
      ctx.strokeStyle = col; ctx.lineWidth = Math.max(1, Pen.w(0.25, px));
      ctx.fillStyle = "#fff"; ctx.fillRect(-w / 2 * px, -h / 2 * px, w * px, h * px); ctx.strokeRect(-w / 2 * px, -h / 2 * px, w * px, h * px);
      ctx.fillStyle = col; ctx.font = `${2.5 * px}px sans-serif`; ctx.textAlign = "center"; ctx.textBaseline = "middle";
      ls.forEach((l, i) => ctx.fillText(l, 0, (i - (ls.length - 1) / 2) * 4.5 * px));
      ctx.restore();
    }
    ctx.restore();
  }
  // the lines clicked so far and the one to the cursor
  function drawPreview(ctx, pts, hover) {
    if (!pts.length) return;
    ctx.save(); ctx.strokeStyle = "#1565c0"; ctx.lineWidth = 2; ctx.setLineDash([12, 3, 3, 3]);
    ctx.beginPath(); pts.forEach((q, i) => (i ? ctx.lineTo(q.x, q.y) : ctx.moveTo(q.x, q.y))); if (hover) ctx.lineTo(hover.x, hover.y); ctx.stroke();
    ctx.restore();
  }
  return { elements, draw, drawPreview };
})();
