# mpv — analiza (F2.5)

> Faza F2.5 planu [`Tauri — plan migracji.md`](<Tauri — plan migracji.md>). Tylko analiza — kod
> aplikacji niezmieniony. Pomiary 2026-12-16 na **mpv v0.41.0-dev-g41f6a6450** (Scoop) i yt-dlp
> 2026.10.26, Windows 11. Narzędzia próbne (PowerShell, scratchpad sesji, poza repo): klient JSON IPC
> wysyłający `get_property` co 1 s i zapisujący każdą linię od mpv; mpv uruchamiane z `--no-config
> --vo=null --ao=null` (bez okna, bez zapisu „watch later”). Pliki: syntetyczne z ffmpeg
> (`a.mp4` 12 s, `song.mp3` 8 s z tagiem tytułu, dwa `01.mp4` w różnych folderach) oraz
> prawdziwe `F:\MyStuff\MoviesShort\MyAnimeJourney\*.mkv` (tylko odczyt). Streamy: YouTube (film
> i transmisja na żywo przez yt-dlp) oraz bezpośredni plik mp4 przez HTTPS.
>
> Dodatkowe życzenie użytkownika (2026-12-16): **w bazie ma być rozróżnienie filmów lokalnych
> i streamów** — §8.

## Werdykt w skrócie

