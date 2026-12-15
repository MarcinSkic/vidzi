import antfu from '@antfu/eslint-config'

export default antfu({
  // C# reference implementation (VlcTracker.Service/ and its dotnet tool manifest), Rust
  // (src-tauri/, checked by cargo fmt/clippy) and Claude docs: antfu would otherwise also
  // lint and reformat their JSON/TOML/YAML/Markdown files.
  ignores: [
    '.claude/**',
    'CLAUDE.md',
    'VlcTracker.Service/**',
    '.config/dotnet-tools.json',
    'src-tauri/**',
  ],
  formatters: true,
  typescript: true,
  vue: true,
  rules: {
    'vue/first-attribute-linebreak': 'off',
  },
})
