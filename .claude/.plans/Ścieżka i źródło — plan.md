# Ścieżka, źródło i odtwarzacz w scrobblach

> Issue [#19](https://github.com/MarcinSkic/vidzi/issues/19). Plan zatwierdzony przez użytkownika 2026-12-19.

**Cel:** każdy nowy scrobble z VLC zapisuje, skąd pochodzi. Liczenie i tożsamość scrobbli się nie zmieniają.
**Gałąź:** `feat/scrobble-source` od `main`. Bez nowych crate'ów.

## Ustalone z użytkownikiem
- Teraz część A. Uzupełnienie historii przeszło do [#18](https://github.com/MarcinSkic/vidzi/issues/18).
- Pełna ścieżka w dymku nazwy pliku w historii, bez nowych kolumn i filtrów w oknie.

## Część A: nowe scrobble
1. **Próba na żywym VLC** (zrobiona 2026-12-19 na plikach syntetycznych): drzewo `children`, liście mają `uri`, a `id` jest **tekstem** równym `currentplid`. Polskie znaki, spacja, `#` i `%` są zakodowane procentowo, `+` jako `%2B`. Stream ma swój adres `http://…`. Płyta CD (sprawdzona z użytkownikiem): wszystkie utwory mają **to samo** `uri` (`cdda:///H:\`), więc w bazie odróżnia je tylko tytuł.
2. **Migracja v2** (`db/mod.rs`): nowe `M::up` z kolumnami `source` (`file`/`stream`/`disc`), `location`, `live` (0/1) i `player` (`vlc`/`mpv`), z `CHECK`. W historii wszystkie są na razie puste.
   - Nowe Vidzi migruje bazę samo i po cichu przy pierwszym uruchomieniu. Użytkownik nic nie robi. Kopia nie jest potrzebna: migracja tylko dodaje puste kolumny i działa w transakcji, więc błąd zostawia bazę bez zmian.
   - Tylko powrót do starego Vidzi (1.0.x) na zmigrowanej bazie kończy się błędem przy starcie. Wystarczy zdanie w opisie wydania.
3. **Rozpoznanie źródła** (nowy `src-tauri/src/media_source.rs`, wspólny dla VLC, mpv i CSV): decyduje tylko początek adresu. Vidzi nie zagląda na dysk, a rozszerzenie pliku nie ma znaczenia.
   - `file:`, litera dysku (`F:\…`) lub `\\serwer\…` → `file` (także NAS i pendrive).
   - `http(s)`, `rtsp`, `rtmp`, `mms`, `udp`, `rtp` → `stream` (także zwykły plik mp4 spod adresu URL).
   - `cdda`, `dvd`, `bluray` → `disc`.
   - Inny początek → `source` puste, `location` zapisane bez zmian. Brak adresu → oba puste.
   - `file:///F:/a%20b.mkv` zapisujemy jako `F:\a b.mkv`, tak jak podaje mpv (`reqwest::Url`, już w projekcie). Z adresów URL usuwamy login i hasło.
4. **Klient VLC** (`vlc/client.rs`, `vlc/models.rs`): odpytywany co sekundę `status.json` podaje tylko nazwę pliku. Pełny adres (`uri`) jest w `playlist.json`, czyli liście odtwarzania z tego samego interfejsu VLC.
   - Pobierany tylko przy zmianie `currentplid` lub nazwy pliku; pozycja szukana po `id`, także w podfolderach.
   - Limit 1 s i najwyżej 3 próby na pozycję, bo to wstrzymuje liczenie. Po błędzie `location` zostaje puste, a scrobble liczy się normalnie. Zamknięcie VLC czyści zapamiętaną ścieżkę.
5. **Silnik** (`scrobbler/engine.rs`): `location` i `source` odświeżane do zapisu, jak tytuł; `player` = `vlc`, `live` puste (VLC tego nie podaje).
6. **Zapis i odczyt** (`db/scrobbles.rs`, `write_queue.rs`): oba `INSERT`, `SELECT`, `ScrobbleModel` i dane ratunkowe w logu (`describe`).
7. **Import CSV** (`db/csv_import.rs`): nowa opcjonalna kolumna `Location` (ścieżka lub URL). `source` wylicza się z niej wg punktu 3; pusta komórka → oba pola puste. `player` i `live` zostają puste. Stare pliki CSV działają bez zmian.
8. **Vue:** schemat Zod w `types/scrobbles.ts` i dymek w `pages/main/columns.ts`.

## Testy i koniec
- Testy: migracja v1 → v2 z zachowaniem danych, rozpoznanie źródeł i ścieżek, zagnieżdżona playlista, błąd `playlist.json`, `location` spóźnione i przy zmianie pliku, `describe`, CSV z `Location` i bez niej, schemat Zod.
- Ręcznie w wersji dev: plik, folder, CD, stream, import CSV, dymek w oknie.
- `architectural_patterns.md`, `CLAUDE.md`, pełne testy, review Rust i Vue, potem pytanie o commit.
- **Poza zakresem:** uzupełnienie historii (#18), miniaturki, mpv, filtry po źródle, zmiana `file_name` płyt CD.
