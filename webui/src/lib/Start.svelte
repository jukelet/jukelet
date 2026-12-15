<script lang="ts">
  import { diagnostic, lifetime } from "./panel";
  const signal = lifetime();
  import * as api from "./api";
  import { t } from "./i18n.svelte";

  let {canUndo}:{canUndo:boolean} = $props();
  let step = $state(0);
  let profile = $state("");
  let title = $state("");
  let source = $state("local-files");
  let location = $state("");
  let file = $state("");
  let config = $state<Awaited<ReturnType<typeof api.current>>>();
  let devices = $state<Awaited<ReturnType<typeof api.devices>>>();
  let definitions = $state<string[]>([]);
  let output = $state("");
  let deck = $state(false);
  let busy = $state(false);
  let error = $state("");
  const id = "music-" + crypto.getRandomValues(new Uint32Array(1))[0];
  const outputs = $derived(devices?.plugins.flatMap(plugin => plugin.devices
    .filter(device => device.output && !device.stations.length && device.state === "available")
    .map(device => ({device,plugin}))) ?? []);
  const simulator = $derived(devices?.plugins.some(plugin => plugin.plugin === "simulated-output" && plugin.devices.length));
  const decks = $derived(devices?.plugins.find(p => p.plugin === "streamdeck"));
  const chosen = $derived(outputs.find(o => o.device.output === output));

  async function undoStation() {
    if (busy || !confirm(t("undo-station")+"?")) return;
    busy = true;
    error = "";
    try { await api.undo(id); step = 0; }
    catch (cause) { error = diagnostic(cause); }
    finally { busy = false; }
  }

  async function begin() {
    busy = true;
    error = "";
    try {
      const [current,found,schema] = await Promise.all([api.current(),api.devices(signal),api.schema()]);
      deck = false;
      config = current;
      devices = found;
      definitions = schema && typeof schema === "object" && "$defs" in schema ? Object.keys(schema.$defs ?? {}) : [];
      output = outputs.length === 1 ? outputs[0]!.device.output ?? "" : "";
      step = 1;
    } catch (cause) { error = diagnostic(cause); }
    finally {busy = false;}
  }

  async function create() {
    if (!config || (!chosen && !(simulator && output === id+"/browser")) || busy) return;
    busy = true;
    error = "";
    try {
      const local = source === "local-files";
      if (!local) {
        const url = new URL(location);
        if (!["https:","http:"].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
          error = t("public-url");
          return;
        }
      }
      const settings = local ? {roots:[location]} : {stations:[{key:"radio",name:title,url:location}]};
      const surfaces = deck ? [decks?.add?.instance] :
        [{plugin:"virtual-surface",settings:{rows:2,columns:3,size:96,id}}];
      const edits: api.Edit[] = [];
      function add(section:string, key:string, value:unknown) {
        const data = config?.configuration[section];
        if ((data && typeof data === "object" && Object.hasOwn(data,key)) ||
            config?.withheld?.some(path => path[0] === section && (!path[1] || path[1] === key))) throw Error();
        edits.push({set:{path:[section,key],value}});
      }
      if (!chosen) add("outputs",id,{plugin:"simulated-output"});
      else if (!chosen.device.instance && chosen.plugin.add?.key)
        add("outputs",chosen.plugin.add.key,chosen.plugin.add.instance);
      add("sources",id,{plugin:source,settings});
      add("screens",id,{name:title,placements:{music:{order:1,label:title,item:{source:id,path:local ? file : "station/radio"}}}});
      add("profiles",id,{name:profile,home:id});
      add("stations",id,{surfaces,output,"default-profile":id});
      if ((await api.current()).revision !== config.revision) {
        error = t("stale");
        step = 0;
        return;
      }
      await api.editScreen(edits,id,t("create"));
      step = 4;
    } catch (cause) {error = diagnostic(cause);}
    finally {busy = false;}
  }
</script>

<section class="studio">
  {#if busy}<p role="status">{t("loading")}</p>{/if}
  {#if step === 0}
    <button disabled={busy} onclick={begin}>{t("start")}</button>
  {:else if step === 4}
    {#if canUndo}<button disabled={busy} onclick={undoStation}>{t("undo-station")}</button>{/if}
    <a href="#jukebox">{t("jukebox")}</a>
  {:else}
    <form onsubmit={e => {e.preventDefault(); if(step < 3) step++; else void create();}}>
      <h3>{step} / 3 · {t(["","source","surface","profile"][step]!)}</h3>
      {#if step === 1}
        <label>{t("source")}
          <select bind:value={source} onchange={() => location = ""}>
            {#each ["local-files","radio"] as plugin}
              {#if definitions.includes("settings."+plugin)}<option value={plugin}>{t(plugin)}</option>{/if}
            {/each}
          </select>
        </label>
        <label>{t("name")} <input required bind:value={title}/></label>
        {#if source === "local-files"}
          <label>{t("folder")} <input required bind:value={location}/></label>
          <label>{t("file")} <input required bind:value={file}/></label>
        {:else}
          <label>{t("public-url")} <input required type="url" bind:value={location}/></label>
        {/if}
      {:else if step === 2}
        <p>{t("unused")}</p>
        <label>{t("speaker")}
          <select required bind:value={output}>
            <option value="">{t("speaker")}</option>
            {#if simulator}<option value={id+"/browser"}>{t("browser")}</option>{/if}
            {#each outputs as o}<option value={o.device.output}>{o.device.name} · {t(o.plugin.plugin)}</option>{/each}
          </select>
        </label>
        <button type="button" disabled={busy} onclick={async () => {await begin(); step = 2;}}>{t("devices")}</button>
        {#if decks?.add && decks.devices.length && decks.devices.every(d => !d.instance)}
          <label><input type="checkbox" bind:checked={deck}/> {t("deck")}</label>
        {/if}
      {:else}
        <label>{t("profile")} <input required bind:value={profile}/></label>
        <p>{title} · {chosen?.device.name ?? t("browser")} · {deck ? "Stream Deck" : t("virtual")}</p>
        <p>{t("live")}</p>
      {/if}
      <button type="button" disabled={busy} onclick={() => step--}>{t("back")}</button>
      <button disabled={busy || (step === 3 && !output)}>{t(step === 3 ? "create" : "next")}</button>
    </form>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
</section>

<style>
  form { width:100%; }
  label { display:block; margin-bottom:1rem; }
</style>
