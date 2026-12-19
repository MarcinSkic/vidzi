# Obsługa mpv

> Issue [#21](https://github.com/MarcinSkic/vidzi/issues/21). Plan z 2026-12-19, oparty na [`mpv — analiza.md`](<mpv — analiza.md>).
> **Zaczynamy dopiero po [#19](https://github.com/MarcinSkic/vidzi/issues/19)** (ścieżka, źródło i odtwarzacz w scrobblach).

**Cel:** Vidzi scrobbluje z mpv (także z kilku okien naraz) tym samym silnikiem co z VLC. Zachowanie VLC się nie zmienia.
**Gałąź:** `feat/mpv` od `main`.

## Ustalone z użytkownikiem
- **Transmisje na żywo** liczą się po stałym czasie oglądania: nowy klucz `liveMinutesRequiredToScrobble` w `settings.json`, domyślnie 10, musi być większy od 0.
- **Skrypt Lua:** tak, osobny pipe `vidzi-mpv-<pid>` na każde okno mpv.
- **Najpierw #19:** migrację z kolumnami `source`, `location`, `live`, `player` robi #19. Tutaj nie ma nowej migracji, mpv tylko wypełnia te kolumny.

## Etap 0: zanim powstanie kod
1. **Co zmieniło #19:** przejrzeć jego kod i poprawić ten plan. Sprawdzić nazwy kolumn, kto ustala `source`, jak silnik dostaje `location` i czy dane ratunkowe w logu (`PendingWrite::describe`) mają nowe pola.
2. **Analiza: czy instalator Vidzi może wgrać skrypt Lua.** Wynik i rekomendacja do decyzji użytkownika.
   - Skąd wziąć folder mpv: szukanie automatyczne (PATH, Scoop, `%APPDATA%\mpv`, `portable_config` obok `mpv.exe`), ścieżka podana przez użytkownika czy szukanie z możliwością poprawienia.
   - **Uprawnienia:** instalator działa dla jednego użytkownika, bez administratora (`installMode: currentUser`). Foldery w profilu użytkownika (`%APPDATA%`, typowy Scoop) powinny być zapisywalne; `portable_config` w `Program Files` raczej nie. Sprawdzić oba przypadki i co wtedy pokazać.
   - Którego folderu mpv naprawdę używa: `portable_config`, jeśli istnieje, ma pierwszeństwo przed `%APPDATA%\mpv`. Przy Scoopie to dowiązanie do `persist`.
   - Aktualizacja i odinstalowanie Vidzi, instalacja cicha (`/S`, `/P`), mpv zainstalowany dopiero po Vidzi.
   - Alternatywa do porównania: przycisk w aplikacji zamiast instalatora. Wariant minimalny: ręczne kopiowanie z instrukcją.
3. **Próba na żywym mpv** (poza repo): czy `ClientOptions::open` od razu daje `NotFound` bez mpv, czy `read_dir` działa na `\\.\pipe\`, co robi `--keep-open=yes`. Zapisać prawdziwe odpowiedzi mpv jako dane do testów (bez prywatnych ścieżek, repo jest publiczne). Jeśli coś nie zadziała, wrócić do użytkownika.

Skrypt (w repo, np. `mpv/vidzi-ipc.lua`):
```lua
-- One IPC pipe per mpv window, named after its PID, so several windows can be tracked.
mp.set_property("input-ipc-server", "vidzi-mpv-" .. mp.get_property("pid"))
```

## Etapy
1. **Wspólne wejście silnika** (nowy `player.rs`, `scrobbler/engine.rs`, `vlc/`): `PlayerPoll` i `PlayerSnapshot` zamiast `VlcPoll` i `VlcStatus`. Pozycja zostaje ułamkiem 0–1 (mpv: `time-pos / duration`). Testy silnika przechodzą na nowy typ z tymi samymi oczekiwaniami.
   - Tożsamość to `id` pozycji + nazwa pliku (VLC) lub `path` (mpv). Tytuł streamu bywa spóźniony albo zmienia się w trakcie i nie może zacząć nowego scrobbla; `file_name` streamu odświeża się do zapisu.
   - Komunikaty podają nazwę odtwarzacza („mpv is paused”).
2. **Adapter** (nowe `mpv/client.rs`, `mpv/models.rs`): stałe połączenie z każdym pipe'em, odpytanie co 1 s z limitem czasu, odpowiedzi dopasowane po `request_id`, zdarzenia pomijane.
   - Chwilowy brak `duration` lub `time-pos` przy zmianie pliku → `TimedOut`: postęp zostaje. `idle-active` → nic nie gra. Koniec strumienia → mpv zamknięty.
   - `in_repeat` = `loop-file`.
   - Dane yt-dlp (`webpage_url`, `live_status`) czytane raz na pozycję playlisty. Gdy ich brak, stream jest traktowany jak zwykły adres URL.
   - Stream: `file_name` = `media-title`, `location` = adres. Plik lokalny: nazwa i pełna ścieżka.
3. **Pętla** (`scrobbler/service.rs`): osobne zadanie odpytujące na każde źródło wysyła wyniki kanałem do jednej pętli. Ta trzyma osobny `Engine` na źródło i wspólną `WriteQueue`.
   - Zamknięty VLC odpowiada dopiero po ok. 1 s (`CONNECT_TIMEOUT`), a silnik liczy odpytania jako sekundy, więc odpytywanie po kolei zaniżałoby czas w mpv.
   - Zamknięcie okna mpv zapisuje czas i usuwa jego silnik. Przy wyjściu `shutdown()` idzie do wszystkich silników, w obecnym limicie 3 s.
4. **Status** (`status.rs`): okno i tray pokazują źródło, które gra; gdy gra kilka, to, które ruszyło ostatnie; gdy żadne, ostatnio zapauzowane. Zamknięty VLC nie zasłania mpv.
   - Ostrzeżenie „mpv działa, ale bez skryptu”, sprawdzane co 30 s i bez migającego okna konsoli.
5. **Transmisje na żywo** (`scrobbler/engine.rs`, `settings.rs`): liczy się tylko czas odtwarzania, do progu z ustawień. Bez reguły 70%, cofania i szacowania długości; `video_duration` = NULL, jeden scrobble na transmisję.
6. **Wgrywanie skryptu** wg decyzji z etapu 0.
7. **Dokumentacja i koniec:** `CLAUDE.md` (opis, drzewo, klucz ustawień), `architectural_patterns.md`, `build.md` (jeśli zmieni się instalator), instrukcja skryptu. Pełne testy, review Rust, potem pytanie o commit.

## Testy i zależności
- Nowe testy: odpowiedzi mpv, zmiana pliku, pętla pliku, transmisja tuż przed progiem i po nim, zmiana tytułu w trakcie, dwa źródła naraz, wybór statusu, nowy klucz ustawień (domyślny i błędny).
- Bez nowych crate'ów: tylko funkcja `net` w `tokio` (named pipe).
- Kontrakt z Vue bez zmian, chyba że #19 zmieniło go tak, że mpv wymaga poprawki.

## Do sprawdzenia ręcznie (wersja dev, osobna baza)
- Plik lokalny, folder, pętla, pauza, film z YouTube i transmisja na żywo.
- Dwa okna mpv; mpv razem z VLC; mpv bez skryptu; VLC działa jak dotąd.
- Wgranie skryptu, jeśli wejdzie do zakresu.

## Poza zakresem
- Zdarzenia mpv (`observe_property`), miniaturki, kilka okien VLC (osobne issue).
