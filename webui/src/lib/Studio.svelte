<script lang="ts">
  import { onMount } from "svelte";
  import * as api from "./api";
  import { t } from "./i18n.svelte";

  let {history, operations}: {history:boolean; operations:string[]} = $props();
  let config = $state<Awaited<ReturnType<typeof api.current>>>();
  let log = $state<Awaited<ReturnType<typeof api.steps>>>();
  let busy = $state(true);
  let error = $state("");
  let screen = $state("");
  let selected = $state("");
  let source = $state("");
  let term = $state("");
  let results = $state<Awaited<ReturnType<typeof api.search>>>();
  async function search(cursor?:string) {
    busy = true;
    results = undefined;
    error = "";
    try { results = await api.search(source,term.trim(),cursor); }
    catch { error = "failed"; }
    finally { busy = false; }
  }
  function add(item:NonNullable<typeof results>["items"][number]) {
    const key = "tile-" + crypto.getRandomValues(new Uint32Array(2)).join("-");
    const path = [...base,key];
    if (!screen || !allowed(path) || key in tiles) return;
    const order = keys.reduce((n,k) => Math.max(n,Number(map(tiles[k]).order ?? 0)),0)+1;
    const value = {order,item:{source:item.source,path:item.path}};
    void refresh(() => api.editScreen([{set:{path,value}}],session));
  }
  let dragged = "";
  const session = Array.from(crypto.getRandomValues(new Uint8Array(16)), n => n.toString(16).padStart(2,"0")).join("");

  function map(value: unknown): Record<string, unknown> {
    return value && typeof value === "object" && !Array.isArray(value) ? Object.fromEntries(Object.entries(value)) : {};
  }
  const screens = $derived(map(config?.configuration.screens));
  const tiles = $derived(map(map(screens[screen]).placements));
  const keys = $derived(Object.keys(tiles).sort((a,b) => Number(map(tiles[a]).order ?? 0) - Number(map(tiles[b]).order ?? 0)));
  const base = $derived(["screens", screen, "placements"]);
  function allowed(path: string[]) {
    return !config?.withheld?.some(hidden => hidden.slice(0,path.length).every((part,i) => part === path[i]));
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
        if (config && (await api.current()).revision !== config.revision) error = "stale";
        else await action();
      }
      if (history) log = await api.steps();
      else {
        config = await api.current();
        const names = Object.keys(map(config.configuration.screens));
        if (!names.includes(screen)) screen = names[0] ?? "";
      }
    } catch { error = "failed"; }
    finally { busy = false; }
  }
  function move(key:string, index:number) {
    const ordered = keys.filter(k => k !== key);
    if (!keys.includes(key) || index < 0 || index >= keys.length || busy) return;
    ordered.splice(index,0,key);
    const edits = ordered.map((k,i) => ({set:{path:[...base,k,"order"],value:i+1}}));
    if (edits.every(e => allowed(e.set.path))) void refresh(() => api.editScreen(edits,session));
  }
  function rename(value:string) {
    const path = [...base,selected,"label"];
    if (!allowed(path) || !value.trim() || label(selected) === value) return;
    void refresh(() => api.editScreen([{set:{path,value:value.trim()}}],session));
  }
  onMount(() => { void refresh(); });
</script>

<h2>{t(history ? "history" : "screens")}</h2>
{#if busy}<p role="status">{t("loading")}</p>{/if}
{#if error}<p role="alert">{t(error)} <button onclick={() => refresh()}>{t("retry")}</button></p>{/if}
{#if history}
  {#each log?.steps ?? [] as step}
    <article>
      <time>{step.at}</time>
      <p>{step.description || step.how}</p>
      {#if operations.includes("config.revert") && step.how !== "start"}
        <button disabled={busy} onclick={() => confirm(t("sure")) && refresh(() => api.revert(step.id))}>{t("revert")}</button>
      {/if}
    </article>
  {:else}
    {#if log}<p>{t("empty")}</p>{/if}
  {/each}
{:else if config}
  <div class="studio">
    <select aria-label={t("screens")} bind:value={screen} onchange={() => selected = ""} disabled={busy}>
      {#each Object.keys(screens) as name}<option>{name}</option>{/each}
    </select>
    {#if operations.includes("config.undo")}
      <button disabled={busy} onclick={() => refresh(() => api.undo(session))}>{t("undo")}</button>
    {/if}
    <p>{t("live")}</p>
    <div class="grid">
      {#each keys as key (key)}
        <button draggable="true" aria-pressed={key === selected} disabled={busy}
          ondragstart={() => dragged = key} ondragend={() => dragged = ""}
          ondragover={e => e.preventDefault()} ondrop={e => {e.preventDefault(); move(dragged,keys.indexOf(key));}}
          onclick={() => selected = key}>{label(key) || key}</button>
      {:else}<p>{t("empty")}</p>{/each}
    </div>
    {#if keys.includes(selected)}
      {@const i = keys.indexOf(selected)}
      <button disabled={busy || i === 0} onclick={() => move(selected,i-1)}>{t("left")}</button>
      <button disabled={busy || i === keys.length-1} onclick={() => move(selected,i+1)}>{t("right")}</button>
      {#if allowed([...base,selected,"label"]) && typeof (map(tiles[selected]).label ?? "") === "string"}
        <label>{t("label")} <input disabled={busy} value={label(selected)} onchange={e => rename(e.currentTarget.value)} /></label>
      {/if}
    {/if}
  </div>
  {#if operations.includes("source.search") && screen}
    <h3>{t("add")}</h3>
    <form class="studio" onsubmit={e => {e.preventDefault(); void search();}}>
      <select required disabled={busy} aria-label={t("source")} bind:value={source} onchange={() => results = undefined}>
        <option value="">{t("source")}</option>
        {#each Object.keys(map(config.configuration.sources)) as name}<option>{name}</option>{/each}
      </select>
      <input required disabled={busy} aria-label={t("search")} bind:value={term} oninput={() => results = undefined}/>
      <button disabled={busy}>{t("search")}</button>
    </form>
    {#if results}
      <div class="studio">
        {#each results.items as item}
          <button disabled={busy || !!item["denied-by"]} onclick={() => add(item)}>+ {item.title} {item.subtitle ?? ""}</button>
        {:else}<p>{t("empty")}</p>{/each}
        {#if results.next}<button disabled={busy} onclick={() => search(results?.next ?? undefined)}>{t("more")}</button>{/if}
      </div>
    {/if}
  {/if}
{/if}

<style>
  article { padding: 1rem; background: var(--surface); margin-block: .75rem; border-radius: 1rem; overflow-wrap: anywhere; }
  .grid { width:100%; display:grid; grid-template-columns:repeat(auto-fit,minmax(5rem,1fr)); gap:.6rem; padding-block:1rem; }
  .grid button { min-height:5rem; overflow-wrap:anywhere; font-weight:600; }
</style>
