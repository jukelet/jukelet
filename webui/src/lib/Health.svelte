<script lang="ts">
  // What needs someone's attention on the node, in words for the household (F-PLG-4): a plugin instance that stopped
  // working, with a way to try it again; what the node remembers, found damaged and replaced as it started, with a
  // way to remove the notice; and the copies of it that the node cannot make. With nothing to say, nothing is shown:
  // the page knows of nothing that is wrong. The node is asked again every `every` milliseconds, and after each action.
  // A button does nothing more while what it asked runs; what the node did not do is said in the household's words.
  // The buttons are offered to a caller that may administer the node, which alone may use them; anyone else is told
  // who can.
  import { tick } from "svelte";
  import * as api from "./api";
  import type { Described, FailedInstance } from "./api";
  import type { Told } from "./health";
  import { copySays, instanceSays, instanceTitle, needsAttention, refusalSays, replacedSays } from "./health";

  interface Props {
    /** How often the node is asked again, in milliseconds. */
    every?: number;
    /** Whether the caller may administer the node: try an instance again, and remove the notice of a repair. */
    administers?: boolean;
  }

  let { every = 15_000, administers = false }: Props = $props();

  /** How long after "Try again" the node is asked again: it makes the instance anew at its next step. */
  const AFTER_RESTART = 2_000;

  let node: Described | undefined = $state();
  let told: Told | undefined = $state();
  /** What runs now, by the action's key: its button does nothing until it is done and the node was read again. */
  let running: Record<string, true> = $state({});
  let box: HTMLElement | undefined = $state();
  let soon: ReturnType<typeof setTimeout> | undefined;

  const failed = $derived(node?.failed ?? []);
  const replaced = $derived(node?.["state-replaced"] ?? undefined);
  const copies = $derived(node?.["snapshots-failed"] ?? []);

  function read(): Promise<void> {
    // A node that does not answer is said by the page's own status line; what was shown stays until it answers.
    return api.overview().then(
      (answer) => {
        node = answer;
      },
      () => {},
    );
  }

  $effect(() => {
    read();
    // News, as that an instance works again already, is said until the node is next asked by itself; a problem stays
    // until the next action.
    const timer = setInterval(() => {
      if (told && !told.alert) {
        told = undefined;
      }
      read();
    }, every);
    return () => {
      clearInterval(timer);
      clearTimeout(soon);
    };
  });

  /** Asks the node for `asked` under `key`, unless that runs already, and reads it again; whether it was done. */
  async function act(key: string, asked: "restart" | "clear", doing: () => Promise<void>): Promise<boolean> {
    if (running[key]) {
      return false;
    }
    running[key] = true;
    told = undefined;
    let done = false;
    try {
      await doing();
      done = true;
    } catch (error) {
      told = refusalSays(asked, error);
    }
    await read();
    delete running[key];
    return done;
  }

  async function restart(instance: FailedInstance): Promise<void> {
    if (await act(`restart ${named(instance)}`, "restart", () => api.restartPlugin(instance))) {
      // The node makes it anew at its next step: the page asks again once that is done.
      clearTimeout(soon);
      soon = setTimeout(read, AFTER_RESTART);
    }
  }

  async function clear(): Promise<void> {
    if (!(await act("clear", "clear", api.clearStateReplaced)) || replaced) {
      return;
    }
    // Its notice is gone with the button that had the focus: the focus goes to the next notice, to the box, or, when
    // nothing else needs attention, to the page's heading.
    await tick();
    const inside = box?.isConnected ? box : undefined;
    const next =
      inside?.querySelector<HTMLElement>("#health-copies") ??
      inside?.querySelector<HTMLElement>("#health-title") ??
      document.querySelector<HTMLElement>("h1");
    next?.focus();
  }

  const named = (instance: FailedInstance): string => `${instance.kind} ${instance.station ?? ""} ${instance.name}`;
  const busy = (key: string): boolean => running[key] === true;
</script>

{#if needsAttention(node) || told}
  <section class="health" aria-labelledby="health-title" bind:this={box}>
    <h2 id="health-title" tabindex="-1">Needs attention</h2>

    {#each failed as instance (named(instance))}
      <article>
        <h3>{instanceTitle(instance)}</h3>
        <p>{instanceSays(instance, administers)} If it keeps stopping, tell whoever set up the jukebox.</p>
        <details>
          <summary>Details</summary>
          <p class="said">Plugin “{instance.plugin}”: {instance.failure}</p>
        </details>
        {#if administers}
          <button
            type="button"
            onclick={() => restart(instance)}
            aria-label="Try again: {instanceTitle(instance)}"
            aria-disabled={busy(`restart ${named(instance)}`)}
          >
            Try again
          </button>
        {/if}
      </article>
    {/each}

    {#if replaced}
      <article>
        <h3>Jukelet repaired what it remembers</h3>
        <p>
          {replacedSays(replaced)} PINs, passwords and sign-ins to services are not affected. Nothing needs to be done;
          Jukelet keeps the damaged data in case someone wants to look at it.
          {#if !administers}Whoever looks after Jukelet can remove this notice.{/if}
        </p>
        <details>
          <summary>Details</summary>
          <p class="said">What the check found: {replaced.damage}</p>
        </details>
        {#if administers}
          <button type="button" onclick={clear} aria-disabled={busy("clear")}>Remove notice</button>
        {/if}
      </article>
    {/if}

    {#if copies.length > 0}
      <article>
        <h3 id="health-copies" tabindex="-1">Jukelet cannot make copies of what it remembers</h3>
        {#each copies as copy (copy.kind)}
          <p>{copySays(copy)}</p>
        {/each}
        <p>Jukelet keeps trying by itself. If this stays, tell whoever set up the jukebox: the disk may be full.</p>
        <details>
          <summary>Details</summary>
          {#each copies as copy (copy.kind)}
            <p class="said">{copy.reason}</p>
          {/each}
        </details>
      </article>
    {/if}

    {#if told}
      <div class="told" role={told.alert ? "alert" : "status"}>
        <p>{told.says}</p>
        {#if told.details}
          <details>
            <summary>Details</summary>
            <p class="said">{told.details}</p>
          </details>
        {/if}
      </div>
    {/if}
  </section>
{/if}

<style>
  .health {
    margin-bottom: 1rem;
    padding: 0.5rem 1rem 0.75rem;
    background: var(--surface);
    border-left: 0.25rem solid var(--accent);
    border-radius: 0.6rem;
  }

  h2 {
    margin: 0.25rem 0 0.5rem;
    font-size: 1rem;
  }

  article {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 0.25rem 0.75rem;
    align-items: start;
    padding: 0.5rem 0;
  }

  article + article {
    border-top: 1px solid var(--background);
  }

  h3 {
    grid-column: 1;
    margin: 0;
    font-size: 0.95rem;
  }

  p,
  details {
    grid-column: 1;
    margin: 0;
  }

  summary {
    color: var(--muted);
    font-size: 0.85rem;
    cursor: pointer;
  }

  .said {
    color: var(--muted);
    font-size: 0.85rem;
    overflow-wrap: anywhere;
  }

  button {
    grid-column: 2;
    grid-row: 1 / span 2;
    padding: 0.35rem 0.7rem;
    font: inherit;
    color: var(--text);
    background: var(--background);
    border: 1px solid var(--muted);
    border-radius: 0.4rem;
    cursor: pointer;
  }

  button[aria-disabled="true"] {
    cursor: progress;
    opacity: 0.6;
  }

  .told {
    margin-top: 0.5rem;
  }
</style>
