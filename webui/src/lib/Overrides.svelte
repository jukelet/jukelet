<script lang="ts">
  // What the household's documents override of the packs and the defaults (S-25). The list says for each value
  // where the pack or the default says it, so that the household knows what it changed of them, and can take the
  // override back: the value is taken out of its document, and what the pack says shows again.
  import * as api from "./api";
  import type { Override } from "./api";

  interface Props {
    /** Changes whenever the node may have changed its configuration; the list is read again then. */
    version?: number;
  }

  let { version = 0 }: Props = $props();

  let overrides: Override[] = $state([]);
  let problem: string | undefined = $state();

  function read(): void {
    api.overrides().then(
      (found) => {
        overrides = found;
        problem = undefined;
      },
      (error: unknown) => {
        overrides = [];
        // A node without the household's documents has nothing to list, and that is no problem of this page.
        const expected = error instanceof api.ApiError && error.reason === "no-configuration-files";
        problem = expected ? undefined : error instanceof Error ? error.message : String(error);
      },
    );
  }

  $effect(() => {
    void version;
    read();
  });

  function drop(override: Override): void {
    problem = undefined;
    api.change([{ drop: { path: override.path } }]).then(read, (error: unknown) => {
      problem = error instanceof Error ? error.message : String(error);
    });
  }

  const written = (value: unknown): string => (typeof value === "string" ? value : JSON.stringify(value));

  function says(override: Override): string {
    switch (override.effect) {
      case "adds":
        return `added: ${written(override.after)}`;
      case "changes":
        return `${written(override.before)} → ${written(override.after)}`;
      case "removes":
        return `removed: ${written(override.before)}`;
      case "changes-nothing":
        return `${written(override.after)}, as the configuration says already`;
      default:
        return "removes what is not there";
    }
  }

  function where(override: Override): string | undefined {
    const place = override.defined;
    if (!place) {
      return undefined;
    }
    const line = place.line ? `, line ${place.line}` : "";
    return place.layer === "files"
      ? `Defined in the file ${place.document}${line}; that file is not changed.`
      : `Defined in the ${place.layer} of this Jukelet.`;
  }
</script>

{#if overrides.length > 0 || problem}
  <section class="overrides" aria-labelledby="overrides-title">
    <h2 id="overrides-title">Changed here</h2>
    <ul>
      {#each overrides as override, index (index)}
        <li>
          <p>
            <span class="path">{override.path.join(" › ")}</span>
            <span class="says">{says(override)}</span>
          </p>
          {#if where(override)}
            <p class="where">{where(override)}</p>
          {/if}
          <button type="button" onclick={() => drop(override)} aria-label="Take back {override.path.join(' ')}">
            Take back
          </button>
        </li>
      {/each}
    </ul>
    {#if problem}
      <p class="problem" role="alert">{problem}</p>
    {/if}
  </section>
{/if}

<style>
  .overrides {
    margin-top: 1rem;
    padding: 0.5rem 1rem 0.75rem;
    background: var(--surface);
    border-radius: 0.6rem;
  }

  h2 {
    margin: 0.25rem 0 0.5rem;
    font-size: 1rem;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 0 0.75rem;
    align-items: center;
    padding: 0.4rem 0;
  }

  li + li {
    border-top: 1px solid var(--background);
  }

  p {
    margin: 0;
  }

  .path {
    display: block;
    color: var(--muted);
    font-size: 0.85rem;
  }

  .where {
    grid-column: 1;
    color: var(--muted);
    font-size: 0.85rem;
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
