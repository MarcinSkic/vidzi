import { createPinia } from 'pinia'
import { createApp } from 'vue'
import App from './App.vue'
import { useThemeStore } from './stores/theme'
import 'vue-sonner/style.css'
import './assets/tailwind.css'

const app = createApp(App)

app.use(createPinia())

// Before mounting: creating the store sets the colours, so nothing is drawn in the wrong ones.
useThemeStore()

app.mount('#app')
