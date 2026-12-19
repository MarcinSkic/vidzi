# VLC Tracker → Tauri — plan migracji (parytet)

> **Brief od użytkownika (2026-12-01):** przepisujemy VLC Trackera z C#/.NET na **Rust + Tauri 2**
> z frontendem w Vue. Prace idą na gałęzi **`refactor/tauri`**, która na czas refaktoru jest
> „główną” gałęzią. **Najpierw odtwarzamy w Tauri to, co działa dziś** — z opcją poprawienia znanych
> błędów po drodze (np. wiele instancji). Dopiero po osiągnięciu parytetu mergujemy na `main`
> i zaczynamy nowe funkcje (pełne menu w trayu, UI à la Last.fm). Użytkownik zna podstawy Rusta
> sprzed kilku lat — **traktujemy go jak nowicjusza** (patrz §0.3).

**Wartość po zakończeniu planu:** ta sama aplikacja co dziś (te same scrobble, ta sama baza,
te same ustawienia), ale jako natywna aplikacja desktopowa: ikona w trayu z tooltipem pokazującym
status, okno z dzisiejszymi statystykami, brak serwera HTTP, instalator kilka–kilkanaście MB
zamiast 105 MB, jedna instancja naraz, czas oglądania zapisywany także przy wyjściu z aplikacji.

