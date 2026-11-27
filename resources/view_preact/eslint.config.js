import js from "@eslint/js";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: ["ui", "node_modules"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  { files: ["dev/**/*.js"], languageOptions: { globals: globals.browser, sourceType: "script" } },
);
