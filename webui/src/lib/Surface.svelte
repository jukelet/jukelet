<script lang="ts" module>
  /** How long a key is held before its press is a long one, as the node has it when a household sets none. */
  export const LONG_PRESS_MS = 600;
  /** How long a click on a key with a double press waits for a second one, as the node has it by default. */
  export const DOUBLE_PRESS_MS = 300;
</script>

<script lang="ts">
  // A control surface in the browser: the keys of a device as buttons. The images are the tiles the node
  // rendered for the device, so the page looks as the device does (ADR 0022); the texts make the same keys
  // usable without the images.
  //
  // Gestures (F-ACT-7): a key held for LONG_PRESS_MS is a long press, sent while it is held, and the click that ends
  // it sends nothing more. On a key that does something of its own for a double press, a click waits DOUBLE_PRESS_MS
  // for a second one: two clicks are a double press, one is a press once the wait is over. Every other click is a
  // press at once. The page says which gesture it means, so the node acts at once.
  import { tileUrl, type Gesture, type Shown } from "./api";

  interface Props {
    shown: Shown;
    onpress: (key: number, gesture: Gesture) => void;
  }

  let { shown, onpress }: Props = $props();

  /** The key held down and its timer of a long press, and whether the long press was sent. */
  let held: { key: number; timer: ReturnType<typeof setTimeout>; sent: boolean } | undefined;
  /** The key whose click waits for a second one, and its timer. */
  let waiting: { key: number; timer: ReturnType<typeof setTimeout> } | undefined;

  function down(key: number): void {
    letGo();
    const timer = setTimeout(() => {
      if (held?.key === key) {
        held.sent = true;
        onpress(key, "long-press");
      }
    }, LONG_PRESS_MS);
    held = { key, timer, sent: false };
  }

  /** The finger left the key before a long press: no long press. */
  function letGo(): void {
    if (held && !held.sent) {
      clearTimeout(held.timer);
      held = undefined;
    }
  }

  function click(key: number): void {
    const long = held?.key === key && held.sent;
    if (held) {
      clearTimeout(held.timer);
      held = undefined;
    }
    if (long) {
      return;
    }
    if (waiting) {
      clearTimeout(waiting.timer);
      const first = waiting.key;
      waiting = undefined;
      if (first === key) {
        onpress(key, "double-press");
        return;
      }
      // A click on another key ends the wait of the first as a press, as on the device.
      onpress(first, "press");
    }
    if (shown.keys[key]?.["double-press"]) {
      const timer = setTimeout(() => {
        waiting = undefined;
        onpress(key, "press");
      }, DOUBLE_PRESS_MS);
      waiting = { key, timer };
      return;
    }
    onpress(key, "press");
  }
</script>

<div class="surface" style:--columns={shown.columns} role="group" aria-label="Control surface">
  {#each shown.keys as key, index (index)}
    <button
      type="button"
      class="key {key.live}"
      aria-label={key.text || "Empty key"}
      aria-busy={key.live === "starting" ? "true" : undefined}
      onpointerdown={() => down(index)}
      onpointerleave={letGo}
      onpointercancel={letGo}
      onclick={() => click(index)}
      oncontextmenu={(event) => event.preventDefault()}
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
    touch-action: manipulation;
    -webkit-touch-callout: none;
    user-select: none;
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