**Poza zakresem tego planu** (osobny plan po merge'u na `main`): pełne menu kontekstowe traya
(wstrzymaj śledzenie, start z Windows jako przełącznik, ustawienia), UI statystyk à la Last.fm
(top serie, heatmapa, wykresy), edycja ustawień w UI, grupowanie po serii/anime, **wdrożenie
obsługi mpv** (w tym planie jest tylko jej analiza — F2.5), **edycja scrobbli w UI**, **folder
pliku w scrobblach** z odtworzeniem dla historii (§5 „Folder pliku”).

---

## 0. Kontekst

### 0.1 Co dziś działa (= definicja parytetu)

Szczegóły mechanizmów: [`.claude/docs/architectural_patterns.md`](../docs/architectural_patterns.md).

| # | Funkcja dziś (C#) | W Tauri |
|---|---|---|
| P1 | Polling VLC `status.json` co 1 s, Basic auth z `vlcPassword` | 1:1 |
| P2 | Maszyna stanów scrobblowania (mediana 7 próbek, próg `percentageRequiredToScrobble`, cofanie, zapis dwufazowy) | 1:1, jako czysta funkcja z testami |
| P3 | Zapis do SQLite (`Scrobbles`), ta sama baza (`dbPath`) | SQLite (`dbPath`), **nowy idiomatyczny schemat**; historia przeniesiona jednorazowo konwerterem (D6, F1.5) |
| P4 | `settings.json` w `%LOCALAPPDATA%\VlcTracker\`, tworzony z domyślnymi | `settings.json` w katalogu konfiguracji Tauri, odchudzone klucze (D8, F1.6); wartości przepisane ręcznie przy wydaniu |
| P5 | `GET /` — status (komunikat, bieżący scrobble, postęp) | tooltip ikony w trayu + karta statusu w oknie |
| P6 | `GET /scrobbles` z filtrami | widok „Historia” w oknie |
| P7 | `GET /scrobbles/filenames` z filtrami | widok „Pliki” (zgrupowane) |
| P8 | `GET /scrobbles/total-time` z filtrami | podsumowanie czasu nad widokami |
| P9 | `POST /scrobbles/import/csv` | przycisk „Importuj CSV” (systemowe okno wyboru pliku) |
| P10 | Filtry: regex po nazwie pliku, od/do daty, „bez importowanych” | ten sam formularz filtrów dla P6–P8 |
| P11 | Logi (konsola, poziom z `logLevel`) | **plik** logów + konsola w dev |
| P12 | Instalator + autostart (HKCU Run) + skróty | instalator NSIS z Tauri + plugin autostart |

### 0.2 Fakty o danych (sprawdzone na kopii bazy 2026-12-01)

- Prawdziwa baza: `G:\MyStuff\VlcTracker\tracker.db` (wskazana przez `dbPath`), **4010 scrobbli**,
  od 2025-09-21. Aktualnie zapisywana przez działającą wersję C#. **Nie wolno do niej pisać
  w trakcie developmentu** — patrz D6.
- Tabela `"Scrobbles"` (bez schematu — SQLite ignoruje `tracker` z konfiguracji EF):
  `Id TEXT PK` (GUID wielkimi literami, 36 znaków), `CreatedAt TEXT NOT NULL` (UTC),
  `Date TEXT NULL` (czas lokalny), `FileName TEXT NOT NULL`, `InRepeat INTEGER`,
  `ScrobbleDuration REAL NULL`, `Title TEXT NULL`, `VideoDuration REAL NULL`;
  indeksy `IX_Scrobbles_FileName`, `IX_Scrobbles_Title`.
- Daty jako tekst w formacie EF: `2026-12-01 13:15:01.1925713` (do 7 cyfr ułamka, końcowe zera
  obcięte).
- Tabele EF: `__EFMigrationsHistory` (7 migracji), `__EFMigrationsLock`.
- 407 scrobbli bez `Date` (import/`saveDate:false`), 277 bez `ScrobbleDuration`.
- **79 scrobbli z `FileName = "H:\"`** (mają `Title`) — VLC odtwarzający coś z katalogu głównego
  dysku/płyty zwraca jako `filename` sam dysk. Patrz B5. Według użytkownika powstały przy
  słuchaniu całego albumu przez VLC „Otwórz folder” (zamiast „Otwórz plik”); dysk `H:` w systemie
  nie istnieje — VLC raportuje jakąś wirtualną ścieżkę.
- Treści: głównie openingi/endingi anime (`0377. Witch Hat Atelier OP1.mkv`, ~90 s) — istotne dla
  przyszłego UI, nie dla parytetu.

### 0.3 Praca z nowicjuszem w Rust — zasady dla wykonawców

- **Prosty, „nudny” Rust ponad sprytny.** Własne typy błędów przez `thiserror`, `?` do propagacji,
  `Arc<Mutex<…>>` zamiast wymyślnych struktur współbieżnych, żadnych własnych makr, żadnych jawnych
  lifetime'ów tam, gdzie da się sklonować `String`. `unwrap()`/`expect()` tylko w testach i tam,
  gdzie błąd jest naprawdę niemożliwy — z komentarzem dlaczego.
- **Mało zależności, każda nazwana w raporcie z uzasadnieniem.**
- **Każdy raport fazy kończy się sekcją „Nowe w Rust”** — 3–6 punktów: jakie pojęcia pojawiły się
  w tej fazie (np. `Result` i `?`, `serde` derive, `Arc<Mutex<T>>`, `async`/`tokio::select!`,
  trait jako punkt testowalności) i w którym pliku zobaczyć przykład.
- Kod komentuje *dlaczego*, ale w miejscach typowo „rustowych” (ownership przy przekazaniu do
  taska, `move` w closure, `Send + 'static`) krótki komentarz *co* jest dozwolony.
- Te zasady trafiają też do `CLAUDE.md` (F0) — obowiązują po zakończeniu planu.

---

## 1. Decyzje

| # | Decyzja | Uzasadnienie |
|---|---|---|
| D1 | **Gałąź `refactor/tauri`** z `main` jako gałąź integracyjna. Fazy commitowane na niej (jeden commit na fazę, za zgodą użytkownika — skill `plan-execution`). Na `main` w tym czasie trafiają tylko pilne poprawki wersji C#. Merge `refactor/tauri` → `main` dopiero po F5. | Wymóg użytkownika. |
| D2 | **Układ repo: aplikacja Tauri w korzeniu repo** (`package.json`, `src/` = Vue, `src-tauri/` = Rust — standardowy układ `create-tauri-app`). `VlcTracker.Service/` zostaje nietknięte jako **implementacja referencyjna** do F5, gdzie jest usuwane. | Standardowy układ = najmniej konfiguracji i najlepsza dokumentacja dla nowicjusza; stary kod pod ręką do porównań. |
| D3 | **Frontend: Vue 3 + TypeScript + Vite + Tailwind + shadcn-vue + Zod + ESLint `@antfu/eslint-config`, pnpm** — konwencje jak w `harmonify-frontend`. | Stack, który użytkownik zna; agent `vue-code-reviewer` da się przenieść. |
| D4 | **Kontrakt Rust ↔ Vue: komendy Tauri (`invoke`) + zdarzenia (`emit`)**. Typy po stronie TS to **schematy Zod** walidujące odpowiedź `invoke` (zasada harmonify: dane z granicy runtime są parsowane, nie castowane). Serde z `#[serde(rename_all = "camelCase")]`. Generatory typów (tauri-specta) — **nie**, na razie. | Zero magii dla nowicjusza; jedno źródło walidacji. Do rozważenia ponownie, gdy liczba komend urośnie. |
| D5 | **SQLite przez `rusqlite`** (feature `bundled`, `functions`) — synchroniczne, jedno `Connection` w `Mutex`, wołane z `tauri::async_runtime::spawn_blocking` tam, gdzie potrzeba. Migracje na `PRAGMA user_version` przez crate `rusqlite_migration` (od F1.5, decyzja użytkownika 2026-12-15; para wersji `rusqlite` ↔ `rusqlite_migration` podbijana razem). **Nie** `sqlx` (makra wymagające bazy przy kompilacji, async — za dużo naraz). REGEXP rejestrowany jako funkcja SQL z crate'a `regex`. **Uwaga:** składnia `regex` nie ma lookaround ani backreference (.NET ma) — wzorzec filtra działający w C# może tu zwrócić błąd; to nie bug, komunikat błędu ma to mówić. | Najprostszy model mentalny; przy tej skali (tysiące wierszy) wydajność bez znaczenia. |
| D6 | **Zmienione 2026-12-15 (decyzja użytkownika).** ~~Ta sama baza i ten sam schemat co EF~~ → **nowy, idiomatyczny schemat + jednorazowa konwersja.** Tabela `scrobbles` w `snake_case`, `id` = UUID (zostaje, decyzja użytkownika; tekst małymi literami — domyślny format crate'a `uuid`), czasy jako **tekst UTC RFC 3339 ze stałą precyzją milisekund** (`2026-12-01T12:15:01.192Z` — sortowalny tekstowo, czytelny w przeglądarce bazy), migracje przez `PRAGMA user_version`. Aplikacja **nie zna EF**: bazę EF (lub schemat z pierwszej wersji F1) wykrywa i odmawia z komunikatem „uruchom konwerter”. Historia przenoszona osobnym programem `src-tauri/examples/convert_ef_db.rs` (F1.5), który **nigdy nie modyfikuje źródła** i pisze do nowego pliku. Rollback do C# = powrót do nietkniętego pliku EF (tracimy scrobble dopisane po przejściu). | Jedyna produkcyjna baza należy do autora — kompatybilność z EF kosztowała więcej (format dat EF, przejmowanie bazy) niż dawała. |
| D7 | **Zmienione 2026-12-15 (decyzja użytkownika). Katalogi Tauri:** ustawienia w `app_config_dir()` (`%APPDATA%\<identifier>\`), baza domyślnie w `app_local_data_dir()` (`%LOCALAPPDATA%\<identifier>\`), logi w `app_log_dir()` (`%LOCALAPPDATA%\<identifier>\logs\`); `dbPath` w ustawieniach dalej może wskazać inną bazę. **Izolacja dev przez identyfikator:** `pnpm tauri:dev` używa `me.skic.vidzi.dev` (do F4: `me.skic.vlctracker.dev`), więc dostaje własne katalogi. Bezpiecznik: build debug z identyfikatorem bez `.dev` (np. gołe `cargo run`) kończy się od razu z komunikatem „użyj `pnpm tauri:dev`”. Wersja Tauri nie dzieli żadnych plików z wersją C# (`%LOCALAPPDATA%\VlcTracker\`). ~~`VlcTracker-dev`, `VLC_TRACKER_DATA_DIR`~~ — usunięte w F1.6. | Standard Tauri zamiast własnej logiki ścieżek; development nie może dotknąć prawdziwej historii. |
| D8 | **Zmienione 2026-12-15 (decyzja użytkownika). Ustawienia jako własna typowana struktura serde** (nie `tauri-plugin-store`: ustawienia czyta Rust, struktura daje typy, domyślne i walidację w jednym miejscu, a przyszła edycja z UI idzie przez komendę `save_settings`, nie przez bezpośredni zapis pliku z JS; store zostaje kandydatem na preferencje należące do UI, np. zapamiętane filtry). Plik `settings.json` (camelCase) w `app_config_dir()`. Klucze: `dbPath` (opcjonalny), `percentageRequiredToScrobble` (0.7), `vlcPassword`, `saveDate` (true), `vlcPort` (**liczba**, 9080), `logLevel` (**nazwy z Rusta:** `off`, `error`, `warn`, `info`, `debug`, `trace`; domyślnie `warn`). Bez `serverPort` i bez zachowywania nieznanych kluczy — nieznany klucz = ostrzeżenie w logu. Brak pliku → zapis domyślnych. **Błędny JSON / typ / nieznana wartość enuma / wartość spoza zakresu → odmowa startu** z komunikatem (plik i powód) w `startup-error.txt` i w logu; plik zostaje nietknięty (decyzja użytkownika 2026-12-15 po review F1.6 — wcześniej „domyślne + ostrzeżenie”, co przy złym pliku po cichu przełączało `dbPath` na pustą bazę domyślną). Nieznany klucz → tylko ostrzeżenie (log, od F2/F3 także status). Odczyt raz przy starcie. Zgodności z plikiem C# nie ma — wartości przepisywane ręcznie przy wydaniu (F5). | Ustawienia należą do backendu; prostszy kod bez dziedzictwa .NET. |
| D9 | **Logi: `tauri-plugin-log`** — plik w `app_log_dir()` (cel `LogDir`), rotacja wg rozmiaru, konsola stdout w dev; `startup-error.txt` też w `app_log_dir()` (awaryjnie w katalogu tymczasowym). Od F3 logi frontendu przez `@tauri-apps/plugin-log` do tego samego pliku. `tracing` — nie (więcej pojęć bez potrzeby). | Dziś logi z zainstalowanej wersji nigdzie nie trafiają. |
| D10 | **Wersja: `src-tauri/Cargo.toml` jest źródłem prawdy** (`tauri.conf.json` bez pola `version` → Tauri bierze ją z Cargo). `package.json` ma `"private": true` bez znaczącej wersji. Pierwsza wersja Tauri: **decyzja przy wydaniu** (propozycja `v1.0.0` jako granica przepisania). | Jedno miejsce, jak dziś `.csproj`. |
| D11 | **Od F4: identyfikator `me.skic.vidzi`** (dev `me.skic.vidzi.dev`), `productName` `Vidzi`, nazwa exe `vidzi` (decyzja użytkownika 2026-12-18, §5). Do F4: `me.skic.vlctracker`, `VLC Tracker`, `vlc-tracker`. Ikona z `VlcTracker.Service/Assets/logo.ico` przez `pnpm tauri icon`. | `skic.me` jest już w `.iss` jako URL wydawcy. |
| D12 | **Zmienione 2026-12-19 (decyzja użytkownika):** wykrywanie działającej starej wersji usunięte w F5; obie mogą działać równolegle, bo każda ma własną bazę, a stara zostaje chwilowo jako backup. Pierwotnie: **Przejście z wersji Inno → NSIS: ręczne** — przed instalacją nowej wersji odinstalować starą (jej deinstalator usuwa wpis `VlcTracker` z `HKCU\…\Run`). Punkt na checkliście wydania + instrukcja w CHANGELOG. Nowa wersja na starcie **wykrywa** działającą starą (proces `VlcTracker.exe`) i pokazuje ostrzeżenie w statusie. | Jedyny użytkownik to autor; automatyczna deinstalacja przez hooki NSIS to sporo kruchej pracy dla jednorazowego zdarzenia. |

### 1.1 Poprawki znanych błędów włączone do parytetu

| # | Błąd dziś | Poprawka | Faza |
|---|---|---|---|
| B1 | Brak ochrony przed wieloma instancjami (autostart + skrót + „uruchom po instalacji” → dwa pollery, zdublowane scrobble) | `tauri-plugin-single-instance`: druga instancja pokazuje okno pierwszej i kończy się | F0 |
| B2 | Przy zamknięciu aplikacji `ScrobbleDuration` bieżącego scrobbla nie jest zapisywany | (a) pętla pollingu reaguje na sygnał zamknięcia (`tokio::select!`) i robi flush przed wyjściem — pokrywa „Zakończ” z traya; (b) **decyzja użytkownika (2026-12-01): tak** — po zapisaniu scrobbla dodatkowo zapisywać `ScrobbleDuration` co 20 s — pokrywa też wylogowanie/zamknięcie Windows, crash i zabicie procesu (dla aplikacji z autostartu to najczęstszy koniec). Czy Tauri dostarcza `ExitRequested` przy końcu sesji Windows — **sprawdzone w F2 (źródła): nie.** tao 0.38 nie obsługuje `WM_QUERYENDSESSION`, a `WM_ENDSESSION` daje tylko `RunEvent::Exit` i od razu `std::process::exit(0)` (`tao-0.38.0/src/platform_impl/windows/event_loop.rs:2341-2353`, `tauri-runtime-wry-2.14.0/src/lib.rs:3863`). Przy wylogowaniu chroni więc tylko B2(b); test ręczny wylogowania pominięty (decyzja użytkownika 2026-12-15: edge case bez znaczenia). Test ręczny F2: „Zakończ” zapisał czas (B2a), zabicie procesu straciło ~2 s (B2b) | F2 |
| B3 | Logi tylko na niewidoczną konsolę | D9 | F1 |
| B4 | `VlcStatus.State` jako surowy string (`// TODO [MS]: Enum`) | enum `PlaybackState { Playing, Paused, Stopped }` z serde, nieznane → `Stopped` + log | F2 |
| B5 | **Analiza przy poprawce (decyzja użytkownika 2026-12-01).** Tożsamość scrobbla = sama nazwa pliku, więc przy `FileName = "H:\"` (VLC „Otwórz folder” z albumem — patrz §0.2) kolejne utwory nie są rozróżniane: „nowy plik” nie jest wykrywany, nowy scrobble powstaje tylko przez gałąź „cofnięcie”, a gdy poprzedni utwór nie był zapisany — nowy utwór liczy się pod tytułem starego. **Pierwszy krok poprawki:** odtworzyć album przez „Otwórz folder” i zapisać kilka odpowiedzi `status.json` (przy zmianie utworu), żeby zobaczyć, co VLC naprawdę raportuje (`filename`, `title`, `currentplid`, inne pola `meta`). Dopiero na tej podstawie wybór klucza tożsamości: B `(FileName, Title)`, C `currentplid` albo inny. Do tego czasu port silnika zachowuje zachowanie 1:1, a test w F2 dokumentuje obecny błąd. Schemat i stare dane bez zmian. **Analiza (2026-12-15, zrzuty `status.json`/`playlist.json`, VLC 3.0.24):** „Otwórz folder” z dysku daje poprawne `filename` każdego utworu — tam błędu nie ma. Wpisy `H:\` (79, 4 dni, różne tytuły) pochodzą z **płyt audio CD** w napędzie USB (`cdda://H:/` — każda ścieżka ma tę samą „nazwę pliku”; potwierdzone przez użytkownika). `currentplid` zmienia się przy każdej zmianie utworu, a nie zmienia przy pętli ani przewijaniu; `title` potrafi przyjść sekundę po `filename`. **Decyzja użytkownika: klucz tożsamości = (`currentplid`, `file_name`)** — nowy scrobble, gdy zmieni się którekolwiek; razem z tym tytuł odświeżany aż do zapisu (Q11). Ścieżki CD dalej mają w bazie `file_name = H:\` (jakość danych → edycja scrobbli / folder po merge'u, §5). | F2 (analiza + poprawka po porcie 1:1) |
| B6 | Notatka użytkownika „InRepeat nie do końca działa?” i „nie działa dla plików krótszych niż 7 s” | ~~Nie naprawiamy w parytecie~~ → **zmienione 2026-12-15 (decyzja użytkownika):** test w F2 dokumentuje obecne zachowanie, analiza i poprawka w F2.1 (Q3, Q7) razem z pozostałymi dziwactwami silnika | F2.1 |

---

## 2. Docelowa struktura

```
vlc-scrobbler/
├── package.json, pnpm-lock.yaml, vite.config.ts, tsconfig*.json, eslint.config.js, components.json
├── index.html
├── src/                              ← Vue
│   ├── main.ts, App.vue
│   ├── lib/                          ← utils (cn), formatowanie czasu
│   ├── types/                        ← schematy Zod kontraktu z Rustem (status, scrobble, filtry…)
│   ├── services/tauri.ts             ← jedyne miejsce wołające invoke/listen; parsuje Zodem
│   ├── stores/                       ← Pinia: status (zdarzenia), stats (dane + filtry)
│   ├── composables/                  ← np. useLiveRefresh (odświeżanie na żywo)
│   ├── components/ui/                ← shadcn-vue (generowane)
│   └── pages/main/                   ← jedno okno parytetu: MainPage, StatusCard, FiltersForm, DateField, TotalTime, DataTable + columns, SortableHeader, CsvImportButton
├── src-tauri/
│   ├── Cargo.toml, tauri.conf.json, build.rs, capabilities/default.json, icons/
│   └── src/
│       ├── main.rs                   ← tylko vlc_tracker_lib::run()
│       ├── lib.rs                    ← Builder: pluginy, stan, setup, komendy, RunEvent
│       ├── paths.rs                  ← katalog danych (D7)
│       ├── settings.rs               ← D8
│       ├── error.rs                  ← AppError (thiserror) + Serialize dla komend
│       ├── db/
│       │   ├── mod.rs                ← otwarcie, REGEXP, migracje rusqlite_migration, ochrona przed bazą EF (D5/D6)
│       │   ├── scrobbles.rs          ← insert/update/listy/agregaty
│       │   ├── filters.rs            ← Filters → fragment WHERE + parametry
│       │   ├── paging.rs             ← PageRequest / PageResult / Sort (stronicowanie w bazie, F3)
│       │   └── csv_import.rs
│       ├── vlc/
│       │   ├── models.rs             ← VlcStatus (serde)
│       │   └── client.rs             ← reqwest, Basic auth, mapowanie błędów na VlcPoll
│       ├── scrobbler/
│       │   ├── engine.rs             ← CZYSTA maszyna stanów + testy
│       │   └── service.rs            ← pętla tokio: poll → engine → efekty (DB, status)
│       ├── old_version.rs            ← D12: wykrycie działającej wersji C# (tasklist)
│       ├── status.rs                 ← StatusState (Arc<Mutex<Status>>) + emit "status-changed"
│       ├── commands.rs               ← #[tauri::command] dla UI
│       └── tray.rs                   ← ikona, tooltip, menu (Show window / Quit)
├── VlcTracker.Service/               ← referencja C#, usuwana w F5
└── .claude/
```

---

## 3. Fazy

Kolejność ścisła: F0 → F1 → F1.5 (nowy schemat + konwerter) → F1.6 (ustawienia, ścieżki i logi po tauriemu) → F2 → F2.1 (dziwactwa silnika z C#) → F2.5 (analiza mpv) → F3 → F4 → F5. F1 i część F3 (frontend) mogłyby iść równolegle,
ale przy nowicjuszu w Rust wolimy krótkie, czytelne kroki jeden po drugim.

### F0 — Szkielet i narzędzia

**Cel:** pusta aplikacja Tauri uruchamia się z `pnpm tauri:dev`, ma ikonę w trayu z „Zakończ”,
jest tylko jedna instancja; repo i dokumentacja Claude wiedzą o dwóch stackach.

1. **Wymagania:** Visual Studio Build Tools 2022 z narzędziami MSVC C++ i Windows SDK 10.0.22621 —
   **już zainstalowane** (sprawdzone `vswhere`, 2026-12-01). WebView2 jest w Windows 11. Do
   doinstalowania tylko `rustup` — przez Scoop (`scoop install rustup`), którym użytkownik zarządza
   już innymi narzędziami. Weryfikacja: `rustup show` pokazuje host `x86_64-pc-windows-msvc` i
   toolchain `stable-x86_64-pc-windows-msvc` jako domyślny; `cargo --version` działa.
2. `pnpm create tauri-app` (Vue + TS, pnpm) do katalogu tymczasowego, przeniesienie do korzenia
   repo (nie nadpisuje `VlcTracker.Service/`, `.claude/`, `CLAUDE.md`). Ustawienia z D10/D11 w
   `tauri.conf.json` i `Cargo.toml` (`[lib] name = "vlc_tracker_lib"`).
3. Frontend jak harmonify: Tailwind, shadcn-vue (`pnpm dlx shadcn-vue@latest init`), Zod, Pinia,
   `@antfu/eslint-config`; skrypty `lint`, `lint:fix`, `type-check`, `test:unit` (Vitest).
4. Rust: `rustfmt.toml` (domyślne), `cargo clippy` bez ostrzeżeń jako standard.
5. `tauri-plugin-single-instance` (B1) — rejestrowany **jako pierwszy** plugin; callback pokazuje
   i fokusuje główne okno.
6. Tray (`tray.rs`): ikona aplikacji, tooltip „VLC Tracker”, menu: „Pokaż okno”, „Zakończ”.
   Zamknięcie okna (X) **chowa je do traya** (`WindowEvent::CloseRequested` → `prevent_close` + `hide`);
   wyjście tylko z menu traya. Okno startuje ukryte (`"visible": false`) — jak dziś aplikacja bez UI.
7. `.gitignore`: `node_modules/`, `dist/`, `src-tauri/target/`, `src-tauri/gen/`.
8. Dokumentacja Claude na okres przejściowy:
   - `CLAUDE.md` — sekcja „Refactor in progress” (dwa stacki, gdzie co jest, który jest
     referencją), komendy Tauri, sekcja „Working with the user” (zasady z §0.3);
   - `implementer.md` — wiersze tabeli dla `src-tauri/` (`cargo fmt`, `cargo clippy -- -D warnings`,
     `cargo test`) i frontendu (`pnpm lint:fix`, `pnpm type-check`, `pnpm vitest run`), oraz wymóg
     sekcji „Nowe w Rust” w raporcie;
   - nowy agent `vue-code-reviewer` — przeniesiony z harmonify, odwołujący się do docs tego repo;
   - nowy `rust-code-reviewer` obok `csharp-code-reviewer` (**decyzja użytkownika 2026-12-01:**
     agent C# zostaje dla referencji i znika w F5) — ta sama struktura; sekcje A–E
     przepisane: ownership/klonowanie, `unwrap` w kodzie produkcyjnym, blokowanie w async,
     trzymanie `MutexGuard` przez `.await`, zgodność kontraktu serde ↔ Zod);
   - `plan-execution` — trzy zakresy: Rust / Vue / C#-referencja.

**Kryterium odbioru:** `pnpm tauri:dev` (dev z identyfikatorem `me.skic.vlctracker.dev` — z review F0,
żeby single-instance nie kolidował z zainstalowanym release) → ikona w trayu, „Pokaż okno” pokazuje okno, X chowa,
„Zakończ” zamyka; drugie uruchomienie nie tworzy drugiej ikony. `cargo clippy -- -D warnings`,
`pnpm lint`, `pnpm type-check` przechodzą.

**Nowe w Rust (oczekiwane):** struktura crate'a (`main.rs` vs `lib.rs`), `Builder` i closure'y,
`Result` z `setup`.

### F1 — Ustawienia, ścieżki, logi, baza

> **Zrealizowane (`2c3a8b9`, 2026-12-15) według pierwotnego D6** (schemat EF). Warstwę bazy przerabia
> F1.5 po zmianie D6; ustawienia, ścieżki, logi i `AppError` zostają bez zmian.

**Cel:** Rust czyta te same ustawienia i tę samą bazę co wersja C#, z pełnym pokryciem zapytań testami.

1. `paths.rs` — `data_dir()` wg D7; tworzy katalog, jeśli nie istnieje. **Zmienna środowiskowa
   `VLC_TRACKER_DATA_DIR`** (jeśli ustawiona) nadpisuje katalog w każdym buildzie — potrzebna do
   testu równoległego w F5 (build release obok działającej wersji C#).
2. `settings.rs` — `struct Settings` (serde, camelCase, `#[serde(default)]` na każdym polu)
   z domyślnymi jak w `Models/Settings.cs` (`percentageRequiredToScrobble` 0.7,
   `vlcPassword` "password", `saveDate` true, `vlcPort` "9080", `logLevel` warning, `dbPath` None).
   Brak pliku → zapis domyślnych (camelCase, jak C#). Błędny JSON → domyślne + `SettingsWarning`
   przekazywany do statusu (D8). Mapowanie `logLevel` (D8). `vlcPort` jako string w JSON (zgodność),
   walidowany do `u16` przy użyciu.
3. `tauri-plugin-log` (D9) — poziom z ustawień; ustawienia czytane **przed** zbudowaniem pluginu.
4. `error.rs` — `AppError` (`thiserror`): `Db`, `Io`, `Json`, `Csv`, `Regex`, `Vlc`; `impl Serialize`
   (komunikat jako string) — wymagane, żeby komenda Tauri mogła zwrócić `Result<T, AppError>`.
5. `db/mod.rs`:
   - otwarcie pliku z `settings.db_path` albo `data_dir()/tracker.db`;
   - rejestracja funkcji `regexp(pattern, text)` (crate `regex`, cache skompilowanego wzorca
     przez `rusqlite` aux data albo prosty `HashMap` — wybór wykonawcy, z uzasadnieniem);
   - migracja wg D6: jeśli `user_version == 0` i tabela `Scrobbles` istnieje → ustaw 1; jeśli nie
     istnieje → `CREATE TABLE` + indeksy dokładnie jak w §0.2, ustaw 1;
   - `PRAGMA journal_mode = WAL`? **Nie** — wersja C# go nie używa, a D6 wymaga, żeby rollback
     działał bez niespodzianek.
6. `db/filters.rs` — `struct Filters { file_name_regex, from_date, to_date, exclude_imported }`
   (wszystkie `Option`), zamiana na `WHERE` + parametry; **semantyka 1:1 z `GetFilteredQuery`**
   (exclude_imported: `Date IS NOT NULL AND ScrobbleDuration IS NOT NULL AND ScrobbleDuration != 0`).
   Daty filtrów przychodzą z UI jako lokalne `NaiveDateTime` i porównywane z kolumną `Date`
   tekstowo — format musi być identyczny (test na granicy dnia).
7. `db/scrobbles.rs` — typy `Scrobble` (wiersz), `ScrobbleModel`, `GroupedByFile`, `TotalTime`
   (serde camelCase, pola jak `Models/Api/*.cs`) i funkcje:
   `insert`, `update_scrobble_duration`, `list(filters)` (malejąco po `Date`),
   `group_by_file(filters)` (śr. `VideoDuration` z pominięciem 0, suma `ScrobbleDuration ?? VideoDuration ?? 0`,
   `RepeatCount`, `Count`; malejąco po `Count`), `total_time(filters)`.
8. `db/csv_import.rs` — crate `csv`, nagłówki `FileName,Count,Title,VideoDuration,Date`
   (tolerancyjnie jak C#: brakujące kolumny → `None`), każdy wiersz rozwinięty `Count` razy,
   **jedna transakcja**; zwraca liczbę dodanych.
9. Testy (`cargo test`, baza w pamięci):
   - każde zapytanie z każdym filtrem osobno i łącznie;
   - zapis → odczyt formatu daty i GUID zgodny z §0.2;
   - adopcja bazy EF: test tworzy schemat EF (DDL z §0.2 + tabele `__EF…`) i sprawdza, że migracja
     go nie zmienia;
   - CSV: plik z brakującymi kolumnami, `Count = 0`, pusty plik.
10. **Test ręczny — metoda porównania z C# (obowiązuje też w F3):** zainstalowana wersja C# działa
    (`VlcTracker.Exe`, API na `localhost:9518`) i trzyma port oraz jedyny `settings.json`, więc
    **nie uruchamiamy drugiej instancji C#**. Zamiast tego:
    1. skopiować `G:\MyStuff\VlcTracker\tracker.db` do katalogu tymczasowego;
    2. **od razu** pobrać z działającej wersji (tylko GET, tylko odczyt) `/scrobbles/filenames`
       i `/scrobbles/total-time` — bez filtrów i z każdym filtrem z osobna (regex, od/do, `excludeImported=true`);
    3. uruchomić build dev z `dbPath` w ustawieniach dev wskazującym na kopię i porównać wyniki
       (skrypt w scratchpadzie, nie w repo). Jedyna dopuszczalna różnica: scrobble dopisany między
       kopią a zapytaniem.

**Nowe w Rust (oczekiwane):** `serde` derive i atrybuty, `Option`/`#[serde(default)]`, `?` i własny
typ błędu, `impl From<…>` przez `#[from]`, moduły i widoczność `pub`, testy `#[cfg(test)]`.

### F1.5 — Nowy schemat bazy i konwerter EF

> Dodane 2026-12-15 po zmianie D6 (decyzje użytkownika: wchodzimy w nowy schemat, czas jako tekst
> UTC, UUID zostaje, migracje przez crate `rusqlite_migration`).

**Cel:** aplikacja ma idiomatyczny schemat z migracjami i nie wie nic o EF. Historia z bazy EF
przechodzi jednorazowo przez osobny konwerter, który da się sprawdzić liczbami.

1. **Zależności:** crate `rusqlite_migration` (2.9 — migracje na `PRAGMA user_version`, każdy krok
   w transakcji, `validate()` do testów). Wymaga `rusqlite ^0.43` → **`rusqlite` cofnięty z 0.44 na
   0.43**; komentarz w `Cargo.toml`: oba crate'y podbijane razem. Własna obsługa `user_version`
   z F1 usunięta.
2. **Schemat v1** (`db/mod.rs`, `MIGRATIONS` jako `Migrations::new(vec![M::up(…)])`; kolejne
   zmiany schematu = nowy `M::up` na końcu listy, wcześniejszych się nie edytuje):
   ```sql
   CREATE TABLE scrobbles (
     id                TEXT PRIMARY KEY NOT NULL, -- UUID v4, małe litery, z myślnikami
     file_name         TEXT NOT NULL,
     title             TEXT,
     played_at         TEXT,                      -- UTC 'YYYY-MM-DDTHH:MM:SS.mmmZ'; NULL = brak daty (import / saveDate=false)
     created_at        TEXT NOT NULL,             -- UTC, ten sam format; chwila zapisu wiersza
     video_duration    REAL,
     scrobble_duration REAL,
     in_repeat         INTEGER NOT NULL DEFAULT 0 CHECK (in_repeat IN (0, 1))
   );
   CREATE INDEX ix_scrobbles_file_name ON scrobbles (file_name);
   CREATE INDEX ix_scrobbles_played_at ON scrobbles (played_at);
   ```
   Format czasu tylko przez jedną funkcję (`chrono` `to_rfc3339_opts(SecondsFormat::Millis, true)`)
   + test, że wynik sortuje się tekstowo jak czas.
3. **Ochrona przed starą bazą:** przed migracją, jeśli istnieje `__EFMigrationsHistory` albo tabela
   `scrobbles` ma kolumnę `FileName` (SQLite nie rozróżnia wielkości liter w nazwach tabel — to też
   łapie bazy dev z F1) → `AppError::LegacySchema` z komunikatem „baza w starym formacie — przekonwertuj
   ją `convert_ef_db` (bazę dev z F1 można po prostu usunąć)”. Usunięte: adopcja EF,
   `EXPECTED_COLUMNS`/`OutdatedSchema`, `format_ef_datetime`/`parse_ef_datetime`.
4. **Typy i zapytania** (`db/scrobbles.rs`, `db/filters.rs`): `DateTime<Utc>` zamiast
   `NaiveDateTime`; pole kontraktu `date` → `playedAt`, doszło `createdAt` (serde camelCase, RFC 3339
   z `Z`). Filtry `from_date`/`to_date` jako `DateTime<Utc>` (serde przyjmuje dowolny offset i
   normalizuje do UTC), porównywane tekstowo po sformatowaniu tą samą funkcją. Semantyka 1:1 z
   `GetFilteredQuery` na nowych nazwach (`exclude_imported`: `played_at IS NOT NULL AND
   scrobble_duration IS NOT NULL AND scrobble_duration != 0`). Agregaty bez zmian.
5. **Import CSV:** nagłówki bez zmian (format plików użytkownika). `Date` z CSV = czas lokalny →
   UTC przez `chrono::Local`; akceptowany też RFC 3339 z offsetem. Pusty `Title` → `""` (jak F1).
6. **Konwerter `src-tauri/examples/convert_ef_db.rs <baza EF> <nowy plik>`:**
   - źródło otwierane **tylko do odczytu**; odmowa, jeśli plik docelowy istnieje; cel tworzony
     przez `db::open` (te same migracje co aplikacja);
   - wiersze w jednej transakcji: `Id` → małe litery; `Date` (lokalny) → UTC przez `chrono::Local`
     (niejednoznaczna godzina przy zmianie czasu → wcześniejsza; nieistniejąca → przesunięta, obie
     liczone w raporcie); `CreatedAt` jako UTC; reszta pól bez zmian;
   - raport na stdout: liczba wierszy, sumy `scrobble_duration` i `video_duration`, liczba `NULL`
     w `played_at` — przed i po (muszą być równe, inaczej kod wyjścia ≠ 0 i plik docelowy usunięty);
     informacyjnie liczba wierszy, gdzie |`played_at` − `created_at`| > 5 s (oczekiwane dla importów
     i wierszy sprzed migracji `AddCreatedAtColumn` z 2025-09-28);
   - testy na bazie EF z fixture'a (DDL EF z testów F1 przeniesiony tutaj albo do wspólnego modułu
     testowego).
7. **`dump_stats`** działa na nowym schemacie; `--from/--to` przyjmują lokalne `YYYY-MM-DDTHH:MM:SS`
   (jak dawne API C#) i zamieniają na UTC. Porównanie z API C# = najpierw konwersja kopii bazy.
8. **Dokumentacja:** `CLAUDE.md` — reguła D6 w „Hard rules” przepisana (nowy schemat, czas UTC
   RFC 3339, UUID, migracje tylko przez dopisanie `M::up`), linia komendy `convert_ef_db`; wzmianka
   o parze `rusqlite` ↔ `rusqlite_migration`.
9. **Testy:** `MIGRATIONS.validate()`; świeża baza ma schemat v1; odmowa dla bazy EF i dla schematu
   z F1; format i sortowanie czasu; zapytania i filtry jak w F1 (przeniesione na nowy schemat, w tym
   granica dnia — teraz w UTC); CSV z lokalną datą; konwerter: liczby i sumy, małe litery `id`,
   przeliczenie strefy (zima i lato), źródło niezmienione, odmowa przy istniejącym celu.

**Kryterium odbioru:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` zielone. Supervisor: konwersja **kopii** prawdziwej bazy przechodzi z równymi liczbami;
`dump_stats` na skonwertowanej kopii daje te same wyniki co porównanie z F1 pkt 10 (API v0.2.0 bez
filtrów + niezależne liczenie z filtrami). Użytkownik: usuwa bazę dev z F1
(`%LOCALAPPDATA%\VlcTracker-dev\tracker.db`), `pnpm tauri:dev` tworzy nową w schemacie v1.

**Nowe w Rust (oczekiwane):** zewnętrzny crate z własnym API (`Migrations`, `M::up`), `DateTime<Utc>`
vs `NaiveDateTime` i strefy w `chrono`, `&mut Connection` w transakcji między dwiema bazami.

> **Zrealizowane (`9cfc8c6`, 2026-12-15).** Konwersja kopii prawdziwej bazy: 4346 wierszy, wszystkie
> sumy równe; `dump_stats` zgodny z liczbami z F1.

### F1.6 — Ustawienia, ścieżki i logi po tauriemu

> Dodane 2026-12-15 po zmianie D7–D9 (decyzje użytkownika: standardowe katalogi Tauri z `dbPath`
> jako opcjonalną inną ścieżką bazy, własna struktura ustawień zamiast `tauri-plugin-store`,
> poziomy logów z nazwami z Rusta). Zgodność z plikami wersji C# nie jest już potrzebna.

**Cel:** zero własnej logiki katalogów i dziedzictwa .NET w ustawieniach; izolacja dev wynika
z identyfikatora.

1. **Ścieżki** (`paths.rs`): katalogi z `app.path()` — `app_config_dir()` (ustawienia),
   `app_local_data_dir()` (domyślna baza `tracker.db`), `app_log_dir()` (logi,
   `startup-error.txt`); tworzone, jeśli nie istnieją. Mała struktura (np. `AppDirs { config, data,
   logs }`) budowana raz w `setup` i trzymana w stanie Tauri. Usunięte: `VlcTracker-dev`,
   `cfg!(debug_assertions)` w ścieżkach, zmienna `VLC_TRACKER_DATA_DIR`.
2. **Bezpiecznik dev:** w buildzie debug, jeśli `app.config().identifier` nie kończy się na `.dev`
   → błąd startu „build debug bez configu dev — uruchom `pnpm tauri:dev`” (do `startup-error.txt`
   w katalogu tymczasowym, bo katalogi release są tu właśnie niedozwolone). Czysta funkcja + test.
3. **Ustawienia** (`settings.rs`) wg D8: `vlcPort: u16`, `logLevel` jako enum z nazwami z Rusta
   (`off`/`error`/`warn`/`info`/`debug`/`trace`, bez rozróżniania wielkości liter), `dbPath:
   Option<PathBuf>` (pusty tekst = brak), bez `serverPort`. Nieznane klucze → ostrzeżenie w logu
   (np. `#[serde(flatten)]` do mapy reszty — bez nowego crate'a). Walidacja zakresu:
   `percentageRequiredToScrobble` w (0, 1] — inaczej domyślna + ostrzeżenie. Zachowanie przy
   braku pliku / błędnym JSON bez zmian (D8). Funkcja `save(&Settings)` **nie** w tej fazie
   (przyjdzie z edycją w UI).
4. **Logi:** `tauri-plugin-log` z celem `LogDir { file_name: Some("vlc-tracker") }` + `Stdout`
   w debug; rotacja jak w F1. `startup-error.txt` w `app_log_dir()`, awaryjnie w katalogu
   tymczasowym.
5. **Baza:** `dbPath` z ustawień albo `app_local_data_dir()/tracker.db`.
6. **Testy:** ustawienia (domyślne, typy, `vlcPort` jako liczba i odrzucenie tekstu, nieznane
   klucze → ostrzeżenie, zakres procentu, `logLevel` z nazwami Rusta i odrzucenie nazw .NET,
   pusty `dbPath`), bezpiecznik identyfikatora, składanie ścieżek plików z katalogów.
7. **Dokumentacja:** `CLAUDE.md` — Runtime i „Hard rules” wg nowych D7–D9 (katalogi Tauri, izolacja
   przez identyfikator, klucze ustawień); usunięte ostrzeżenie o `VLC_TRACKER_DATA_DIR`.
   `examples/` bez zmian (biorą ścieżki z argumentów).

**Kryterium odbioru:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` zielone. Użytkownik: `pnpm tauri:dev` tworzy
`%APPDATA%\me.skic.vlctracker.dev\settings.json` z nowymi kluczami,
`%LOCALAPPDATA%\me.skic.vlctracker.dev\tracker.db` i `…\logs\vlc-tracker.log`; tray działa jak
w F0. Stary katalog `%LOCALAPPDATA%\VlcTracker-dev\` można usunąć.

**Nowe w Rust (oczekiwane):** `PathBuf`/`Path`, stan aplikacji z `app.path()`, enum z serde
(`rename_all = "lowercase"`), `#[serde(flatten)]`.

### F2 — Silnik scrobblowania

**Cel:** aplikacja scrobbluje dokładnie jak wersja C# (z poprawkami B2, B4, a na końcu fazy — B5 po analizie).

**B5:** port silnika najpierw 1:1; poprawka B5 dopiero po nim, zaczynając od analizy z §1.1 (wymaga udziału użytkownika — odtworzenie albumu przez „Otwórz folder”).

1. `vlc/models.rs` — `VlcStatus { position: f64, repeat: bool, state: PlaybackState, information: Option<…> }`;
   `meta.filename`, `meta.title: Option<String>`. Brak `information` (VLC otwarty, nic nie gra)
   modelujemy jawnie jako `None`, a nie jako błąd deserializacji (dziś: `JsonException`).
2. `vlc/client.rs` — jeden `reqwest::Client` na cały czas życia (timeout ~2 s), Basic auth z pustym
   użytkownikiem. Wynik jako enum `VlcPoll { Status(VlcStatus), NothingPlaying, Unauthorized, Unreachable, Malformed(String) }`.
3. `scrobbler/engine.rs` — **czysta** maszyna stanów, bez I/O, bez zegara systemowego:
   - `struct EngineState` (bieżący scrobble, `current_duration`, `last_position`, kolejka 7 próbek,
     `saved`), `fn step(&mut self, poll: VlcPoll, now: NaiveDateTime, settings: &EngineSettings) -> Vec<Effect>`;
   - `enum Effect { Insert(Scrobble), UpdateDuration { id, seconds }, Status(StatusUpdate) }`;
   - logika przeniesiona **linijka po linijce** z `ScrobblerBackgroundService.cs`
     (`AnalyzeVlcStatus`, `TryCalculateTotalDuration`, `SetNewScrobble`, `ResetCurrentScrobble`,
     `TrySaveCurrentScrobbleTime`, mediana `TotalDuration`), z komentarzami odsyłającymi do
     odpowiednich metod C# — usuwane w F5 razem z referencją;
   - `fn shutdown(&mut self) -> Vec<Effect>` — flush dla B2;
   - teksty statusu po angielsku jak dziś („VLC is paused”, „Scrobble progress: …”).
4. Testy silnika — scenariusze jako sekwencje `VlcPoll`, każdy z oczekiwanymi efektami:
   pełne obejrzenie → 1 insert + 1 update przy zmianie pliku; pauza nie nalicza; seek wstecz przed
   zapisem odejmuje; seek wstecz po zapisie = nowy scrobble; VLC zamknięty → flush; mediana
   odporna na pojedynczy skok; plik < 7 s (dokumentuje B6); `InRepeat` (dokumentuje B6); ta sama nazwa pliku + zmiana tytułu (dokumentuje B5, potem test poprawki).
5. `status.rs` — `Status { message, current_scrobble: Option<ScrobbleModel>, scrobble_duration, total_duration, warning: Option<String> }`
   w `Arc<Mutex<…>>` zarządzanym przez Tauri (`app.manage`); każda zmiana → `app.emit("status-changed", &status)`
   i aktualizacja tooltipu traya (F3 podpina tooltip; tu tylko zdarzenie).
6. `scrobbler/service.rs` — task `tauri::async_runtime::spawn`: `tokio::time::interval(1 s)`
   (`MissedTickBehavior::Delay`), `tokio::select!` na ticku i na `CancellationToken`
   (`tokio-util`); efekty DB wykonywane przez `spawn_blocking`. Po anulowaniu: `engine.shutdown()`,
   wykonanie efektów, sygnał „gotowe” (`oneshot`).
7. `lib.rs` — `RunEvent::ExitRequested`: jeśli flush nie zakończony → `api.prevent_exit()`,
   anuluj token, poczekaj na `oneshot` (limit 3 s), potem `app.exit(0)`. **Strażnik ponownego
   wejścia** (np. `AtomicBool`): `app.exit(0)` znów wywołuje `ExitRequested` — drugie wywołanie
   nie może być zablokowane. Jeśli wybrano B2(b): w `engine` okresowy efekt `UpdateDuration`
   co 20 s po zapisie scrobbla (stała `DURATION_CHECKPOINT_SECS = 20`, test w scenariuszach).
   Sprawdzić i zapisać w raporcie, czy `ExitRequested` przychodzi przy wylogowaniu Windows.
8. D12: na starcie sprawdzenie, czy działa proces `VlcTracker.exe` (crate `sysinfo` albo
   `tasklist` — wybór wykonawcy) → ostrzeżenie w `Status.warning`.

#### F2 — doprecyzowania przed realizacją (2026-12-15)

Decyzje użytkownika:

- **B2(b): tak** — `DURATION_CHECKPOINT_SECS = 20`: po zapisaniu scrobbla co 20 s (wg `now`
  przekazanego do `step`) efekt `UpdateDuration` z tą samą wartością co flush
  (`min(current_duration, total_duration)`).
- **B5 dwuetapowo.** Etap 1 (implementer): port 1:1 + test, który **dokumentuje obecny błąd**
  (ta sama nazwa pliku `H:\`, inny tytuł → brak „nowego pliku”). Etap 2 (analiza `status.json`
  z użytkownikiem przy „Otwórz folder”, wybór klucza, poprawka) — **sesja główna z użytkownikiem,
  nie implementer**; implementacja F2 kończy się po etapie 1.
- **Status ostrzeżeń:** zamiast `warning: Option<String>` pole `warnings: Vec<String>` — ostrzeżenia
  z `LoadedSettings.warnings` (nieznane klucze) + ostrzeżenie D12. Ustalane raz przy starcie,
  silnik ich nie zmienia.
- **Usuwanie nieaktualnego `startup-error.txt`** (otwarty punkt z F1): po udanym `init` usunąć plik
  z katalogu logów i awaryjny z katalogu tymczasowego; brak pliku to nie błąd, inny błąd → `log::warn!`.
- **`ExitRequested` przy wylogowaniu Windows:** implementer sprawdza w źródłach `tao`/`tauri-runtime-wry`
  (rejestr cargo), czy `WM_QUERYENDSESSION`/`WM_ENDSESSION` prowadzi do `ExitRequested`, i zapisuje
  wynik w raporcie; potwierdzenie empiryczne — w teście ręcznym użytkownika (log na poziomie `info`).

Doprecyzowania z referencji C# (supervisor):

- Czas w silniku: `now: DateTime<Utc>` (nie `NaiveDateTime` — po F1.5 wszystko w UTC). `played_at`
  = `now` w chwili `SetNewScrobble` (gdy `saveDate`), `created_at` też = ta chwila (w C#
  `CreatedAt = DateTime.UtcNow` przy konstrukcji encji, nie przy zapisie).
- `video_duration` przy insercie = `TotalDuration` obcięte do całych sekund (`(int)` w C#).
- Mapowanie `VlcPoll` na zachowanie C#: `Unauthorized` → tylko status „Can't connect to VLC: incorrect
  password” (bez resetu, jak `continue`); `Unreachable` → reset (z flushem) + „VLC is disabled”;
  `Malformed` (w tym odpowiedź HTTP inna niż 2xx/401) → reset + „Could not deserialize VLC status as
  video” (`log::warn!`); `NothingPlaying` → reset jak `Malformed` (w C# to był ten sam `JsonException`),
  ale z własnym komunikatem „Nothing is playing in VLC” i bez ostrzeżenia w logu.
- Status początkowy: „Scrobbler is initializing”. Błąd zapisu efektu w bazie → `log::error!`, pętla
  działa dalej (stan silnika się nie cofa).
- D12: nazwa procesu wersji C# to `VlcTracker.Exe` (porównanie bez wielkości liter). Preferowane bez
  nowego crate'a (`tasklist` z flagą `CREATE_NO_WINDOW`), sprawdzenie w `spawn_blocking`/wątku,
  żeby nie opóźniać startu.

**Kryterium odbioru:** `cargo test` zielony; test ręczny z VLC w buildzie dev: obejrzenie pliku
tworzy wiersz w bazie dev z poprawnymi polami; „Zakończ” z traya w trakcie oglądania zapisuje
`ScrobbleDuration` (B2a); B2(b) — zabicie procesu w Menedżerze zadań traci najwyżej 20 s.

**Nowe w Rust (oczekiwane):** enumy z danymi i `match`, `&mut self`, `Vec<Effect>` jako sposób
oddzielenia logiki od I/O, `async`/`.await`, `tokio::select!`, `Arc<Mutex<T>>`, `move` w taskach.

### F2.1 — Dziwactwa silnika z C#: analiza i poprawki

> Dodane 2026-12-15 na prośbę użytkownika, po porcie 1:1 w F2. Port zachował świadomie
> nieintuicyjne zachowania wersji C#; każde z nich ma w `src-tauri/src/scrobbler/engine.rs` test,
> który je dokumentuje. Ta faza przegląda je jedno po drugim: **co nie ma sensu — poprawiamy, co
> ma — zostaje z komentarzem „dlaczego”**. Rozszerza parytet (wcześniej B6 było „po merge'u”).

**Cel:** silnik liczy to, co użytkownik intuicyjnie uważa za „obejrzane”, a każde zachowanie
odbiegające od intuicji jest albo poprawione, albo opisane jako świadoma decyzja.

**Kolejność:** po F2 (w tym etapie 2 B5 — oba zmieniają `engine.rs`, a poprawka B5 może zmienić
odpowiedzi na Q1/Q2), przed F2.5.

**Wejście do analizy — dane z prawdziwego VLC.** Skrypt zbierający `status.json` + `playlist.json`
z etapu 2 B5 (scratchpad, nie repo) zbiera też dane do tej fazy. Do sprawdzenia w zrzutach:
- czy `status.json` podaje **`length`** (długość w sekundach), **`time`** i **`rate`** (szybkość
  odtwarzania) — C# ich nie używa; jeśli są wiarygodne, estymacja długości (Q2) i część Q1/Q3
  może być zbędna;
- co VLC raportuje po „Stop” bez zamykania programu (Q8): czy znika `information`, jaki `state`
  i `position`;
- co raportuje przy końcu pliku, przy przejściu do następnego w playliście i w pętli (Q7);
- przy okazji (dla funkcji po merge'u, §5 „Folder pliku”): czy pełna ścieżka bieżącego pliku jest
  gdzieś dostępna (`uri` w `playlist.json`?) — tylko zanotować, bez zmian w kodzie.

**Dziwactwa do przeglądu** (test dokumentujący → nazwa w `engine.rs`):

| # | Zachowanie dziś (C# = Rust po F2) | Skutek | Kierunek do oceny | Test |
|---|---|---|---|---|
| Q1 | Czas oglądania = liczba odpytań, w których VLC „grał” (+1 s na tick), nie zegar ani `time` z VLC | przy `rate` ≠ 1 liczy czas rzeczywisty, nie czas filmu; wolne odpowiedzi VLC zaniżają wynik | liczyć z `now` (różnica czasu między tickami, z limitem) albo z `time`/`rate` VLC | `full_watch_inserts_once_and_updates_on_file_change`, `checkpoint_uses_time_not_poll_count` |
| Q2 | Długość pliku **szacowana**: `1 s / zmiana position`, mediana z 7 ostatnich; `video_duration` obcięte do pełnych sekund | długość przybliżona; pierwsze sekundy każdego pliku bez długości | `length` z VLC, jeśli wiarygodne (fallback: obecna estymacja); bez obcinania | `median_ignores_a_single_jump`, `flush_is_capped_at_the_file_length` |
| Q3 | Zapis wymaga **dokładnie 7** pomiarów długości | plik < ~7 s nigdy się nie zapisze (B6); każdy plik musi grać ≥ ~7 s, nawet gdy próg minął wcześniej | z dokładną długością (Q2) warunek znika; inaczej mniejsze minimum | `b6_short_file_played_once_is_never_saved`, `b6_short_file_on_repeat_is_saved_only_on_the_third_loop` |
| Q4 | W pauzie (i przy `total == 0`) `last_position` nie jest aktualizowane | przewinięcie w pauzie „wychodzi” po wznowieniu: do tyłu odejmuje czas, do przodu daje fałszywy pomiar długości | aktualizować pozycję także w pauzie | `pause_does_not_count` |
| Q5 | Przewinięcie do tyłu przed zapisem: `max(current − cofnięty fragment − 1, 0)`, potem `+1` w tym samym ticku | wynik poprawny, zapis mylący | uprościć zapis (bez zmiany wyniku) | `seek_back_before_save_subtracts`, `seek_back_further_than_counted_floors_at_zero` |
| Q6 | Przewinięcie do tyłu **po** zapisie = nowy scrobble (od razu, o dowolną odległość) | cofnięcie o 5 s po zapisie zaczyna nowy scrobble, a stary dostaje czas do chwili cofnięcia | nowy scrobble tylko przy powrocie blisko początku (próg do ustalenia); mały seek = odejmowanie jak przed zapisem | `seek_back_after_save_is_a_new_scrobble` |
| Q7 | `in_repeat` czytane tylko przy starcie scrobbla (notatka użytkownika: „InRepeat nie do końca działa?”, B6) | włączenie pętli w trakcie nie oznacza bieżącego odtworzenia; pierwsze odtworzenie przed pętlą nigdy nie ma `in_repeat` | ustalić, co `in_repeat` ma znaczyć (statystyka „powtórki”?), potem: `repeat` przy zapisie albo „to samo pole co poprzedni scrobble” | `b6_in_repeat_is_taken_when_the_scrobble_starts` |
| Q8 | Tylko `paused` wstrzymuje liczenie; **`stopped` idzie ścieżką odtwarzania** | jeśli VLC po „Stop” zostawia `information`: pozycja 0 → odjęcie, potem +1 s co tick w zatrzymaniu → niedokończony plik może się zapisać | `stopped` jak `paused` (lub jak „nic nie gra”) — po sprawdzeniu w zrzutach | `stopped_state_counts_like_playing` |
| Q9 | Flush przy zmianie pliku/resecie = `min(obejrzane, długość)`, liczony starą długością przed wyczyszczeniem kolejki; świeży scrobble ma w pamięci `video_duration = 0` do zapisu | sensowne (ochrona przed zawieszonym VLC); `0` widać tylko w statusie | zostawić z komentarzem; status bez długości (`null`) zamiast `0` | `flush_is_capped_at_the_file_length` |
| Q10 | Checkpoint B2(b) tylko na ścieżce liczącej (nie w pauzie) | po crashu w pauzie ginie do 20 s sprzed pauzy | flush przy przejściu w pauzę (jeden `UpdateDuration`) | `checkpoint_every_20_seconds_after_save` |
| Q11 | ~~Tytuł brany tylko z pierwszej odpowiedzi VLC przy starcie scrobbla~~ **→ zrobione w F2 razem z B5 (decyzja użytkownika 2026-12-15): tytuł odświeżany do chwili zapisu** | **zaobserwowane w teście F2:** VLC podał `title` dopiero sekundę po `filename` → scrobble zapisany z `title = NULL` | brać tytuł przy zapisie (insert), nie przy starcie | — (dopisać) |
| Q12 | Stop w VLC (bez zamykania) = „nic nie gra” → reset; niezapisany postęp przepada | wznowienie tego samego pliku liczy od zera | zostawić albo pamiętać postęp tego samego pliku przez krótki czas | `nothing_playing_resets` |

**Ustalenia z testu ręcznego F2 (2026-12-15, VLC 3.0.24, zrzuty `status.json`):**
- `status.json` ma **`length`** (całe sekundy; plik 82 s — estymacja dała 80), **`time`**, **`rate`**,
  a obok `repeat` także **`loop`** (pętla playlisty) — istotne dla Q1–Q3 i Q7.
- **Q8 rozstrzygnięte w praktyce:** zarówno koniec pliku, jak i ręczny Stop dają `state: stopped`
  **bez `information`** (`currentplid: -1`) → `NothingPlaying`; gałąź „stopped liczy jak
  odtwarzanie” się nie uruchamia. Do decyzji zostaje tylko, czy dla porządku traktować ją jak pauzę.
- Pauza nie nalicza (11 s pauzy → 0 s); B2(a) i B2(b) działają (patrz B2).
- We wszystkich ~120 zrzutach: `length` > 0 od pierwszej odpowiedzi z `information` (82 s przy
  estymacji 80), `time` rośnie równo, `rate` zawsze 1. Zliczanie ticków dokładne przy `rate` 1
  (227 s przy 228 s w VLC, 67 s przy 67 s).

**Decyzje (użytkownik, 2026-12-16):**

| # | Decyzja |
|---|---|
| Q1 | **zostaje** — zliczanie ticków (dokładne przy `rate` 1); komentarz „dlaczego” w kodzie |
| Q2 | **`length` z VLC**, gdy > 0: `total_duration = length`, `video_duration = length`. Estymacja medianą zostaje wyłącznie jako zapas, gdy `length` ≤ 0 (strumienie) |
| Q3 | przy znanym `length` **bez wymogu 7 próbek** — zapis, gdy `current / length > pct`; wymóg 7 próbek tylko na ścieżce estymacji |
| Q4 | **zostaje** z komentarzem (cofnięcie w pauzie poprawnie odejmie po wznowieniu; fałszywa próbka przy przewinięciu do przodu bez znaczenia przy `length`) |
| Q5 | uproszczony zapis odejmowania przy cofnięciu przed zapisem — **ten sam wynik** (test bez zmian) |
| Q6 | po zapisie cofnięcie zaczyna nowy scrobble **tylko, gdy z nowej pozycji da się jeszcze osiągnąć próg**: `1 − position ≥ percentageRequiredToScrobble` (przy 0,7 → cofnięcie do pierwszych 30%). Mniejsze cofnięcie = ten sam scrobble, czas dalej liczony (flush i tak `min(current, total)`). Pętla (powrót do ~0) = nowy scrobble jak dotąd |
| Q7 | `in_repeat` = wartość `repeat` **w chwili zapisu** (insert); tylko `repeat`, nie `loop` (pętla playlisty) |
| Q8 | `stopped` **jak `paused`** (nie liczy) |
| Q9 | `video_duration` w pamięci = `None`, dopóki długość nieznana (ścieżka estymacji); status pokazuje `null` zamiast 0 |
| Q10 | przy przejściu w pauzę (lub `stopped`) zapisanego scrobbla — **jeden** `UpdateDuration`, jeśli czas zmienił się od ostatniego zapisu |
| Q11 | zrobione w F2 (B5) |
| Q12 | **zostaje** — Stop kończy niezapisane odtworzenie (świadome zakończenie) |

**Wykonanie:**
1. **Analiza (sesja główna z użytkownikiem):** na podstawie zrzutów VLC i tabeli — dla każdego Q
   decyzja: poprawić (jak) / zostawić (dlaczego). Decyzje dopisane do tej sekcji.
2. **Poprawki (implementer):** każda zmiana = zmieniony test dokumentujący (nazwa i asercja mówią
   o nowym zachowaniu) + nowy test przypadku, który był błędny. Q, które zostają, dostają komentarz
   „dlaczego” w kodzie. Bez zmian schematu bazy i kontraktu (chyba że Q9 zmieni `Status`).
3. **F5:** test równoległy z wersją C# — różnice wyjaśnione przez poprawione Q są oczekiwane
   (jak przy B2/B5); lista Q z decyzją „poprawić” trafia do kryteriów porównania.

**Kryterium odbioru:** każde Q ma zapisaną decyzję; `cargo fmt --check`, `cargo clippy
--all-targets -- -D warnings`, `cargo test` zielone; test ręczny z VLC dla poprawionych Q (np. krótki
plik < 7 s, Stop bez zamykania VLC, przewinięcie w pauzie).

### F2.5 — Analiza: obsługa odtwarzacza mpv (tylko analiza)

> **Zrobione 2026-12-16:** [`mpv — analiza.md`](<mpv — analiza.md>), decyzje użytkownika w §9
> analizy i w §5 tego planu („mpv — wynik F2.5”).

> Dodane na prośbę użytkownika (2026-12-01): znajomi polecają [mpv](https://mpv.io) jako
> nowocześniejszy i bardzo konfigurowalny odtwarzacz; użytkownik być może przesiądzie się na niego
> w przyszłości. mpv jest już zainstalowany przez Scoop (0.41.0, `portable_config/` w katalogu Scoopa).

**Cel:** odpowiedź na pytanie „czy i jak VLC Tracker może scrobblować z mpv” na podstawie
**prawdziwych pomiarów**, a nie pamięci — z rekomendacją i szkicem planu wdrożenia.
**Faza nie zmienia kodu aplikacji.** Wdrożenie mpv to osobna funkcja **po merge'u na `main`** —
nie rozszerza parytetu. Jeśli analiza wykaże, że silnik z F2 warto przebudować pod wiele
odtwarzaczy, ta przebudowa też trafia do planu po merge'u.

**Wykonanie:** sesja główna (supervisor) z udziałem użytkownika, który odtwarza pliki w mpv —
nie agent `implementer`. Kod próbny (spike) tylko w scratchpadzie albo w osobnym przykładzie
`src-tauri/examples/mpv_probe.rs`, usuwanym przed końcem fazy, chyba że użytkownik zdecyduje inaczej.

**Pytania, na które analiza odpowiada** (każda odpowiedź z dowodem: fragment dokumentacji mpv
albo zapis z prawdziwego mpv):

1. **Mechanizm połączenia.** Kandydaci do porównania:
   - JSON IPC (`--input-ipc-server`, na Windows named pipe, np. `\\.\pipe\mpvsocket`) — klient
     w Rust przez `tokio::net::windows::named_pipe`;
   - skrypt Lua/JS uruchamiany przez samo mpv (np. zapisujący stan do pliku albo wysyłający go do
     aplikacji);
   - inne (np. zewnętrzne skrypty z HTTP API) — tylko jeśli dokumentacja daje powód.
   Kryteria: konfiguracja po stronie użytkownika, niezawodność, co się dzieje przy kilku oknach mpv
   naraz (nazwa pipe'a), wykrywanie „mpv zamknięte”.
2. **Dostępne dane i mapowanie na `Scrobble`.** Które właściwości mpv odpowiadają polom VLC
   (kandydaci do sprawdzenia: `path`, `filename`, `media-title`, `duration`, `time-pos`,
   `percent-pos`, `pause`, `loop-file`, `loop-playlist`, `playlist-pos`, `metadata`). Szczególnie:
   czy mpv podaje **dokładną długość pliku** — wtedy estymacja medianą z 7 próbek jest potrzebna
   tylko dla VLC.
3. **Polling czy zdarzenia.** `get_property` co 1 s (ten sam rytm co VLC, ten sam silnik) vs
   `observe_property` + zdarzenia (`file-loaded`, `end-file`, `seek`, `pause`). Co prostsze do
   utrzymania dla nowicjusza w Rust, co dokładniejsze.
4. **Wpływ na silnik z F2.** Szkic wspólnego, niezależnego od odtwarzacza wejścia silnika (np.
   `PlayerSnapshot { identity, title, position_secs, duration_secs: Option, state, repeat }`)
   i oceny, ile kodu F2 trzeba by ruszyć. Gdzie żyje estymacja długości (adapter VLC vs silnik).
5. **Przypadki brzegowe:** odtwarzanie folderu/playlisty (analogia do B5 — co raportuje mpv przy
   zmianie pozycji), pętla pliku (`InRepeat`), przewijanie, pauza, strumienie z sieci (np. yt-dlp,
   który użytkownik ma zainstalowany), pliki bez tytułu.
6. **Model danych.** Czy potrzebna kolumna „odtwarzacz” w `scrobbles` (= zwykła migracja `M::up`,
   ale jako nowa funkcja najwcześniej po merge'u) i co z jednoczesnym odtwarzaniem w VLC i mpv.
7. **Konfiguracja dla użytkownika.** Co trzeba dopisać w `mpv.conf` (w `portable_config/` instalacji
   Scoopa), czy aplikacja może to wykryć i podpowiedzieć w statusie.

**Rezultat:** dokument `.claude/.plans/mpv — analiza.md` (po polsku): odpowiedzi 1–7 z dowodami,
rekomendacja (wspierać / nie wspierać / wspierać inaczej), szacunek pracy i szkic faz wdrożenia
po merge'u. Krótkie streszczenie decyzji dopisane do §5 tego planu.

**Kryterium odbioru:** użytkownik przeczytał dokument i podjął decyzję (albo świadomie ją odłożył);
kod aplikacji niezmieniony (`git diff` poza `.claude/` pusty po usunięciu spike'a).

### F3 — Okno i tray (parytet API)

> **Zrobione 2026-12-17:** test ręczny na skonwertowanej kopii prawdziwej bazy (4354 scrobble)
> zaliczony — tray, okno, liczby zgodne z `dump_stats`, sortowanie, stronicowanie, filtry, import
> CSV, foldery, odświeżanie na żywo. Uwagi z testu → §5 „Dopracowanie UI”.

**Cel:** wszystko, co dawało API HTTP, jest dostępne w aplikacji.

1. `commands.rs` — `get_status`, `get_scrobbles(filters, page, sort)`, `get_scrobbles_by_file(filters, page, sort)` (stronicowane w bazie — pkt 8),
   `get_total_time(filters)`, `import_csv(path) -> usize`, `open_data_dir`, `open_log_dir`.
   Każda zwraca `Result<T, AppError>`; DB przez `spawn_blocking`. Uprawnienia w
   `capabilities/default.json` — tylko to, czego okno potrzebuje.
2. Tray: tooltip = `"VLC Tracker — {message}"` + tytuł/plik bieżącego scrobbla i postęp
   (`1:12 / 1:30 ✓` gdy zapisany), **przycięty do 127 znaków** (limit Windows) z `…` — funkcja
   czysta z testem. Aktualizacja tooltipu tylko przy zmianie tekstu.
3. Frontend:
   - `src/types/` — schematy Zod dla `Status`, `ScrobbleModel`, `GroupedByFile`, `TotalTime`, `Filters`;
   - `src/services/tauri.ts` — opakowania `invoke`/`listen`, parsowanie Zodem, błędy jako `toast.error`;
   - `stores/status` (subskrypcja `status-changed`, odsubskrybowanie przy dispose), `stores/stats`
     (filtry + dane + `isLoading`/`loadError`);
   - `pages/main/` — karta statusu (z ostrzeżeniami z D8/D12), formularz filtrów (regex, od/do, „bez
     importowanych”), zakładki Historia / Pliki, czas łączny, import CSV (`tauri-plugin-dialog`
     → ścieżka → `import_csv` → toast z liczbą → odświeżenie), linki „Otwórz folder danych / logów”.
   - Wygląd: czysto i czytelnie na shadcn-vue, **bez** projektowania pod Last.fm — to następny plan.
   - **Okno (z review F1.6):** dziś okno z `tauri.conf.json` powstaje przed `setup`, więc gołe exe
     debug tworzy cache WebView2 w katalogu release, zanim zadziała bezpiecznik D7. Przy pracy nad
     oknem rozważyć `"create": false` + budowanie okna w `init` po bezpieczniku.
4. Testy: Vitest dla schematów Zod i formatowania czasu; Rust — test tooltipu.
5. **Kontrakt dat (po F1.5):** `playedAt`/`createdAt` przychodzą jako RFC 3339 UTC z `Z`
   (`2026-12-01T12:15:01.192Z`) — Zod `z.iso.datetime()`, wyświetlanie w czasie lokalnym po stronie
   UI. Filtry `fromDate`/`toDate`: frontend zamienia lokalny wybór (np. „od początku dnia”) na UTC
   i wysyła `toISOString()`. `id` — UUID małymi literami.
6. **Kontrakt `Status` (po F2/F2.1):** `totalDuration`, `scrobbleDuration` i `currentScrobble` mogą
   być `null` (`z.number().nullable()`), a `currentScrobble.videoDuration` też, dopóki długość nieznana;
   `warnings: string[]`. Komunikaty statusu to stałe angielskie teksty z `engine.rs`.
   **Dodane w realizacji F3:** `currentScrobbleSaved: boolean` (czy bieżący scrobble jest już
   zapisany — do ✓ w tooltipie i karcie statusu; `scrobbleDuration` modelu jest `null` aż do
   pierwszego zapisu czasu).

#### F3 — doprecyzowania przed realizacją (przegląd planu, decyzje użytkownika 2026-12-16)

7. **Język: całość po angielsku** — UI, menu traya (dziś „Pokaż okno” / „Zakończ” → „Show
   window” / „Quit”), tooltip, toasty. Komunikaty statusu z `engine.rs` już są po angielsku.
8. **Historia i Pliki jako data table shadcn-vue** (wzorzec „Data Table” z dokumentacji
   shadcn-vue, zbudowany na **`@tanstack/vue-table`** — sam komponent `Table` to tylko ostylowany
   `<table>`) z sortowaniem po kolumnach i stronicowaniem.
   **Stronicowanie i sortowanie po stronie bazy (decyzja użytkownika 2026-12-16)** — frontend nie
   dostaje kilku tysięcy wierszy naraz:
   - `get_scrobbles` i `get_scrobbles_by_file` przyjmują oprócz `filters` także `page`
     (`pageIndex`, `pageSize`, domyślnie 100, z górnym limitem w Rust) i `sort` (kolumna +
     kierunek) i zwracają `{ items, total }` (`total` = liczba wierszy po filtrach, do licznika
     stron). To zmiana kształtu względem API C# — świadoma.
   - Rust: `LIMIT ? OFFSET ?` + osobne `COUNT(*)` z tym samym `build_where`; kolumna sortowania jako
     **enum** mapowany na stały fragment SQL (nigdy tekst z frontendu w SQL); domyślne sortowanie
     jak dziś (Historia: `played_at DESC`, Pliki: `COUNT(*) DESC, file_name`), a przy równych
     wartościach drugi klucz (`id` / `file_name`) — stabilna kolejność między stronami.
   - TanStack w trybie `manualPagination` + `manualSorting`: zmiana strony / sortowania / filtrów
     = nowe wywołanie komendy (zmiana filtrów wraca na pierwszą stronę).
   - `get_total_time(filters)` bez zmian (jeden wiersz). `dump_stats` dalej używa pełnych list
     (funkcje bez stronicowania zostają albo stronicowanie jest opcjonalne — implementer wybiera
     prostsze).
   - Testy Rust: stronicowanie (granice, ostatnia niepełna strona, `total`), każda kolumna
     sortowania, stabilność kolejności.
9. **Odświeżanie na żywo:** Rust emituje zdarzenie **`scrobbles-changed`** (bez danych) po
   zapisie nowego scrobbla i po zapisie czasu oglądania (efekty `Insert` / `UpdateDuration`
   w `scrobbler/service.rs`, po udanym zapisie do bazy) oraz po imporcie CSV. Frontend
   (`stores/stats`) pobiera ponownie **bieżącą stronę** i czas łączny, **gdy okno jest widoczne**
   (ukryte → jedno pobranie przy pokazaniu), z prostym ograniczeniem (najwyżej raz na kilka
   sekund), bo `UpdateDuration` przychodzi co 20 s. Zdarzenie dopisane do kontraktu (Zod nie jest potrzebny — brak danych).
10. **Daty w filtrach: kalendarz shadcn-vue** (Date Picker: `Popover` + `Calendar`, zależność
    `@internationalized/date`). „Od” = początek wybranego dnia lokalnie, „do” = koniec dnia
    lokalnie → UTC `toISOString()` (pkt 5).
11. **Zależności (do nazwania w raporcie):** Rust — `tauri-plugin-dialog` (okno wyboru pliku CSV),
    `tauri-plugin-opener` (otwieranie folderów danych/logów; alternatywnie własna komenda —
    implementer wybiera prostsze i uzasadnia); npm — `@tauri-apps/plugin-dialog`,
    `@tauri-apps/plugin-log` (D9), ewentualnie `@tauri-apps/plugin-opener`, `@tanstack/vue-table`,
    `@internationalized/date`, `vue-sonner` (toasty shadcn-vue) oraz to, co dociąga `shadcn-vue add`
    (`reka-ui`, `lucide-vue-next`…). Wtyczki JS przypięte do tej samej wersji minor co ich
    odpowiedniki w Rust.
12. **Uprawnienia** (`capabilities/default.json`): tylko potrzebne — `dialog:allow-open`,
    `log:default`, ewentualnie `opener:allow-open-path` zawężone do katalogów aplikacji.
13. **Tooltip bez nazwy na sztywno:** prefiks z `productName` (`app.package_info().name`), bo przed
    F4 zmieniamy nazwę aplikacji.
14. **Okno tworzone po bezpieczniku D7 — robimy** (nie „rozważyć”): `"create": false` w
    `tauri.conf.json`, okno budowane w `init` po bezpieczniku i po stanie aplikacji.
15. **Kolejność w `stores/status`:** najpierw `listen('status-changed')`, potem `get_status`, żeby
    zmiana między wywołaniami nie przepadła.

**Kryterium odbioru:** każdy wiersz P5–P10 z §0.1 sprawdzony ręcznie na kopii prawdziwej bazy;
liczby zgodne z API działającej wersji C# — metoda z F1 pkt 10.

**Nowe w Rust (oczekiwane):** `#[tauri::command]`, `State<'_, T>`, serializacja błędów, `spawn_blocking`.

### F4 — Autostart i instalator

> **Zrobione 2026-12-18.** Test ręczny instalatora zaliczony (instalacja, scrobble, odinstalowanie
> z danymi). **Niesprawdzone:** start po wylogowaniu i zalogowaniu — wpis `Run` powstał poprawnie;
> sprawdzić po docelowej instalacji w F5. Świadomie zostawione: ręczna aktualizacja z „Uninstall
> before installing” gubi autostart (rozwiązane 2026-12-19: o autostart pyta instalator).

**Cel:** instalowalna wersja release zastępująca wersję Inno.

0. **Najpierw zmiana nazwy i identyfikatora** — patrz §5 „Zmiana nazwy i identyfikatora”
   (decyzja użytkownika 2026-12-15: wsparcie dla więcej niż VLC; nazwa **Vidzi** — 2026-12-18).

1. **Zmienione 2026-12-19 (decyzja użytkownika):** o autostart pyta instalator (pole na ostatniej
   stronie, przy każdej ręcznej instalacji od nowa), aplikacja go nie rusza; plugin i `state.json`
   usunięte. Szczegóły w `build.md`. Pierwotnie: `tauri-plugin-autostart` (Windows: wpis w `HKCU\…\Run`); w parytecie autostart **włączany przy
   pierwszym uruchomieniu** release (jak dziś robi instalator), bez przełącznika w UI (przełącznik
   = następny plan). Flaga „już włączono” w pliku stanu w katalogu danych, żeby nie nadpisywać
   późniejszego wyboru użytkownika.
2. Bundle: tylko NSIS (`"targets": ["nsis"]`), `installMode: "currentUser"`, skrót w menu Start,
   ikona z D11. Sprawdzić rozmiar instalatora i zapisać w `build.md`.
3. Release: `pnpm tauri build` → `src-tauri/target/release/bundle/nsis/Vidzi_{VERSION}_x64-setup.exe`
   (dokładną nazwę potwierdzić po pierwszym buildzie).
4. `.claude/docs/build.md` przepisany pod Tauri; skill `github-release` — wersja z `Cargo.toml`,
   artefakt NSIS, krok checklisty D12 („odinstaluj wersję Inno”) w notatkach pierwszego wydania.

**Kryterium odbioru:** instalacja na czystym koncie użytkownika (albo po odinstalowaniu wersji C#):
aplikacja startuje po zalogowaniu, ikona w trayu, scrobbluje do bazy z `settings.json`.

### F5 — Weryfikacja parytetu, sprzątanie, merge

> **Etapy 1–3 zrobione 2026-12-19, zostaje etap 4 (merge i wydanie).** Prawdziwa historia
> przekonwertowana do `G:\MyStuff\Vidzi\tracker.db`: 4362 wiersze, sumy równe, oryginał bez zmian.
> Vidzi 0.1.0 zainstalowane i sprawdzone na żywo: 8 odtworzeń = 8 wierszy, tyle samo co w starej
> wersji działającej równolegle. Konwerter usunięty, ostatnio jest w commicie `5aa6781`.
> **Niesprawdzone:** start po wylogowaniu i zalogowaniu (wpis `Run` powstał poprawnie) —
> użytkownik sprawdzi 2026-12-20; etap 3 zrobiony wcześniej na jego prośbę.

1. ~~**Test równoległy**~~ — **pominięty decyzją użytkownika (2026-12-16):** silnik sprawdzony
   ręcznie w F2/F2.1, oryginał bazy na G: zostaje nietknięty jako kopia na powrót. Kolejność
   potwierdzona: F3 → F4 → F5 (pełny plan), **potem wdrożenie mpv** (§5 „mpv — wynik F2.5”), po
   którym użytkownik przenosi się z VLC na mpv. Pierwotny opis testu (dla porządku):
   **Test równoległy (1–3 dni, użytkownik):** wersja C# zainstalowana i działająca na prawdziwej
   bazie; build release Tauri z własnymi katalogami (D7 — nie dzieli plików z C#) i własną,
   **pustą** bazą (bez `dbPath`). Porównanie: te same pliki, te same godziny
   (±2 s), `VideoDuration` równe, `ScrobbleDuration` różnice tylko tam, gdzie B2/B5 to tłumaczą.
   Skrypt porównujący — Node `node:sqlite`, w scratchpadzie, nie w repo; mapuje kolumny EF
   (`FileName`, `Date` lokalny) na nowy schemat (`file_name`, `played_at` UTC).
2. Usunięcie `VlcTracker.Service/` i `.config/dotnet-tools.json`; usunięcie komentarzy-odsyłaczy
   do C# z `engine.rs`.
3. Dokumentacja Claude docelowa: `CLAUDE.md` i `architectural_patterns.md` przepisane pod Tauri
   (maszyna stanów, efekty, kontrakt komend/zdarzeń, katalogi danych, schemat i zasada migracji
   „tylko dopisujemy `M::up`”), agent `csharp-code-reviewer` usunięty,
   `plan-execution` z zakresami Rust / Vue.
4. **Przejście na prawdziwą historię** (instalator zbudowany z gałęzi): odinstalowanie wersji C# → **konwersja prawdziwej bazy**
   (`convert_ef_db G:\MyStuff\VlcTracker\tracker.db <nowy plik>`; oryginał zostaje nietknięty jako
   kopia na rollback) → w `settings.json` Tauri (`%APPDATA%\me.skic.vidzi\`) ręcznie:
   `dbPath` na nowy plik, `vlcPassword` i ewentualnie próg z pliku C# → instalacja Tauri. Po
   potwierdzeniu, że działa: usunięcie `examples/convert_ef_db.rs` (zostaje w historii git).
5. Merge `refactor/tauri` → `main` (merge commit, bez squasha — historia faz zostaje), usunięcie
   gałęzi po potwierdzeniu użytkownika.
6. **Wydanie z `main`** (`github-release`) — po merge'u (decyzja użytkownika 2026-12-18).

**Kryterium odbioru planu:** wszystkie wiersze §0.1 zrealizowane, B1–B4 naprawione, B5 przeanalizowane i naprawione wg analizy,
B6 i pozostałe dziwactwa silnika (F2.1) przeanalizowane, każde poprawione albo opisane jako świadoma decyzja; `main` zawiera wyłącznie wersję Tauri.

#### F5 — plan szczegółowy (zatwierdzony 2026-12-19)

W razie różnic z listą wyżej obowiązuje ta wersja.

**Stan wyjściowy:** testy Rusta (131) i frontendu (34), clippy, lint i typy przechodzą. Drzewo robocze jest czyste.
**Twoje decyzje:** baza w `G:\MyStuff\Vidzi\tracker.db`, folder C# usuwany w całości, `logo.ico` nie zostaje, wersja `v1.0.0`.

##### Etap 1. Sprzątanie (jedyna zmiana zachowania: znika ostrzeżenie o starej wersji)
- Usunąć `VlcTracker.Service/` razem z plikami spoza gita (także instalator 0.2.0), `.config/dotnet-tools.json` i `.claude/agents/csharp-code-reviewer.md`. Powrót do C# będzie wymagał zbudowania go z historii gita.
- `eslint.config.js`, `vitest.config.ts`: usunąć wykluczenia dla C#.
- `src-tauri/src/` (głównie `scrobbler/engine.rs`, poza tym `service.rs`, `status.rs`, `commands.rs`, `vlc/`, `db/`): usunąć odsyłacze `C#: …`. Jeśli komentarz tłumaczy *dlaczego*, zostaje przeredagowany bez odwołania do C#.
- Usunąć sprawdzanie, czy działa stara wersja (zmiana D12, Twoja decyzja z 2026-12-19): `old_version.rs` z testami, `check_old_version` i jego wywołanie w `lib.rs`, nieużywane już `add_warning` w `status.rs` oraz wzmianki w `build.md`. D12 w planie migracji dostaje adnotację.
- Samo pole `warnings` w statusie zostaje, bo pokazuje nieznane klucze z `settings.json`. Kontrakt z Vue się nie zmienia.
- Obie wersje mogą działać równolegle: każda pisze do własnej bazy, więc w żadnej nic się nie dubluje.
- Zostają: odmowa otwarcia bazy EF i F1, import dat lokalnych z CSV oraz `dump_stats.rs` (zmienione tylko komentarze).
- `CLAUDE.md`: opis gotowej aplikacji, bez sekcji o refaktorze i C#. Trafiają tam konwencje Tauri z §1 i §2 planu, a folder `vlc-scrobbler` zmienia się na `vidzi`.
- `architectural_patterns.md`: napisany od nowa na podstawie kodu Rust (maszyna stanów, efekty, komendy i zdarzenia, katalogi danych, schemat, migracje tylko przez dopisanie `M::up`).
- `build.md`, `frontend_conventions.md`, skill `plan-execution`, agenci `implementer`, `rust-code-reviewer` i `vue-code-reviewer`: usunąć zakres C#.
- Wykonuje `implementer`, potem review Rust i Vue oraz pełne testy. **Pytam o commit 1.**

##### Etap 2. Przejście na prawdziwą historię (każdy krok po Twojej zgodzie)
1. Buduję instalator z gałęzi (`pnpm tauri build`, wersja 0.1.0). Z ustawień C# odczytuję próg i port, bez wypisywania hasła.
2. VlcTracker zostaje zainstalowany i działa dalej jako tymczasowy backup. Nie zamykam go i nie sprawdzam. Odinstalujesz go, kiedy zechcesz.
3. Kopiuję bazę z `G:` do katalogu tymczasowego (gdy VLC nic nie odtwarza), sprawdzam spójność kopii (`PRAGMA integrity_check`) i konwertuję **kopię** do `G:\MyStuff\Vidzi\tracker.db`. Porównuję liczbę wierszy i sumy kopii z nową bazą. Oryginał tylko czytam, dalej dopisuje do niego VlcTracker.
   - Odtworzenia między kopią a pierwszym startem Vidzi trafią tylko do starej bazy, więc kroki 3–6 robimy jeden po drugim.
4. Ty instalujesz Vidzi i **odznaczasz uruchomienie** na ostatniej stronie.
5. Tworzę `%APPDATA%\me.skic.vidzi\settings.json` (UTF-8 bez BOM) z `dbPath`, hasłem z ustawień dev oraz progiem i portem z C#.
6. Ty uruchamiasz Vidzi i sprawdzasz historię, nowy scrobble oraz start po wylogowaniu i zalogowaniu.

##### Etap 3. Usunięcie konwertera (gdy potwierdzisz, że działa)
- Usunąć `examples/convert_ef_db.rs`, wpis `[[example]]` w `Cargo.toml` i wzmianki w dokumentacji. `chrono-tz` zostaje, bo używają go testy `time.rs`.
- `error.rs`: komunikat o starej bazie nie może już odsyłać do konwertera. Propozycja: „baza w starym formacie VLC Tracker, Vidzi jej nie czyta; ustaw `dbPath` na inny plik”.
- W planie migracji oznaczyć F5 jako zrobione. Testy i review. **Pytam o commit 2.**

##### Etap 4. Merge i wydanie
- `git merge --no-ff refactor/tauri` na `main`, bo zwykły merge zrobiłby fast-forward bez merge commita. Push wyśle też 3 lokalne commity z `main`, których nie ma na GitHubie. **Pytam przed merge'em i przed pushem.**
- Gałąź usuwam dopiero po Twoim potwierdzeniu.
- Wydanie `v1.0.0` skillem `github-release`: `CHANGELOG.md` z informacją, że Vidzi ma osobną bazę, a VLC Tracker można odinstalować (bez nieaktualnego „every play is counted twice”, także w skillu i `build.md`). **Pytam o treść, commit i publikację.**
- Aktualizacja u Ciebie z 0.1.0 do 1.0.0: instalator pyta o autostart na ostatniej stronie. Potem sprawdzam wpis `Run`.

##### Poza zakresem
- Uwagi do UI, updater i mpv (§5 planu).

---

## 4. Ryzyka

| Ryzyko | Ograniczenie |
|---|---|
| Subtelna zmiana zachowania przy przepisaniu silnika | port linijka po linijce + testy scenariuszy (F2) + test równoległy (F5) |
| Zapis do prawdziwej bazy w trakcie developmentu | D7 (identyfikator `.dev` + bezpiecznik w debug), kopie bazy do testów ręcznych; plik na G: tylko do odczytu do F5 |
| Konwersja gubi albo przekłamuje historię | konwerter nie modyfikuje źródła; kontrola liczby wierszy i sum przed/po (kod wyjścia ≠ 0 przy różnicy); próba na kopii w F1.5; `dump_stats` porównany z liczbami z F1 |
| Rollback do C# po przejściu | oryginalny plik EF zostaje nietknięty; tracimy tylko scrobble dopisane po konwersji |
| Dwa pollery po aktualizacji (stara + nowa wersja) | B1 (w obrębie Tauri), D12 (wykrycie starej wersji) |
| Nowicjusz w Rust nie rozumie, co dostał | §0.3, sekcja „Nowe w Rust” w każdym raporcie, krótkie fazy |
| Wolny pierwszy build Rusta (kilka minut) | normalne; `target/` w `.gitignore`, kolejne buildy przyrostowe |

## 5. Otwarte pytania

- **B5** — klucz tożsamości wybierany po analizie odpowiedzi VLC przy „Otwórz folder” (F2).
- ~~**Wersja pierwszego wydania Tauri**~~ — `v1.0.0` (decyzja użytkownika 2026-12-19).
- **Zmiana nazwy i identyfikatora — przed F4 (pierwszym wydaniem Tauri).** Decyzja użytkownika
  2026-12-15: nazwa ma się zmienić, bo aplikacja ma wspierać nie tylko VLC (mpv — F2.5 i plan po
  merge'u). **Ustalone 2026-12-18: Vidzi** (*vidi* + „widzi” + *video*; bez VLC i bez „scrobble”
  w nazwie): `productName` `Vidzi`, identyfikator `me.skic.vidzi` (dev `me.skic.vidzi.dev`), exe
  `vidzi.exe`, repo na GitHubie `vidzi` (zmiana w F4, potem `git remote set-url`), folder lokalny
  `F:\repos\vlc-scrobbler` na razie bez zmian. Zmienić `tauri.conf.json`,
  `tauri.dev.conf.json` (`.dev`), `Cargo.toml` (nazwa pakietu → exe), teksty w trayu, CLAUDE.md
  i plan. **Musi być przed pierwszym wydaniem:** identyfikator wyznacza katalogi danych (D7) —
  zmiana po wydaniu przenosi ustawienia i bazę domyślną. Zrobione w F4.
- **BŁĄD: nieudany zapis scrobbla przepada — do naprawy po merge'u** (znalezione w F5, 2026-12-19,
  przez czytanie kodu; nieodtworzone na żywo). Gdy `Effect::Insert` się nie uda (np. dysk z bazą
  na chwilę zniknie albo baza jest zablokowana), `service.rs` tylko loguje „Cannot save scrobble
  of …”, a silnik (`engine.rs`) uznaje scrobble za zapisany. Wiersz nie powstaje, zapis nie jest
  ponawiany, a późniejsze `UPDATE`-y czasu oglądania nie trafiają w żaden wiersz i nie zgłaszają
  błędu.
  - Do ustalenia: jak silnik ma się dowiedzieć o porażce (pozostając czysty, bez I/O), jak długo
    i jak często ponawiać, co przy zmianie pliku i zamknięciu aplikacji, zanim zapis się uda, oraz
    czy pokazać błąd w oknie / trayu. `UPDATE`, który zmienił 0 wierszy, powinien być błędem
    w logu.
  - Testy: nieudany zapis, potem udany — dokładnie jeden wiersz z właściwym czasem oglądania.
- **Folder pliku w scrobblach — po merge'u.** Życzenie użytkownika 2026-12-15: oprócz nazwy pliku
  przechowywać też jego **folder**. Kolejność (decyzja użytkownika):
  1. **Edycja scrobbli w UI** (nowa funkcja po merge'u) — najpierw, bo użytkownik musi ręcznie
     posprzątać część wpisów (m.in. 79 × `H:\` z §0.2).
  2. **Nowe kolumny** = nowe `M::up` w `MIGRATIONS`. **Zmienione decyzją F2.5 (2026-12-16):**
     zamiast samej `folder` — `source` (`file`/`stream`/`disc`, NULL dla historii), `location`
     (pełna ścieżka albo URL; folder wyliczany z niej), `live`, `player` — szczegóły
     [`mpv — analiza.md`](<mpv — analiza.md>) §8. Skąd ścieżka: VLC — `uri` z `playlist.json`
     (potwierdzone w zrzutach B5: `file:///…`, `cdda://H:/`), mpv — `path`.
  3. **Odtworzenie folderów dla istniejących scrobbli** — jednorazowy skrypt/program (np.
     `examples/`), który szuka plików o danej nazwie w **obecnej lokalizacji** na dysku (wskazane
     przez użytkownika katalogi) i uzupełnia `folder`. Zasady: najpierw tryb „na sucho” z raportem
     (znaleziono / brak / kilka kandydatów), niejednoznaczne i nieznalezione zostają `NULL` (albo
     do ręcznego rozstrzygnięcia w edycji z pkt 1); działa na kopii bazy, a na prawdziwej dopiero
     po akceptacji raportu przez użytkownika. Uruchamiany **po** sprzątaniu z pkt 1.
  4. **Miniaturki filmików na liście scrobbli — do analizy** (życzenie użytkownika 2026-12-16),
     dopiero gdy jest `folder` (pkt 2–3), bo potrzebna jest pełna ścieżka do pliku. Do sprawdzenia:
     skąd wziąć miniaturkę (cache miniatur Windows przez Shell API, klatka wyciągnięta np. przez
     ffmpeg, okładka z metadanych / `artwork_url` z VLC dla audio); co, gdy plik już nie istnieje
     albo leży na odłączonym dysku; gdzie i jak cache'ować wynik (katalog danych aplikacji,
     a nie baza); jak podać obrazek do Vue (protokół `asset:` albo własna komenda) i czy ładować
     leniwie tylko widoczne wiersze. Wynik analizy: rekomendacja + koszt (nowe zależności,
     wydajność przy długiej liście) do decyzji użytkownika. Dla streamów z YouTube yt-dlp podaje
     gotowy URL `thumbnail` (F2.5, §8 analizy).
- **Dopracowanie UI — po merge'u.** Zbiorcza lista uwag użytkownika do okna (dopisywać tu
  kolejne; poprawki błędów blokujących F3 robimy od razu, reszta czeka):
  - **Dark mode** (2026-12-17): ciemny motyw okna — shadcn-vue ma gotowe zmienne CSS dla `.dark`;
    do ustalenia przełącznik (systemowy motyw Windows przez `prefers-color-scheme` / Tauri `theme`
    vs ręczny wybór zapamiętany w ustawieniach UI) i czy ikona traya też ma wariant ciemny.
  - **Długie tytuły rozpychają tabelę** (2026-12-17, z testu ręcznego F3): przy długim tytule /
    nazwie pliku tabela dostaje poziomy scroll. Tekst w kolumnie ma się przycinać (`truncate`
    z `…`, stała/maksymalna szerokość kolumny, pełna nazwa w podpowiedzi `title` / tooltipie).
  - **Filtry bez przycisku „Apply”** (2026-12-17, z testu ręcznego F3): filtry nakładają się same
    po zmianie, z debounce (np. ~300–500 ms dla pola regex; data / checkbox od razu). Uwaga przy
    wdrożeniu: niedokończony regex w trakcie pisania jest często niepoprawny — błąd pokazywać
    inline przy polu (bez lawiny toastów), dane zostają z ostatniego poprawnego filtra (tak już
    działa store po review F3).
  - **Import CSV otwiera ostatnio użyty folder** (2026-12-17). **Sprawdzone w teście F3: samo
    nie działa** — okno za każdym razem startuje w „Dokumentach” (pamięć ostatniego folderu przez
    Windows nie zadziałała z `tauri-plugin-dialog`). Więc aplikacja pamięta sama: frontend
    zapisuje folder ostatniego importu (preferencja UI — `localStorage` albo
    `tauri-plugin-store`, por. D8) i przekazuje go jako `defaultPath` do `open()`.
  - **Znacznik progu scrobbla na pasku postępu** (2026-12-17, z testu ręcznego F3): pionowa
    linia na pasku postępu karty statusu w miejscu `percentageRequiredToScrobble` (np. 70%), żeby
    było widać, od kiedy scrobble się zapisze. Próg trzeba dać frontendowi — np. pole w `Status`
    albo osobna komenda z ustawieniami tylko do odczytu (Zod + Rust razem).
  - **Zaokrąglanie liczb w postępie** (2026-12-18, z testu ręcznego F4): komunikat „Scrobble
    progress” pokazuje próg jako `/62.9999999999` (błąd zmiennoprzecinkowy z `0.7 × długość`).
    Tekst powstaje w jednym miejscu, `engine.rs` (`format!("Scrobble progress: {}s/{}s", …)`),
    i trafia do karty statusu i tooltipa traya. Formatować obie liczby do pełnych sekund
    (`72s/63s`); zmienia się tylko tekst, próg w silniku zostaje dokładny.
  - **Za małe okno domyślne** (2026-12-18): „Show window” otwiera okno 800×600
    (`app.windows` w `tauri.conf.json`), za małe na tabelę. Ustalić większy rozmiar domyślny
    i minimalny; do rozważenia zapamiętywanie rozmiaru i położenia (oficjalny
    `tauri-plugin-window-state`).
  - **Dwuklik na ikonie w trayu otwiera okno** (2026-12-19, z testu ręcznego F5): tak działa
    większość aplikacji. Ma robić to samo co „Show window” w menu traya (pokazać okno i dać mu
    fokus, także gdy jest zminimalizowane); menu pod prawym przyciskiem zostaje.
- **Automatyczne aktualizacje — po merge'u** (życzenie użytkownika 2026-12-18). Oficjalny
  `tauri-plugin-updater`, nowe wersje z GitHub Releases (`MarcinSkic/vidzi`, repo publiczne).
  - Do zrobienia: para kluczy podpisu aktualizacji (darmowa, wymagana przez plugin; to nie jest
    certyfikat Windows) — klucz prywatny poza repo i z kopią zapasową, bo bez niego zainstalowane
    wersje nie przyjmą aktualizacji; `bundle.createUpdaterArtifacts`; plik `latest.json`
    i podpis jako artefakty wydania → skill `github-release` i `build.md`.
  - Do decyzji: kiedy sprawdzać (start / co jakiś czas / ręcznie z traya) i czy pytać przed
    instalacją. Przed restartem bieżący scrobble musi zostać zapisany (flush jak w B2a).
  - Autostart: aktualizacja ma zostawić wybór użytkownika bez pytania — updater ma uruchamiać
    instalator pasywnie (`/P`, bez ostatniej strony) i z `/UPDATE`; **sprawdzić przy wdrożeniu**.
  - Pierwszą wersję z updaterem trzeba zainstalować ręcznie.
- **Discord Rich Presence — „co oglądam” (po merge'u, „na kiedyś”).** Osobny plan:
  [`Discord — plan.md`](<Discord — plan.md>) (2026-12-17). Zależy od folderu/`location` (punkt
  wyżej): mapowanie folder → wpis AniList podany przez użytkownika, wysyłane tylko sprawdzone dane.
- **mpv — wynik F2.5 (2026-12-16).** Analiza: [`mpv — analiza.md`](<mpv — analiza.md>).
  Decyzje użytkownika: **wspieramy mpv po merge'u** (JSON IPC przez named pipe, polling co 1 s,
  ten sam silnik z wejściem niezależnym od odtwarzacza); **transmisje na żywo** scrobblowane po
  stałym czasie oglądania (wartość przy wdrożeniu), `video_duration` = NULL; **model danych**
  `source`/`location`/`live`/`player` zamiast samej `folder` (punkt wyżej); **`file_name` streamu
  = tytuł**. Do potwierdzenia przy planie wdrożenia: skrypt Lua (jeden pipe na okno) i czy
  aplikacja ma go sama instalować. Szkic faz: §10 analizy.
- ~~Commit setupu Claude na `main`~~ — zrobione (`9f39d28`), `refactor/tauri` od tego commita.
