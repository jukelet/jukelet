<script lang="ts">
  import { diagnostic, lifetime } from "./panel";
  import { onMount } from "svelte";
  const signal = lifetime();
  import * as api from "./api";
  import { preferences, t } from "./i18n.svelte";

  let {history, operations, preview}: {
    history:boolean;
    operations:string[];
    preview?: api.Preview;
  } = $props();
  let config = $state<Awaited<ReturnType<typeof api.current>>>();
  let log = $state<Awaited<ReturnType<typeof api.steps>>>();
  let busy = $state(true);
  let error = $state("");
  let screen = $state("");
  import Halves from "./Halves.svelte";
  let right = $state(false);
  let columns = $state(0);
  let deviceWidth = $state(0);
  let deviceRows = $state(0);
  let shown = $state<api.Preview>();
  let station = $state("");
  let profile = $state("");
  let options = $state<Awaited<ReturnType<typeof api.profiles>>>();
  let warning = $state("");
  let selected = $state("");
  import {map, previewGrid, screenPaths} from "./placement";
  let empty = $state(-1);
  let reference = $state("");
  let source = $state("");
  let term = $state("");
  let results = $state<Awaited<ReturnType<typeof api.search>>>();
  async function search(cursor?:string) {
    busy = true;
    results = undefined;
    error = "";
    try { results = await api.search(source,term.trim(),cursor,signal,station || undefined,profile || undefined); }
    catch (cause) { error = diagnostic(cause); }
    finally { busy = false; }
  }
  let dragged = "";
  const session = Array.from(crypto.getRandomValues(new Uint8Array(16)), n => n.toString(16).padStart(2,"0")).join("");
  const screens = $derived(map(config?.configuration.screens));
  let finding = $state(false);
  let filter = $state("");
  let editLinks = $state(false);
  let input = $state<HTMLInputElement>();
  const paths = $derived(screenPaths(screens,"home"));
  const trail = $derived(paths.get(screen) ?? []);
  const matches = $derived(Array.from(paths).filter(([id,path]) =>
    (path.map(title).join(" ")+" "+id).toLocaleLowerCase().includes(filter.trim().toLocaleLowerCase())));
  function title(id:string) {
    const name = map(screens[id]).name;
    return typeof name === "string" && name ? name : id.replaceAll("-"," ");
  }
  function destination(key:string) {
    const target = map(tiles[key]).screen;
    return typeof target === "string" && paths.has(target) ? target : "";
  }
  function openScreen(id:string) {
    screen = id;
    right = false;
    choose();
    finding = false;
    filter = "";
    editLinks = false;
  }
  function activate(key:string) {
    const target = destination(key);
    if (target && !editLinks) openScreen(target);
    else choose(key);
  }
  const tiles = $derived(map(map(screens[screen]).placements));
  const keys = $derived(Object.keys(tiles).sort((a,b) => Number(map(tiles[a]).order ?? 0) - Number(map(tiles[b]).order ?? 0)));
  const savedWidth = $derived.by(() => {
    const saved = map(map(screens[screen]).layout);
    const grids = Object.keys(map(saved.variants));
    if (saved.mode !== "fixed" || grids.length !== 1) return 0;
    return grids[0] === "8x4" ? 8 : grids[0] === "5x3" ? 5 : grids[0] === "3x2" ? 3 : 0;
  });
  const width = $derived(columns || deviceWidth || savedWidth || (keys.length > 15 ? 8 : keys.length > 6 ? 5 : 3));
  const rows = $derived(!columns && deviceRows ? deviceRows : width === 8 ? 4 : width === 5 ? 3 : 2);
  const layout = $derived(previewGrid(config?.configuration ?? {},screen,width,rows,keys,profile));
  const sources = $derived(map(config?.configuration.sources));
  const spotify = $derived(map(sources[source]).plugin === "spotify");
  const editable = $derived(empty >= 0 || (keys.includes(selected) && map(tiles[selected]).item != null));
  const base = $derived(["screens", screen, "placements"]);
  function allowed(path: string[]) {
    return !config?.withheld?.some(hidden => hidden.slice(0,path.length).every((part,i) => part === path[i]));
  }
  function choose(key = "", index = -1) {
    selected = key;
    empty = index;
    const item = map(map(tiles[key]).item);
    source = typeof item.source === "string" ? item.source : Object.keys(sources)[0] ?? "";
    reference = String(item.uri ?? item.path ?? "");
    term = "";
    results = undefined;
    error = "";
  }
  function position(key:string, index:number):api.Edit[] {
    const root = ["screens",screen,"layout"];
    const edits:api.Edit[] = [];
    if (layout.layout.mode !== "fixed") edits.push({set:{path:[...root,"mode"],value:"fixed"}});
    edits.push({set:{path:[...root,"variants",layout.grid,key],value:[Math.floor(index/width)+1,index%width+1]}});
    return edits;
  }
  function assign(value:string) {
    const id = value.trim();
    if (!source || !id || !editable || !screen || busy) return;
    if (/^https?:/i.test(id)) {
      try {
        const url = new URL(id);
        if (url.username || url.password || url.search || url.hash) {error = t("public-url"); return;}
      } catch {error = t("public-url"); return;}
    }
    const item = spotify ? {source,uri:id} : {source,path:id};
    const key = selected || "tile-" + crypto.getRandomValues(new Uint32Array(2)).join("-");
    const order = keys.reduce((n,k) => Math.max(n,Number(map(tiles[k]).order ?? 0)),0)+1;
    const edits:api.Edit[] = selected
      ? [{set:{path:[...base,key,"item"],value:item}}]
      : [{set:{path:[...base,key],value:{order,item}}}, ...position(key,empty)];
    if (!edits.every(e => "set" in e && allowed(e.set.path))) { error = t("failed"); return; }
    void refresh(() => api.editScreen(edits,session,t(selected ? "replace" : "assign"))).then(() => {
      if (!error) choose(key);
    });
  }
  function liveKey(key:string) {
    if (shown?.screen !== screen || shown.page !== 0 || shown.columns !== width || shown.rows !== rows ||
        (options && profile !== options.active.key)) return;
    return shown.keys?.[layout.cells.indexOf(key)];
  }
  function caption(key:string) {
    const item = map(map(tiles[key]).item);
    const path = String(item.path ?? item.uri ?? "");
    const live = liveKey(key);
    if (live?.label || live?.text) return live.label || live.text;
    if (destination(key)) return label(key) || title(destination(key));
    return label(key) || (key.startsWith("tile-") && path ? path.split("/").pop() || path : key);
  }
  function label(key: string) {
    const value = map(tiles[key]).label;
    return typeof value === "string" ? value : "";
  }
  async function refresh(action?: () => Promise<unknown>) {
    if (busy && action) return;
    busy = true;
    error = "";
    try {
      if (action) {
        if (config && (await api.current()).revision !== config.revision) {choose(); error = t("stale");}
        else {await action(); shown = undefined;}
      }
      if (history) log = await api.steps();
      else {
        config = await api.current();
        const names = Object.keys(map(config.configuration.screens));
        if (!names.includes(screen)) screen = names.includes("home") ? "home" : names[0] ?? "";
      }
    } catch (cause) { error = diagnostic(cause); }
    finally { busy = false; }
  }
  function move(key:string, index:number) {
    const ordered = layout.cells.filter(k => k && k !== key);
    const target = layout.cells[index];
    if (layout.reserved.has(index) || layout.turns.has(index) || target === key || busy || !keys.includes(key) || index < 0) return;
    if (layout.fixed.size || !target) {
      const from = layout.cells.indexOf(key);
      if (index >= width*rows || (target && from >= width*rows)) {error = t("failed"); return;}
      const edits = position(key,index);
      if (target) edits.push(...position(target,from));
      if (!edits.every(e => "set" in e && allowed(e.set.path))) {error = t("failed"); return;}
      choose(key);
      void refresh(() => api.editScreen(edits,session,t("position"))).then(() => right = index%8 >= 4);
      return;
    }
    index = layout.cells.filter(Boolean).indexOf(target);
    if (!keys.includes(key) || index < 0 || index >= keys.length || busy) return;
    if (keys[index] === key) return;
    ordered.splice(index,0,key);
    const edits = ordered.map((k,i) => ({set:{path:[...base,k,"order"],value:i+1}}));
    if (!edits.every(e => allowed(e.set.path))) {
      error = t("failed");
      return;
    }
    choose(key);
    void refresh(() => api.editScreen(edits,session,t("position"))).then(() => {
      right = layout.cells.indexOf(key) % 8 >= 4;
    });
  }
  function removeButton() {
    if (!keys.includes(selected) || busy || !confirm(t("delete-confirm")+" "+caption(selected))) return;
    const edits:api.Edit[] = [];
    // A pin in any variant would otherwise refer to a missing placement.
    for (const [grid, pins] of Object.entries(map(layout.layout.variants))) {
      if (Object.hasOwn(map(pins),selected)) {
        edits.push({drop:{path:["screens",screen,"layout","variants",grid,selected]}});
      }
    }
    edits.push({drop:{path:[...base,selected]}});
    if (edits.some(edit => "drop" in edit && !allowed(edit.drop.path))) {error = t("error-permission"); return;}
    void refresh(() => api.editScreen(edits,session,t("buttons-removed"))).then(() => { if (!error) choose(); });
  }
  function rename(value:string) {
    const path = [...base,selected,"label"];
    if (!allowed(path) || !value.trim() || label(selected) === value) return;
    void refresh(() => api.editScreen([{set:{path,value:value.trim()}}],session,t("label")));
  }
  async function moreSteps() {
    if (busy || !log?.["more-after"]) return;
    busy = true;
    error = "";
    try {
      const next = await api.steps(log["more-after"]);
      log = {...next,steps:[...log.steps,...next.steps]};
    } catch (cause) {error = diagnostic(cause);}
    finally {busy = false;}
  }
  async function initialize() {
    const requested = preview;
    if (!history) {
      if (requested && !requested.screen.startsWith("@")) screen = requested.screen;
      shown = requested;
      station = requested?.station ?? "";
      try {
        if (!shown && operations.includes("node.overview") && operations.includes("surface.screen")) {
          const node = await api.overview();
          const details = node["station-details"]?.find(s => s.surfaces.length);
          station = details?.station ?? "";
          const surface = details?.surfaces[0] ?? node.surfaces[0];
          if (surface) shown = await api.screen(surface);
        }
        deviceWidth = shown?.columns ?? 0;
        deviceRows = shown?.rows ?? 0;
        if (station && operations.includes("station.profile")) {
          options = await api.profiles(station);
          profile = options.active.key === "private" ? "" : options.active.key;
        }
      } catch (cause) {warning = diagnostic(cause);}
    }
    await refresh();
    const index = requested?.empty;
    if (requested?.screen === screen && index != null && layout.cells[index] === "" && !layout.reserved.has(index) && !layout.turns.has(index)) {
      right = index%8 >= 4;
      choose("",index);
    }
  }
  onMount(() => { void initialize(); });
