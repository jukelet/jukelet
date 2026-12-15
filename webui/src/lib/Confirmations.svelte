<script lang="ts">
  // What an assistant or another program with a token asked for, and that waits for a person: each in the household's
  // words, with exactly what was sent, to approve or deny. Nothing of it is done until someone approves it here; what
  // nobody answers ends by itself. The list is read again every few seconds, so that a new request shows up while the
  // page is open, and below it are those answered or ended lately.
  import { onMount } from "svelte";
  import * as api from "./api";
  import { details } from "./arguments";

  /** How often the list is read again, in milliseconds. */
  const EVERY = 5000;

  let all: api.Confirmation[] = $state([]);
  let read = $state(false);
  let problem: string | undefined = $state();
  let said: string | undefined = $state();
  // The confirmation being answered, so that its buttons are not pressed twice.
  let answering: string | undefined = $state();

  const pending = $derived(all.filter((each) => each.state === "pending"));
  const answered = $derived(all.filter((each) => each.state !== "pending").reverse());

  const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

  function refresh(): void {
    api.confirmations().then(
      (found) => {
        all = found;
        read = true;
      },
      (error: unknown) => (problem = message(error)),
    );
  }

  onMount(() => {
    refresh();
    const timer = setInterval(refresh, EVERY);
    return () => clearInterval(timer);
  });

  const text = (value: unknown): string | undefined =>
    typeof value === "string" || typeof value === "number" ? String(value) : undefined;

  const list = (value: unknown): string[] =>
    Array.isArray(value) ? value.map(text).filter((each): each is string => each !== undefined) : [];

  /** What a token's scope lets it do, in the household's words. */
  const SCOPES: Record<string, string> = {
    read: "see what was played",
    control: "control playback",
    administration: "change screens, cards and the jukebox's setup",
  };

  /** A gesture on a key, in the household's words. */
  const GESTURES: Record<string, string> = {
    press: "Press",
    "long-press": "Long-press",
    "double-press": "Double-press",
  };

  /** What kind of plugin a restart makes anew, in the household's words. */
  const KINDS: Record<string, string> = {
    source: "music source",
    output: "speaker",
    surface: "button deck",
    integration: "integration",
  };

  /** What a key's action or steps do, in the household's words, from `{ do, with }` or a list of such steps. */
  function actions(value: unknown): string {
    const steps = (Array.isArray(value) ? value : [value]).filter(
      (step): step is Record<string, unknown> => typeof step === "object" && step !== null,
    );
    const said = steps.map((step) => {
      const with_ = (step.with ?? {}) as Record<string, unknown>;
      switch (text(step.do)) {
        case "profile.switch":
          return `switch to the profile ${text(with_.profile) ?? "?"}`;
        case "mode.start":
          return `start the mode “${text(with_.mode) ?? "?"}”`;
        case "mode.stop":
          return "end the mode";
        case "http.request":
          return `send the request “${text(with_.request) ?? "?"}”`;
        default:
          return `do “${text(step.do) ?? "?"}”`;
      }
    });
    return `do this: ${said.length > 0 ? said.join(", then ") : "?"}`;
  }

  /** Where a behaviour is set, in the household's words. */
  function place(given: Record<string, unknown>): string {
    const at = [
      text(given.tile) ? `the tile “${text(given.tile)}”` : undefined,
      text(given.screen) ? `the screen “${text(given.screen)}”` : undefined,
      text(given.item) ? `the item ${text(given.item)}` : undefined,
      text(given["item-type"]) ? `every ${text(given["item-type"])}` : undefined,
    ].filter((each): each is string => each !== undefined);
    const profile = text(given.profile);
    if (at.length === 0) {
      return profile ? ` for ${profile}` : " for the whole household";
    }
    return ` on ${at.join(" of ")}${profile ? `, for ${profile}` : ""}`;
  }

  /** The built-in rule templates, in the household's words. */
  const RULE_TEMPLATES: Record<string, string> = {
    "daily-count-limit": "so many items a day",
    "daily-time-limit": "so many minutes a day",
    "quiet-hours": "quiet hours",
    "volume-ceiling-by-time": "a lower volume at some hours",
    schedule: "play at a time",
    "return-to-default-profile": "go back to a profile at a time",
    "sleep-timer": "sleep timer",
  };

  /** Whom a rule binds, as a call gives it. */
  function scope(given: Record<string, unknown>): string {
    const bound = given.scope;
    if (bound === undefined) {
      return "";
    }
    if (bound === "household") {
      return " for the whole household";
    }
    const [kind, key] = Object.entries((bound ?? {}) as Record<string, unknown>)[0] ?? ["?", "?"];
    return ` for the ${kind} ${text(key) ?? "?"}`;
  }

  /** The mode whose own rule a call changes. */
  const ofMode = (given: Record<string, unknown>): string => {
    const mode = text(given.mode);
    return mode ? ` of the mode “${mode}”` : "";
  };

  /** What a call would do, in the household's words. */
  function described(confirmation: api.Confirmation): string {
    const given = (confirmation.arguments ?? {}) as Record<string, unknown>;
    const field = (name: string): string => text(given[name]) ?? "?";
    // The fields a call sets that its sentence does not say, and those it takes away.
    const more = (...said: string[]): string => details(given, said);
    switch (confirmation.operation) {
      case "station.start-mode": {
        const until = text(given.until);
        const lasting = text(given.for);
        const end = until ? ` until ${until}` : lasting ? ` for ${lasting}` : "";
        return `Start the mode “${field("mode")}” on ${field("station")}${end}`;
      }
      case "station.stop-mode":
        return `End the mode on ${field("station")}`;
      case "counters.reset":
        return `Reset today's count of “${field("counter")}” for ${field("profile")}, so the limit allows more`;
      case "surface.press": {
        const gesture = GESTURES[text(given.gesture) ?? "press"] ?? "Press";
        return `${gesture} key ${field("key")} of ${field("surface")}, which starts or ends a mode`;
      }
      case "scene.run":
        return `Run the scene “${field("scene")}” on ${field("station")}`;
      case "history.delete": {
        const from = text(given.from);
        const to = text(given.to);
        const period =
          from && to ? ` from ${from} to ${to}` : from ? ` from ${from} on` : to ? ` up to ${to}` : ", all of it";
        return `Delete what ${field("profile")} listened to${period}`;
      }
      case "token.make": {
        const scopes = list(given.scopes).map((scope) => SCOPES[scope] ?? scope);
        const profiles = list(given.profiles);
        const may = scopes.length > 0 ? scopes.join(", ") : "?";
        const as = profiles.length > 0 ? `only as ${profiles.join(", ")}` : `as every profile ${confirmation.user} may`;
        const ends = confirmation["token-ends"];
        const lasting = ends ? `until ${day(ends)}` : `for ${text(given.days) ?? "90"} days`;
        return `Make a new token “${field("name")}” for ${confirmation.user}, which may ${may}, ${as}, ${lasting}`;
      }
      case "token.revoke":
        return `Revoke ${text(given.user) ?? confirmation.user}'s token “${field("name")}”`;
      case "user.remove":
        return `Remove ${field("name")}, who will no longer sign in`;
      case "user.set-role":
        return `Make ${field("name")} ${field("role")}`;
      case "account.sign-out":
        return `Sign the account “${field("account")}” of ${field("source")} out`;
      case "plugin.restart": {
        const kind = KINDS[text(given.kind) ?? ""] ?? "plugin";
        const station = text(given.station);
        return `Start the ${kind} “${field("name")}”${station ? ` of ${station}` : ""} anew`;
      }
      case "node.clear-state-replaced":
        return "Forget that the jukebox replaced its damaged memory";
      case "config.revert":
        return `Take back the change “${field("step")}” of the household's settings`;
      case "config.restore":
        return `Put the household's settings back as they were before the change “${field("before")}”`;
      case "config.undo": {
        const session = text(given.session);
        return `Take back ${confirmation.user}'s last change of the household's settings${
          session ? ` made in “${session}”` : ""
        }`;
      }
      case "config.change":
        return "Change the household's settings: rules, limits, modes, scenes or profiles";
      case "config.history-delete":
        return "Delete the history of the household's settings";
      case "screen.remove":
        return `Remove the screen “${field("screen")}” and its tiles`;
      case "tile.remove":
        return `Remove the tile “${field("tile")}” from the screen “${field("screen")}”`;
      case "tile.bind": {
        const gesture = GESTURES[text(given.gesture) ?? "press"] ?? "Press";
        return `${gesture} the tile “${field("tile")}” of the screen “${field("screen")}” to ${actions(given.action)}`;
      }
      case "tile.add": {
        const label = text(given.label);
        const action = (given.content as Record<string, unknown> | undefined)?.action;
        return `Add a tile${label ? ` “${label}”` : ""} to the screen “${field("screen")}”, which will ${actions(action)}`;
      }
      case "tile.update": {
        const action = (given.content as Record<string, unknown> | undefined)?.action;
        return `Change the tile “${field("tile")}” of the screen “${field("screen")}”, which will ${actions(action)}`;
      }
      case "tile.hide-for":
        return `Hide the tile “${field("tile")}” of the screen “${field("screen")}” from ${field("profile")}`;
      case "tile.show-for":
        return `Show the tile “${field("tile")}” of the screen “${field("screen")}” to ${field("profile")} again`;
      case "behaviour.set":
        return `Set “${field("behaviour")}” to ${JSON.stringify(given.value)}${place(given)}`;
      case "behaviour.clear":
        return `Take the value of “${field("behaviour")}” away${place(given)}`;
      // Each command of the profiles, items, collections and rules says, after what it acts on, every other field it
      // sets with its value and every field it takes away (`details`), so that a person confirms all it changes.
      case "profile.create":
        return `Make a new profile “${field("name")}”, whose home screen is “${field("home")}”${more(
          "name",
          "home",
        )}`;
      case "profile.update":
        return `Change the profile ${field("profile")}${more("profile")}`;
      case "profile.remove":
        return `Remove the profile ${field("profile")} and its own settings${more("profile")}; what it listened to is kept`;
      case "profile.attach-screen":
        return `Let ${field("profile")} see the screen “${field("screen")}”${more("profile", "screen")}`;
      case "profile.detach-screen":
        return `Take the screen “${field("screen")}” away from ${field("profile")}${more("profile", "screen")}`;
      case "profile.set-home":
        return `Make “${field("screen")}” the home screen of ${field("profile")}${more("profile", "screen")}`;
      case "item.update": {
        const forProfile = text(given.profile) ? `, for ${field("profile")}` : "";
        return `Change the item ${field("item")}${forProfile}${more("item", "profile")}`;
      }
      case "collection.create":
        return `Make a new collection “${field("name")}”${more("name")}`;
      case "collection.add":
        return `Add to the collection “${field("collection")}”${more("collection")}`;
      case "collection.remove-item":
        return `Take item ${field("position")} out of the collection “${field("collection")}”${more(
          "collection",
          "position",
        )}`;
      case "collection.move-item":
        return `Move item ${field("from")} of the collection “${field("collection")}” to ${field("to")}${more(
          "collection",
          "from",
          "to",
        )}`;
      case "collection.remove":
        return `Remove the collection “${field("collection")}”${more("collection")}`;
      case "rule.add": {
        const template = RULE_TEMPLATES[field("template")] ?? field("template");
        return `Add a rule “${template}”${scope(given)}${ofMode(given)}${more("template", "scope", "mode")}`;
      }
      case "rule.update": {
        const binds = given.scope === undefined ? "" : `, so it binds${scope(given)}`;
        return `Change the rule “${field("rule")}”${ofMode(given)}${binds}${more("rule", "mode", "scope")}`;
      }
      case "rule.remove":
        return `Remove the rule “${field("rule")}”${ofMode(given)}${more("rule", "mode")}`;
      default:
        return `Make “${confirmation.operation}”`;
    }
  }

  const who = (confirmation: api.Confirmation): string =>
    `Asked by ${confirmation.user}'s program “${confirmation.token}”`;

  /** The day of a time, as the browser's language writes it. */
  const day = (at: string): string =>
    new Date(at).toLocaleDateString([], { year: "numeric", month: "long", day: "numeric" });

  const time = (at: string): string => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

  const outcome = (confirmation: api.Confirmation): string => {
    const by = confirmation["decided-by"] ? ` by ${confirmation["decided-by"]}` : "";
    switch (confirmation.state) {
      case "done":
        return `Approved${by}, and done`;
      case "approved":
        return `Approved${by}, being done`;
      case "failed":
        return `Approved${by}, but not done: ${confirmation.error?.message ?? "the jukebox refused it"}`;
      case "denied":
        return `Denied${by}`;
      case "expired":
        return "Nobody answered in time, so it was not done";
      default:
        return "Waits";
    }
  };

  function answer(confirmation: api.Confirmation, yes: boolean): void {
    answering = confirmation.id;
    problem = said = undefined;
    const what = described(confirmation);
    (yes ? api.approve(confirmation.id) : api.deny(confirmation.id)).then(
      (now) => {
        answering = undefined;
        said = `${what}: ${outcome(now).toLowerCase()}.`;
        refresh();
      },
      (error: unknown) => {
        answering = undefined;
        problem = message(error);
        refresh();
      },
    );
  }
