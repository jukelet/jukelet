<script lang="ts">
  // The setup of a node without users (ADR 0023): the setup code that the node printed where it was started, or
  // shows on its devices, proves that whoever enters it is in the household; with it, the first user, an
  // administrator, is made and signed in.
  import * as api from "./api";
  import type { Session } from "./api";

  interface Props {
    /** Called with the session of the new administrator. */
    onsetup: (session: Session) => void;
  }

  let { onsetup }: Props = $props();

  let code = $state("");
  let name = $state("");
  let password = $state("");
  let again = $state("");
  let busy = $state(false);
  let shown = $state(false);
  let problem: string | undefined = $state();

  const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

  function show(): void {
    problem = undefined;
    api.showSetupCode().then(
      () => (shown = true),
      (error: unknown) => (problem = message(error)),
    );
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    problem = undefined;
    if (password !== again) {
      problem = "The two passwords differ.";
      return;
    }
    busy = true;
    api.finishSetup(code.trim().toUpperCase(), name.trim(), password).then(onsetup, (error: unknown) => {
      busy = false;
      problem = error instanceof api.ApiError && error.reason === "setup-code-wrong"
        ? "That is not the setup code."
        : message(error);
    });
  }
</script>

<form class="panel" onsubmit={submit} aria-labelledby="setup-title">
  <h2 id="setup-title">Set up Jukelet</h2>
  <p>
    Nobody uses this Jukelet yet. Enter the setup code that it printed where it was started, and the name and the
    password of its first user, who looks after it.
  </p>
  <label>
    Setup code
    <input bind:value={code} name="code" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false"
      required />
  </label>
  <p class="small">
    <button type="button" onclick={show}>Show the code on the device</button>
    {#if shown}
      <span role="status">The code is on the device's keys now.</span>
    {/if}
  </p>
  <label>
    Name
    <input bind:value={name} name="username" autocomplete="username" autocapitalize="none" spellcheck="false" required />
  </label>
  <label>
    Password
    <input bind:value={password} type="password" name="password" autocomplete="new-password" required />
  </label>
  <label>
    Password again
    <input bind:value={again} type="password" name="password-again" autocomplete="new-password" required />
  </label>
  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}
  <button type="submit" disabled={busy}>Set up</button>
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

  p {
    margin: 0;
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

  .small {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.5rem 0.75rem;
    font-size: 0.9rem;
    color: var(--muted);
  }

  .problem {
    font-weight: 600;
  }
</style>
