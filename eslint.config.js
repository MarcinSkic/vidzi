import antfu from '@antfu/eslint-config'

export default antfu({
  // Rust (src-tauri/, checked by cargo fmt/clippy) and Claude docs: antfu would otherwise also
  // lint and reformat their JSON/TOML/YAML/Markdown files.
  ignores: [
    '.claude/**',
    'CLAUDE.md',
    'src-tauri/**',
  ],
  formatters: true,
  typescript: true,
  vue: true,
  rules: {
    'vue/first-attribute-linebreak': 'off',
  },
})
