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
  let { operations = [] }: { operations?: string[] } = $props();
  let choices = $state<{name:string; output:string}[]>([]);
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
        station.surfaces.map(name => ({name, output: station.output})));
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
  {#if shown}
    <Surface {shown} onpress={press} />
  {/if}

  <section class="state" aria-live="polite">
    {#if playing?.now}
      <p><span class="what">{t(playing.now.state)}</span> {playing.now.title}</p>
    {:else}
      <p class="muted">{t("idle")}</p>
    {/if}
    {#if playing?.now}
      <div class="controls">
        {#each (["previous", playing.now.state === "paused" ? "resume" : "pause", "next", "stop"] as const) as action}
          {#if operations.includes("playback." + action)}
            <button onclick={() => control(action)}>{t(action)}</button>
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
  .state {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    min-height: 3rem;
    margin-top: 1rem;
    padding: 0.25rem 1rem;
    background: var(--surface);
    border-radius: 0.6rem;
  }

  .what {
    color: var(--accent);
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
  }

  .small {
    font-size: 0.85rem;
  }
</style>
