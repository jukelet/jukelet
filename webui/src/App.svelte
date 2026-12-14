<script lang="ts">
  // The page of the node: whom the node takes the browser for decides what it shows. A node without users is set up
  // first; on the local network a person signs in; a signed-in person, or a browser of the node's own machine where
  // nobody needs to sign in, sees the jukebox, and an administrator also the accounts at music services and the people
  // who sign in. A signed-in person also sees what programs with a token ask a person to confirm. What needs someone's attention on the node is shown above each view. A service's sign-in comes back
  // to `/accounts/finish`, which completes it once an administrator is signed in: the address is kept until then.
  import { onMount } from "svelte";
  import NavIcon from "./lib/NavIcon.svelte";
  import Accounts from "./lib/Accounts.svelte";
  import Confirmations from "./lib/Confirmations.svelte";
  import * as api from "./lib/api";
  import type { Session } from "./lib/api";
  import { answerAt } from "./lib/finish";
  import Health from "./lib/Health.svelte";
  import Home from "./lib/Home.svelte";
  import Password from "./lib/Password.svelte";
  import People from "./lib/People.svelte";
  import Setup from "./lib/Setup.svelte";
  import SignIn from "./lib/SignIn.svelte";

  import { preferences, t } from "./lib/i18n.svelte";
  import Studio from "./lib/Studio.svelte";

  $effect(() => {
    document.documentElement.lang = preferences.language;
    document.documentElement.dataset.theme = preferences.theme;
    localStorage.setItem("language", preferences.language);
    localStorage.setItem("theme", preferences.theme);
  });

  import Tools from "./lib/Tools.svelte";
  type View = "tools" | "screens" | "history" | "jukebox" | "confirm" | "accounts" | "people" | "password";

  const VIEWS = ["#tools", "#screens", "#history", "#confirm", "#accounts", "#people", "#password"];
  const viewOf = (hash: string): View => (VIEWS.includes(hash) ? (hash.slice(1) as View) : "jukebox");

  let session: Session | undefined = $state();
  let problem: string | undefined = $state();
  // What a service sent back to `/accounts/finish`, until the page completes the sign-in with it.
  let answer = $state(answerAt(window.location));
  let preview = $state<Pick<api.Shown, "screen" | "columns"> & {empty?:number}>();
  let view: View = $state(answerAt(window.location) ? "accounts" : viewOf(window.location.hash));

  const administrator = $derived(
    session?.caller === "local" || (session?.caller === "user" && session.role === "administrator"),
  );

  const say = (error: unknown): void => {
    problem = error instanceof Error ? error.message : String(error);
  };

  onMount(() => {
    // A session that ended, as when its user was taken away or the password changed, brings the sign-in back; one
    // another tab signed in to is shown as it is.
    api.onSessionChanged((now) => {
      preview = undefined;
      session = now ?? { caller: "nobody", "setup-needed": session?.["setup-needed"] ?? false };
    });
    api.sessionStatus().then((found) => {
      session = found;
    }, say);
    const moved = (): void => {
      answer = undefined;
      view = viewOf(window.location.hash);
    };
    window.addEventListener("hashchange", moved);
    return () => {
      api.onSessionChanged(undefined);
      window.removeEventListener("hashchange", moved);
    };
  });

  // Once an administrator completes the sign-in, the address no longer holds the service's answer: a reload or the
  // browser's history does not bring it back.
  $effect(() => {
    if (answer && administrator) {
      window.history.replaceState(null, "", "/#accounts");
    }
  });

  function signedIn(next: Session): void {
    problem = undefined;
    preview = undefined;
    session = next;
    if (next.caller === "user" && !next.operations) {
      api.sessionStatus().then(found => { if (session?.user === next.user) session = found; }, say);
    }
  }

  function signOut(): void {
    problem = undefined;
    api.signOut().then(signedIn, say);
  }

  const views = $derived(
    [
      { view: "jukebox", name: "Jukebox", shown: true },
      { view: "screens", shown: session?.operations?.includes("config.get") && session.operations.includes("config.change") },
      { view: "tools", shown: session?.operations?.some(op => ["token.list","node.devices","statistics.listening"].includes(op)) },
      { view: "history", shown: session?.operations?.includes("config.history") },
      // Only a person signed in answers what a program with a token asks for.
      { view: "confirm", name: "To confirm", shown: session?.caller === "user" },
      { view: "accounts", name: "Accounts", shown: administrator },
      { view: "people", name: "People", shown: administrator },
      { view: "password", name: "Your password", shown: session?.caller === "user" && !administrator },
    ].filter((each) => each.shown),
  );
