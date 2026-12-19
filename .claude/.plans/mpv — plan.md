# Obsługa mpv

> Issue [#21](https://github.com/MarcinSkic/vidzi/issues/21). Podstawa: [`mpv — analiza.md`](<mpv — analiza.md>). Plan z 2026-12-19, zaktualizowany po #19 (commit `5a1cf64`).

**Cel:** Vidzi scrobbluje z mpv (także z kilku okien naraz) tym samym silnikiem co z VLC. Zachowanie VLC się nie zmienia.
**Gałąź:** `feat/mpv` od `main`.

## Ustalone z użytkownikiem
- **Transmisje na żywo** liczą się po stałym czasie oglądania: nowy klucz `liveMinutesRequiredToScrobble` w `settings.json`, domyślnie 10, musi być większy od 0.
- **Skrypt Lua:** tak, osobny pipe `vidzi-mpv-<pid>` na każde okno mpv.
- **Po etapie 0 (2026-12-19):**
  - Skrypt użytkownik wgrywa ręcznie: plik w repo, instrukcja i ostrzeżenie w statusie. Bez instalatora i przycisku.
  - Nazwa transmisji na żywo to `fulltitle` z yt-dlp (bez daty), nie `media-title`.
  - Gdy użytkownik ma własny `input-ipc-server`, skrypt go nie rusza, a Vidzi nie śledzi takiego okna.
  - Realizujemy etapy 1–7.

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
-- mpv has only one such pipe, so one set by the user (for another tool) is left alone.
if mp.get_property("input-ipc-server", "") == "" then
    mp.set_property("input-ipc-server", "vidzi-mpv-" .. mp.get_property("pid"))
end
```

## Wynik etapu 0 (2026-12-19)

Próba: mpv v0.41.0-dev (Scoop), yt-dlp 2026.10.26, klient próbny w Rust (`tokio`, poza repo).

**Potwierdzone**
- Bez mpv `ClientOptions::open` zwraca `NotFound` w mikrosekundach. `read_dir(r"\\.\pipe\")` działa (ok. 440 wpisów w 1 ms).
- Skrypt Lua daje osobny pipe każdemu oknu, także gdy `portable_config` jest dowiązaniem (junction, jak w Scoopie).
- Zwykłe odpytanie trwa poniżej 1 ms. `duration` i `time-pos` znikają na chwilę przy zmianie pliku.
- Zamknięcie mpv to koniec strumienia albo błąd zapisu `BrokenPipe`: oba znaczą „mpv zamknięty”.
- `--keep-open=yes`: na końcu pliku `pause=true`, `eof-reached=true`, pozycja stoi. Silnik zobaczy zwykłą pauzę, nic nie trzeba dodawać.
- `loop-file` to `false`, liczba albo `"inf"`.

**Zmiany względem założeń**
- **Ścieżka względna:** `path` jest zawsze pełna, z `\`, także dla `./sub/../a.mp4` i `file:///…`. `working-directory` niepotrzebne. Ukośniki `/` i ścieżki względne są tylko w `playlist`, więc z `playlist` bierzemy samo `id`.
- **Płyty:** ta wersja mpv nie ma protokołów `dvd`, `bd`, `bluray` ani `cdda`. Adresów nie dało się potwierdzić, więc `recognise` zostaje bez nowych schematów.
- **Tytuł transmisji:** yt-dlp dokleja datę i godzinę (`… 2026-12-19 18:38`), a `media-title` ją przejmuje. Statystyki grupują po `file_name`, więc każde oglądanie byłoby osobną pozycją. Czysty tytuł jest w polu `fulltitle` yt-dlp: dla transmisji bierzemy go zamiast `media-title`.
- **Wczytywanie streamu** trwa 3–6 s. `path` już jest, `media-title` to jeszcze `watch?v=…` lub `live`, a `duration` i `time-pos` brak → `TimedOut`, więc zły tytuł nie trafi do silnika.
- **Dane yt-dlp:** 47–680 KB w jednej linii, ok. 35 ms. Limit długości linii musi to pomieścić.
- **Własny `input-ipc-server` użytkownika:** mpv ma tylko jeden taki pipe i skrypt go zastępuje, co psuje inne narzędzia. Skrypt powinien najpierw sprawdzić, czy opcja jest pusta; jeśli nie, zostawia ją, a okno nie jest śledzone.
- **Zmiana pliku:** tuż po `playlist-next` wpis `current` w `playlist` ma już nowe `id`, a `path` jeszcze stary plik; `duration` i `time-pos` wtedy brak. Dlatego `TimedOut` trzeba zwrócić, zanim adapter zbuduje tożsamość lub zajrzy do zapamiętanych danych. Ta odpowiedź ma być testem.
- **Kiedy czytać dane yt-dlp:** dopiero przy pełnej migawce (jest `duration`). W próbach dane były wtedy zawsze gotowe, a przy zmianie pliku mpv je usuwał. Wcześniejsze próby mogłyby się wyczerpać, zanim yt-dlp skończy (3–6 s). `property not found` przy pełnej migawce = brak yt-dlp, bez ponawiania.
- **Dane do testów (repo publiczne):** pisane ręcznie, tylko czytane pola. Surowy JSON yt-dlp zawiera adres IP użytkownika, a `path` nazwę konta.

## Wgrywanie skryptu: porównanie

| | Instalator | Przycisk w aplikacji | Ręcznie + ostrzeżenie |
|---|---|---|---|
| mpv zainstalowany po Vidzi | nie działa | działa | działa |
| Znalezienie folderu | zgadywanie: PATH, Scoop, typowe foldery | z działającego `mpv.exe`, z poprawką użytkownika | użytkownik |
| Cicha instalacja i aktualizacja (`/S`, `/P`, `/UPDATE`) | pomija strony, więc nie ma kiedy zapytać | bez znaczenia | bez znaczenia |
| Testy | tylko ręczne (NSIS) | zwykłe testy w Rust | nic do testowania |
| Koszt | średni: nowa strona NSIS | średni: komendy, Zod, Vue | mały |

- **Uprawnienia:** `%APPDATA%\mpv` i folder Scoopa użytkownik może zapisywać (sprawdzone `icacls`). W `Program Files` zwykły użytkownik ma tylko odczyt, a instalator i aplikacja działają bez administratora. Wtedy pokazać ścieżkę i poprosić o ręczne skopiowanie, bez podnoszenia uprawnień.
- **Kolejność:** jeśli obok `mpv.exe` jest `portable_config`, mpv używa go zamiast `%APPDATA%\mpv`. Przy Scoopie zapis trafia do `persist`, więc przetrwa aktualizację mpv.
- **Odinstalowanie Vidzi:** pozostawiony skrypt jest nieszkodliwy, tylko nazywa pipe. Deinstalator nie musi go szukać.
- **Rekomendacja:** nie w instalatorze. Na start ręcznie: plik w repo, instrukcja i ostrzeżenie w statusie, które mówi, gdzie go wgrać. To jeden plik wgrywany raz. Przycisk można dodać później bez zmian w reszcie kodu.

## Etapy
1. **Wspólne wejście silnika** (nowy `player.rs`, `scrobbler/engine.rs`, `vlc/`): `PlayerPoll` i `PlayerSnapshot` zamiast `VlcPoll` i `VlcStatus`.
   - Migawka niesie surowy adres (dziś `VlcStatus.location`), `live` i odtwarzacz (istniejący `media_source::Player`). `take_location` czyta z niej i odświeża też `live` do zapisu.
   - Odtwarzacz musi być znany także bez migawki, bo komunikaty podają jego nazwę („mpv is paused”). Najprościej: `Engine::new(player)`.
   - Pozycja zostaje ułamkiem 0–1 (mpv: `time-pos / duration`).
   - Tożsamość to `id` pozycji + klucz: nazwa pliku (VLC) lub `path` (mpv). Tytuł streamu bywa spóźniony albo zmienia się w trakcie i nie może zacząć nowego scrobbla; `file_name` streamu odświeża się do zapisu.
   - Nowy wariant `PlayerPoll::Loading`: działa jak `TimedOut` (postęp zostaje), ale z komunikatem „mpv is loading a file”. Inaczej każde otwarcie streamu pokazywałoby przez kilka sekund „mpv is not responding”.
   - `VlcClient` z pobieraniem adresu z `playlist.json` i `LocationCache` zostaje w `vlc/`. Testy silnika, także te z #19, przechodzą na nowy typ z tymi samymi oczekiwaniami.
2. **Adapter** (nowe `mpv/client.rs`, `mpv/models.rs`): stałe połączenie z każdym pipe'em, odpytanie co 1 s z limitem czasu, odpowiedzi dopasowane po `request_id`, zdarzenia pomijane.
   - Chwilowy brak `duration` lub `time-pos` przy zmianie pliku → `Loading`: postęp zostaje. Sprawdzane przed wszystkim innym (zob. wynik etapu 0). `idle-active` → nic nie gra. Koniec strumienia → mpv zamknięty.
   - `in_repeat` = `loop-file`.
   - Zła lub niepełna odpowiedź zawsze staje się zwykłym wynikiem (`PlayerPoll`), nigdy `panic`: w wersji release `panic` zamyka całą aplikację, także dla VLC.
   - Dane yt-dlp (`webpage_url`, `live_status`) czytane raz na pozycję playlisty, dopiero przy pełnej migawce; ponawiane (z limitem jak w `LocationCache`) tylko po przekroczeniu czasu. Gdy ich brak: adres z `path`, `live` = NULL i zwykłe reguły.
   - Po przekroczeniu czasu połączenie jest zamykane i otwierane na nowo, żeby spóźnione lub urwane linie nie mieszały się z nowymi. Pamięć danych yt-dlp zostaje.
   - Stream: `file_name` = `media-title` (transmisja: `fulltitle`), adres z `webpage_url`. Plik lokalny: `filename` i `path`.
   - `media_source.rs`: bez nowych schematów płyt; usunięcie uwag „mpv jeszcze nieobsługiwany”.
3. **Pętla** (`scrobbler/service.rs`): osobne zadanie odpytujące na każde źródło wysyła wyniki kanałem do jednej pętli. Ta trzyma osobny `Engine` na źródło i wspólną `WriteQueue`.
   - Zamknięty VLC odpowiada dopiero po ok. 1 s, a po #19 `playlist.json` może zająć kolejną sekundę na próbę. Silnik liczy odpytania jako sekundy, więc odpytywanie po kolei zaniżałoby czas w mpv.
   - `VlcClient::poll` wymaga teraz `&mut self`, więc klient należy do swojego zadania.
   - Źródła nie blokują się nawzajem: zawieszone lub zamknięte nie zatrzymuje pozostałych. Kanał nie gubi odpowiedzi, gdy pętla czeka na zablokowaną bazę (ok. 1 s na próbę).
   - Każda odpowiedź niesie godzinę odpytania i to ją dostaje silnik jako `now`, żeby opóźnienie w pętli nie przesuwało czasu odtworzenia.
   - Nowe okna: co 1 s lista pipe'ów z prefiksem `vidzi-mpv-`, jedno zadanie na okno. Okno, do którego nie ma dostępu, trafia do logu raz i nie jest ponawiane, dopóki jego pipe istnieje.
   - Przed wyjściem pętla najpierw przetwarza odpowiedzi czekające w kanale.
   - Zamknięcie okna mpv zapisuje czas i usuwa jego silnik. Przy wyjściu `shutdown()` idzie do wszystkich silników, w obecnym limicie 3 s.
4. **Status** (`status.rs`): okno i tray pokazują źródło, które gra; gdy gra kilka, to, które ruszyło ostatnie; gdy żadne, ostatnio zapauzowane. Zamknięty VLC nie zasłania mpv.
   - Ostrzeżenie „mpv działa, ale bez skryptu”, sprawdzane co 30 s i bez migającego okna konsoli.
5. **Transmisje na żywo** (`scrobbler/engine.rs`, `settings.rs`): przy `live` = true liczy się tylko czas odtwarzania, do progu z ustawień. Bez reguły 70%, cofania i szacowania długości; `video_duration` = NULL, jeden scrobble na transmisję.
6. **Skrypt w repo:** `mpv/vidzi-ipc.lua` (treść wyżej) i krótka instrukcja: gdzie go wgrać (`portable_config\scripts` obok `mpv.exe`, jeśli istnieje, inaczej `%APPDATA%\mpv\scripts`). Ostrzeżenie z etapu 4 podaje nazwę pliku i folder. Sprawdzenie na żywym mpv: zwykły start oraz własny `input-ipc-server`.
7. **Dokumentacja i koniec:** `CLAUDE.md` (opis, drzewo, klucz ustawień), `architectural_patterns.md` (też kolumny `live` i `player`), instrukcja skryptu. Pełne testy, review Rust, potem pytanie o commit.

## Testy i zależności
- Nowe testy: odpowiedzi mpv, zmiana pliku, pętla pliku, transmisja tuż przed progiem i po nim, zmiana tytułu w trakcie, `live` i adres przychodzące z opóźnieniem, `player` = `mpv` w zapisanym scrobblu, dwa źródła naraz, zawieszone źródło nie zatrzymuje drugiego, odpowiedzi czekające w kanale nie giną, błędne dane z mpv, wybór statusu, nowy klucz ustawień (domyślny i błędny).
- Bez nowych crate'ów: tylko funkcja `net` w `tokio` (named pipe).

## Do sprawdzenia ręcznie (wersja dev, osobna baza)
- Plik lokalny, folder, pętla, pauza, film z YouTube i transmisja na żywo. W historii właściwa nazwa i ścieżka lub adres po najechaniu.
- Dwa okna mpv; mpv razem z VLC; mpv bez skryptu; VLC działa jak dotąd, razem ze ścieżką.
- Wgranie skryptu według instrukcji.

## Poza zakresem
- Zdarzenia mpv (`observe_property`), miniaturki, uzupełnianie historii (#18), kilka okien VLC (#23).
