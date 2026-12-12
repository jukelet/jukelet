<script lang="ts">
  // The people who sign in to this Jukelet, for an administrator: who they are and in what role, a new one with a
  // first password, another role, a new password, or none of them any more. The node keeps one administrator at
  // least, and says so when a change would leave it without.
  import { onMount } from "svelte";
  import * as api from "./api";
  import Password from "./Password.svelte";

  interface Props {
    /** The signed-in user's name; none for a caller of the node's own machine. */
    me?: string;
  }

  let { me }: Props = $props();

  const ROLES: { role: api.Role; name: string }[] = [
    { role: "administrator", name: "Administrator" },
    { role: "member", name: "Member" },
    { role: "guest", name: "Guest" },
  ];

  let users: api.User[] = $state([]);
  let problem: string | undefined = $state();
  let said: string | undefined = $state();
  // The user whose password is being set, and the one whose removal waits to be confirmed.
  let setting: string | undefined = $state();
  let removing: string | undefined = $state();

  let name = $state("");
  let role: api.Role = $state("member");
  let password = $state("");
  let again = $state("");
  let adding = $state(false);
  let addProblem: string | undefined = $state();

  const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

  function read(): void {
    api.users().then((found) => {
      users = found;
    }, (error: unknown) => (problem = message(error)));
  }

  onMount(read);

  function done(text: string): void {
    problem = undefined;
    said = text;
    read();
  }

  function add(event: SubmitEvent): void {
    event.preventDefault();
    addProblem = undefined;
    said = undefined;
    if (password !== again) {
      addProblem = "The two passwords differ.";
      return;
    }
    adding = true;
    const added = name.trim();
    api.createUser(added, role, password).then(
      () => {
        adding = false;
        name = password = again = "";
        role = "member";
        done(`${added} can sign in now.`);
      },
      (error: unknown) => {
        adding = false;
        addProblem = message(error);
      },
    );
  }

  /** Gives a user the role its list chose; one the node refuses goes back to the role the user has. */
  function changeRole(user: api.User, select: HTMLSelectElement): void {
    const next = select.value as api.Role;
    said = undefined;
    api.setRole(user.name, next).then(
      () => done(`${user.name} is ${ROLES.find((each) => each.role === next)?.name.toLowerCase()} now.`),
      (error: unknown) => {
        problem = message(error);
        select.value = user.role;
      },
    );
  }

  function remove(user: api.User): void {
    said = undefined;
    removing = undefined;
    api.removeUser(user.name).then(
      () => done(`${user.name} is removed and signed out everywhere.`),
      (error: unknown) => (problem = message(error)),
    );
  }
</script>

<section aria-labelledby="people-title">
  <h2 id="people-title">People</h2>
  <p class="muted">
    An administrator changes everything here. A member plays, edits screens, cards and limits, and uses its own
    profiles. A guest only plays.
  </p>

  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}
  {#if said}
    <p class="said" role="status">{said}</p>
  {/if}

  <ul class="panel">
    {#each users as user (user.name)}
      <li>
        <div class="user">
          <span class="name">{user.name}{user.name === me ? " (you)" : ""}</span>
          <label>
            <span class="hidden">Role of {user.name}</span>
            <select value={user.role} onchange={(event) => changeRole(user, event.currentTarget)}>
              {#each ROLES as each (each.role)}
                <option value={each.role}>{each.name}</option>
              {/each}
            </select>
          </label>
          <button
            type="button"
            aria-expanded={setting === user.name}
            onclick={() => (setting = setting === user.name ? undefined : user.name)}
          >
            {user.name === me ? "Change your password" : "Set a password"}
          </button>
          {#if removing === user.name}
            <span class="confirm">
              <span>Remove {user.name}?</span>
              <button type="button" onclick={() => remove(user)}>Remove</button>
              <button type="button" onclick={() => (removing = undefined)}>Keep</button>
            </span>
          {:else}
            <button type="button" onclick={() => (removing = user.name)} aria-label={`Remove ${user.name}`}>
              Remove
            </button>
          {/if}
        </div>
        {#if setting === user.name}
          <div class="password">
            <Password name={user.name} own={user.name === me} />
          </div>
        {/if}
      </li>
    {/each}
  </ul>

  <form class="panel" onsubmit={add} aria-labelledby="add-title">
    <h3 id="add-title">Add someone</h3>
    <label>
      Name
      <input
        bind:value={name}
        autocomplete="off"
        autocapitalize="none"
        spellcheck="false"
        aria-describedby="name-rule"
        required
      />
      <span id="name-rule" class="muted small">Lower-case letters, digits and hyphens, starting with a letter.</span>
    </label>
    <label>
      Role
      <select bind:value={role}>
        {#each ROLES as each (each.role)}
          <option value={each.role}>{each.name}</option>
        {/each}
      </select>
    </label>
    <label>
      Password
      <input bind:value={password} type="password" autocomplete="new-password" minlength="8" maxlength="128" required />
    </label>
    <label>
      Password again
      <input bind:value={again} type="password" autocomplete="new-password" required />
    </label>
    {#if addProblem}
      <p class="problem" role="alert">{addProblem}</p>
    {/if}
    <button type="submit" disabled={adding}>Add</button>
  </form>
</section>

<style>
  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.25rem;
  }

  h3 {
    margin: 0;
    font-size: 1.05rem;
  }

  .panel {
    margin: 1rem 0 0;
    padding: 1rem;
    background: var(--surface);
    border-radius: 0.6rem;
  }

  ul {
    list-style: none;
  }

  li + li {
    margin-top: 0.75rem;
    padding-top: 0.75rem;
    border-top: 1px solid var(--background);
  }

  .user {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 0.75rem;
  }

  .name {
    flex: 1;
    font-weight: 600;
  }

  .confirm {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .password {
    margin-top: 0.75rem;
  }

  form {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  form label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  input,
  select,
  button {
    font: inherit;
    padding: 0.3rem 0.6rem;
  }

  form button {
    align-self: flex-start;
  }

  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .problem {
    font-weight: 600;
  }

  p {
    margin: 0.25rem 0;
  }

  .muted {
    color: var(--muted);
  }

  .small {
    font-size: 0.85rem;
  }
</style>