</script>

<main>
  <header>
    <!-- Focusable from the page's code, as where the focus goes when what had it is gone. -->
    <h1 tabindex="-1">Jukelet</h1>
    <div>
      <select aria-label="Language / Język" bind:value={preferences.language}>
        <option value="en">EN</option><option value="pl">PL</option>
      </select>
      <select aria-label={t("theme")} bind:value={preferences.theme}>
        {#each ["auto","light","dark"] as theme}<option value={theme}>{t(theme)}</option>{/each}
      </select>
    </div>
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
    {#if answer}
      <p class="notice" role="status">Sign in as an administrator to finish signing the account in.</p>
    {/if}
    <SignIn onsignedin={signedIn} />
  {:else if answer && !administrator}
    <p class="notice" role="alert">
      Only an administrator finishes signing an account in. Sign out, and sign in as an administrator.
    </p>
  {:else}
    {#if views.length > 1}
      <nav aria-label="Views">
        {#each views as each (each.view)}
          <a href={each.view === "jukebox" ? "#" : `#${each.view}`} aria-current={view === each.view ? "page" : undefined}>
            <NavIcon view={each.view} /> {t(each.view === "screens" ? "editor" : each.view)}
          </a>
        {/each}
      </nav>
    {/if}
    {#if problem}
      <p class="muted small" role="alert">{problem}</p>
    {/if}
    <Health administers={administrator} />
    {#if view === "confirm" && session.caller === "user"}
      <Confirmations />
    {:else if view === "accounts" && administrator}
      <Accounts {answer} />
    {:else if view === "people" && administrator}
      <People me={session.user ?? undefined} />
    {:else if view === "password" && session.user}
      <section aria-labelledby="password-title">
        <h2 id="password-title">Your password</h2>
        <Password name={session.user} own={true} />
      </section>
    {:else}
      {#if view === "tools" && views.some(v => v.view === view)}
        {#key session.user}<Tools operations={session.operations ?? []} />{/key}
      {:else if (view === "screens" || view === "history") && views.some(v => v.view === view)}
        {#key view}<Studio {preview} history={view === "history"} operations={session.operations ?? []} />{/key}
      {:else}
        <Home onshown={value => preview = value} operations={session.operations ?? []} />
      {/if}
    {/if}
  {/if}
</main>

<style>
  main {
    max-width: 82rem;
    margin: 0 auto;
    padding: 1.5rem 1.25rem;
  }

  header > div { display:flex; gap:.35rem; }
  header select { padding-inline:.5rem; font-size:.875rem; }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    margin: 0 0 1rem;
  }

  h1 {
    margin: 0;
    font-size: 2rem; letter-spacing: -.06em; text-transform: lowercase;
  }

  h1::before {
    content:""; display:inline-block; width:.82em; height:.82em; margin-right:.25em;
    border-radius:50%; background:radial-gradient(var(--text) 0 20%,var(--background) 22% 33%,var(--orange) 35%);
  }
  h1::after { content:"."; }
  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.25rem;
  }

  nav {
    display: flex;
    flex-wrap: wrap;
    width:fit-content; max-width:100%; box-sizing:border-box; gap:.2rem; background:var(--line); padding:.25rem; border-radius:1rem;
    margin: 0 0 1rem;
  }

  nav a {
    display:inline-flex;
    align-items:center;
    justify-content:center;
    gap:.45rem;
    text-decoration: none;
    padding:.75rem 1rem; font-weight:600; color:var(--text); font-size:.9rem; border-radius:.8rem;

  }

  nav a[aria-current="page"] {
    color: var(--text);
    background:var(--surface); box-shadow:var(--shade);
  }

  @media(max-width: 640px) {
    main { padding:1rem; }
    header { gap:.4rem; }
    h1 { font-size:1.6rem; }
    nav { width:100%; }
    nav a { padding:.65rem .6rem; flex:auto; text-align:center; }
  }
  nav a[aria-current="page"] :global(svg) { color:var(--accent); }
  @media(max-width:540px) {
    nav { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); }
    nav a { flex-direction:column; gap:.2rem; font-size:.8rem; padding:.45rem .1rem; }
  }
  .who {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin: 0;
    color: var(--muted);
  }

  .notice {
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
  }

  .small {
    font-size: 0.85rem;
  }
</style>
