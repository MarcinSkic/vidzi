# Edycja ustawień w oknie: plan (#12)

Branch `feat/settings-window`, na końcu PR. Jedna nowa migracja bazy, bez nowych zależności.

## Czy issue jest aktualne
- **Nadal potrzebne:** nie ma żadnej komendy zapisu, a `settings.json` jest czytany tylko przy starcie.
- **Brakuje klucza** `liveMinutesRequiredToScrobble` (transmisje na żywo); plan go obejmuje.
- **Nieaktualne „po #21 także mpv”:** mpv już działa, więc oba włączniki robimy od razu. #24 też jest gotowe.
- **Zmienia się zasada D8:** dziś istniejący plik nigdy nie jest nadpisywany. Od teraz: tylko po zmianie zrobionej w oknie.
- Jeśli się zgodzisz, poprawię treść issue (brakujący klucz i ustalenia poniżej).

## Ustalenia
- **Od razu czy po restarcie:** wszystko działa od razu, oprócz `dbPath`, przy którym okno napisze, że potrzebny jest restart.
- **Zapis:** każde pole osobno, po Enterze lub wyjściu z pola, jak w zakładce Discord. Bez przycisku „Save”.
- **Nieznane klucze** zostają w pliku. Zapis zmienia tylko to, co zmieniono w oknie, więc ręczne poprawki nie giną; układ i kolejność kluczy mogą się zmienić.
- **Niepoprawny plik:** przy starcie nadal odmowa. Gdy ktoś zepsuje go w trakcie działania, zapis z okna kończy się błędem i plik zostaje nietknięty.
- **Hasło VLC:** ukryte kropkami, z przyciskiem „pokaż”. Nigdy nie trafia do logów.
- **Okładka czy miniaturka, globalnie:** `thumbnailSource` w `settings.json`: `cover` (domyślnie, jak dziś) lub `file`. Gdy wybranego obrazka nie ma, pokazuje się drugi.
- **To samo dla folderu:** „jak globalnie” (domyślnie), okładka lub miniaturka, w formularzu folderu w zakładce Discord i w bazie obok jego reszty. Dotyczy więc tylko folderów z tej listy. Decyduje ten sam folder, który decyduje o wpisie AniList; plik z własnym wpisem też stosuje wybór swojego folderu. Wybór działa tylko na listy, nie na Discorda ani kartę statusu, i formularz to napisze.
- **Włączniki odtwarzaczy:** `trackVlc` i `trackMpv`, oba domyślnie `true`. Wyłączenie w trakcie odtwarzania zapisuje obejrzany czas już policzonego scrobbla.

## Faza 1: zapis ustawień (Rust) — zrobione
- `settings.rs`: nowe klucze; `save` czyta plik ponownie, podmienia zmienione klucze, sprawdza całość tą samą funkcją co przy starcie i zapisuje przez plik tymczasowy.
- `dbPath` jest sprawdzany przed zapisem (pełna ścieżka, istniejący folder, nie stara baza VLC Tracker), bo zły zablokowałby następny start. Okno uprzedzi, że dane nie są przenoszone.
- `SettingsState` zamiast `LoadedSettings`; komendy `get_settings` i `save_settings`, zdarzenie `settings-changed`. „Open data folder” nadal otwiera folder bazy używanej teraz.

## Faza 2: działanie od razu (Rust) — zrobione
- `service.rs` dostaje nowe ustawienia kanałem i przekazuje je do `Tracker` i `StatusState` (próg na pasku postępu).
- `sources.rs`: osobny kanał zdarzeń dla VLC przez HTTP, okien VLC ze skryptem i mpv. Zamknięcie kanału kończy jego zadania, tak jak dziś przy wyjściu. Zmiana portu lub hasła wymienia tylko klienta HTTP i nie przerywa scrobbla.
- `Tracker`: usunięcie źródeł wyłączonego odtwarzacza i brak ostrzeżeń o nim. Nowy komunikat, gdy oba są wyłączone; bez tego karta statusu pokazywałaby ostatni plik.
- Pętla dostaje własny takt co sekundę, bo ponawianie zapisu do bazy opiera się dziś na odpowiedziach VLC.
- `lib.rs`: poziom logów zmieniany w locie, także dla logów z okna.
- `db/mod.rs`: nowa migracja, kolumna `thumbnail_source` w `discord_folders` (`NULL` = jak globalnie). Pole w `DiscordFolder` i `FolderForm` (`db/discord.rs`).
- `thumbnails.rs`: kolejność źródeł według wyboru folderu, a bez niego według globalnego.

