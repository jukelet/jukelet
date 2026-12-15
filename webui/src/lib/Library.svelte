<script lang="ts">
  import { diagnostic } from "./panel";
  import * as api from "./api";
  import { t } from "./i18n.svelte";
  let config = $state<Awaited<ReturnType<typeof api.current>>>();
  let section = $state("profiles");
  let key = $state("");
  let name = $state("");
  let home = $state("");
  let source = $state("");
  let path = $state("");
  let busy = $state(false);
  let error = $state("");
  const session = crypto.getRandomValues(new Uint32Array(4)).join("-");
  function fields(value:unknown): Record<string,unknown> {
    return value && typeof value === "object" ? Object.fromEntries(Object.entries(value)) : {};
  }
  function publicKeys(group:string) {
    return Object.keys(fields(config?.configuration[group])).filter(k =>
      k !== "private" && !config?.withheld?.some(p => p[0] === group && (!p[1] || p[1] === k)));
  }
  const item = $derived(fields(fields(config?.configuration[section])[key]));
  function choose() {
    key = "";
    name = "";
    home = "";
    source = "";
    path = "";
  }
  async function load(edit?:api.Edit) {
    if (busy) return;
    busy = true;
    error = "";
    try {
      const current = await api.current();
      if (edit && config?.revision !== current.revision) {
        error = t("stale");
        choose();
      } else if (edit) {
        await api.editScreen([edit],session,t(section)+" · "+t("drop" in edit ? "delete" : key ? "step-change" : "new"));
        if ("drop" in edit) choose();
        if (!key && "set" in edit) key = edit.set.path[1]!;
      }
      config = edit ? await api.current() : current;
    } catch (cause) {error = diagnostic(cause);}
    finally {busy = false;}
  }
  function create() {
    const id = "new-" + crypto.getRandomValues(new Uint32Array(2)).join("-");
    if (!name.trim() || id in fields(config?.configuration[section]) ||
      config?.withheld?.some(p => p[0] === section && (!p[1] || p[1] === id))) return;
    const value = {name:name.trim(),...(section === "profiles" ? {home} :
      section === "series" ? {recipe:{from:{source,path}}} : {})};
    void load({set:{path:[section,id],value}});
  }
  function set(field:string,value:unknown) {
    if (publicKeys(section).includes(key)) void load({set:{path:[section,key,field],value}});
  }
</script>

<section class="studio">
  {#if !config}
    <button disabled={busy} onclick={() => load()}>{t("library")}</button>
  {:else}
    <select disabled={busy} aria-label={t("library")} bind:value={section} onchange={choose}>
      {#each ["profiles","screens","series","stations"] as group}<option value={group}>{t(group)}</option>{/each}
    </select>
    <select disabled={busy} aria-label={t(section)} bind:value={key}>
      <option value="">{section === "stations" ? t("stations") : t("new")}</option>
      {#each publicKeys(section) as id}
        <option value={id}>{fields(fields(config.configuration[section])[id]).name ?? id} · {id}</option>
      {/each}
    </select>
    {#if key && publicKeys(section).includes(key)}
      <p>{t("live")}</p>
      {#if section !== "stations"}
      <label>{t("name")} <input disabled={busy} value={String(item.name ?? "")}
        onchange={e => e.currentTarget.value.trim() && set("name",e.currentTarget.value.trim())}/></label>
      {/if}
      {#if section === "profiles"}
        <label>{t("home")}
          <select disabled={busy} value={String(item.home)} onchange={e => set("home",e.currentTarget.value)}>
            {#each publicKeys("screens") as screen}<option value={screen}>{fields(fields(config.configuration.screens)[screen]).name ?? screen}</option>{/each}
          </select>
        </label>
        <label>{t("limit")} <input type="number" min="0" max="100" required disabled={busy}
          value={Number(fields(item.volume).max ?? 100)}
          onchange={e => e.currentTarget.reportValidity() && set("volume",{max:e.currentTarget.valueAsNumber})}/></label>
      {/if}
      <button disabled={busy} onclick={() => {
        if (confirm(t("delete-confirm")+" "+(item.name ?? key))) void load({drop:{path:[section,key]}});
      }}>{t("delete")}</button>
    {:else if section === "stations"}
      <p>{t("start")}</p>
    {:else}
      <form class="studio" onsubmit={e => {e.preventDefault(); create();}}>
        <label>{t("name")} <input required disabled={busy} bind:value={name}/></label>
        {#if section === "profiles"}
          <label>{t("home")}
            <select required disabled={busy} bind:value={home}>
              <option value="">{t("screens")}</option>
              {#each publicKeys("screens") as screen}<option value={screen}>{fields(fields(config.configuration.screens)[screen]).name ?? screen}</option>{/each}
            </select>
          </label>
        {:else if section === "series"}
          <select required disabled={busy} aria-label={t("source")} bind:value={source}>
            <option value="">{t("source")}</option>
            {#each publicKeys("sources") as id}<option>{id}</option>{/each}
          </select>
          <label>{t("container")} <input required bind:value={path}/></label>
        {/if}
        <button disabled={busy}>{t("new")}</button>
      </form>
    {/if}
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
</section>
