<script lang="ts">
  // The accounts of the node's sources at their services, for an administrator: whether each is signed in, what the
  // node has to say about it, and a button that signs it in. The button opens the service's sign-in page; the service
  // sends the browser through the project's relay page back to `/accounts/finish` on this node, which completes the
  // sign-in here with what the service answered (`answer`).
  import { onMount } from "svelte";
  import * as api from "./api";
  import { notCompleted, serviceSaid } from "./finish";
  import Register from "./Register.svelte";
  import { appOf } from "./services";

  interface Props {
    /** What a service sent back to `/accounts/finish`, to complete; `incomplete` for an address that was cut short. */
    answer?: api.CompleteSignIn | "incomplete";
  }

  let { answer }: Props = $props();

  /** What became of a sign-in: under way or not, or done, for the account it names. */
  type Outcome = { done: false; text: string } | { done: true; source: string; account: string; who?: string | null };

  let sources: api.Source[] = $state([]);
  let notices: api.Notice[] = $state([]);
  let keeps = $state(false);
  let read = $state(false);
  let problem: string | undefined = $state();
  let outcome: Outcome | undefined = $state();
  let beginning: string | undefined = $state();
  let left = false;

  const say = (error: unknown): void => {
    problem = error instanceof Error ? error.message : String(error);
  };

  function readAll(): void {
    Promise.all([api.overview(), api.notices()]).then(([node, found]) => {
      sources = node.sources ?? [];
      keeps = node["keeps-changes"] ?? false;
      notices = found;
      read = true;
    }, say);
  }

  const labelOf = (source: string, account: string): string =>
    sources.find((each) => each.source === source)?.accounts.find((each) => each.account === account)?.label ??
    account;

  // The account's label is looked up as the outcome is shown, so that a sign-in completed before the accounts were
  // read is named by its label once they are.
  const outcomeText = $derived.by(() => {
    if (outcome === undefined || !outcome.done) {
      return outcome?.text;
    }
    const who = outcome.who ? ` as ${outcome.who}` : "";
    const label = labelOf(outcome.source, outcome.account);
    return `The account “${label}” of the source ${outcome.source} is signed in${who}.`;
  });

  const pause = (milliseconds: number) => new Promise((done) => setTimeout(done, milliseconds));

  /**
   * Completes the sign-in with what the service sent back. The node asks the service for the account's tokens while
   * the page waits; when the service is slow it answers that the sign-in is under way, and the page asks again.
   */
  async function complete(brought: api.CompleteSignIn | "incomplete"): Promise<void> {
    if (brought === "incomplete") {
      outcome = {
        done: false,
        text: "The address the service sent back is incomplete, so no account was signed in. Sign in again below.",
      };
      return;
    }
    outcome = { done: false, text: "Completing the sign-in…" };
    const started = Date.now();
    try {
      for (;;) {
        const completed = await api.completeSignIn(brought);
        if (left) {
          return;
        }
        if (completed.state === "signed-in") {
          outcome = { done: true, source: completed.source, account: completed.account, who: completed.who };
          break;
        }
        if (Date.now() - started > 60_000) {
          outcome = {
            done: false,
            text: "The service has not answered yet. The account shows as signed in once it does; look again in a minute.",
          };
          break;
        }
        await pause(1000);
      }
    } catch (error) {
      const refused = error instanceof api.ApiError && error.reason === "refused-by-service";
      outcome = { done: false, text: brought.error && refused ? serviceSaid(brought.error) : notCompleted(error) };
    }
    readAll();
  }

  onMount(() => {
    readAll();
    if (answer) {
      void complete(answer);
    }
    return () => {
      left = true;
    };
  });

  /** Begins a sign-in and opens the service's page, which sends the browser back to this node afterwards. */
  function begin(source: api.Source, account: api.Account): void {
    problem = undefined;
    outcome = undefined;
    beginning = `${source.source}/${account.account}`;
    api.beginSignIn(source.source, account.account, window.location.origin).then(
      (begun) => window.location.assign(begun.open),
      (error: unknown) => {
        beginning = undefined;
        say(error);
      },
    );
  }

  const noticesOf = (source: string, account: string): api.Notice[] =>
    notices.filter(
      (notice) => notice.source === source && notice.account === account && notice.kind !== "authorisation-needed",
    );

  // Notices about sign-ins the node keeps for accounts that the configuration no longer has.
  const others = $derived(
    notices.filter(
      (notice) =>
        !sources.some(
          (source) =>
            source.source === notice.source && source.accounts.some((account) => account.account === notice.account),
        ),
    ),
  );

  function noticeText(notice: api.Notice): string {
    if (notice.kind === "sign-in-ends-soon") {
      const when = notice.days === 0 ? "today" : notice.days === 1 ? "in a day" : `in ${notice.days} days`;
      return `The sign-in runs out ${when}: sign in again before then to keep its tiles playing.`;
    }
    return notice.message.charAt(0).toUpperCase() + notice.message.slice(1) + ".";
  }