## Faza 3: zakładka Settings (Vue) — zrobione
- Trzecia zakładka obok Statistics i Discord, z sekcjami: Players, Scrobbling, Pictures, Advanced (baza, logi). Próg w procentach.
- `types/settings.ts` (Zod), `stores/settings.ts`, `SettingsTab.vue` z małymi polami. Błąd pod polem, nieudany zapis w toaście.
- Formularz folderu (`DiscordFolderForm.vue`, także przy dodawaniu folderu) dostaje wybór obrazka; schemat Zod w `types/discord.ts`.
- `stores/thumbnails.ts`: zmiana wyboru globalnego lub folderu odświeża obrazki na listach.

## Sprawdzenie
- Testy Rust: zachowane nieznane i ręcznie zmienione klucze, odrzucone wartości, zepsuty plik nietknięty, wyłączenie odtwarzacza w trakcie, zmiana portu bez podwójnego scrobbla, kolejność obrazków (globalnie, folder, folder w folderze), migracja istniejącej bazy. Vitest: schemat, store, pola.
- Ręcznie w `pnpm tauri:dev`: złe i dobre hasło VLC, oba włączniki podczas odtwarzania, zmiana progu w trakcie, `dbPath` po restarcie.
- Aktualizacja `CLAUDE.md` (D8, Runtime), `.claude/docs/` i `vlc/README.md`.

## Poza zakresem
- Pozostałe ustawienia Discorda (zostają w swojej zakładce i w bazie), motyw, przenoszenie bazy, autostart.

## Szczegóły implementacji

Zatwierdzone przez użytkownika 2027-01-02. Fazy po kolei: 1 → 2 → 3. Po każdej fazie wszystkie testy przechodzą.

### Faza 1 (Rust)
- `Settings` dostaje `track_vlc: bool` (true), `track_mpv: bool` (true), `thumbnail_source: ThumbnailSource` (`enum { Cover, File }`, małe litery, domyślnie `Cover`). `Debug` dla `Settings` nie może wypisać hasła.
- Jedna zmiana naraz: `enum SettingsChange` (`DbPath(Option<PathBuf>)`, `VlcPort(u16)`, `VlcPassword(String)`… po jednym wariancie na klucz), serde camelCase, czyli w JSON `{ "vlcPort": 9080 }`. Dzięki temu dwa szybkie zapisy nie cofają się nawzajem, a zserializowana zmiana to gotowy klucz i wartość do podmiany.
- `settings::save(path, change) -> Result<LoadedSettings, AppError>`: odczyt pliku jako mapa JSON → podmiana klucza → `parse` całości → zapis do pliku tymczasowego w tym samym folderze → zmiana nazwy. Brak pliku = zaczynamy od domyślnych. Plik niepoprawny już przed zmianą = błąd, bez zapisu. Nieznane klucze i ich wartości zostają. Pusty `dbPath` zapisuje się jako `null`.
- Sprawdzenie nowego `dbPath` (osobna funkcja, przed zapisem, tylko przy zmianie tego klucza): pełna ścieżka, folder istnieje, ścieżka nie jest folderem; istniejący plik musi dać się otworzyć przez `db::open_read_only` (odrzuca starą bazę i plik, który nie jest bazą) i nie może mieć nowszego schematu niż aplikacja. Niczego nie tworzy.
- `SettingsState` (stan Tauri, `Mutex`) zamiast `LoadedSettings`: bieżące ustawienia i ścieżka bazy otwartej przy starcie. Zapisy po kolei (jeden zamek na odczyt, zapis i zastosowanie), dysk poza głównym wątkiem.
- Komendy: `get_settings() -> SettingsView` i `save_setting(change) -> ()`. `SettingsView { settings (spłaszczone), activeDbPath, defaultDbPath, isRestartNeeded }`; `isRestartNeeded` = ścieżka wynikająca z ustawień różni się od używanej. Zdarzenie `settings-changed` z tym samym kształtem, tylko po udanym zapisie.
- Błędy po angielsku, jako warianty `AppError`; hasło i ścieżki użytkownika nie trafiają do logów.
- `open_data_dir` korzysta ze ścieżki używanej teraz.

