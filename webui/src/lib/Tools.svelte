<script lang="ts">
  import { diagnostic, lifetime } from "./panel";
  import Start from "./Start.svelte";
  import Library from "./Library.svelte";
  const signal = lifetime();
  import * as api from "./api";
  import { t } from "./i18n.svelte";
  let { operations }: { operations:string[] } = $props();
  let devices = $state<Awaited<ReturnType<typeof api.devices>>>();
  let tokens = $state<Awaited<ReturnType<typeof api.tokens>>>();
  let stats = $state<Awaited<ReturnType<typeof api.listening>>>();
  let secret = $state("");
  let name = $state("");
  import {onMount} from "svelte";
  import {map} from "./placement";
  let scopes = $state<Parameters<typeof api.issue>[0]["scopes"]>(["read"]);
  let allowed = $state<string[]>([]);
  let names = $state<Record<string,string>>({});
  let manual = $state("");
  let profileError = $state("");
  async function loadProfiles() {
    const found = new Map<string,string>();
    if (operations.includes("config.get")) {
      const current = await api.current();
      for (const [id,data] of Object.entries(map(current.configuration.profiles))) {
        if (id !== "private" && data !== "private" && !current.withheld?.some(p=>p[0]==="profiles" && p[1]===id && p.length===2))
          found.set(id,String(map(data).name ?? id));
      }
    }
    if (!found.size && operations.includes("node.overview") && operations.includes("station.profile")) {
      for (const station of (await api.overview()).stations) {
        const choices = await api.profiles(station);
        for (const p of choices.selectable) if (p.key !== "private") found.set(p.key,p.name);
      }
    }
    names = Object.fromEntries(found);
  }
  onMount(() => {
    if (operations.includes("token.list")) void run(list);
    if (operations.includes("statistics.listening") || operations.includes("token.make"))
      void loadProfiles().catch(error => profileError = diagnostic(error));
  });
  let days = $state(30);
  let profile = $state("");
  let from = $state("");
  let to = $state("");
  let busy = $state(false);
  let failed = $state("");
  async function run(task:()=>Promise<void>) {
    if (busy) return;
    busy = true;
    failed = "";
    try { await task(); } catch (cause) { failed = diagnostic(cause); }
    finally { busy = false; }
  }
  async function list() { tokens = await api.tokens(); }
  async function issue() {
    secret = (await api.issue({name,days,scopes,...(allowed.length ? {profiles:allowed} : {})})).secret;
    name = "";
    scopes = ["read"];
    allowed = [];
    await list();
  }
</script>

