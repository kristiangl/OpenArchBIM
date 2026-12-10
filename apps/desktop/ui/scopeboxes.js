// Scope boxes in plan views: drawn dashed with their name, picked by their edges so a box over the whole building
// does not swallow every click inside it. View > Scope Box draws one with two clicks, corner to corner.
const ScopeBoxes = (() => {
  function segDist(p, a, b) {
    const dx = b[0] - a[0], dy = b[1] - a[1], l = dx * dx + dy * dy;
    const t = l ? Math.max(0, Math.min(1, ((p.x - a[0]) * dx + (p.y - a[1]) * dy) / l)) : 0;
    return Math.hypot(p.x - a[0] - t * dx, p.y - a[1] - t * dy);
  }
  function elements(data) {
    return (data?.scope_boxes || []).map((b) => ({
      id: b.id, kind: "scopebox", category: "Scope Boxes", ring: b.corners, pinned: b.pinned, display: "normal",
      hit: (p, tol) => { const d = Math.min(...b.corners.map((a, i) => segDist(p, a, b.corners[(i + 1) % 4]))); return d <= tol ? d : Infinity; },
    }));
  }
  function draw(ctx, data, toScreen, sel = new Set()) {
    ctx.save();
    for (const b of data?.scope_boxes || []) {
      const on = sel.has(b.id), pts = b.corners.map((c) => toScreen({ x: c[0], y: c[1] }));
      ctx.strokeStyle = on ? "#2e6f9e" : "#6a6a6a"; ctx.lineWidth = on ? 2 : 1;
      ctx.setLineDash([10, 4, 2, 4]);
      ctx.beginPath(); pts.forEach((q, i) => (i ? ctx.lineTo(q.x, q.y) : ctx.moveTo(q.x, q.y))); ctx.closePath(); ctx.stroke();
      ctx.setLineDash([]);
      // the name sits along the top edge, inside the box
      const top = pts.reduce((m, q, i) => (q.y < pts[m].y || (q.y === pts[m].y && q.x < pts[m].x) ? i : m), 0);
      ctx.fillStyle = on ? "#2e6f9e" : "#555"; ctx.font = "11px sans-serif"; ctx.textBaseline = "top";
      ctx.fillText(b.name, pts[top].x + 4, pts[top].y + 4);
    }
    ctx.restore();
  }
  function drawPreview(ctx, a, b) {
    ctx.save(); ctx.strokeStyle = "#1565c0"; ctx.lineWidth = 1; ctx.setLineDash([10, 4, 2, 4]);
    ctx.strokeRect(Math.min(a.x, b.x), Math.min(a.y, b.y), Math.abs(b.x - a.x), Math.abs(b.y - a.y));
    ctx.restore();
  }
  return { elements, draw, drawPreview };
})();
