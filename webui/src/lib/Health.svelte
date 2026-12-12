<script lang="ts">
  // What needs someone's attention on the node, in words for the household (F-PLG-4): a plugin instance that stopped
  // working, with a way to try it again; what the node remembers, found damaged and replaced as it started, with a
  // way to remove the notice; and the copies of it that the node cannot make. With nothing to say, nothing is shown:
  // the page knows of nothing that is wrong. The node is asked again every `every` milliseconds, and after each action.
  import * as api from "./api";
  import type { Described, FailedInstance } from "./api";
  import { copySays, instanceSays, instanceTitle, needsAttention, replacedSays } from "./health";

  interface Props {
    /** How often the node is asked again, in milliseconds. */
    every?: number;
  }

  let { every = 15_000 }: Props = $props();

  /** How long after "Try again" the node is asked again: it makes the instance anew at its next step. */
  const AFTER_RESTART = 2_000;

  let node: Described | undefined = $state();
  let problem: string | undefined = $state();
  let soon: ReturnType<typeof setTimeout> | undefined;

  const failed = $derived(node?.failed ?? []);
  const replaced = $derived(node?.["state-replaced"] ?? undefined);
  const copies = $derived(node?.["snapshots-failed"] ?? []);

  function read(): void {
    // A node that does not answer is said by the page's own status line; what was shown stays until it answers.
    api.overview().then(
      (answer) => (node = answer),
      () => {},
    );
  }

  $effect(() => {
    read();
    const timer = setInterval(read, every);
    return () => {
      clearInterval(timer);
      clearTimeout(soon);
    };
  });

  function act(doing: Promise<void>, again = false): void {
    problem = undefined;
    doing.then(
      () => {
        read();
        if (again) {
          clearTimeout(soon);
          soon = setTimeout(read, AFTER_RESTART);
        }
      },
      (error: unknown) => {
        // An instance that came back by itself meanwhile is no problem: the list is read again without it.
        const back = error instanceof api.ApiError && error.reason === "not-failed";
        problem = back ? undefined : error instanceof Error ? error.message : String(error);
        read();
      },
    );
  }

  const named = (instance: FailedInstance): string => `${instance.kind} ${instance.station ?? ""} ${instance.name}`;
</script>

{#if needsAttention(node) || problem}
  <section class="health" aria-labelledby="health-title">
    <h2 id="health-title">Needs attention</h2>

    {#each failed as instance (named(instance))}
      <article>
        <h3>{instanceTitle(instance)}</h3>
        <p>{instanceSays(instance)} If it keeps stopping, tell whoever set up the jukebox.</p>
        <details>
          <summary>Details</summary>
          <p class="said">Plugin “{instance.plugin}”: {instance.failure}</p>
        </details>
        <button
          type="button"
          onclick={() => act(api.restartPlugin(instance), true)}
          aria-label="Try again: {instanceTitle(instance)}"
        >
          Try again
        </button>
      </article>
    {/each}

    {#if replaced}
      <article>
        <h3>Jukelet repaired what it remembers</h3>
        <p>
          {replacedSays(replaced)} PINs, passwords and sign-ins to services are not affected. Nothing needs to be done;
          Jukelet keeps the damaged data in case someone wants to look at it.
        </p>
        <details>
          <summary>Details</summary>
          <p class="said">What the check found: {replaced.damage}</p>
        </details>
        <button type="button" onclick={() => act(api.clearStateReplaced())}>Remove notice</button>
      </article>
    {/if}

    {#if copies.length > 0}
      <article>
        <h3>Jukelet cannot make copies of what it remembers</h3>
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

    {#if problem}
      <p class="problem" role="alert">{problem}</p>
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

  .problem {
    margin-top: 0.5rem;
  }
</style>
