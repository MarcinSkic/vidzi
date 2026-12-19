# Obsługa mpv

> Issue [#21](https://github.com/MarcinSkic/vidzi/issues/21). Podstawa: [`mpv — analiza.md`](<mpv — analiza.md>). Plan z 2026-12-19, zaktualizowany po #19 (commit `5a1cf64`).

**Cel:** Vidzi scrobbluje z mpv (także z kilku okien naraz) tym samym silnikiem co z VLC. Zachowanie VLC się nie zmienia.
**Gałąź:** `feat/mpv` od `main`.

## Ustalone z użytkownikiem
- **Transmisje na żywo** liczą się po stałym czasie oglądania: nowy klucz `liveMinutesRequiredToScrobble` w `settings.json`, domyślnie 10, musi być większy od 0.
- **Skrypt Lua:** tak, osobny pipe `vidzi-mpv-<pid>` na każde okno mpv.

## Co jest gotowe po #19
- **Baza:** kolumny `source`, `location`, `live`, `player` (wartość `mpv` już dozwolona), oba zapisy do bazy i dane ratunkowe w logu. Nowej migracji nie ma.
- **Kontrakt z Vue:** `ScrobbleModel` i Zod znają te pola, a historia pokazuje `location` po najechaniu na nazwę. Vue zostaje bez zmian.
- **`media_source::recognise`** zamienia surowy adres na `location` i `source`, usuwa też login z adresu. Adapter mpv podaje tylko surowy adres.
- **Silnik** odświeża `location` do zapisu i nie wlicza go do tożsamości. Na stałe wpisuje jednak `Player::Vlc` i `live: None`; to zmienia etap 1.

## Etap 0: zanim powstanie kod
1. **Analiza: czy instalator Vidzi może wgrać skrypt Lua.** Wynik i rekomendacja do decyzji użytkownika.
   - Folder mpv: szukanie automatyczne (PATH, Scoop, `%APPDATA%\mpv`, `portable_config` obok `mpv.exe`), ścieżka od użytkownika czy szukanie z możliwością poprawienia.
   - **Uprawnienia:** instalator działa bez administratora (`currentUser`). Profil użytkownika powinien być zapisywalny, `portable_config` w `Program Files` raczej nie. Sprawdzić oba i co wtedy pokazać.
   - `portable_config`, jeśli istnieje, ma pierwszeństwo przed `%APPDATA%\mpv`. Przy Scoopie to dowiązanie do `persist`.
   - Aktualizacja i odinstalowanie Vidzi, instalacja cicha (`/S`, `/P`), mpv zainstalowany dopiero po Vidzi.
   - Do porównania: przycisk w aplikacji oraz ręczne kopiowanie z instrukcją.
2. **Próba na żywym mpv** (poza repo). Jeśli coś nie zadziała, wrócić do użytkownika.
   - Czy `ClientOptions::open` od razu daje `NotFound` bez mpv, czy `read_dir` działa na `\\.\pipe\`, co robi `--keep-open=yes`.
   - Co zwraca `path`, gdy mpv dostał ścieżkę względną (`mpv film.mkv`). `recognise` nie rozpozna takiej jako pliku, więc może trzeba dołączyć `working-directory`.
   - Jakie adresy daje mpv dla płyt. `recognise` zna `cdda`, `dvd` i `bluray`, a mpv używa też `bd://`.
   - Zapisać prawdziwe odpowiedzi jako dane do testów, bez prywatnych ścieżek (repo jest publiczne).

Skrypt (w repo, np. `mpv/vidzi-ipc.lua`):
```lua
-- One IPC pipe per mpv window, named after its PID, so several windows can be tracked.
mp.set_property("input-ipc-server", "vidzi-mpv-" .. mp.get_property("pid"))
```

## Etapy
1. **Wspólne wejście silnika** (nowy `player.rs`, `scrobbler/engine.rs`, `vlc/`): `PlayerPoll` i `PlayerSnapshot` zamiast `VlcPoll` i `VlcStatus`.
   - Migawka niesie surowy adres (dziś `VlcStatus.location`), `live` i odtwarzacz (istniejący `media_source::Player`). `take_location` czyta z niej i odświeża też `live` do zapisu.
   - Odtwarzacz musi być znany także bez migawki, bo komunikaty podają jego nazwę („mpv is paused”). Najprościej: `Engine::new(player)`.
   - Pozycja zostaje ułamkiem 0–1 (mpv: `time-pos / duration`).
   - Tożsamość to `id` pozycji + klucz: nazwa pliku (VLC) lub `path` (mpv). Tytuł streamu bywa spóźniony albo zmienia się w trakcie i nie może zacząć nowego scrobbla; `file_name` streamu odświeża się do zapisu.
   - `VlcClient` z pobieraniem adresu z `playlist.json` i `LocationCache` zostaje w `vlc/`. Testy silnika, także te z #19, przechodzą na nowy typ z tymi samymi oczekiwaniami.
2. **Adapter** (nowe `mpv/client.rs`, `mpv/models.rs`): stałe połączenie z każdym pipe'em, odpytanie co 1 s z limitem czasu, odpowiedzi dopasowane po `request_id`, zdarzenia pomijane.
   - Chwilowy brak `duration` lub `time-pos` przy zmianie pliku → `TimedOut`: postęp zostaje. `idle-active` → nic nie gra. Koniec strumienia → mpv zamknięty.
   - `in_repeat` = `loop-file`.
   - Zła lub niepełna odpowiedź zawsze staje się zwykłym wynikiem (`PlayerPoll`), nigdy `panic`: w wersji release `panic` zamyka całą aplikację, także dla VLC.
   - Dane yt-dlp (`webpage_url`, `live_status`) czytane raz na pozycję playlisty, z limitem prób jak w `LocationCache`. Gdy ich brak: adres z `path`, `live` = NULL i zwykłe reguły.
   - Stream: `file_name` = `media-title`, adres z `webpage_url`. Plik lokalny: `filename` i `path`.
   - `media_source.rs`: nowe schematy płyt, jeśli próba je potwierdzi, oraz usunięcie uwag „mpv jeszcze nieobsługiwany”.
3. **Pętla** (`scrobbler/service.rs`): osobne zadanie odpytujące na każde źródło wysyła wyniki kanałem do jednej pętli. Ta trzyma osobny `Engine` na źródło i wspólną `WriteQueue`.
   - Zamknięty VLC odpowiada dopiero po ok. 1 s, a po #19 `playlist.json` może zająć kolejną sekundę na próbę. Silnik liczy odpytania jako sekundy, więc odpytywanie po kolei zaniżałoby czas w mpv.
   - `VlcClient::poll` wymaga teraz `&mut self`, więc klient należy do swojego zadania.
   - Źródła nie blokują się nawzajem: zawieszone lub zamknięte nie zatrzymuje pozostałych. Kanał nie gubi odpowiedzi, gdy pętla czeka na zablokowaną bazę (ok. 1 s na próbę).
   - Każda odpowiedź niesie godzinę odpytania i to ją dostaje silnik jako `now`, żeby opóźnienie w pętli nie przesuwało czasu odtworzenia.
   - Zamknięcie okna mpv zapisuje czas i usuwa jego silnik. Przy wyjściu `shutdown()` idzie do wszystkich silników, w obecnym limicie 3 s.
4. **Status** (`status.rs`): okno i tray pokazują źródło, które gra; gdy gra kilka, to, które ruszyło ostatnie; gdy żadne, ostatnio zapauzowane. Zamknięty VLC nie zasłania mpv.
   - Ostrzeżenie „mpv działa, ale bez skryptu”, sprawdzane co 30 s i bez migającego okna konsoli.
5. **Transmisje na żywo** (`scrobbler/engine.rs`, `settings.rs`): przy `live` = true liczy się tylko czas odtwarzania, do progu z ustawień. Bez reguły 70%, cofania i szacowania długości; `video_duration` = NULL, jeden scrobble na transmisję.
6. **Wgrywanie skryptu** wg decyzji z etapu 0.
7. **Dokumentacja i koniec:** `CLAUDE.md` (opis, drzewo, klucz ustawień), `architectural_patterns.md` (też kolumny `live` i `player`), `build.md` (jeśli zmieni się instalator), instrukcja skryptu. Pełne testy, review Rust, potem pytanie o commit.

## Testy i zależności
- Nowe testy: odpowiedzi mpv, zmiana pliku, pętla pliku, transmisja tuż przed progiem i po nim, zmiana tytułu w trakcie, `live` i adres przychodzące z opóźnieniem, `player` = `mpv` w zapisanym scrobblu, dwa źródła naraz, zawieszone źródło nie zatrzymuje drugiego, odpowiedzi czekające w kanale nie giną, błędne dane z mpv, wybór statusu, nowy klucz ustawień (domyślny i błędny).
- Bez nowych crate'ów: tylko funkcja `net` w `tokio` (named pipe).

## Do sprawdzenia ręcznie (wersja dev, osobna baza)
- Plik lokalny, folder, pętla, pauza, film z YouTube i transmisja na żywo. W historii właściwa nazwa i ścieżka lub adres po najechaniu.
- Dwa okna mpv; mpv razem z VLC; mpv bez skryptu; VLC działa jak dotąd, razem ze ścieżką.
- Wgranie skryptu, jeśli wejdzie do zakresu.

## Poza zakresem
- Zdarzenia mpv (`observe_property`), miniaturki, uzupełnianie historii (#18), kilka okien VLC (#23).