<h2>{t("tools")}</h2>
{#if operations.includes("config.get") && operations.includes("config.change")}<Library />{/if}
{#if ["config.get","config.schema","config.change","node.devices"].every(op => operations.includes(op))}
  <Start canUndo={operations.includes("config.undo")} />
{/if}
{#if busy}<p role="status">{t("loading")}</p>{/if}
{#if profileError}<p role="alert">{profileError}</p>{/if}
{#if failed}<p role="alert">{failed}</p>{/if}
{#if operations.includes("node.devices")}
  <section class="studio">
    <button disabled={busy} onclick={() => run(async () => {devices = await api.devices(signal);})}>{t("devices")}</button>
    {#each devices?.plugins ?? [] as plugin}
      <article><strong>{t(plugin.plugin)}</strong>
        {#if plugin.reason}
          <details><summary>{t("discovery-info")}</summary><p lang="en">{plugin.reason}</p></details>
        {/if}
        {#each plugin.devices as device}
          <p>{device.name} · {device.model ?? ""} · {t(device.state)}</p>
        {:else}<p>{t("empty")}</p>{/each}
      </article>
    {/each}
  </section>
{/if}
{#if operations.includes("statistics.listening")}
  <h3>{t("stats")}</h3>
  <form class="studio" onsubmit={e => {e.preventDefault(); void run(async () => {
    stats = undefined;
    const days = (Date.parse(to)-Date.parse(from))/86400000;
    if (!Number.isFinite(days) || days < 0 || days > 365) {failed=t("period"); return;}
    stats = await api.fullListening(profile || manual,from,to,signal);
  });}}>
    {#if Object.keys(names).length}
      <label>{t("profile")}
        <select disabled={busy} bind:value={profile}>
          <option value="">{t("manual")}</option>
          {#each Object.entries(names) as [id,title]}<option value={id}>{title}</option>{/each}
        </select>
      </label>
    {/if}
    {#if !profile}<label>{t("profile")} <input required disabled={busy} bind:value={manual} /></label>{/if}
    <label>{t("from")} <input required disabled={busy} type="date" bind:value={from} /></label>
    <label>{t("to")} <input required disabled={busy} type="date" bind:value={to} /></label>
    <button disabled={busy}>{t("stats")}</button>
  </form>
  {#if stats}
    <article>{names[stats.profile] ?? stats.profile}
      {#if stats.state === "not-recorded"}<p>{t("no-history")}</p>{/if}
      {#if stats.state === "recorded" || stats.all.plays || stats.all["heard-ms"]}
        · {t("plays")} {stats.all.plays} · {Math.round(stats.all["heard-ms"]/60000)} min
      {#if stats["more-from"] || stats.days.some(day => day.unreadable)}<p>{t("incomplete")}</p>{/if}
      {#each stats.days as day}
        <p>{day.date} · {day.unreadable ? "—" : Math.round((day["heard-ms"] ?? 0)/60000) + " min"}</p>
      {/each}
      {/if}
    </article>
  {/if}
{/if}
{#if operations.includes("token.list")}
  <h3>{t("tokens")}</h3>
  <div class="studio">
    <button disabled={busy} onclick={() => run(list)}>{t("refresh")}</button>
    {#each tokens?.tokens ?? [] as token}
      <article>{token.user} · {token.name} · {token.scopes.map(t).join(", ")} · {token.expires}
        {#if token.profiles}<p>{token.profiles.map(id => names[id] ?? id).join(", ")}</p>{/if}
        {#if operations.includes("token.revoke")}
          <button disabled={busy} onclick={() => confirm(t("sure")) && run(async () => {
            await api.revoke(token); secret = ""; await list();
          })}>{t("revoke")}</button>
        {/if}
      </article>
    {:else}{#if tokens}<p>{t("empty")}</p>{/if}{/each}
  </div>
  {#if secret}
    <article>{t("once")} <code>{secret}</code> <button onclick={() => secret = ""}>{t("close")}</button></article>
  {:else if operations.includes("token.make")}
    <form class="studio" onsubmit={e => {e.preventDefault(); if(confirm(t("sure"))) void run(issue);}}>
      <label>{t("name")} <input required maxlength="32" pattern={"[a-z][a-z0-9\\-]{0,31}"} bind:value={name} aria-describedby="token-format" /></label>
      <label>{t("days")} <input required type="number" min="1" max="365" bind:value={days}/></label>
      <small id="token-format">{t("token-format")}</small>
      <fieldset><legend>{t("access")}</legend>
        {#each ["read","control","administration"] as value}
          <label><input type="checkbox" bind:group={scopes} {value}/>{t(value)}</label>
        {/each}
      </fieldset>
      {#if Object.keys(names).length}
        <fieldset><legend>{t("profiles")}</legend>
          <small>{t("all-profiles")}</small>
          {#each Object.entries(names) as [id,title]}
            <label><input type="checkbox" bind:group={allowed} value={id}/>{title}</label>
          {/each}
        </fieldset>
      {/if}
      <button disabled={busy || !scopes.length}>{t("issue")}</button>
    </form>
  {/if}
{/if}

<style>
  fieldset { min-width:0; border:1px solid var(--line); border-radius:1rem; }
  fieldset label { display:flex; align-items:center; gap:.5rem; }
  article { width:100%; overflow-wrap:anywhere; background:var(--surface); padding:1rem; border-radius:1rem; }
  form { margin-block:1rem; align-items:end; }
  label { display:grid; min-width:0; }
</style>