</script>

<section aria-labelledby="accounts-title">
  <h2 id="accounts-title">Accounts</h2>
  <p class="muted">
    Music services that Jukelet plays from need an account signed in. Signing in opens the service's own page; after
    you agree there, it comes back here.
  </p>

  {#if outcome}
    <p class={["outcome", { done: outcome.done }]} role="status">{outcomeText}</p>
  {/if}
  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}

  {#if read && sources.length === 0}
    <p class="muted">No source of this Jukelet has accounts.</p>
  {/if}

  {#each sources as source (source.source)}
    {@const app = appOf(source.plugin)}
    <section class="panel" aria-labelledby={`source-${source.source}`}>
      <h3 id={`source-${source.source}`}>
        {source.source}
        {#if app}<span class="muted">· {app.service}</span>{/if}
      </h3>
      {#if app}
        <Register
          {app}
          source={source.source}
          {keeps}
          open={!source.accounts.some((account) => account["signed-in"])}
          onchanged={readAll}
        />
      {/if}
      <ul>
        {#each source.accounts as account (account.account)}
          <li>
            <div class="account">
              <span class="label">{account.label}</span>
              <span class={{ signed: account["signed-in"] }}>
                {account.known ? (account["signed-in"] ? "Signed in" : "Not signed in") : "Not one of the source's"}
              </span>
              <button
                type="button"
                onclick={() => begin(source, account)}
                disabled={!account.known || beginning !== undefined}
                aria-label={`Sign in ${account.label}`}
              >
                {account["signed-in"] ? "Sign in again" : "Sign in"}
              </button>
            </div>
            {#each noticesOf(source.source, account.account) as notice, index (index)}
              <p class="small muted">{noticeText(notice)}</p>
            {/each}
          </li>
        {/each}
      </ul>
    </section>
  {/each}

  {#if others.length > 0}
    <section class="panel" aria-labelledby="kept-title">
      <h3 id="kept-title">Kept sign-ins</h3>
      {#each others as notice, index (index)}
        <p class="small">{noticeText(notice)}</p>
      {/each}
    </section>
  {/if}
</section>

<style>
  section > section {
    margin-top: 1rem;
  }

  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.25rem;
  }

  h3 {
    margin: 0 0 0.5rem;
    font-size: 1.05rem;
  }

  .panel {
    padding: 1rem;
    background: var(--surface);
    border-radius: 0.6rem;
  }

  ul {
    margin: 0.75rem 0 0;
    padding: 0;
    list-style: none;
  }

  li + li {
    margin-top: 0.75rem;
  }

  .account {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.5rem 1rem;
  }

  .label {
    font-weight: 600;
  }

  .signed {
    color: var(--accent);
  }

  button {
    margin-left: auto;
    font: inherit;
    padding: 0.3rem 0.9rem;
  }

  .outcome,
  .problem {
    padding: 0.5rem 0.75rem;
    border-left: 0.25rem solid var(--muted);
    background: var(--surface);
  }

  .outcome.done {
    border-color: var(--accent);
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
