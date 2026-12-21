<script setup lang="ts">
import { Toaster } from '@/components/ui/sonner'
import MainPage from '@/pages/main/MainPage.vue'
import { useThemeStore } from '@/stores/theme'

const theme = useThemeStore()
</script>

<template>
  <MainPage />
  <Toaster :theme="theme.isDark ? 'dark' : 'light'" rich-colors close-button />
</template>
