# TMDB dla filmów i seriali: plan (#41)

Branch `feat/tmdb`, na końcu PR. Stan: zaakceptowany 2027-01-02, wdrożenie jeszcze nie zaczęte. Gry są poza zakresem.

## Ustalenia

- **Źródło:** TMDB, każdy użytkownik podaje własny klucz. Bez klucza AniList działa jak dotąd.
- **Linki:** `/movie/<id>`, `/tv/<id>`, `/tv/<id>/season/<n>`. To samo pole w formularzu co AniList, źródło wynika z linku.
- **Regulamin API** zabrania trzymać dane dłużej niż 6 miesięcy. Dlatego: odświeżanie po 150 dniach, usunięcie po 180.
- **Tytuł poprawiony przez użytkownika** jest jego i zostaje zawsze.
- **Scrobble** zapisuje dla TMDB tylko numer wpisu, bez tytułu.

Sprawdzone tylko w dokumentacji, bez wywołania API: [serial](https://developer.themoviedb.org/reference/tv-series-details), [film](https://developer.themoviedb.org/reference/movie-details), [klucz](https://developer.themoviedb.org/docs/authentication-application), [błędy](https://developer.themoviedb.org/docs/errors), [rozmiary obrazów](https://developer.themoviedb.org/reference/configuration-details), [regulamin](https://www.themoviedb.org/api-terms-of-use).

## Budżet zapytań

To jest wymaganie, a nie opis. Każdy wiersz ma test liczący zapytania na lokalnym serwerze.

| Zdarzenie | Zapytania do `api.themoviedb.org` |
|---|---|
| Start, otwarcie okna, przewijanie list, gdy wpisy są świeże | 0 |
| Zapis klucza w ustawieniach | 0 (zły klucz wyjdzie przy pierwszym „Fetch”) |
| „Fetch” filmu, serialu lub sezonu | 1 |
| Drugi klik z tym samym linkiem w trakcie pobierania | 0 (tak jest już dziś) |
| Zapis formularza, zmiana tytułu, zmiana szablonu, podgląd | 0 |
| Wpis starszy niż 150 dni, który gra lub jest widoczny na liście | 1, potem 0 przez 150 dni |
| Wpis nieużywany | 0 |

- **Sezon to jedno zapytanie:** `GET /3/tv/{id}` zwraca też tablicę `seasons` z `season_number`, `name` i `poster_path`.
- **`/configuration` nie jest wywoływane:** baza `https://image.tmdb.org/t/p/` i rozmiar `w500` są stałymi w kodzie.
- **Nie ma wyszukiwania** ani zgadywania wpisu z nazwy pliku.
- Okładki idą z `image.tmdb.org` przez istniejący `ImageCache`: jedno pobranie na adres, pojedynczo.

## Model danych

### Identyfikator wpisu
Dziś wpis ma `id: i64`, czyli numer AniList. Numery różnych źródeł się pokrywają (film 603 i serial 603), więc identyfikatorem staje się jeden tekst:

| Wpis | `id` |
|---|---|
| AniList | `anilist:101633` |
| Film | `tmdb:movie:603` |
| Serial | `tmdb:tv:1399` |
| Sezon | `tmdb:tv:1399:2` (sezon 0 = odcinki specjalne) |

```rust
pub enum EntryId {
    Anilist(i64),
    TmdbMovie(i64),
    TmdbTv { id: i64, season: Option<u32> },
}
```

`Display` i `FromStr` to jedyne miejsce z tym formatem. Serde, `ToSql` i `FromSql` idą przez nie. Dzięki jednemu tekstowi klucz obcy ma jedną kolumnę, a `===` w oknie dalej działa.

### Wpis
```rust
pub struct Entry {
    pub id: EntryId,
    pub title: String,          // pusty = dane wygasły
    pub is_own_title: bool,     // poprawiony przez użytkownika
    pub cover_url: Option<String>,
    pub fetched_at: String,     // format_utc; kiedy źródło naprawdę odpowiedziało
}
```

**Pułapka w obecnym kodzie:** `save_entry` ustawia `fetched_at` na „teraz” przy każdym zapisie formularza, także po zmianie samego szablonu. Dla TMDB przedłużałoby to 6 miesięcy bez pobrania danych. `fetched_at` ustawia więc tylko `fetch` i odświeżanie, a zapis formularza go przenosi.

### Migracja v9 (nowy `M::up`)
- Nowa tabela `entries (id TEXT PRIMARY KEY NOT NULL, title TEXT NOT NULL, is_own_title INTEGER NOT NULL DEFAULT 0 CHECK (is_own_title IN (0, 1)), cover_url TEXT, fetched_at TEXT NOT NULL)`, wypełniona z `anilist_entries` jako `'anilist:' || id`.
- `discord_folders` i `discord_files` zapisane od nowa z `entry_id TEXT REFERENCES entries (id)`, bo SQLite nie usunie kolumny z kluczem obcym. Reszta kolumn i `CHECK` bez zmian. Potem `DROP TABLE anilist_entries`.
- `scrobbles`: `ADD COLUMN entry_id TEXT`, przepisanie z `anilist_id`, `DROP COLUMN anilist_id`, `RENAME COLUMN anilist_title TO entry_title`. Nadal bez klucza obcego, z tego samego powodu co w v6.
- Test migracji z v8: folder z wpisem i bez, plik, scrobble z wpisem, bez wpisu i z wpisem, którego nie ma już w tabeli.

Starsza wersja Vidzi nie otworzy bazy po tej migracji. Zasada jest ta sama co przy poprzednich.

## Układ kodu

```
src-tauri/src/entries/
├── mod.rs      ← Entry, EntryId, Source, parse_link, fetch(link, token), Entry::validated
├── anilist.rs  ← przeniesiony anilist.rs: pytanie i odpowiedź
├── tmdb.rs     ← pytanie i odpowiedź TMDB
└── refresh.rs  ← kiedy wolno zapytać (czyste) i zadanie, które pyta
src-tauri/src/db/entries.rs  ← zapis, odświeżenie, wygaszenie (save_entry przenosi się z db/discord.rs)
src/lib/entryId.ts           ← źródło i link z id; jedyne miejsce w oknie, które zna format
```

- Tylko `entries/` wie, jakie są źródła. `discord/`, `thumbnails.rs`, `write_queue.rs` i formularze znają `Entry`.
- Bez cechy (trait) dla źródeł: są dwa, więc zwykły `match` w `entries::fetch`.
- Bez nowych crate'ów i paczek npm.

## Fazy

Kolejność 1 → 2 → 3 → 4 → 5. Po każdej wszystkie testy przechodzą.

### Faza 1: sama zmiana nazw i modelu, bez TMDB
Osobno, żeby w przeglądzie nie mieszać zmiany nazw z nowym zachowaniem. Dla użytkownika nic się nie zmienia.

- Migracja v9, `Entry`, `EntryId` (od razu ze wszystkimi wariantami), moduł `entries/`, `db/entries.rs`.
- Nazwy po obu stronach kontraktu:

| Dziś | Po zmianie |
|---|---|
| `AnilistEntry`, pole `anilist` | `Entry`, pole `entry` |
| `fetch_anilist_entry` | `fetch_entry` |
| `set_discord_file_anilist` | `set_discord_file_entry` |
| `updateAnilist`, `deleteAnilist` | `updateEntries`, `deleteEntries` |
| `fill_anilist`, `anilist_entry_of` | `fill_entries`, `entry_of` |
| `AnilistForm.vue`, `useAnilistForm.ts`, `anilistEntries.ts`, `scrobbleAnilist.ts`, `useScrobbleAnilist.ts`, `FileAnilistDialog.vue`, `ScrobbleAnilistButton.vue` | `EntryForm.vue`, `useEntryForm.ts`, `savedEntries.ts`, `scrobbleEntry.ts`, `useScrobbleEntry.ts`, `FileEntryDialog.vue`, `ScrobbleEntryButton.vue` |

- Pliki przenosić przez `git mv`, żeby historia została czytelna.
- Błędy źródeł dostają parametr zamiast kopii dla TMDB: `EntryNotFound(Source)`, `SourceTooManyRequests(Source)`, `SourceUnreachable(Source)`, `SourceUnexpectedAnswer(Source)`. `Source` wypisuje się jako „AniList” lub „TMDB”. `InvalidAnilistLink` → `InvalidEntryLink`, `InvalidAnilistEntry` → `InvalidEntry`.
- **Szablony:** nowe pole `entry`. `anilist` zostaje na stałe jako druga nazwa tej samej wartości, więc zapisane szablony działają bez zmian i nikt ich nie przepisuje. Nowe foldery i gotowe zestawy używają `entry`; komunikat o dostępnych polach wymienia tylko `entry`. `Renderer::check` usuwa w próbach obie nazwy. `entry` dochodzi do `RESERVED_GROUPS`.
- `is_own_title`: formularz ustawia `true`, gdy użytkownik zmienił tytuł, a w innym razie przenosi to, co jest zapisane.

### Faza 2: klucz w ustawieniach
- Klucz `tmdbToken` w `Settings`, `SettingsChange` i schemacie Zod; domyślnie `""` = brak.
- `Password` → `Secret`, wspólny dla hasła i klucza, nadal z ukrytym `Debug`. Komunikat o złym typie wymienia oba klucze, bo `TryFrom` nie wie, który czyta.
- Rust odrzuca klucz ze znakami spoza widocznego ASCII (nie da się go wysłać w nagłówku). Okno obcina spacje na końcach.
- Sekcja „TMDB” w ustawieniach: pole z okiem jak przy haśle VLC (wspólny komponent `SecretField.vue` zamiast kopii), link do `https://www.themoviedb.org/settings/api`, a pod nim logo i formułka: „This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.” Logo z [oficjalnej strony](https://www.themoviedb.org/about/logos-attribution), zapisane w repo i widoczne zawsze.
- Wpisany krótki klucz v3 (32 znaki szesnastkowe) daje podpowiedź, że chodzi o dłuższy „API Read Access Token”.
- `SettingsState::tmdb_token()` zwraca `Option<Secret>`.

### Faza 3: pobieranie z TMDB
- `parse_link`: cały host `themoviedb.org` lub `www.themoviedb.org`; numer z przodu segmentu (`603-the-matrix`); dalsze części i `?language=` ignorowane; `/tv/1/season/2/episode/3` = sezon 2. Sam numer bez linku znaczy nadal AniList.
- `GET https://api.themoviedb.org/3/movie/{id}` albo `/3/tv/{id}`, oba z `language=en-US`. Nagłówek `Authorization: Bearer`, oznaczony `set_sensitive(true)`. Limit 10 s, bez przekierowań, `User-Agent` jak dziś.
- Tytuł: film `title`, serial `name`, sezon `{name}: {nazwa sezonu}`. Okładka sezonu, a bez niej okładka serialu. Nieznany sezon = `EntryNotFound`.
- `poster_path` może być `null` lub go nie być: wpis jest dobry, tylko bez okładki.
- `validated`: okładka AniList tylko z `anilist.co`, okładka TMDB tylko z `image.tmdb.org`; źródło okładki musi pasować do źródła wpisu.
- Nowe błędy: `TmdbTokenMissing` (bez zapytania) i `TmdbTokenRefused` (401). Reszta z fazy 1.
- Logi: bez adresu, numeru, tytułu i klucza, przez `without_url()` jak przy AniList.
- Adres bazowy jest parametrem funkcji wewnętrznej, żeby testy używały lokalnego serwera.
- Okno: etykieta „AniList or TMDB link”, teksty pomocy, „Cover” zamiast „AniList cover”.
- Scrobble z wpisem TMDB zapisuje `entry_id`, a `entry_title` zostaje `NULL`.

### Faza 4: odświeżanie i wygasanie
Dotyczy tylko TMDB. AniList nigdy nie jest pytany bez kliknięcia.

**Kto zgłasza wpis** (`EntryRefresher::request(id)`, tanie i bez czekania), tylko gdy `fetched_at` ma ponad 150 dni:
1. pętla scrobblera, obok `discord.update`, dla wpisu pliku, który gra,
2. `thumbnails::find_image`, dla wpisu, z którego ma być miniaturka.

**Kiedy wolno zapytać** (`RefreshRules`, czysty typ: dostaje `now`, nie czyta zegara):
- jest klucz,
- ten wpis nie czeka już w kolejce,
- od ostatniej próby dla tego wpisu minęły 24 godziny, niezależnie od jej wyniku,
- źródło nie jest zablokowane.

**Blokady całej kolejki** (kolejka jest wtedy czyszczona, a wpisy zgłoszą się same, gdy znów będą widoczne):

| Odpowiedź | Skutek |
|---|---|
| 401 | blokada do zmiany klucza w ustawieniach |
| 429 | blokada na `Retry-After`, ale co najmniej godzinę |
| brak sieci, 5xx, niezrozumiała odpowiedź | blokada na godzinę |
| 404 | bez blokady, następna próba tego wpisu po 24 godzinach |

**Zadanie** w tle bierze po jednym wpisie, z przerwą co najmniej 1 s. Zapis: `UPDATE entries` z nowym `cover_url` i `fetched_at`, a tytuł tylko przy `is_own_title = 0`. Przechodzi przez `DiscordState::save_lists`, żeby baza i pamięć się nie rozjechały. `discord-changed` jest wysyłane raz, gdy kolejka się opróżni, a nie po każdym wpisie: każda zmiana okładki ładuje w oknie wszystkie miniaturki od nowa.

**Wygaszanie** przy starcie i co 24 godziny, bez sieci: wpisom TMDB starszym niż 180 dni znika `cover_url` oraz tytuł, o ile nie jest własny. `fetched_at` zostaje, więc wpis odświeży się przy następnym użyciu. Pusty tytuł nie potrzebuje osobnego stanu: szablony już dziś traktują puste pole jak brak, więc `{{ entry or file }}` pokaże nazwę pliku. Wiersz folderu i formularz piszą wtedy „The data from TMDB has expired. Press Fetch.”

**Pliki okładek:** `ImageCache` traktuje plik starszy niż 180 dni jak brakujący i pobiera go ponownie, a przy starcie usuwa takie pliki. Zasada jest ogólna, więc obejmie też AniList: najwyżej jedno ponowne pobranie okładki na pół roku. Dzięki temu cache nadal nic nie wie o źródłach.

### Faza 5: dokumentacja i próba na żywo
- `CLAUDE.md`: struktura, `tmdbToken`, akapit o Discordzie i o miniaturkach, zasada „kto i kiedy pyta TMDB”. `.claude/docs/architectural_patterns.md`: `entries/`, tabele, komendy, budżet zapytań. `frontend_conventions.md`: nowe nazwy.
- Próba z kluczem użytkownika: najwyżej 5 zapytań, po jego zgodzie.

## Sprawdzenie

**Testy Rust**
- Linki: poprawne formy i odrzucone (obcy host, `/person/…`, zero, za duży numer).
- Odpowiedzi: film, serial, sezon, sezon bez okładki, brak sezonu, `poster_path: null`, 401, 404, 429, niepoprawny JSON.
- `RefreshRules`: każdy warunek i każda blokada, z podanym czasem.
- Budżet: 20 zgłoszeń tego samego wpisu = 1 zapytanie; 50 wpisów po 401 = 1 zapytanie.
- Zapis formularza nie zmienia `fetched_at`. Odświeżenie nie rusza własnego tytułu. Wygaszenie nie rusza AniList.
- Klucz nie pojawia się w `Debug` ani w komunikatach błędów.

**Vitest:** schematy, `entryId.ts`, formularz z oboma źródłami, własny tytuł, wygasły wpis.

**Ręcznie** w `pnpm tauri:dev`, z datami `fetched_at` cofniętymi w bazie deweloperskiej:
- film przypisany do pliku, serial i sezon do folderu; Discord, karta statusu i miniaturki,
- brak klucza i zły klucz,
- wpis sprzed 160 i sprzed 190 dni, z siecią i bez,
- stare szablony z `{{ anilist }}`.

## Poza zakresem
- Gry, wyszukiwanie po tytule, tytuły w innych językach, link do TMDB na Discordzie.
- Tytuły wpisów w historii: #38. Dla TMDB trzeba tam brać tytuł z `entries`, a nie ze scrobble'a.
