<script lang="ts">
  // What a caller the node knows sees: the node's control surface, to press, and what it plays, to hear.
  import { onMount } from "svelte";
  import * as api from "./api";
  import type { Playing, Shown } from "./api";
  import Overrides from "./Overrides.svelte";
  import Player from "./Player.svelte";
  import { follow, type Status } from "./stream";
  import Surface from "./Surface.svelte";

  import { t } from "./i18n.svelte";
  let { operations = [], onshown }: {
    operations?: string[];
    onshown?: (value: api.Preview | undefined) => void;
  } = $props();
  let choices = $state<{name:string; output:string; station:string}[]>([]);
  let surface: string | undefined = $state();
  let fallback = $state("");
  let output: string | undefined = $state();
  let shown: Shown | undefined = $state();
  let playing: Playing | undefined = $state();
  let status: Status = $state("connecting");
  let problem: string | undefined = $state();
  // Counts what the surface was sent, which is also when a changed configuration shows.
  let redrawn = $state(0);
  // Whether the node keeps changes of its configuration; one that does not has no overrides to show.
  let keeps = $state(false);

  const say = (error: unknown): void => {
    problem = error instanceof Error ? error.message : String(error);
  };

  onMount(() => {

    let left = false;
    api.overview().then((node) => {
      if (left) {
        return;
      }
      fallback = node["default-output"];
      choices = (node["station-details"] ?? []).flatMap(station =>
        station.surfaces.map(name => ({name, output: station.output, station:station.station})));
      surface = choices[0]?.name ?? node.surfaces[0];
      keeps = node["keeps-changes"] ?? false;
      if (!surface) {
        problem = "This node has no control surface to show.";
      }
    }, say);
    return () => { left = true; };
  });

  $effect(() => {
      if (!surface) return;
      shown = undefined;
      onshown?.(undefined);
      playing = undefined;
      output = choices.find(c => c.name === surface)?.output ?? fallback;
      const topics: api.Topic[] = [{ topic: "playback", output }];
      if (surface) {
        topics.push({ topic: "surface", surface });
      }
      return follow(topics, {
        onEvent(event) {
          if (event.event === "surface-changed" && event.surface === surface) {
            shown = event.screen;
            onshown?.({...shown,station:choices.find(c => c.name === surface)?.station});
            redrawn += 1;
          } else if (event.event === "playback-changed" && event.playing.output === output) {
            playing = event.playing;
          }
        },
        onStatus: (next) => (status = next),
      });

  });

  function press(key: number, gesture: api.Gesture): void {
    problem = undefined;
    if (shown && shown.page === 0 && !shown.screen.startsWith("@") && shown.keys[key]?.text === ""
        && keeps && operations.includes("config.get") && operations.includes("config.change")
        && shown.columns > 0) {
      onshown?.({...shown,station:choices.find(c => c.name === surface)?.station,empty:key});
      window.location.hash = "screens";
      return;
    }
    if (surface) {
      api.press(surface, key, gesture).catch(say);
    }
  }

  function ended(): void {
    if (output) {
      api.stop(output).catch(say);
    }
  }

  function control(action: "previous" | "next" | "pause" | "resume" | "stop") {
    problem = undefined;
    if (output) (action === "stop" ? api.stop(output) : api.transport(action, output)).catch(say);
  }
</script>