### Faza 2 (Rust)
- `ScrobblerHandle::apply(&Settings)` wysyła ustawienia kanałem do pętli `run`; ta zmienia `Tracker` (`EngineSettings`), `StatusState` (próg) i źródła. Zmiana progu w trakcie działa od następnej sekundy i nie cofa zapisanego scrobbla.
- `sources.rs`: struktura z osobnymi odbiornikami: VLC HTTP, okna VLC, mpv, procesy; asynchroniczne „następne zdarzenie” z dowolnego z nich, bezpieczne w `select!`. Wyłączenie = zamknięcie odbiornika; osobne kanały są potrzebne też po to, aby zaległe zdarzenia nie przywróciły usuniętego źródła. Port lub hasło: nowy klient i kanał tylko dla HTTP, `Engine` tego źródła zostaje. Ustawienia bez zmian dla danego odtwarzacza nie ruszają jego zadań.
- `Tracker`: usunięcie źródeł odtwarzacza przez `shutdown()` (zapis obejrzanego czasu, jak w `add_vlc_window`), zero procesów w `Untracked` dla wyłączonego i czyszczenie jego ostrzeżeń od razu. `shown()` po wyłączeniu nie może zostawić starego pliku na karcie, w tooltipie ani na Discordzie: komunikat „No player is tracked” (oba wyłączone) albo `NOTHING_PLAYING`.
- Szybkie wyłączenie i włączenie VLC: nazwa pipe'a może być jeszcze zajęta; istniejące ponawianie w `open_vlc_pipe` ma to obsłużyć bez mylącego ostrzeżenia, o ile da się to zrobić prosto.
- Takt co sekundę w pętli `run` dla ponawiania zapisu i statusu, także gdy oba odtwarzacze są wyłączone.
- Logi: plugin budowany z poziomem `Trace` i filtrem według `log::max_level()` (logi z okna omijają `max_level`, więc sam `set_max_level` nie wystarczy); potem `log::set_max_level`. `reqwest` i `hyper_util` nadal najwyżej `warn`.
- Migracja: `ALTER TABLE discord_folders ADD COLUMN thumbnail_source TEXT CHECK (thumbnail_source IN ('cover', 'file'))`, `NULL` = jak globalnie. `DiscordFolder` i `FolderForm` dostają `thumbnail_source: Option<ThumbnailSource>` (JSON `thumbnailSource`, `null` = jak globalnie).
- `thumbnails::sources` dostaje wybór globalny; folder z `find_file` go nadpisuje. `File`: najpierw miniatura Windows, potem okładka. Plik poza listą folderów: wybór globalny. `Answer::NotYet` nadal kończy szukanie.

### Faza 3 (Vue)
- `types/settings.ts`, funkcje w `services/tauri.ts` (`getSettings`, `saveSetting`, `onSettingsChanged`, wybór pliku bazy), `stores/settings.ts` na wzór `stores/discord.ts`.
- `SettingsTab.vue`: Players (włączniki, port i hasło VLC z przyciskiem pokaż/ukryj), Scrobbling (próg w %, minuty transmisji, zapis daty), Pictures (okładka / miniaturka), Advanced (plik bazy z wyborem i „domyślny”, poziom logów). Bez nowych paczek.
- Pole zapisuje się po zdarzeniu `change`; niepoprawna wartość = błąd pod polem i brak zapisu. Hasła nie logujemy, także w treści błędu.
- Baza: uwaga, że dane nie są przenoszone i że nowy, nieistniejący plik oznacza pustą bazę; po zapisie informacja o restarcie (`isRestartNeeded`) z używaną teraz ścieżką. Bez przycisku restartu: wystarczy zamknąć aplikację z traya i uruchomić ją ponownie.
- `DiscordFolderForm.vue`: wybór „Same as in Settings / AniList cover / File thumbnail” z dopiskiem, że dotyczy tylko list. Zmiana samego wyboru nie musi odświeżać podglądu linii. `AddFolderDialog.vue`: domyślnie `null`.
- `stores/thumbnails.ts`: klucz obejmuje wybór folderów i globalny.
- Dokumentacja: `CLAUDE.md`, `.claude/docs/architectural_patterns.md`, `vlc/README.md`, dopisek przy D8 w planie migracji.
