<script lang="ts">
  // Signing in with a name and a password (ADR 0023): the node sets the session's cookie, and answers whom it takes
  // the browser for from then on.
  import * as api from "./api";
  import type { Session } from "./api";

  interface Props {
    /** Called with the session once the user is signed in. */
    onsignedin: (session: Session) => void;
  }

  let { onsignedin }: Props = $props();

  let name = $state("");
  let password = $state("");
  let busy = $state(false);
  let problem: string | undefined = $state();

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    busy = true;
    problem = undefined;
    api.signIn(name.trim(), password).then(
      (session) => {
        password = "";
        onsignedin(session);
      },
      (error: unknown) => {
        busy = false;
        password = "";
        problem = error instanceof api.ApiError && error.reason === "sign-in-failed"
          ? "The name or the password is wrong."
          : error instanceof Error ? error.message : String(error);
      },
    );
  }
</script>

<form class="panel" onsubmit={submit} aria-labelledby="sign-in-title">
  <h2 id="sign-in-title">Sign in</h2>
  <label>
    Name
    <input bind:value={name} name="username" autocomplete="username" autocapitalize="none" spellcheck="false" required />
  </label>
  <label>
    Password
    <input bind:value={password} type="password" name="password" autocomplete="current-password" required />
  </label>
  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}
  <button type="submit" disabled={busy}>Sign in</button>
</form>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 1rem;
    background: var(--surface);
    border-radius: 0.6rem;
  }

  h2 {
    margin: 0;
    font-size: 1.15rem;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  input {
    font: inherit;
    padding: 0.4rem 0.5rem;
  }

  button {
    align-self: flex-start;
    font: inherit;
    padding: 0.4rem 1rem;
  }

  .problem {
    margin: 0;
    color: var(--text);
    font-weight: 600;
  }
</style>
