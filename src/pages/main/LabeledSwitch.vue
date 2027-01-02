<script setup lang="ts">
import { useId } from 'vue'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'

defineProps<{
  label: string
  /** The id of a help text. */
  describedBy?: string
}>()

const model = defineModel<boolean>({ required: true })

const id = useId()
</script>

<template>
  <div class="flex items-center gap-3">
    <!-- Green when on, hollow when off: the default colours look filled in both states. -->
    <Switch
      :id="id"
      v-model="model"
      class="data-[state=checked]:bg-green-600 data-[state=checked]:[&>span]:bg-white data-[state=unchecked]:border-muted-foreground data-[state=unchecked]:bg-transparent data-[state=unchecked]:[&>span]:bg-muted-foreground"
      :aria-describedby="describedBy"
    />
    <Label :for="id">{{ label }}</Label>
    <!-- Hidden from screen readers: the switch says it already. -->
    <span aria-hidden="true" class="text-sm text-muted-foreground">{{ model ? 'On' : 'Off' }}</span>
  </div>
</template>