**Wspierać, przez JSON IPC i ten sam silnik z pollingiem co 1 s.** mpv daje wszystko, czego
silnik potrzebuje, i to lepiej niż VLC: dokładną długość, pełną ścieżkę pliku, stabilny
identyfikator pozycji playlisty, tytuł z tagów. Żadnego HTTP, żadnego hasła. Po stronie
użytkownika: jeden skrypt Lua (1 linijka) w `portable_config/scripts/`. Koszt w Rust: adapter mpv
(klient named pipe z `tokio`, bez nowych crate'ów) + wydzielenie wejścia silnika niezależnego od
odtwarzacza. Wdrożenie — **po merge'u**, jak zakłada plan.

## 1. Mechanizm połączenia

| Kandydat | Ocena |
|---|---|
| **JSON IPC** (`input-ipc-server`, named pipe) | ✅ **Rekomendowany.** Protokół: jedna linia JSON na komendę (`{"command":["get_property","duration"],"request_id":1}`), odpowiedź z tym samym `request_id` (`{"data":82.081,"request_id":1,"error":"success"}`); zdarzenia (`{"event":"seek"}`) przychodzą tym samym kanałem. Brak właściwości = `"error":"property unavailable"`. |
| Skrypt Lua robiący całe śledzenie | ❌ Lua w mpv nie ma HTTP ani bazy; musiałby pisać stan do pliku, który aplikacja i tak by czytała — gorsza wersja IPC. **Ale** malutki skrypt Lua jest potrzebny do nazwania pipe'a (niżej). |
| Zewnętrzne skrypty z HTTP API | ❌ Brak powodu — IPC jest wbudowane. |

**Zmierzone zachowanie pipe'a:**

- **mpv nie działa** → pipe nie istnieje. (Klient .NET czekał do swojego timeoutu 2 s; w Rust
  `tokio::net::windows::named_pipe::ClientOptions::open` zwraca od razu `NotFound` — do
  potwierdzenia w spike'u przy wdrożeniu.) Odpowiednik „VLC is disabled”.
- **mpv kończy się** (koniec playlisty bez `--idle`, zamknięcie okna, kill) → klient dostaje
  koniec strumienia (`ReadLine` = null). Natychmiastowe wykrycie „mpv zamknięte”.
- **Kilka okien mpv z tą samą nazwą pipe'a:** pipe ma tylko **pierwsze** okno; drugie loguje
  `[ipc] Couldn't create first pipe instance: Odmowa dostępu` i jest **nieśledzone**. Po
  zamknięciu pierwszego pipe znika — drugie go nie przejmuje.
- **`${pid}` w `mpv.conf` się nie rozwija** (`input-ipc-server=mpv-conf-${pid}` dało pipe
  dosłownie `\\.\pipe\mpv-conf-${pid}`).
- **Rozwiązanie na wiele okien — zweryfikowane:** skrypt `scripts/tracker-ipc.lua`:
  ```lua
  -- One IPC pipe per mpv window, named after its PID, so several windows can be tracked.
  mp.set_property("input-ipc-server", "mpv-tracker-" .. mp.get_property("pid"))
  ```
  Dwa okna naraz → `\\.\pipe\mpv-tracker-27848` i `\\.\pipe\mpv-tracker-13912`, każde odpowiada
  swoim plikiem. Aplikacja znajduje okna, listując `\\.\pipe\` po prefiksie (`std::fs::read_dir`
  na przestrzeni pipe'ów — do potwierdzenia w spike'u).
- Jedno okno mpv obsługuje kilku klientów naraz (każde połączenie dostaje własny „handle”) —
  aplikacja nie blokuje innych narzędzi.
- Bezpieczeństwo: manual mówi wprost, że IPC „is not 'secure'” — każdy proces użytkownika może
  sterować mpv. Dla lokalnej, jednoosobowej aplikacji akceptowalne (VLC HTTP też jest tylko
  hasłem na localhost).

## 2. Dostępne dane i mapowanie na `Scrobble`

| Pole silnika / `Scrobble` | VLC (`status.json`) | mpv | Uwagi z pomiarów |
|---|---|---|---|
| tożsamość pozycji (B5) | `currentplid` + `filename` | **`playlist` → `id` pozycji `current`** (+ `path`) | `id` stałe dla pozycji; powrót (`playlist-prev`) do tej samej pozycji = **to samo** `id` (jak `currentplid`); dwa `01.mp4` z różnych folderów = różne `id` i różne `path`. Zdarzenia `start-file`/`end-file` niosą `playlist_entry_id`. |
| `file_name` | `information.category.meta.filename` | `filename` (lokalnie), patrz §8 dla streamów | `filename` = nazwa bez ścieżki. |
| pełna ścieżka / folder | brak (tylko `playlist.json` → `uri`) | **`path`** — pełna ścieżka absolutna, np. `F:\MyStuff\...\0001. Death Note OP1.mkv` | Rozwiązuje „folder pliku” (plan §5) dla mpv bez dodatkowego zapytania. Przy otwarciu folderu wpisy `playlist` mają `filename` z mieszanymi separatorami (`...\mpvfiles/a.mp4`), ale `path` bieżącego pliku jest znormalizowane (`\`). |
| `title` | `meta.title` | **`media-title`** (tag tytułu, a bez tagu = `filename`) | `Death Note OP1.mkv` → „Death Note S01E01”; mp3 z tagiem → tytuł z tagu. Pełne tagi w `metadata` (`TITLE`, `ARTIST`, …). |
| `video_duration` | `length` (int s) | **`duration`** (float s) | `82.081` dla Death Note OP1 (VLC: 82). Dokładna od pierwszego odczytu po `file-loaded`. **Estymacja medianą (Q2/Q3) jest potrzebna tylko dla VLC.** Wyjątek: transmisje na żywo — §5. |
| pozycja | `position` (0–1) | `time-pos` (s) / `percent-pos` | Silnik liczy ticki (Q1), pozycja służy do wykrywania cofnięcia — `time-pos` wystarcza. |
| stan | `state` | `pause` (bool); `core-idle` | `pause=true` przy pauzie; `core-idle=true` też przy pauzie i przez chwilę przy przejściu/buforowaniu. Bez `--idle` mpv nie ma stanu „stopped” — kończy pracę. Z `--idle` po końcu: `idle-active=true`, `playlist-pos=-1`, brak `path`/`duration`. |
| `in_repeat` (Q7) | `repeat` | **`loop-file`** (`false` / `inf` / liczba) | `loop-playlist` = odpowiednik VLC `loop` (nie liczy się do `in_repeat`, zgodnie z decyzją Q7). |
| szybkość | `rate` | `speed` | 1.0 w testach. |

## 3. Polling czy zdarzenia

**Polling `get_property` co 1 s** — ten sam rytm i ten sam silnik co VLC. Jedno odpytanie to
~8 komend `get_property` wysłanych naraz i odebranych po `request_id` (jedno połączenie trzymane
otwarte, nie nowe co sekundę). Dla nowicjusza w Rust: ten sam kształt co klient VLC — „zapytaj,
dostań migawkę, daj silnikowi”.

`observe_property` + zdarzenia byłyby dokładniejsze (natychmiastowe `seek`, `end-file`), ale
wymagają składania stanu z różnych komunikatów w czasie (asynchroniczny strumień zdarzeń +
odpowiedzi przeplatane) — więcej kodu i trudniejsze testy. Zysk niewielki, bo silnik i tak liczy
czas tickami co 1 s. Zdarzeń warto użyć najwyżej jako uzupełnienia (np. `end-file` z `reason`),
nie na start.

**Pułapka przejść (zmierzona):** przez ~0,1 s przy zmianie pliku (`playlist-next/prev`, koniec
pliku w playliście) `path` bywa już nowy, a `duration`/`time-pos` są `property unavailable`,
`core-idle=true`. Adapter musi to traktować jak **`TimedOut`** (tylko status, bez resetu), a nie
jak „nic nie gra”.

## 4. Wpływ na silnik z F2

Silnik (`scrobbler/engine.rs`) jest już czystą maszyną stanów: `step(VlcPoll, now, settings) ->
Vec<Effect>`. Zmiana: wejście niezależne od odtwarzacza, np.

```rust
enum PlayerPoll { Playing(PlayerSnapshot), NothingPlaying, PlayerClosed, AuthError, TimedOut, Malformed(String) }

struct PlayerSnapshot {
    item_id: Option<i64>,        // VLC currentplid / mpv playlist id
    file_name: String,           // to, co trafia do scrobbles.file_name (dla streamów — §8)
    title: Option<String>,
    location: Option<String>,    // pełna ścieżka albo URL (§8); VLC: z playlist.json, gdy będzie
    source: SourceKind,          // §8
    position_secs: f64,          // albo 0–1, do ustalenia przy wdrożeniu
    duration_secs: Option<f64>,  // None = nieznana → estymacja (tylko VLC) albo „live”
    state: PlaybackState,        // Playing / Paused / Stopped
    loop_file: bool,
}
```

- Adaptery: `vlc/` mapuje `VlcStatus` → `PlayerSnapshot` (dzisiejsze `length == 0` → `None`),
  nowy `mpv/` mapuje odpowiedzi IPC.
- **Estymacja długości zostaje w silniku** (tam gdzie dziś), uruchamiana tylko przy
  `duration_secs = None`. Przeniesienie do adaptera VLC byłoby czystsze, ale to ruszanie kodu po
  F2.1 bez zysku dla użytkownika.
- Szacunek: silnik — zmiana typu wejścia i nazw pól, logika bez zmian (testy F2/F2.1 przepisane
  na nowy typ, ~mechanicznie); `VlcPoll` → `PlayerPoll`; serwis — pętla per źródło.
- **Kilka źródeł naraz** (VLC + jedno lub więcej okien mpv): najprostsze — **osobna instancja
  `Engine` na źródło** (silnik nie ma globalnego stanu, więc to tanie), wspólny zapis do bazy.
  Status/tray pokazuje źródło, które ostatnio odtwarzało.

## 5. Przypadki brzegowe (zmierzone)

| Przypadek | mpv |
|---|---|
| Folder/playlista | `mpv <folder>` rozwija folder w playlistę (pliki i podfoldery jako wpisy, każdy z `id`). Zmiana pozycji: `end-file` (`reason: stop` przy ręcznej zmianie, `eof` przy końcu) → `start-file` z nowym `playlist_entry_id`. Brak problemu B5 — ścieżka i `id` się różnią. |
| Pętla pliku (`loop-file=inf`) | Na końcu pliku tylko zdarzenie `seek` + `playback-restart`, `time-pos` wraca do ~0, **to samo `id`**, brak `end-file`. Silnik widzi to jak dzisiejszy „moved back” w VLC — ta sama ścieżka kodu (Q6). |
| Pętla playlisty | Powrót do pierwszej pozycji = to samo `id` co wcześniej (`end-file eof` → `start-file` id 1). Jak VLC. |
| Przewijanie | Zdarzenie `seek`, `time-pos` od razu nowy. |
| Pauza | `pause=true`, `time-pos` stoi. |
| Pliki bez tytułu | `media-title` = `filename`. Silnik zapisuje tytuł jak dziś (Q11). |
| **Transmisja na żywo** (YouTube przez yt-dlp, `@LofiGirl/live`) | `duration` = **94638 s** (okno DVR ~26 h, rośnie), `time-pos` = 94626 (tuż przy końcu). **`duration` istnieje, ale nic nie znaczy** — reguła 70% nie ma sensu (próg 66 000 s). Jedyny pewny sygnał „na żywo”: `live_status: "is_live"` z yt-dlp (§8). **Decyzja użytkownika potrzebna** — §9. |
| Film z YouTube (VOD) | `duration` = 634.6 (yt-dlp: 635), `media-title` = prawdziwy tytuł, `filename` = `watch?v=aqz-KE-bpKQ` (bezużyteczny). |
| Bezpośredni plik przez HTTPS | `path` = URL, `filename` = `Big_Buck_Bunny_360_10s_1MB.mp4`, `duration` dokładna (10.0), tytuł z tagu. yt-dlp nie bierze udziału (`user-data/mpv/ytdl` = `property not found`). |
| `--keep-open` / `--idle` | Domyślnie oba wyłączone: mpv zamyka się po ostatnim pliku → pipe zamknięty → „mpv zamknięte”. Z `--idle`: zostaje z `idle-active=true` → „nic nie gra”. Obie ścieżki są obsłużone. |

## 6. Model danych — odtwarzacz

- **Kolumna `player`** (`'vlc'` / `'mpv'`, NULL dla historii) — nowe `M::up`, po merge'u. Tania
  i przydatna w statystykach („ile przez mpv”), ale nie jest konieczna do działania.
- **Jednoczesne odtwarzanie w VLC i mpv:** osobne silniki (§4) → dwa niezależne scrobble, każdy
  liczony od siebie. Nie trzeba niczego scalać; to rzadki przypadek.

## 7. Konfiguracja dla użytkownika

U użytkownika: `~/scoop/apps/mpv/current/portable_config` → dowiązanie do
`~/scoop/persist/mpv/portable_config/` (dziś pusty, poza `cache/`). Do dodania **jeden plik**:

```
C:\Users\<user>\scoop\persist\mpv\portable_config\scripts\tracker-ipc.lua
```

(treść w §1). Wariant prostszy — linia `input-ipc-server=mpv-tracker` w `mpv.conf` — działa
tylko dla pierwszego okna; nie polecam.

**Wykrywanie i podpowiedź w statusie:** aplikacja może sprawdzić, czy `mpv.exe` działa
(`tasklist`, jak D12), a pipe'a `mpv-tracker-*` nie ma → ostrzeżenie w statusie „mpv działa, ale
nie jest śledzone — dodaj skrypt …”. Opcjonalnie przycisk „zainstaluj skrypt” (aplikacja zapisuje
plik do katalogu `scripts/`, wskazanego przez użytkownika albo wykrytego dla Scoopa:
`portable_config` obok `mpv.exe`, inaczej `%APPDATA%\mpv\scripts\`).

## 8. Pliki lokalne vs streamy w bazie (życzenie użytkownika)

### Jak rozpoznać

- **`demuxer-via-network` się nie nadaje:** `true` zarówno dla YouTube, jak i bezpośredniego
  pliku przez HTTPS; `false` dla lokalnego. Nie odróżnia „stream” od „plik z sieci”, a dla plików
  na udziale sieciowym (NAS, `\\serwer\...`) **niesprawdzone** (brak zmapowanych dysków na tej
  maszynie).
- **Rekomendacja: klasyfikacja po schemacie `path`/URI**, niezależna od odtwarzacza:
  - litera dysku (`F:\...`), UNC (`\\serwer\...`), `file://` → **plik** (`local`) — także NAS;
  - `http://`, `https://` (i inne sieciowe: `rtsp://`, `rtmp://`…) → **stream**;
  - `cdda://` → **płyta CD** — to jest przypadek 79 historycznych wpisów `H:\` (§0.2 planu).
- Dla VLC to samo da się zrobić z `uri` z `playlist.json` (mamy je w zrzutach B5:
  `file:///...`, `cdda://H:/`) — więc kolumna działa dla obu odtwarzaczy. Wymaga dodatkowego
  zapytania VLC, ale tylko przy zmianie `currentplid` (to samo zapytanie potrzebne dla folderu).

### Co wiemy o streamie (yt-dlp)

mpv odtwarza YouTube przez wbudowany `ytdl_hook`, który zostawia pełny wynik yt-dlp we
właściwości `user-data/mpv/ytdl/json-subprocess-result/stdout` (JSON). Zmierzone pola:

| Pole yt-dlp | Film (VOD) | Transmisja na żywo |
|---|---|---|
| `extractor` | `youtube` | `youtube` |
| `id` | `aqz-KE-bpKQ` | `4t4AQ15yj1M` |
| `webpage_url` | `https://www.youtube.com/watch?v=aqz-KE-bpKQ` | `https://www.youtube.com/watch?v=4t4AQ15yj1M` |
| `original_url` (= `path` w mpv) | to samo | `https://www.youtube.com/@LofiGirl/live` |
| `live_status` / `is_live` | `not_live` / false | `is_live` / true |
| `duration` | 635 | brak |
| `channel` | Blender | Lofi Girl |
| `thumbnail` | URL miniaturki | URL miniaturki |

- **Tożsamość streamu:** `extractor` + `id` (stabilne; dla `/live` kanału `path` to adres kanału,
  a faktyczne `id` zmienia się z każdą transmisją). Tytuł: `media-title`. Adres do zapisania:
  `webpage_url`. Bez yt-dlp (bezpośredni URL) — `path`.
- **`file_name` dla streamu:** `filename` mpv jest bezużyteczne (`watch?v=...`, `live`), a
  statystyki grupują po `file_name`. Propozycja: `file_name` = **tytuł** (`media-title`) — tak
  YouTube trafi do statystyk czytelnie; tożsamość trzyma osobna kolumna `location`.
- **Ryzyko:** `user-data/mpv/ytdl/...` ustawia skrypt wbudowany w mpv; nie znalazłem tego w
  manualu jako stabilnego API — może się zmienić między wersjami. Odczyt **raz na nową pozycję
  playlisty**, nie co sekundę (JSON zawiera całą listę formatów, setki KB). Gdy go brak →
  zachowanie jak dla bezpośredniego URL (bez `live_status`, bez `id`).
- VLC też odtwarza YouTube (własny skrypt Lua), ale nie daje danych yt-dlp; dla VLC stream =
  tylko schemat URI + tytuł.

### Proponowany model (do decyzji)

Nowe `M::up` po merge'u, razem z „folderem” (plan §5) — **zamiast** osobnej kolumny `folder`:

| Kolumna | Typ | Znaczenie |
|---|---|---|
| `source` | `TEXT NULL` | `'file'` / `'stream'` / `'disc'`; **NULL = nieznane** (historia) |
| `location` | `TEXT NULL` | pełna ścieżka pliku albo URL (`webpage_url`); folder = katalog z `location` |
| `live` | `INTEGER NULL` | 1 = transmisja na żywo (tylko gdy wiadomo — yt-dlp) |
| `player` | `TEXT NULL` | `'vlc'` / `'mpv'` (§6) |

- **Historia:** `source = NULL`, nie `'file'` — bo wśród starych wpisów są płyty CD (`H:\`).
  Uzupełnienie z planu §5 pkt 3 (szukanie plików na dysku) może ustawić `'file'` + `location`
  tam, gdzie plik się znajdzie; resztę użytkownik poprawi w edycji scrobbli.
- Folder jako osobna kolumna przestaje być potrzebny (wylicza się z `location`); punkt 3 planu
  §5 („odtworzenie folderów”) uzupełniałby `location`.
- Miniaturki (plan §5 pkt 4): dla streamów yt-dlp podaje gotowy URL `thumbnail` — darmowe
  rozwiązanie dla tej części listy.

## 9. Decyzje użytkownika (2026-12-16)

| # | Pytanie | Decyzja |
|---|---|---|
| 1 | Wspieramy mpv? | **Tak, po merge'u**, wg tej analizy (JSON IPC, polling co 1 s, ten sam silnik). |
| 2 | Transmisje na żywo | **Scrobble po stałym czasie oglądania** (np. 10 min — dokładna wartość przy wdrożeniu), czas oglądania zapisywany jak dziś, `video_duration` = NULL. |
| 3 | Model danych | **Cały zestaw:** `source` / `location` / `live` / `player` w jednym `M::up` po merge'u, **zamiast** osobnej kolumny `folder` (folder wyliczany z `location`). Historia: `source = NULL`. |
| 4 | `file_name` streamu | **Tytuł** (`media-title`); URL w `location`. |
| 5 | Konfiguracja mpv | Nie rozstrzygnięte osobno — rekomendacja (skrypt Lua, jeden pipe na okno) do potwierdzenia przy planie wdrożenia, razem z pytaniem, czy aplikacja ma sama instalować skrypt. |

## 10. Szkic wdrożenia (po merge'u)

1. **Wejście silnika niezależne od odtwarzacza** (`PlayerPoll`/`PlayerSnapshot`), adapter VLC,
   testy F2/F2.1 przeniesione — zachowanie VLC bez zmian. *(mała–średnia)*
2. **Migracja** `source` / `location` / `live` / `player` + zapis dla VLC (`uri` z
   `playlist.json` przy zmianie `currentplid`). *(mała)*
3. **Adapter mpv:** klient named pipe (`tokio`, feature `net` — bez nowego crate'a), wykrywanie
   okien po prefiksie `mpv-tracker-`, polling co 1 s, przejścia jako `TimedOut`, odczyt danych
   yt-dlp raz na pozycję. Testy na zapisanych odpowiedziach z tej analizy. *(średnia)*
4. **Serwis:** silnik na źródło, status/tray z aktywnego źródła. *(mała–średnia)*
5. **Status/konfiguracja:** ostrzeżenie „mpv działa bez skryptu”, ewentualnie instalacja skryptu.
   *(mała)*
6. **Reguła dla transmisji na żywo** wg decyzji 2. *(mała)*
7. **Zmiana nazwy aplikacji** (plan §5 — już zaplanowana przed F4) uwzględnia, że to nie tylko VLC.

**Niesprawdzone, do spike'u przy wdrożeniu:** natychmiastowe `NotFound` z
`tokio::net::windows::named_pipe` przy braku mpv; `read_dir("\\.\pipe\")` w Rust;
`demuxer-via-network` dla plików na udziale sieciowym; zachowanie przy `--keep-open=yes` (pauza
na końcu pliku).
