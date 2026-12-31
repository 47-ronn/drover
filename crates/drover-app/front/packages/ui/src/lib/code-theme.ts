const DROVER_CODE_SUPPORTED_LANGUAGES = [
  "bash",
  "css",
  "diff",
  "go",
  "html",
  "javascript",
  "json",
  "jsx",
  "markdown",
  "python",
  "sql",
  "toml",
  "tsx",
  "typescript",
  "yaml",
] as const;

export type DroverCodeLanguage = (typeof DROVER_CODE_SUPPORTED_LANGUAGES)[number];

const DROVER_CODE_LANGUAGE_ALIASES: Record<string, DroverCodeLanguage | ""> = {
  cjs: "javascript",
  js: "javascript",
  mjs: "javascript",
  md: "markdown",
  plain: "",
  plaintext: "",
  shell: "bash",
  sh: "bash",
  text: "",
  ts: "typescript",
  txt: "",
  yml: "yaml",
  zsh: "bash",
};

const DROVER_CODE_LANGUAGE_SET = new Set<string>(DROVER_CODE_SUPPORTED_LANGUAGES);

export const DROVER_CODE_THEMES = {
  light: "vitesse-light",
  dark: "vitesse-dark",
} as const;

export const DROVER_CODE_DEFAULT_THEME = "dark";

export type DroverCodeThemeName = (typeof DROVER_CODE_THEMES)[keyof typeof DROVER_CODE_THEMES];
export type CodeBlockResolvedTheme = keyof typeof DROVER_CODE_THEMES;
export type CodeBlockThemeMode = CodeBlockResolvedTheme | "auto";

export function normalizeDroverCodeLanguage(language?: string | null): DroverCodeLanguage | null {
  const rawLanguage =
    language
      ?.trim()
      .toLowerCase()
      .replace(/^language-/, "") ?? "";
  if (!rawLanguage) return null;

  const aliasedLanguage = DROVER_CODE_LANGUAGE_ALIASES[rawLanguage];
  if (aliasedLanguage !== undefined) {
    return aliasedLanguage === "" ? null : aliasedLanguage;
  }

  return DROVER_CODE_LANGUAGE_SET.has(rawLanguage) ? (rawLanguage as DroverCodeLanguage) : null;
}

export function resolveDroverCodeThemeName(theme: CodeBlockResolvedTheme): DroverCodeThemeName {
  return DROVER_CODE_THEMES[theme];
}

export { DROVER_CODE_SUPPORTED_LANGUAGES };
