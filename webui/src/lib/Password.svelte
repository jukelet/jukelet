<script lang="ts">
  // A new password for a user. A user who sets its own gives the one it has, so that whoever finds its browser
  // signed in cannot lock it out; an administrator who sets another user's gives none.
  import * as api from "./api";

  interface Props {
    name: string;
    /** Whether the user sets its own password. */
    own: boolean;
    /** Called once the node took the new password. */
    ondone?: () => void;
  }

  let { name, own, ondone }: Props = $props();

  let current = $state("");
  let password = $state("");
  let again = $state("");
  let busy = $state(false);
  let said: string | undefined = $state();
  let problem: string | undefined = $state();

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    said = undefined;
    problem = undefined;
    if (password !== again) {
      problem = "The two new passwords differ.";
      return;
    }
    busy = true;
    api.setPassword(name, password, own ? current : undefined).then(
      () => {
        busy = false;
        current = password = again = "";
        said = own ? "Your password is changed." : `The password of ${name} is changed; ${name} signs in again with it.`;
        ondone?.();
      },
      (error: unknown) => {
        busy = false;
        current = "";
        problem =
          error instanceof api.ApiError && error.reason === "current-password-wrong"
            ? "The current password is wrong."
            : error instanceof Error
              ? error.message
              : String(error);
      },
    );
  }
</script>

<form onsubmit={submit} aria-label={own ? "Your password" : `Password of ${name}`}>
  <input type="text" name="username" value={name} autocomplete="username" hidden readonly />
  {#if own}
    <label>
      Current password
      <input bind:value={current} type="password" autocomplete="current-password" required />
    </label>
  {/if}
  <label>
    New password
    <input bind:value={password} type="password" autocomplete="new-password" minlength="8" maxlength="128" required />
  </label>
  <label>
    New password again
    <input bind:value={again} type="password" autocomplete="new-password" required />
  </label>
  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}
  {#if said}
    <p role="status">{said}</p>
  {/if}
  <button type="submit" disabled={busy}>Set the password</button>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  input {
    font: inherit;
    padding: 0.3rem 0.5rem;
  }

  button {
    align-self: flex-start;
    font: inherit;
    padding: 0.3rem 0.9rem;
  }

  p {
    margin: 0;
  }

  .problem {
    font-weight: 600;
  }
</style>
