<script lang="ts">
  // The sound of the demo's simulated output: the page plays the address the node handed the output.
  import type { Now } from "./api";
  import { decide } from "./player";

  interface Props {
    now: Now | null;
    /** The tune came to its end. */
    onended: () => void;
  }

  let { now, onended }: Props = $props();

  let audio: HTMLAudioElement | undefined = $state();
  // Browsers do not let a page make sound before someone has used it.
  let blocked = $state(false);
  let before: Now | null = null;

  function play(): void {
    audio?.play().then(
      () => (blocked = false),
      (error: unknown) => (blocked = error instanceof DOMException && error.name === "NotAllowedError"),
    );
  }

  $effect(() => {
    const action = decide(before, now);
    before = now;
    if (!audio) {
      return;
    }
    if (action === "start" && now?.stream) {
      audio.src = now.stream;
      audio.currentTime = 0;
      play();
    } else if (action === "resume") {
      play();
    } else if (action === "pause") {
      audio.pause();
    } else if (action === "silence") {
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
      blocked = false;
    }
  });
</script>

<audio bind:this={audio} {onended} preload="auto"></audio>
{#if blocked}
  <button type="button" class="unblock" onclick={play}>Turn the sound on</button>
{/if}

<style>
  .unblock {
    font: inherit;
    padding: 0.4rem 0.9rem;
    border: 1px solid var(--accent);
    border-radius: 0.4rem;
    background: none;
    color: var(--accent);
    cursor: pointer;
  }
</style>