<div>
  {#if choices.length > 1}
    <select aria-label={t("surface")} bind:value={surface}>
      {#each choices as c}<option value={c.name}>{c.name} · {c.output}</option>{/each}
    </select>
  {/if}
  <div class="console" class:wide={shown && shown.columns >= 6}>
  <section class="state" aria-live="polite">
    <div class="album" aria-hidden="true">
      <div class="vinyl" class:spin={playing?.now?.state === "playing"}></div>
      <div class="sleeve"><strong>jukelet.</strong><small>STEREO / 01</small></div>
    </div>
    <div class="description">
    {#if playing?.now}
      <p><span class="what">{t(playing.now.state)}</span> {playing.now.title}</p>
    {:else}
      <p class="muted">{t("idle")}</p>
    {/if}
    </div>
    {#if playing?.now}
      <div class="controls">
        {#each (["previous", playing.now.state === "paused" ? "resume" : "pause", "next", "stop"] as const) as action}
          {#if operations.includes("playback." + action)}
            <button onclick={() => control(action)} aria-label={t(action)} title={t(action)}
              class:primary={action === "pause" || action === "resume"}>
              <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                {#if action === "previous"}<path d="M4 4h3v16H4zm16 0L8 12l12 8z"/>
                {:else if action === "next"}<path d="M17 4h3v16h-3zM4 4l12 8-12 8z"/>
                {:else if action === "pause"}<path d="M5 4h5v16H5zm9 0h5v16h-5z"/>
                {:else if action === "resume"}<path d="M6 3l15 9-15 9z"/>
                {:else}<rect x="4" y="4" width="16" height="16" rx="2"/>{/if}
              </svg>
            </button>
          {/if}
        {/each}
      </div>
    {/if}
    {#if playing?.volume != null && operations.includes("playback.set-volume")}
      <label>{t("volume")} {playing.volume}%
        <input type="range" min="0" max="100" value={playing.volume}
          onchange={e => output && api.volume(output, e.currentTarget.valueAsNumber).catch(say)} />
      </label>
    {/if}
    <Player now={playing?.now ?? null} onended={ended} />
  </section>

  <section class="board">
    <div class="row"><h2>{shown?.name || t("buttons")}</h2>
      {#if shown}<span class="engraved">{shown.columns} × {shown.rows}</span>{/if}
    </div>
    {#if shown}
      {#key surface}<Surface {shown} onpress={press} />{/key}
      <div class="row">
        <span class="muted">{surface}</span>
        {#if keeps && operations.includes("config.get") && operations.includes("config.change")}
          <a href="#screens">{t("customize")} →</a>
        {/if}
      </div>
    {/if}
  </section>
  </div>

  {#if keeps}
    <Overrides version={redrawn} />
  {/if}

  <p class="muted small" role="status">
    {#if problem}
      {problem}
    {:else if status === "open"}
      Connected to the node at {window.location.host}.
    {:else}
      Connecting to the node…
    {/if}
  </p>
</div>

<style>
  .console {
    display:grid;
    grid-template-columns:minmax(0, .85fr) minmax(0,1.35fr);
    gap:clamp(1.75rem,5vw,5rem);
    align-items:center;
    max-width:69rem;
    margin:3rem auto;
  }
  .console.wide { grid-template-columns:minmax(15rem,1fr) minmax(0,2.7fr); max-width:none; gap:3vw; }
  .row { display:flex; align-items:center; justify-content:space-between; gap:1rem; }
  .row h2 { margin:0 0 1rem; }
  .row a { padding:.65rem .9rem; border:1px solid var(--line); border-radius:.9rem; text-decoration:none; font-weight:600; }
  .album { width:65%; position:relative; margin-bottom:1.75rem; container-type:inline-size; }
  .vinyl {
    position:absolute; width:96%; height:96%; left:48%; top:2%; border-radius:50%;
    background:radial-gradient(circle,#eee 0 2%,#c64316 2% 28%,transparent 29%),
      conic-gradient(transparent,#ffffff38,transparent 25%,transparent 50%,#ffffff32,transparent 75%),
      repeating-radial-gradient(circle,#131413 0 2px,#292929 2px 3px);
    box-shadow:0 5px 16px #0003;
  }
  @media(prefers-reduced-motion:no-preference) {
    .spin { animation:turn 6s linear infinite; }
  }
  @keyframes turn { to { transform:rotate(360deg); } }
  .sleeve {
    position:relative; aspect-ratio:1; background:var(--orange); color:#431e26;
    box-shadow:0 8px 18px #30150026; border-radius:3px;
  }
  .sleeve::before,.sleeve::after { position:absolute; content:""; }
  .sleeve::before { inset:11%; border-radius:50%; background:repeating-radial-gradient(circle,#431e26 0 4cqw,transparent 4cqw 6cqw); }
  .sleeve::after { inset:50% 0 0; background:repeating-linear-gradient(0deg,var(--orange) 0 2cqw,transparent 2cqw 4cqw); }
  .sleeve strong { position:absolute; left:6%; top:6%; padding:0 3%; font-size:9cqw; background:#431e26; color:var(--orange); letter-spacing:-.06em; }
  .sleeve small { position:absolute; bottom:4%; right:5%; font:600 4cqw monospace; background:var(--orange); z-index:1; }
  .description p { font-size:clamp(1.55rem,3vw,3rem); line-height:1.1; font-weight:700; letter-spacing:-.05em; margin:0; }
  .description .muted { font-size:1.35rem; line-height:1.3; }
  .what { display:block; font:600 .8rem monospace; text-transform:uppercase; letter-spacing:.12em; color:var(--accent); margin-bottom:.5rem; }
  .controls { justify-content:center; margin-block:1.25rem; }
  .controls button { width:46px; height:46px; border-radius:50%; display:grid; place-content:center; }
  .controls .primary { color:var(--background); background:var(--accent); width:56px; height:56px; }
  label { display:flex; align-items:center; gap:.75rem; font-size:.875rem; white-space:nowrap; margin-top:.75rem; }
  input { flex:1; padding:0; }
  .muted,label { color:var(--muted); }
  .small { font-size:.82rem; text-align:center; }
  @media(max-width:900px) {
    .console,.console.wide { display:flex; flex-direction:column; gap:1.25rem; margin:1.5rem auto; }
    .board,.state { width:100%; min-width:0; }
    .state { display:grid; grid-template-columns:7rem 1fr; align-items:center; gap:.5rem; }
    .album { width:4.5rem; margin:0; }
    .controls,label { grid-column:1/-1; margin:0; }
    .description .muted { font-size:1.05rem; }
  }
</style>
