<script lang="ts">
  // How a household registers its app at a service, step by step: the address to give as the app's Redirect URI,
  // which is the one the source uses, usually the project's relay page, and the app's Client ID, which the node keeps
  // as a setting of the source when it keeps changes of its configuration.
  import * as api from "./api";
  import { type App, RELAY } from "./services";

  interface Props {
    app: App;
    /** The source the app is for. */
    source: string;
    /** The address the source's service sends a sign-in back to, as the source says. */
    redirect: string;
    /** Whether the node keeps changes of its configuration, so that the Client ID can be given here. */
    keeps: boolean;
    /** Whether the steps are shown at first. */
    open?: boolean;
    /** Called once the node took a Client ID. */
    onchanged: () => void;
  }

  let { app, source, redirect, keeps, open = false, onchanged }: Props = $props();

  let address: HTMLInputElement | undefined = $state();
  let copied: string | undefined = $state();
  let clientId = $state("");
  let saving = $state(false);
  let saved: string | undefined = $state();

  /** Copies the address, or selects it for the person to copy where the browser lets the page copy nothing. */
  function copy(): void {
    const clipboard = navigator.clipboard as Clipboard | undefined;
    const selectIt = (): void => {
      address?.select();
      copied = "Press Ctrl+C, or ⌘C on a Mac, to copy it.";
    };
    if (!clipboard) {
      selectIt();
      return;
    }
    clipboard.writeText(redirect).then(() => (copied = "Copied."), selectIt);
  }

  function save(event: SubmitEvent): void {
    event.preventDefault();
    saving = true;
    saved = undefined;
    api.change([{ set: { path: ["sources", source, "settings", "client-id"], value: clientId.trim() } }]).then(
      () => {
        saving = false;
        saved = "Saved. The source uses the app from now on.";
        onchanged();
      },
      (error: unknown) => {
        saving = false;
        saved = error instanceof Error ? error.message : String(error);
      },
    );
  }
</script>

<details {open}>
  <summary>Register the app at {app.service}</summary>
  <ol>
    <li>
      Open <a href={app.dashboard} target="_blank" rel="noreferrer">{app.service}'s developer dashboard</a>, sign in,
      and create an app. Its name is what {app.service}'s sign-in page shows.
    </li>
    <li>
      <label for={`redirect-${source}`}>Give this address as its Redirect URI, exactly so:</label>
      <span class="copy">
        <input
          id={`redirect-${source}`}
          bind:this={address}
          value={redirect}
          readonly
          spellcheck="false"
          onfocus={(event) => event.currentTarget.select()}
        />
        <button type="button" onclick={copy}>Copy</button>
      </span>
      {#if copied}<span class="small muted" role="status">{copied}</span>{/if}
      <span class="small muted">
        {#if redirect === RELAY}
          It is Jukelet's page that sends you back to this Jukelet after you sign in; it keeps nothing.
        {:else}
          It is the address that the setting <code>redirect</code> of the source <code>{source}</code> names. After you
          agree at {app.service}, your browser ends there, and you paste the address it ended at into this page.
        {/if}
        If the form asks which API the app uses, it is the Web API.
      </span>
    </li>
    <li>
      {#if keeps}
        <form onsubmit={save}>
          <label>
            The app's settings show its Client ID. Give it here:
            <span class="copy">
              <input bind:value={clientId} name="client-id" autocomplete="off" spellcheck="false" required />
              <button type="submit" disabled={saving}>Save</button>
            </span>
          </label>
        </form>
        {#if saved}<span class="small" role="status">{saved}</span>{/if}
      {:else}
        The app's settings show its Client ID: write it into the configuration as the setting
        <code>client-id</code> of the source <code>{source}</code>.
      {/if}
    </li>
    <li>{app.listeners}</li>
  </ol>
</details>

<style>
  details {
    margin: 0.25rem 0 0.5rem;
  }

  summary {
    cursor: pointer;
    color: var(--accent);
  }

  ol {
    margin: 0.5rem 0 0;
    padding-left: 1.25rem;
  }

  li + li {
    margin-top: 0.5rem;
  }

  label,
  li > span {
    display: block;
  }

  .copy {
    display: flex;
    gap: 0.5rem;
    margin: 0.25rem 0;
  }

  input {
    flex: 1;
    min-width: 0;
    font: inherit;
    padding: 0.3rem 0.5rem;
  }

  button {
    font: inherit;
    padding: 0.3rem 0.9rem;
  }

  .muted {
    color: var(--muted);
  }

  .small {
    font-size: 0.85rem;
  }
</style>
