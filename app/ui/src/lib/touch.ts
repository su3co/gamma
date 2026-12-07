// Canvas coordinates in CSS pixels. A pinch moves its midpoint and changes its span.
export interface Point { x: number; y: number }

export function bindTouch(canvas: HTMLCanvasElement,
  transform: (before: Point, after: Point, scale: number) => void,
  tap: (point: Point) => void) {
  const fingers = new Map<number, Point>();
  let tapStart: Point | null = null;
  const point = (event: PointerEvent): Point => {
    const rect = canvas.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  };
  const pose = () => {
    const [a, b] = fingers.values();
    if (!b) return { center: a, span: 0 };
    return { center: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, span: Math.hypot(a.x - b.x, a.y - b.y) };
  };
  canvas.addEventListener("pointerdown", (event) => {
    if (event.pointerType !== "touch") return;
    canvas.setPointerCapture(event.pointerId);
    const p = point(event);
    fingers.set(event.pointerId, p);
    tapStart = fingers.size === 1 ? p : null;
  });
  canvas.addEventListener("pointermove", (event) => {
    if (!fingers.has(event.pointerId)) return;
    const p = point(event);
    if (tapStart && Math.hypot(p.x - tapStart.x, p.y - tapStart.y) < 5) return;
    tapStart = null;
    const before = pose();
    fingers.set(event.pointerId, p);
    const after = pose();
    transform(before.center, after.center, before.span > 1 && after.span > 1 ? after.span / before.span : 1);
  });
  const end = (event: PointerEvent) => {
    if (!fingers.delete(event.pointerId)) return;
    const p = point(event);
    if (event.type === "pointerup" && tapStart && Math.hypot(p.x - tapStart.x, p.y - tapStart.y) < 5) tap(p);
    tapStart = null;
  };
  canvas.addEventListener("pointerup", end);
  canvas.addEventListener("pointercancel", end);
  canvas.addEventListener("lostpointercapture", end);
}
