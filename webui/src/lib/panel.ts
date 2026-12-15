import { onDestroy } from "svelte";
import { ApiError } from "./api";
import { t } from "./i18n.svelte";

/** Keep the node's diagnostic (including the document location) beside a localized summary. */
export function diagnostic(error:unknown):string {
  if (!(error instanceof ApiError)) return t("failed");
  const key = "error-" + (error.reason === "sign-in-needed" ? error.reason : error.kind);
  const summary = t(key);
  return [summary === key ? error.kind : summary,error.message,error.reason].filter(Boolean).join(" · ");
}

export function lifetime() {
  const controller = new AbortController();
  onDestroy(() => controller.abort());
  return controller.signal;
}
