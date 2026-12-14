<script lang="ts">
  let {view}:{view:string} = $props();
</script>

<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor"
  stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  {#if view === "jukebox"}
    <circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="3"/>
    <path d="M5 12a7 7 0 0 1 7-7m7 7a7 7 0 0 1-7 7"/>
  {:else if view === "screens"}
    {#each [3,14] as x}{#each [3,14] as y}<rect {x} {y} width="7" height="7" rx="1.6"/>{/each}{/each}
  {:else if view === "tools"}
    <path d="M3 6h4m4 0h10M3 12h10m4 0h4M3 18h4m4 0h10"/>
    <circle cx="9" cy="6" r="2"/><circle cx="15" cy="12" r="2"/><circle cx="9" cy="18" r="2"/>
  {:else if view === "history"}
    <path d="M3 4v6h6M3 10a9 9 0 1 1 1 7m8-10v5l3 2"/>
  {:else if view === "people"}
    <circle cx="9" cy="8" r="4"/><path d="M2 21v-2a7 5 0 0 1 14 0v2M16 4a4 4 0 0 1 0 8m2 3q4 1 4 6"/>
  {:else if view === "accounts"}
    <path d="M9 17V5l12-2v12M9 9l12-2"/><ellipse cx="6" cy="17" rx="3" ry="3"/><circle cx="18" cy="15" r="3"/>
  {:else if view === "confirm"}
    <circle cx="12" cy="12" r="10"/><path d="m7 12 3 3 7-7"/>
  {:else}
    <rect x="4" y="10" width="16" height="11" rx="3"/><path d="M7 10V7a5 5 0 0 1 10 0v3m-5 5v2"/>
  {/if}
</svg>
