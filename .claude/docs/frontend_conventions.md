# Frontend Conventions — Vue / TypeScript (`src/`)

Conventions for Vidzi's frontend, and the calibration `vue-code-reviewer` judges changes
by. Adapted from the `harmonify-frontend` conventions the user already works with (D3 in
[the migration plan](<../.plans/Tauri — plan migracji.md>)).

Where this file and the tree disagree, the tree wins — fix this file.

## Automated checks — run them, do not eyeball them

From the repo root:

```bash
pnpm lint          # eslint . — pnpm lint:fix to apply fixes
pnpm type-check    # vue-tsc
pnpm vitest run    # unit tests, single run (= pnpm test:unit); add a path to scope it
```

Scope the linter to a subtree with `pnpm exec eslint src/pages/main`. The config is
`@antfu/eslint-config` (TypeScript + Vue): it already enforces formatting, quote style and import
ordering. Never format by hand, and never file a review finding the linter would have caught.

## Layout

| Location | Holds |
|---|---|
| `src/types/` | **Zod schemas of the Rust contract** — status, scrobble, grouped by file and by folder, by period, total time, filters, update, Discord, settings |
| `src/services/tauri.ts` | **the only module calling `invoke` / `listen`** from `@tauri-apps/api` |
| `src/stores/` | Pinia stores — `status` (event-driven), `stats` (filters + data + measure of the bars), `update`, `discord` and `settings` (event-driven), `thumbnails` (when the pictures in the lists are loaded again), `theme` (System / Light / Dark) |
| `src/lib/` | pure utilities reused across the app — `cn()`, time formatting, filter → UTC and the escaping of a name for the regex filter, TanStack sorting → `sort`, `localStorage` (`storage.ts`), Windows paths compared as in Rust, which paths and addresses it accepts, and a path split before its last name (`paths.ts`), plays or time (`measure.ts`), ranges and bars of the chart (`periods.ts`), its axis (`chartScale.ts`) |
| `src/composables/` | reactive logic reused by stores/components — `useLiveRefresh` (refetch on `scrobbles-changed` while visible) |
| `src/components/ui/` | shadcn-vue primitives — **generated** |
| `src/pages/main/` | the main window: `MainPage` (tabs Statistics, Discord and Settings; the hidden ones stay mounted, so filters, sorting, pages and texts not saved yet are kept), `UpdateAlert` (a newer version), `StatusCard` (+ `statusMessages.ts`, which messages to show) + `CurrentScrobble` (cover, lines, bar; `scrobbleDisplay.ts` which lines, the places on the bar and its texts) + `WatchedBar` (the file as a bar: watched parts, a circle at the position, a line where it will count) + `ScrobbleAnilistButton` (opens `FileAnilistDialog` for the current file) + `AddFolderButton` (only when the folder of the file is not on the Discord list; opens `AddFolderDialog`, the form of a folder that is added only by Save), `FiltersForm` + `DateField`, `TotalTime`, `MeasureSwitch`, `PeriodChart` (range, arrows, folding) + `PeriodBars` (bars and axis), `ValueBar` (a value on a pale bar, in the chart, Files and Folders), `CsvImportButton`, `ThemeSwitch`, `LabeledSwitch` (a switch with its label and On / Off, in Discord and Settings), `SettingsTab` (sections and texts) + `SettingField` (a text field; `useSettingField.ts` when it saves, `settingValues.ts` text ↔ value) + `SettingSwitch` + `SettingChoice` (one of a few values) + `VlcPasswordField` + `DatabaseField` (the file, its buttons and the note about a restart), all saving through `useSaveSetting.ts`, `DiscordTab` (switch, folders) + `PauseMinutesField` + `DiscordFolderRow` (entry and both templates) + `DiscordFolderForm` (the AniList entry, the name pattern, the two lines and the choice of pictures of a folder, under its row; `useFolderFields.ts` what is in it, `FolderPictureChoice` the pictures, `folderPresets.ts` ready templates, `useFolderPreview.ts` asks Rust what the form would show, after a pause in typing, and puts its errors next to the fields) + `CodeField` (a monospaced field with its error and help) + `FolderPreviewList` (the files with their lines; `folderPreview.ts` the summary: how many are shown, episode numbers, repeated ones), `EditMenuItems` (edit and delete, in the menus of both tables) + `EditScrobblesDialog` + `DeleteScrobblesDialog` (`useScrobbleDialog.ts` what they share, `scrobbleSelection.ts` which scrobbles and what changes, `useScrobbleDraft.ts` the fields for editing, `pathLink.ts` + `LinkButton` the chain between the name and the path, `entryEffects.ts` what happens to the AniList entries of files), `ScrobbleMenu` (menu of a row in History, also with adding the folder of the file to the Discord list; `useScrobbleAnilist.ts` and `scrobbleAnilist.ts` when an entry can be set, also for the button in the card) + `FileAnilistDialog` (the AniList entry of one file), `AnilistForm` (link, cover and title, shared by both forms; `useAnilistForm.ts` its state and saving; with `saveWithoutEntry`, given only for a folder, the entry is optional and can be removed; `anilistEntries.ts` entries shared by folders and files), `CoverImage` (a cover from an address, nothing when it is missing or cannot be downloaded; size and border come from the parent), generic `DataTable` + `SortableHeader`, `columns.ts` (History / Files / Folders column definitions and widths), `FoldersTab` (the list of folders, `FolderGroupingSwitch`, and `withoutFolder.ts`, the text about scrobbles in no folder) + `FolderPath` (a long path is cut before the name of the folder), `RowThumbnail` (the picture before a name) + `ThumbnailPopup` (the same one enlarged under the mouse; `useThumbnailPopup.ts` when, `popupPlacement.ts` how large and where), `rowGroups.ts` (headings between rows), `daySummary.ts` (the sums of a day in its heading), `useFiltersForm.ts` (when the filters apply), `importFolder.ts` (the last CSV folder) |

