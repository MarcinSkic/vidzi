import { fileURLToPath } from 'node:url'
import { configDefaults, defineConfig, mergeConfig } from 'vitest/config'
import viteConfig from './vite.config.ts'

export default defineConfig(configEnv =>
  mergeConfig(
    viteConfig(configEnv),
    {
      test: {
        exclude: [...configDefaults.exclude, 'src-tauri/**', 'VlcTracker.Service/**'],
        root: fileURLToPath(new URL('./', import.meta.url)),
      },
    },
  ),
)
