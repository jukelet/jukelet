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
  let scope = $state<Parameters<typeof api.issue>[0]["scopes"][number]>("read");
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
    secret = (await api.issue({name,days,scopes:[scope]})).secret;
    name = "";
    await list();
  }
</script>

<h2>{t("tools")}</h2>
{#if operations.includes("config.get") && operations.includes("config.change")}<Library />{/if}
{#if ["config.get","config.schema","config.change","node.devices"].every(op => operations.includes(op))}
  <Start canUndo={operations.includes("config.undo")} />
{/if}
{#if busy}<p role="status">{t("loading")}</p>{/if}
{#if failed}<p role="alert">{failed}</p>{/if}
{#if operations.includes("node.devices")}
  <section class="studio">
    <button disabled={busy} onclick={() => run(async () => {devices = await api.devices(signal);})}>{t("devices")}</button>
    {#each devices?.plugins ?? [] as plugin}
      <article><strong>{plugin.plugin}</strong>
        {#each plugin.devices as device}
          <p>{device.name} · {device.model ?? ""} · {device.state}</p>
        {:else}<p>{plugin.reason ?? t("empty")}</p>{/each}
      </article>
    {/each}
  </section>
{/if}
{#if operations.includes("statistics.listening")}
  <h3>{t("stats")}</h3>
  <form class="studio" onsubmit={e => {e.preventDefault(); void run(async () => {
    stats = undefined;
    stats = await api.listening(profile,from,to);
  });}}>
    <label>{t("profile")} <input required disabled={busy} bind:value={profile} /></label>
    <label>{t("from")} <input required disabled={busy} type="date" bind:value={from} /></label>
    <label>{t("to")} <input required disabled={busy} type="date" bind:value={to} /></label>
    <button disabled={busy}>{t("stats")}</button>
  </form>
  {#if stats}
    <article>{stats.profile} · {t("plays")} {stats.all.plays} · {Math.round(stats.all["heard-ms"]/60000)} min
      {#if stats["more-from"] || stats.days.some(day => day.unreadable)}<p>{t("incomplete")}</p>{/if}
      {#each stats.days as day}
        <p>{day.date} · {day.unreadable ? "—" : Math.round((day["heard-ms"] ?? 0)/60000) + " min"}</p>
      {/each}
    </article>
  {/if}
{/if}
{#if operations.includes("token.list")}
  <h3>{t("tokens")}</h3>
  <div class="studio">
    <button disabled={busy} onclick={() => run(list)}>{t("tokens")}</button>
    {#each tokens?.tokens ?? [] as token}
      <article>{token.user} · {token.name} · {token.scopes.map(t).join(", ")} · {token.expires}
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
      <label>{t("name")} <input required bind:value={name} /></label>
      <label>{t("days")} <input required type="number" min="1" bind:value={days}/></label>
      <label>{t("access")}
        <select bind:value={scope}>
          {#each ["read","control","administration"] as value}<option {value}>{t(value)}</option>{/each}
        </select>
      </label>
      <button disabled={busy}>{t("issue")}</button>
    </form>
  {/if}
{/if}

<style>
  article { width:100%; overflow-wrap:anywhere; background:var(--surface); padding:1rem; border-radius:1rem; }
  form { margin-block:1rem; align-items:end; }
  label { display:grid; min-width:0; }
</style>