There is one window, so there are no feature slices yet. When a second window or a stats area
appears, give it its own folder under `src/pages/`; code used by several pages is promoted to
`src/components/`, `src/composables/` or `src/lib/` — not imported across page folders.

## The Rust contract — Tauri commands and events (D4)

- Components and stores never import from `@tauri-apps/api` directly. They call functions in
  `src/services/tauri.ts`, which wrap `invoke` (commands) and `listen` (events).
- Every value coming back from Rust is **parsed with its Zod schema** in the service before it
  reaches a store or a component — never cast with `as`. A Tauri command returns `unknown` as far
  as the frontend is concerned.
- Rust serializes with `#[serde(rename_all = "camelCase")]`, so schema field names are camelCase.
  A Rust `Option<T>` serializes as `null` → `.nullable()`; a field skipped with
  `skip_serializing_if` is absent → `.optional()`. Rust dates arrive as strings — parse them
  explicitly, do not assume a `Date`.
- A change to a Rust command or serde type and the matching schema in `src/types/` happen in the
  same change.
- `listen` returns an unlisten function; the store or component that subscribes calls it on
  dispose (`onScopeDispose` / `onUnmounted`).
- Command errors arrive as a rejected promise carrying `AppError`'s message string; the service
  lets them propagate, and the caller surfaces them (see *Error handling*).

## Types — schema first

- Pattern: `export const fooSchema = z.object({...})` then
  `export type Foo = z.infer<typeof fooSchema>`. Never write a TS type that parallels a schema.
- Schemas compose with `.extend()`, `.pick()`, `.extract()` rather than being copied.
- A plain `interface` is fine for an internal shape that never crosses a runtime boundary (props,
  local view state). Anything that comes from Rust, a file, or storage has a schema.
- `any`, unchecked non-null `!` on values that can genuinely be null, `@ts-ignore` without a reason
  — not allowed.

## Vue

- `<script setup lang="ts">` throughout; type-only macros: `defineProps<{...}>()`,
  `defineEmits<{...}>()`, `defineModel<T>()`. Two-way binding uses `defineModel`.
- `computed` instead of a `ref` kept in sync by hand; template logic that needs a comment belongs
  in a computed.
- No destructuring of reactive state, no mutated props, `key` on every `v-for`.
- Listeners, intervals, observers and Tauri event subscriptions are cleaned up.

## Pinia

- **Setup style** (`defineStore('name', () => {...})`) for every store.
- Stores hold app state and call services; components read stores and do not call services that
  touch Rust themselves, except for one-off user actions that the store does not model.
- A store that loads data exposes `isLoading` / `loadError` and the view renders loading, error
  and empty states from them.

## UI — shadcn-vue

- Primitives in `src/components/ui/` are added with `pnpm dlx shadcn-vue@latest add <component>`,
  not hand-written; they follow shadcn's conventions, not this file's.
- Built on `reka-ui`, styled with Tailwind + `class-variance-authority`; `cn()` from `src/lib/`
  merges classes.
- After `shadcn-vue add`, replace `lucide-vue-next` imports in the generated files with `@lucide/vue`:
  the CLI (style `default`) still generates the deprecated package while installing `@lucide/vue`.
  `pnpm lint:fix` also formats `src/components/ui/` — that is expected, not a hand modification.
- Use an existing primitive before hand-rolling one.
- Both themes have to be readable. Colours come from the variables in `src/assets/tailwind.css`;
  `text-destructive` has its own (`--destructive-text`), because in dark the colour of filled parts is
  too dark for text.
- The breakpoint `wide` (1360px, `tailwind.css`) puts the chart beside the table; below it the chart is above and can be folded. Only CSS decides, no component reads the window's width.
- Small choices made in the window (theme, last CSV folder, measure, grouping of folders, folded chart) go to `localStorage` through
  `src/lib/storage.ts`, never to `settings.json`, which changes only in the Settings tab (D8).

