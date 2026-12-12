/** 翻译可选语言：设置页与实时面板共用一份，免得两处列表慢慢走散。 */
export interface LanguageOption {
  code: string;
  label: string;
}

export const LANGUAGES: LanguageOption[] = [
  { code: "zh-CN", label: "简体中文" },
  { code: "zh-TW", label: "繁體中文" },
  { code: "yue", label: "粤语" },
  { code: "en", label: "English" },
  { code: "ja", label: "日本語" },
  { code: "ko", label: "한국어" },
  { code: "es", label: "Español" },
  { code: "fr", label: "Français" },
  { code: "de", label: "Deutsch" },
  { code: "pt", label: "Português" },
  { code: "ru", label: "Русский" },
  { code: "it", label: "Italiano" },
  { code: "nl", label: "Nederlands" },
  { code: "pl", label: "Polski" },
  { code: "tr", label: "Türkçe" },
  { code: "uk", label: "Українська" },
  { code: "ar", label: "العربية" },
  { code: "hi", label: "हिन्दी" },
  { code: "th", label: "ไทย" },
  { code: "vi", label: "Tiếng Việt" },
  { code: "id", label: "Bahasa Indonesia" },
];

export function languageLabel(code: string): string {
  return LANGUAGES.find((language) => language.code === code)?.label ?? code;
}

/** 同传的「对方语言」默认值：中文用户说英语，其它用户说简体中文。 */
export function counterpartLanguage(system: string): string {
  return system.startsWith("zh") ? "en" : "zh-CN";
}

/** 中文各变体算同一门口语，与后端 `translate::same_language` 保持一致。 */
export function sameSpokenLanguage(a: string, b: string): boolean {
  const base = (code: string) =>
    code.startsWith("zh") || code === "yue" ? "zh" : code.split("-")[0];
  return base(a) === base(b);
}
