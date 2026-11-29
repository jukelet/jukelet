<script lang="ts">
  // The first page of the WebUI. The virtual control surface and the state view of milestone M0 are built on
  // top of this skeleton.
  const node = window.location.host;
</script>

<main>
  <h1>Jukelet</h1>
  <p>This node is running at <code>{node}</code>.</p>
  <p class="muted">
    The page that shows the control surface is not built yet. Until then the node answers through its API at
    <code>/api/v1</code>.
  </p>
</main>

<style>
  main {
    max-width: 40rem;
    margin: 0 auto;
    padding: 2rem 1.25rem;
  }

  h1 {
    margin: 0 0 1rem;
    font-size: 1.75rem;
  }

  code {
    background: var(--surface);
    padding: 0.1em 0.35em;
    border-radius: 0.25rem;
  }

  .muted {
    color: var(--muted);
  }
</style>