</script>

<h2>{t(history ? "history" : "editor")}</h2>
{#if busy}<p role="status">{t("loading")}</p>{/if}
{#if error}<p role="alert">{error} <button onclick={() => refresh()}>{t("retry")}</button></p>{/if}
{#if history}
  {#each log?.steps ?? [] as step}
    <article>
      <time datetime={step.at}>{new Date(step.at).toLocaleString(preferences.language)}</time>
      {#if step.who}
        · {step.who.kind === "local" ? t("local-user") : step.who.kind === "user" ? step.who.name : step.who.key}
      {/if}
      <h3>{step.description || t("step-"+step.how)}</h3>
      {#each step.paths ?? [] as path}<div><code>{path.join(" › ")}</code></div>{/each}
      {#if step.patch}<details><summary>{t("patch")}</summary><pre>{step.patch}</pre></details>{/if}
      {#if operations.includes("config.revert") && step.how !== "start"}
        <button disabled={busy} onclick={() => confirm(t("sure")) && refresh(() => api.revert(step.id))}>{t("revert")}</button>
      {/if}
    </article>
  {:else}
    {#if log}<p>{t("empty")}</p>{/if}
  {/each}
  {#if log?.["more-after"]}<button disabled={busy} onclick={moreSteps}>{t("more")}</button>{/if}
{:else if config}
  <div class="trail">
    {#each trail as id,i}
      {#if i > 0}<span aria-hidden="true">›</span>{/if}
      {#if id === screen}<strong>{title(id)}</strong>
      {:else}<button disabled={busy} onclick={() => openScreen(id)}>{title(id)}</button>{/if}
    {/each}
    <button class="find" disabled={busy} aria-expanded={finding} onclick={() => {
      finding = !finding;
      filter = "";
      if (finding) requestAnimationFrame(() => input?.focus());
    }}>{t("find-screen")}</button>
  </div>
  {#if finding}
    <section class="picker">
      <input type="search" bind:this={input} bind:value={filter} placeholder={t("find-screen")}
        aria-label={t("find-screen")} onkeydown={e => {
          if (e.key === "Escape") finding = false;
          if (e.key === "Enter" && matches.length === 1) openScreen(matches[0]![0]);
        }}/>
      <div class="matches">
        {#each matches as [id,path]}
          <button disabled={busy} aria-current={id === screen ? "page" : undefined} onclick={() => openScreen(id)}>
            <strong>{title(id)}</strong>
            {#if path.length > 1}<small>{path.slice(0,-1).map(title).join(" › ")}</small>{/if}
          </button>
        {:else}<p>{t("no-screens")}</p>{/each}
      </div>
    </section>
  {/if}
  <div class="studio">
    {#if keys.some(key => destination(key))}
      <button aria-pressed={editLinks} disabled={busy} onclick={() => {choose(); editLinks = !editLinks;}}>
        {t(editLinks ? "browse" : "shortcut")}
      </button>
    {/if}
    {#if operations.includes("config.undo")}
      <button disabled={busy} onclick={() => {choose(); void refresh(() => api.undo(session));}}>{t("undo")}</button>
    {/if}
    <label>{t("columns")}
      <select bind:value={columns} onchange={() => {if (empty >= 0) choose(); right = false;}}>
        <option value={0}>Auto · {width} × {rows}</option>
        {#each [3,5,8] as count}<option value={count}>{count}</option>{/each}
      </select>
    </label>
    <p>{t("live")}</p>
  </div>
  {#if warning}<p role="alert">{warning}</p>{/if}
  {#if options?.selectable.length}
    <label>{t("profile")}
      <select disabled={busy} bind:value={profile} onchange={() => {choose(); right=false;}}>
        {#if !options.selectable.some(p => p.key === options?.active.key)}
          <option value={options.active.key === "private" ? "" : options.active.key}>{t("active-profile")}</option>
        {/if}
        {#each options.selectable as p}<option value={p.key}>{p.name}</option>{/each}
      </select>
    </label>
  {/if}
  <div class="workbench">
    <div class="deck-frame">
    {#if width === 8}<Halves bind:right />{/if}
    <div class="deck" class:split={width === 8} class:right style:--columns={width}>
      {#each layout.cells as key,n}
        {#if layout.reserved.has(n) || (!key && layout.turns.has(n))}
          <div class="blank reserved" title={t("reserved")}>{layout.reserved.get(n) === "back" ? (shown?.screen === screen && shown.keys?.[n]?.text === "" ? "" : "↩ "+t("back")) : layout.reserved.get(n) === "@page" || layout.turns.has(n) ? t("page-key") : layout.reserved.get(n)}</div>
        {:else if !key}
          <button class="blank" disabled={busy || !screen} aria-pressed={empty === n}
            aria-label={t("empty-button")+" "+(n+1)} onclick={() => choose("",n)}
            ondragover={e => e.preventDefault()} ondrop={e => {e.preventDefault(); move(dragged,n);}}>+</button>
        {:else}
        <button draggable="true" aria-pressed={key === selected} disabled={busy}
          ondragstart={() => dragged = key} ondragend={() => dragged = ""}
          ondragover={e => e.preventDefault()} ondrop={e => {e.preventDefault(); move(dragged,n);}}
          onclick={() => activate(key)} title={caption(key)}>
          {#if liveKey(key)?.tile}
            <img src={api.tileUrl(liveKey(key)!.tile)} alt="" draggable="false"/>
            <span class="sr">{caption(key)}</span>
          {:else}
          <span aria-hidden="true">{map(map(tiles[key]).icon).emoji ?? "♪"}</span>
          <strong>{caption(key)}</strong>
          {#if destination(key) && !editLinks}<i aria-hidden="true">›</i>{/if}
          {/if}
        </button>
        {/if}
      {/each}
    </div>
    </div>
    <aside class="studio">
    {#if keys.includes(selected)}
      {@const i = layout.cells.indexOf(selected)}
      <span class="engraved">{t("position")} · {i+1} / {layout.cells.length}</span>
      <div class="positions">
        {#each layout.cells as k,n}
          <button aria-pressed={k === selected} disabled={busy || k === selected || layout.reserved.has(n)}
            onclick={() => move(selected,n)}>{n+1}</button>
        {/each}
      </div>
      <button disabled={busy || i === 0 || layout.reserved.has(i-1)} onclick={() => move(selected,i-1)}>{t("left")}</button>
      <button disabled={busy || i === layout.cells.length-1 || layout.reserved.has(i+1)} onclick={() => move(selected,i+1)}>{t("right")}</button>
      {#if allowed([...base,selected,"label"]) && typeof (map(tiles[selected]).label ?? "") === "string"}
        <label>{t("label")} <input disabled={busy} placeholder={caption(selected)} value={label(selected)} onchange={e => rename(e.currentTarget.value)} /></label>
      {/if}
      <button disabled={busy} onclick={removeButton}>{t("delete")}</button>
    {:else if empty >= 0}
      <h3>{t("empty-button")} {empty+1}</h3>
    {:else}
      <p>{t("pick-button")}</p>
    {/if}
    {#if editable}
      <label>{t("source")}
        <select disabled={busy} bind:value={source} onchange={() => {reference=""; results=undefined;}}>
          {#each Object.keys(sources) as name}<option>{name}</option>{/each}
        </select>
      </label>
      <form onsubmit={e => {e.preventDefault(); assign(reference);}}>
        <label>{spotify ? "Spotify URI" : t("reference")}
          <input required disabled={busy} bind:value={reference} placeholder={spotify ? "spotify:track:…" : ""}/>
        </label>
        <button disabled={busy || !source || !reference.trim()}>{t(selected ? "replace" : "assign")}</button>
      </form>
    {#if operations.includes("source.search")}
    <form onsubmit={e => {e.preventDefault(); void search();}}>
      <label>{t("or-search")}
      <input required disabled={busy} aria-label={t("search")} bind:value={term} oninput={() => results = undefined}/></label>
      <button disabled={busy}>{t("search")}</button>
    </form>
    {#if results}
      <div class="studio">
        {#each results.items as item}
          <button disabled={busy} onclick={() => assign(item.path)}>{t(selected ? "replace" : "assign")} · {item.title} {item.subtitle ?? ""} {item["denied-by"] ? " · "+t("blocked")+" · "+item["denied-by"] : ""}</button>
        {:else}<p>{t("empty")}</p>{/each}
        {#if results.next}<button disabled={busy} onclick={() => search(results?.next ?? undefined)}>{t("more")}</button>{/if}
      </div>
    {/if}
    {/if}
    {/if}
    </aside>
  </div>
{/if}

<style>
  pre { white-space:pre-wrap; overflow-wrap:anywhere; }
  details { margin-block:1rem; }
  .deck img { display:block; width:100%; height:100%; }
  .deck .sr { position:absolute; width:1px; height:1px; clip-path:inset(50%); overflow:hidden; }
  .trail { display:flex; flex-wrap:wrap; align-items:center; gap:.5rem; margin-bottom:1rem; }
  .trail strong { font-size:1.2rem; }
  .trail span { color:var(--muted); font-size:1.35rem; }
  .find { margin-left:auto; color:var(--accent); }
  .picker { padding:1rem; background:var(--surface); border-radius:1rem; margin-bottom:1rem; }
  .picker input { width:100%; background:var(--background); }
  .matches { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(13rem,100%),1fr)); gap:.5rem; margin-top:.75rem; max-height:40vh; overflow:auto; }
  .matches button { display:grid; gap:.15rem; text-align:left; }
  .matches button:hover,.matches button[aria-current] { background:var(--background); border-color:var(--accent); }
  .matches small { color:var(--muted); font-weight:400; }
  .deck button { position:relative; }
  .deck i { position:absolute; top:0; right:8%; font:1.3rem system-ui; color:#ff9966; }
  .studio button[aria-pressed=true]:enabled { background:var(--text); color:var(--background); }
  aside form,aside select { width:100%; }
  aside form button { margin-top:.5rem; }
  .deck button.blank { color:#eee; font-size:1.6rem; }
  .reserved { display:grid; place-items:center; color:#ccc; font-size:.75rem; overflow:hidden; }
  article { padding: 1rem; background: var(--surface); margin-block: .75rem; border-radius: 1rem; overflow-wrap: anywhere; }
  .workbench { display:grid; grid-template-columns:minmax(0,2.4fr) minmax(19rem,1fr); gap:2rem; align-items:start; margin-top:1rem; }
  aside { background:var(--surface); padding:1.25rem; border-radius:1.2rem; box-shadow:var(--shade); }
  aside label,aside input { width:100%; }
  .positions { display:grid; grid-template-columns:repeat(6,1fr); gap:.25rem; width:100%; max-height:16rem; overflow:auto; }
  .positions button { padding:0; }
  .positions button[aria-pressed=true] { background:var(--text); color:var(--background); opacity:1; }
  .deck button { display:flex; flex-direction:column; justify-content:center; align-items:center; gap:4%; }
  .deck span { font-size:clamp(1rem,4cqw,2.5rem); color:#ff9966; }
  .deck strong { max-width:90%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:clamp(.72rem,1.9cqw,1rem); }
  .blank { aspect-ratio:1; border-radius:13%; background:#1b1c19; box-shadow:inset 0 2px 6px #0009; }
  @media(max-width:940px) { .workbench { grid-template-columns:minmax(0,1fr); gap:0; } }
</style>
