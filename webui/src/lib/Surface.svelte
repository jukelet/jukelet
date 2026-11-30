<script lang="ts">
  // A control surface in the browser: the keys of a device as buttons. The images are the tiles the node
  // rendered for the device, so the page looks as the device does (ADR 0022); the texts make the same keys
  // usable without the images.
  import { tileUrl, type Shown } from "./api";

  interface Props {
    shown: Shown;
    onpress: (key: number) => void;
  }

  let { shown, onpress }: Props = $props();
</script>

<div class="surface" style:--columns={shown.columns} role="group" aria-label="Control surface">
  {#each shown.keys as key, index (index)}
    <button
      type="button"
      class="key {key.live}"
      aria-label={key.text || "Empty key"}
      aria-busy={key.live === "starting" ? "true" : undefined}
      onclick={() => onpress(index)}
    >
      <img src={tileUrl(key.tile)} alt="" draggable="false" />
    </button>
  {/each}
</div>
{#if shown.pages > 1}
  <p class="page">Page {shown.page + 1} of {shown.pages}</p>
{/if}

<style>
  .surface {
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(0, 7.5rem));
    gap: 0.75rem;
    justify-content: center;
    padding: 1rem;
    background: #05070b;
    border-radius: 1rem;
  }

  .key {
    aspect-ratio: 1;
    padding: 0;
    border: 0;
    border-radius: 0.6rem;
    overflow: hidden;
    background: none;
    cursor: pointer;
  }

  .key:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }

  .key:active {
    transform: scale(0.96);
  }

  img {
    display: block;
    width: 100%;
    height: 100%;
  }

  .page {
    margin: 0.5rem 0 0;
    text-align: center;
    color: var(--muted);
    font-size: 0.9rem;
  }
</style>
