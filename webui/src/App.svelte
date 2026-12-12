<script lang="ts">
  // The page of the node: whom the node takes the browser for decides what it shows. A node without users is set up
  // first; on the local network a person signs in; a signed-in person, or a browser of the node's own machine where
  // nobody needs to sign in, sees the jukebox.
  import { onMount } from "svelte";
  import * as api from "./lib/api";
  import type { Session } from "./lib/api";
  import Health from "./lib/Health.svelte";
  import Home from "./lib/Home.svelte";
  import Setup from "./lib/Setup.svelte";
  import SignIn from "./lib/SignIn.svelte";

  let session: Session | undefined = $state();
  let problem: string | undefined = $state();

  const say = (error: unknown): void => {
    problem = error instanceof Error ? error.message : String(error);
  };

  onMount(() => {
    // A session that ended, as when its user was taken away or the password changed, brings the sign-in back; one
    // another tab signed in to is shown as it is.
    api.onSessionChanged((now) => {
      session = now ?? { caller: "nobody", "setup-needed": session?.["setup-needed"] ?? false };
    });
    api.sessionStatus().then((found) => {
      session = found;
    }, say);
    return () => api.onSessionChanged(undefined);
  });

  function signedIn(next: Session): void {
    problem = undefined;
    session = next;
  }

  function signOut(): void {
    problem = undefined;
    api.signOut().then(signedIn, say);
  }
</script>

<main>
  <header>
    <!-- Focusable from the page's code, as where the focus goes when what had it is gone. -->
    <h1 tabindex="-1">Jukelet</h1>
    {#if session?.caller === "user"}
      <p class="who">
        <span>Signed in as {session.user}</span>
        <button type="button" onclick={signOut}>Sign out</button>
      </p>
    {/if}
  </header>

  {#if session === undefined}
    <p class="muted small" role="status">{problem ?? "Connecting to the node…"}</p>
  {:else if session.caller === "nobody" && session["setup-needed"]}
    <Setup onsetup={signedIn} />
  {:else if session.caller === "nobody"}
    <SignIn onsignedin={signedIn} />
  {:else}
    {#if problem}
      <p class="muted small" role="alert">{problem}</p>
    {/if}
    <Health administers={session.caller === "local" || session.role === "administrator"} />
    <Home />
  {/if}
</main>

<style>
  main {
    max-width: 34rem;
    margin: 0 auto;
    padding: 1.5rem 1.25rem;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    margin: 0 0 1rem;
  }

  h1 {
    margin: 0;
    font-size: 1.5rem;
  }

  .who {
    display: flex;
    align-items: baseline;
    gap: 0.75rem;
    margin: 0;
    color: var(--muted);
  }

  .muted {
    color: var(--muted);
  }

  .small {
    font-size: 0.85rem;
  }
</style>
