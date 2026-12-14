export function map(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value) ? Object.fromEntries(Object.entries(value)) : {};
}

function anchor(value: unknown, width:number, rows:number) {
  if (typeof value !== "string") return -1;
  const corner = /^(top|bottom)-(left|right)$/.exec(value);
  if (corner) return (corner[1] === "top" ? 0 : rows-1)*width + (corner[2] === "left" ? 0 : width-1);
  const match = /^row (\S+?)\s*,\s*(?:column )?(\S+)$/.exec(value);
  if (!match) return -1;
  function line(text:string, count:number) {
    if (text === "first") return 0;
    if (text === "last") return count-1;
    return Number(text) < 0 ? count + Number(text) : Number(text)-1;
  }
  const row = line(match[1]!,rows), column = line(match[2]!,width);
  return row >= 0 && row < rows && column >= 0 && column < width ? row*width+column : -1;
}

export function previewGrid(config:Record<string,unknown>, screen:string, width:number, rows:number, keys:string[]) {
  const doc = map(map(config.screens)[screen]);
  const template = doc.template ?? map(config.household)["layout-template"];
  const slots = typeof template === "string" ? map(map(map(config.templates)[template]).slots) : {};
  const reserved = new Map<number,string>();
  for (const [id, value] of Object.entries(slots)) {
    const slot = map(value);
    if (map(doc.slots)[id] === false || ["nav.previous-page","nav.next-page"].includes(String(slot.action))) continue;
    const index = anchor(slot.anchor,width,rows);
    if (index >= 0) reserved.set(index,id);
  }
  const layout = map(doc.layout);
  const grid = width+"x"+rows;
  const variant = map(map(layout.variants)[grid]);
  const cells = Array<string>(width*rows).fill("");
  const fixed = new Set<string>();
  if (layout.mode === "fixed") {
    for (const key of keys) {
      const pair = variant[key];
      if (!Array.isArray(pair)) continue;
      const index = (Number(pair[0])-1)*width+Number(pair[1])-1;
      if (index >= 0 && index < cells.length && !reserved.has(index)) {
        cells[index] = key;
        fixed.add(key);
      }
    }
  }
  let n = 0;
  for (const key of keys) {
    if (fixed.has(key)) continue;
    while (cells[n] || reserved.has(n)) n++;
    cells[n++] = key;
  }
  return {cells, reserved, fixed, grid, layout, variant};
}

// Follow actual screen links, even when the keys share no prefix. A cycle has no natural
// root, so start at the first unvisited screen in each remaining component.
export function screenPaths(screens:Record<string,unknown>, home:string) {
  const links = new Map<string,string[]>();
  const children = new Set<string>();
  for (const [id,screen] of Object.entries(screens)) {
    const targets = Object.values(map(map(screen).placements)).map(tile => map(tile).screen)
      .filter((target):target is string => typeof target === "string" && Object.hasOwn(screens,target));
    links.set(id,targets);
    for (const target of targets) children.add(target);
  }
  const paths = new Map<string,string[]>();
  const names = Object.keys(screens);
  for (const root of [home,...names.filter(id => !children.has(id)),...names]) {
    if (!links.has(root) || paths.has(root)) continue;
    paths.set(root,[root]);
    const queue = [root];
    for (const id of queue) {
      for (const target of links.get(id) ?? []) {
        if (paths.has(target)) continue;
        paths.set(target,[...paths.get(id)!,target]);
        queue.push(target);
      }
    }
  }
  return paths;
}
