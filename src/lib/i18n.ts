// Interface language. The English text in the source is the key: `t("Open mailbox")`
// returns the Italian from `i18n.it.ts` when Italian is on, and the English otherwise,
// so a string nobody has translated yet still reads correctly. `{name}` placeholders
// are filled from `vars`.
//
// Changing the language remounts the window (see App.tsx), so components call `t`
// during render and never need to subscribe to anything.

import { it } from "./i18n.it";

export type Lang = "en" | "it";
export type LangSetting = "system" | Lang;

let current: Lang = "en";

/// What "system" means here: the WebView reports the Windows display language.
export function systemLang(): Lang {
  const langs = navigator.languages?.length ? navigator.languages : [navigator.language];
  return langs.some((l) => l?.toLowerCase().startsWith("it")) ? "it" : "en";
}

export function resolveLang(setting: LangSetting | undefined): Lang {
  return setting === "it" || setting === "en" ? setting : systemLang();
}

export function setLang(lang: Lang) {
  current = lang;
  document.documentElement.lang = lang;
}

export function getLang(): Lang {
  return current;
}

export function t(text: string, vars?: Record<string, string | number>): string {
  let out = current === "it" ? (it[text] ?? text) : text;
  if (vars) out = out.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m));
  return out;
}

/// `t` for a word whose translation depends on where it stands: "Convert" is a verb on a
/// button and a noun in a job list. Looks up "context|text" first, then the plain text.
export function tc(context: string, text: string): string {
  return current === "it" ? (it[`${context}|${text}`] ?? it[text] ?? text) : text;
}

/// "1 message" / "3 messages", in either language.
export function plural(n: number, one: string, many: string, vars?: Record<string, string | number>): string {
  return t(n === 1 ? one : many, { n: n.toLocaleString(locale()), ...vars });
}

/// The locale for numbers and dates in the interface.
export function locale(): string {
  return current === "it" ? "it-IT" : "en-US";
}
