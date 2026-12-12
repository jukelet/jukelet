// What the service of a plugin asks of a household before an account there can sign in: an app of the household's
// own, registered at the service with the address the service sends a sign-in back to. The node's page knows the
// services of the plugins that come with Jukelet; a source of another plugin shows its accounts without these steps.

export interface App {
  /** The service, as people call it. */
  service: string;
  /** Where the household registers its app. */
  dashboard: string;
  /** The address the app's settings name as where a sign-in comes back: the project's relay page. */
  redirect: string;
  /** Who may sign in with an app the service has not reviewed, for the steps to say. */
  listeners: string;
}

const APPS: Record<string, App> = {
  spotify: {
    service: "Spotify",
    dashboard: "https://developer.spotify.com/dashboard",
    redirect: "https://auth.jukelet.org/callback",
    listeners:
      "In the app's settings, add each other Spotify account that listens through the jukebox under its users, by " +
      "its name and e-mail address; the account that registered the app needs no entry. An app in development mode " +
      "takes up to five.",
  },
};

/** What the service of `plugin` asks, if the page knows it. */
export const appOf = (plugin: string): App | undefined => (Object.hasOwn(APPS, plugin) ? APPS[plugin] : undefined);