</script>

<section aria-labelledby="confirm-title">
  <h2 id="confirm-title">To confirm</h2>
  <p class="muted">
    An assistant or another program asks here for what a person decides: starting or ending a mode, lifting a limit,
    changing who may do what. Nothing is done until you approve it, and what nobody answers within 15 minutes is
    dropped.
  </p>

  {#if problem}
    <p class="problem" role="alert">{problem}</p>
  {/if}
  {#if said}
    <p class="said" role="status">{said}</p>
  {/if}

  {#if read && pending.length === 0}
    <p class="panel muted">Nothing waits for you.</p>
  {:else if pending.length > 0}
    <ul class="panel" aria-label="Waiting">
      {#each pending as confirmation (confirmation.id)}
        <li>
          <p class="what">{described(confirmation)}</p>
          <p class="muted small">{who(confirmation)}, waits until {time(confirmation.expires)}</p>
          <details>
            <summary class="small">Exactly what was asked</summary>
            <pre>{confirmation.operation} {JSON.stringify(confirmation.arguments, null, 2)}</pre>
          </details>
          <div class="answers">
            <button
              type="button"
              disabled={answering === confirmation.id}
              onclick={() => answer(confirmation, true)}
              aria-label={`Approve: ${described(confirmation)}`}>Approve</button
            >
            <button
              type="button"
              disabled={answering === confirmation.id}
              onclick={() => answer(confirmation, false)}
              aria-label={`Deny: ${described(confirmation)}`}>Deny</button
            >
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if answered.length > 0}
    <h3>Lately</h3>
    <ul class="panel" aria-label="Lately">
      {#each answered as confirmation (confirmation.id)}
        <li>
          <p class="what">{described(confirmation)}</p>
          <p class="muted small">{who(confirmation)}. {outcome(confirmation)}.</p>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.25rem;
  }

  h3 {
    margin: 1.25rem 0 0;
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

  p {
    margin: 0;
  }

  .what {
    font-weight: 600;
  }

  details {
    margin: 0.4rem 0 0;
  }

  pre {
    margin: 0.4rem 0 0;
    font-size: 0.8rem;
    white-space: pre-wrap;
    word-break: break-word;
  }

  .answers {
    display: flex;
    gap: 0.75rem;
    margin: 0.6rem 0 0;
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

  .problem {
    margin: 0.75rem 0 0;
    font-weight: 600;
  }

  .said {
    margin: 0.75rem 0 0;
  }
</style>