### Lists of the statistics

- The regex filter (`fileRegex`) matches the file name or the path of a file, so it can match only some plays of a row in Files; the dialogs for editing and deleting say so for every filter (`canFiltersSplitFile`).
- A name in Files is a button: `showInHistory` (`MainPage`) puts `^<escaped name>$` into the filter through the form, switches to History and moves the focus to its tab. Nothing switches when the load failed.
- Functions in column definitions (headers, cells with something that can have the focus) have to stay the same between refreshes; a new one makes Vue create the element again, and the focus is lost. Hence `createFilesColumns`, called once.
- `DataTable` identifies rows by `rowKey`, so a row that only moved after a refresh keeps its elements and its picture.
- Folders load together with the other lists, but their failure does not hold back the rest: it goes to `foldersError`, shown instead of their table, and a grouping being loaded is dropped. Loaded alone (page, sort, grouping), they behave like any other list.

### Thumbnails

`RowThumbnail` shows `thumbnailUrl(id, version)` (`services/tauri.ts`) from the protocol `thumb`, in a box that is always there.

- Without a picture for sure (`null`) nothing is asked for: in History decided by `thumbnailIdOf`, in Files and Folders by `thumbnailScrobbleId`.
- The browser reuses a picture it has already shown without asking, whatever `Cache-Control` says. So `version` in the address changes when the picture can be another one: after a change of AniList entries, of the folders on the list or of the choice of pictures, in a folder or in the settings (not of other settings), and after editing scrobbles.
- A missing picture is asked for again when the row is created again, with a new `version`, and when the user comes back to the window, at most once a minute. Never by a timer or a live refresh. Missing can be temporary: a cover still waiting for its download is a 404 too.
- `<img>` has the `key` of its row: after a new play of the same file the old picture stays until the new one comes, and an element never goes to another row.
- `ThumbnailPopup` is one for all lists. It listens on the whole page for the mouse over an `<img data-thumbnail>`, so the rows have no listeners. It closes on leaving, scrolling, any press or key, and when a refresh moves the row or changes its picture.

### ScrollArea

`ScrollArea` scrolls only when its root has a bounded height:

- parent with a `max-height` (e.g. a dialog): `class="flex max-h-full flex-col justify-start"`;
- parent sized by a flex chain (full-window layout): `class="min-h-0 flex-1"` — and every flex
  ancestor without an explicit height needs `min-h-0` too (default `min-height: auto` stops the
  item from shrinking);
- grid parent: use `minmax(0,1fr)` instead of `1fr` for the track **and** `min-h-0` on the grid
  item;
- padding goes on an element inside the slot — the root has `overflow-hidden` and clips it.

### Dialog

- The first field gets the focus in `@open-auto-focus`, not in `onMounted`: until then the menu that opened the dialog still holds the focus.
- When the opener is gone after closing (a menu item, a table row), `@close-auto-focus` has to move the focus to something that always exists. A tab that is not selected is a bad choice: focusing it switches to it.
- Content that can be higher than a small window needs its own `max-height` and `overflow-y-auto`.

## Error handling and feedback

- A **user-initiated** action that can fail (CSV import, loading stats)
  surfaces the failure with `toast.error(...)` (`vue-sonner` via shadcn-vue's Sonner). A silent `catch`, or one that only
  logs, is not acceptable for user-initiated work.
- Invalid input in a field is shown under that field (`aria-invalid`, `aria-describedby`), without a
  toast — the regex filter is checked while the user is still typing.
- A rejection that can quote the user's path or password (`save_setting`, adding folders) is shown, but
  logged without its message.
- Background failures (an event payload failing to parse) may only log — a toast every second
  would be noise.

## Where extracted code goes

| Extract to | When |
|---|---|
| a co-located `*.ts` next to the component | helpers or reactive logic for that one component |
| `src/lib/` | pure utilities reused across components (formatting, `cn`) |
| `src/composables/` | reactive logic reused across components |
| `src/services/tauri.ts` | anything talking to Rust |
| a subcomponent | a self-contained template chunk with its own state |

Size: measure the `<script setup>` block, not the file. Past ~100 lines of script, look for an
extraction — a trigger to investigate, not a rule. A long template of straight-line markup is fine.

## Naming, magic values, comments

- Names say *what*, not *how*. Avoid `data`, `handle`, `tmp`, `doStuff`; booleans are
  `is*` / `has*` / `should*`.
- Repeated literals go into a named constant; a one-off value with a comment explaining it is fine.
- Comments explain *why*. No comments restating the code, no commented-out code, no docblocks on
  self-evident functions.

## Review exclusions

- `src/components/ui/` (generated) — flag only if hand-modified in the diff under review.
- `dist/`, `node_modules/`, `pnpm-lock.yaml`, `.claude/`.
- `src-tauri/` — `rust-code-reviewer`'s scope.
