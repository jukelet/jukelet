/**
 * What a call held for a person gives, field by field, in the household's words: every field it sets, with its value,
 * and every field it takes away. It is rendered from the call's arguments themselves, not from a list of the fields a
 * command has, so that a field a command is given later is shown too, by its own name where it has no word here.
 */

/** The words for the fields of the commands, where a field's own name is not plain enough. */
const FIELDS: Record<string, string> = {
  "volume-max": "loudest volume",
  history: "keeps its history",
  statistics: "keeps statistics",
  return: "goes back to the station's profile",
  "after-inactivity": "after no one pressed a key for",
  "stay-while-own-session-plays": "waits while its own music plays",
  home: "home screen",
  screens: "screens",
  "item-type": "type of item",
  "at-least": "at least",
  "at-least-minutes": "at least minutes",
  "automatic-starts": "counts what starts by itself",
};

/** What the household reads for a field of a call. */
export const fieldName = (name: string): string => FIELDS[name] ?? name;

/** What is about the call itself, not about what it changes. */
const ABOUT_THE_CALL = new Set(["dry-run", "session", "description"]);

/** A value of an argument, in words: a text quoted, a yes or no, a list and a map spelt out. */
export function value(given: unknown): string {
  if (typeof given === "string") {
    return `“${given}”`;
  }
  if (typeof given === "number") {
    return String(given);
  }
  if (typeof given === "boolean") {
    return given ? "yes" : "no";
  }
  if (Array.isArray(given)) {
    return given.length === 0 ? "none" : given.map(value).join(", ");
  }
  if (given !== null && typeof given === "object") {
    const entries = Object.entries(given as Record<string, unknown>);
    const at = given as Record<string, unknown>;
    // An item at a source, as a tile's or a collection's is given.
    if (entries.length === 2 && typeof at.source === "string" && typeof at.path === "string") {
      return `“${at.path}” of ${at.source}`;
    }
    return entries.length === 0 ? "nothing" : `(${entries.map(([name, inner]) => fieldValue(name, inner)).join(", ")})`;
  }
  return "nothing";
}

/** A field and its value. */
function fieldValue(name: string, given: unknown): string {
  if (name === "volume-max" && typeof given === "number") {
    return `${fieldName(name)}: ${given}%`;
  }
  return `${fieldName(name)}: ${value(given)}`;
}

/**
 * The fields of `given` the sentence of the command does not say (`said`), each with its value, then the fields
 * `unset` takes away; empty where there are none. `with`, the values of a rule's template, is spelt out field by field.
 */
export function details(given: Record<string, unknown>, said: readonly string[]): string {
  const parts: string[] = [];
  for (const [name, inner] of Object.entries(given)) {
    if (ABOUT_THE_CALL.has(name) || said.includes(name) || name === "unset") {
      continue;
    }
    if (name === "with" && inner !== null && typeof inner === "object" && !Array.isArray(inner)) {
      for (const [parameter, set] of Object.entries(inner as Record<string, unknown>)) {
        parts.push(fieldValue(parameter, set));
      }
      continue;
    }
    parts.push(fieldValue(name, inner));
  }
  const unset = Array.isArray(given.unset) ? given.unset.map((name) => fieldName(String(name))) : [];
  if (unset.length > 0) {
    parts.push(`takes away: ${unset.join(", ")}`);
  }
  return parts.length === 0 ? "" : `: ${parts.join("; ")}`;
}
