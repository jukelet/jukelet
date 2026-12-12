// The page `/accounts/finish`, where the project's relay page sends a browser back from a service's sign-in with what
// the service answered: a code and the state, or the service's word for why it did not sign the account in. The page
// completes the sign-in with it (`account.sign-in.complete`), after the person signed in to Jukelet if they must.

import { ApiError, type CompleteSignIn } from "./api";

/** The path of the page. */
export const FINISH = "/accounts/finish";

/**
 * What the service sent back, if the page is `/accounts/finish`: the answer, or `incomplete` when the address lacks
 * the state or has neither a code nor an error, as when it was cut short while it was copied.
 */
export function answerAt(location: { pathname: string; search: string }): CompleteSignIn | "incomplete" | undefined {
  if (location.pathname !== FINISH) {
    return undefined;
  }
  const query = new URLSearchParams(location.search);
  const state = query.get("state");
  const code = query.get("code");
  const error = query.get("error");
  if (!state || (code === null) === (error === null)) {
    return "incomplete";
  }
  return code !== null ? { state, code } : { state, error };
}

/** What a person reads when the service did not sign the account in, for the service's word for why. */
export function serviceSaid(error: string): string {
  return error === "access_denied"
    ? "You did not agree at the service, so the account is not signed in."
    : `The service did not sign the account in (it said “${error}”).`;
}

/** What a person reads when the node did not complete a sign-in. */
export function notCompleted(error: unknown): string {
  if (!(error instanceof ApiError)) {
    return error instanceof Error ? error.message : String(error);
  }
  switch (error.reason) {
    case "not-begun":
      return (
        "This sign-in is over: it was finished already, it waited longer than ten minutes, or the node restarted. " +
        "Sign in again from the list below."
      );
    case "answered":
      return (
        "This sign-in was finished with another answer already. If the account is not signed in, sign in again " +
        "from the list below."
      );
    case "not-the-answer":
    case "malformed":
      return "The address the service sent back does not fit this sign-in. Sign in again from the list below.";
    case "refused-by-service":
      return `The service refused the sign-in: ${error.message}.`;
    default:
      return error.kind === "permission"
        ? "Only an administrator signs accounts in."
        : `The sign-in could not be completed: ${error.message}.`;
  }
}

/** What a person reads when the address they pasted did not finish a sign-in. */
export function notFinished(error: unknown): string {
  return error instanceof ApiError && error.reason === "not-the-answer"
    ? "That is not the address this sign-in waits for. After you agree at the service, copy the whole address from " +
        "the browser's address bar, and paste it again."
    : notCompleted(error);
}
