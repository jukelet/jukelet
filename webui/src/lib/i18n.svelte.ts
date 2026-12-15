import { FluentBundle, FluentResource } from "@fluent/bundle";
import en from "./en.ftl?raw";
import pl from "./pl.ftl?raw";

export const bundles = [en, pl].map((source, i) => {
  const bundle = new FluentBundle(i ? "pl" : "en");
  const errors = bundle.addResource(new FluentResource(source));
  if (errors.length) throw errors[0];
  return bundle;
});
export const preferences = $state({
  language: localStorage.getItem("language") ?? (navigator.language.startsWith("pl") ? "pl" : "en"),
  theme: localStorage.getItem("theme") ?? "auto",
});
export function t(id: string) {
  const bundle = bundles[preferences.language === "pl" ? 1 : 0]!;
  const pattern = bundle.getMessage(id)?.value;
  return pattern ? bundle.formatPattern(pattern) : id;
}
