<script lang="ts">
  // The page of milestone M0: the node's control surface, to press, and what it plays, to hear.
  import { onMount } from "svelte";
  import * as api from "./lib/api";
  import type { Playing, Shown } from "./lib/api";
  import Overrides from "./lib/Overrides.svelte";
  import Player from "./lib/Player.svelte";
  import { follow, type Status } from "./lib/stream";
  import Surface from "./lib/Surface.svelte";

  let surface: string | undefined = $state();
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
    let close: (() => void) | undefined;
    let left = false;
    api.overview().then((node) => {
      if (left) {
        return;
      }
      // The first station that has a surface: the page shows that surface and follows the output its presses play
      // on. A node of before the stations were described names its one station's output.
      const station = (node["station-details"] ?? []).find((details) => details.surfaces.length > 0);
      surface = station ? station.surfaces[0] : node.surfaces[0];
      output = station ? station.output : node["default-output"];
      keeps = node["keeps-changes"] ?? false;
      if (!surface) {
        problem = "This node has no control surface to show.";
      }
      const topics: api.Topic[] = [{ topic: "playback", output }];
      if (surface) {
        topics.push({ topic: "surface", surface });
      }
      close = follow(topics, {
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
    }, say);
    return () => {
      left = true;
      close?.();
    };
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

  const states = { starting: "Starting", playing: "Playing", paused: "Paused" } as const;
</script>

<main>
  <h1>Jukelet</h1>

  {#if shown}
    <Surface {shown} onpress={press} />
  {/if}

  <section class="state" aria-live="polite">
    {#if playing?.now}
      <p><span class="what">{states[playing.now.state]}</span> {playing.now.title}</p>
    {:else}
      <p class="muted">Nothing is playing. Press a tile.</p>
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
</main>

<style>
  main {
    max-width: 34rem;
    margin: 0 auto;
    padding: 1.5rem 1.25rem;
  }

  h1 {
    margin: 0 0 1rem;
    font-size: 1.5rem;
  }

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
