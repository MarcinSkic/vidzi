# Kilka okien naraz (#23) — plan

> Issue [#23](https://github.com/MarcinSkic/vidzi/issues/23). Plan z 2026-12-20, zatwierdzony przez użytkownika.

**Cel:** po zwykłym ustawieniu odtwarzacza, bez skryptów, Vidzi scrobbluje jedno okno VLC i jedno okno mpv, a przy kilku ostrzega. Ze skryptem śledzi wszystkie okna danego odtwarzacza.

## Co wyszło z badania
- **Jedno okno VLC** działa bez skryptu, przez interfejs Web, jak dziś. Kilka okien otwiera ten sam port **bez błędu** (VLC ustawia `SO_REUSEADDR`); odpowiada pierwsze, a po jego zamknięciu przejmuje następne.
- **Kilka okien VLC: odwracamy kierunek.** Vidzi otwiera jeden stały pipe `\\.\pipe\vidzi-vlc`, a skrypt Lua w każdym oknie sam się łączy i co 1 s wysyła stan. Nie ma portów do losowania ani szukania, nie ma hasła, a port 9080 działa jak dotąd.
- Sprawdzone na VLC 3.0.24 bez GUI: dwa okna naraz, pauza i zmiana pliku, polskie znaki, zamknięcie okna, restart odbiorcy (powrót w ok. 2 s), VLC uruchomiony przed odbiorcą. Bez odbiorcy VLC zamyka się normalnie.
- Skrypt podaje od razu pełny adres pliku, więc dla tych okien odpada pytanie o `playlist.json`.
- **Odrzucone:** stałe kolejne porty (VLC nie zgłasza, że port jest zajęty, a sprawdzanie trwa ok. 2 s), kontrolki multimediów Windows (w VLC 3 wymagają obcej wtyczki DLL w folderze VLC; nie znalazłem, żeby podawała ścieżkę), „tylko jedna instancja” (zostaje jedno okno).
- **mpv 0.41:** na jedno okno wystarczy linia `input-ipc-server=vidzi-mpv-main` w `mpv.conf`; kod połączenia się nie zmienia. Pipe ma tylko pierwsze okno i po jego zamknięciu drugie go **nie** przejmuje.
- **Jedna pętla czy osobne zadania:** osobne zadanie (task) na okno, jak już jest przy mpv. Osobne procesy to overengineering.

## Etapy
1. **mpv bez skryptu:** linia w `mpv.conf` jako podstawowy sposób w `mpv/README.md`, skrypt jako opcja dla kilku okien. `vidzi-ipc.lua` traktuje `vidzi-mpv-main` jak brak ustawienia, więc linia może zostać (sprawdzone na dwóch oknach).
2. **Skrypt `vlc/vidzi.lua` + `vlc/README.md`.** Użytkownik kopiuje go do `%APPDATA%\vlc\lua\intf\` i w ustawieniach VLC włącza dodatkowy interfejs Lua o nazwie `vidzi` (`extraintf=http:luaintf`, `lua-intf=vidzi`). Wysyła jedną linię JSON w kształcie `status.json` plus `uri`. Zapis przez zwykłe `io`, bo `vlc.io` gubi błędy i nie wykryłby restartu Vidzi.
3. **Serwer pipe'a** (nowy `vlc/pipe.rs`, `tokio`, bez nowych crate'ów): zadanie na każde połączone okno, parser wspólny z `vlc/models.rs`, limit długości linii. Koniec połączenia → `Unreachable`, 5 s ciszy → `TimedOut`. Zajęta nazwa pipe'a → wpis w logu, reszta aplikacji działa. Pipe tylko odbiera (`access_outbound(false)`), bez połączeń z sieci.
4. **Źródła i silniki** (`scrobbler/sources.rs`, `tracker.rs`), dwie drogi do VLC bez bałaganu:
   - `vlc/client.rs` (port) i `vlc/pipe.rs` (pipe) tylko odbierają dane. Oba dają ten sam `PlayerPoll` przez wspólny parser, a silnik, zapis i status nie wiedzą, którą drogą przyszły.
   - `SourceId::VlcWeb` (dzisiejsze `Vlc`) i `SourceId::VlcWindow(numer połączenia)`.
   - **Jedna reguła w jednym miejscu (`Tracker`):** gdy połączone jest choć jedno okno przez pipe, port się nie liczy. Przy pierwszym połączeniu źródło z portu się kończy (zapisany scrobble dostaje swój czas, niezapisany przepada); po ostatnim rozłączeniu port wraca.
   - Testy reguły: to samo okno w obu drogach → jeden scrobble; pipe łączy się w trakcie filmu; jedno z dwóch okien się zamyka; rozłączenie ostatniego; okno bez skryptu obok okna ze skryptem.
5. **Ostrzeżenia** (`status.rs`, sprawdzanie `tasklist` co 30 s wspólne dla obu odtwarzaczy), dopiero po dwóch kolejnych sprawdzeniach:
   - więcej procesów VLC lub mpv niż śledzonych okien → ile jest pominiętych i skąd wziąć skrypt;
   - mpv bez żadnego pipe'a: jak dziś, ale radzi najpierw dopisać linię do `mpv.conf`.
6. **Status kilku źródeł** (Rust i Vue razem): nowe pole `otherScrobbles`. W `StatusCard.vue` krótka lista „Also open” pod głównym scrobblem, w tooltipie „+2 more”. Schemat Zod w `types/status.ts`.
7. **Dokumentacja:** `CLAUDE.md`, `architectural_patterns.md`.

Kolejno, od 1 do 7. Gałąź `feat/multiple-windows`; plan trafi do `.claude/.plans/Kilka okien — plan.md`. Schemat bazy i silnik bez zmian.

## Ograniczenia
- Okna otwarte przed dograniem skryptu trzeba uruchomić ponownie. Do tego czasu, obok okna ze skryptem, nie są śledzone (pokaże to ostrzeżenie).
- mpv ma jeden `input-ipc-server`. Kto używa go do innego narzędzia, nie doda naszej linii, a takie okno dalej nie jest śledzone.
- Dodatki mpv, które uruchamiają w tle drugi `mpv.exe` (np. miniaturki thumbfast), dają fałszywe ostrzeżenie o kilku oknach, ale tylko przy samej linii w `mpv.conf`. Gdy działa nasz skrypt mpv, tego ostrzeżenia nie ma. Dalsza decyzja, razem z `tasklist`: [#25](https://github.com/MarcinSkic/vidzi/issues/25).
- Wersja deweloperska i zwykła używają tej samej nazwy pipe'a, więc naraz działa z nim tylko jedna.

## Sprawdzenie
- Testy: serwer pipe'a (dwa okna → dwa scrobble, rozłączenie, cisza, zła linia), brak podwójnego liczenia z `vlcPort`, ostrzeżenia, lista w statusie, Zod; do tego fmt, clippy, lint i type-check.
- Ręcznie, na `pnpm tauri:dev`: włączenie skryptu w ustawieniach VLC z GUI (dotąd tylko przez plik konfiguracji, bez GUI); VLC i mpv z jednym i dwoma oknami, ze skryptem i bez; VLC + mpv; restart Vidzi w trakcie; tooltip.

## Szczegóły dla wykonawcy

### Etap 1: `mpv/vidzi-ipc.lua`
Warunek: wartość pusta **albo** równa `vidzi-mpv-main` → ustaw `vidzi-mpv-<pid>`. Każdą inną zostaw.

### Etap 2: `vlc/vidzi.lua` (w katalogu głównym repo, jak `mpv/`)
Działająca wersja z próby (VLC 3.0.24); dopracować nazwy i komentarze, nie mechanizm:
```lua
local json = require "dkjson"
local PIPE = [[\\.\pipe\vidzi-vlc]]
local pipe
local function snapshot()
  local s = { currentplid = vlc.playlist.current(), state = vlc.playlist.status(),
              ["repeat"] = vlc.var.get(vlc.object.playlist(), "repeat"), position = 0, length = 0 }
  local item, input = vlc.input.item(), vlc.object.input()
  if item and input then
    s.position = vlc.var.get(input, "position")
    s.length = vlc.var.get(input, "length") / 1000000
    s.uri = item:uri()
    local metas = item:metas()
    s.information = { category = { meta = { filename = metas.filename or item:name(), title = metas.title } } }
  end
  return json.encode(s)
end
while true do
  if not pipe then
    pipe = io.open(PIPE, "w")
  end
  if pipe then
    local ok, line = pcall(snapshot)
    if not ok then vlc.msg.warn("vidzi: " .. tostring(line)) line = "{}" end
    local sent = pipe:write(line, "\n") and pipe:flush()
    if not sent then pcall(pipe.close, pipe) pipe = nil end
  end
  -- mwait rzuca błąd, gdy VLC się zamyka
  if not pcall(vlc.misc.mwait, vlc.misc.mdate() + 1000000) then break end
end
if pipe then pipe:close() end
```
- `length` z pipe'a ma ułamki, a z `status.json` to pełne sekundy. Zaokrąglać w dół, żeby `video_duration` był taki sam obiema drogami.
- `filename` ma być tym samym, co daje `status.json`, bo po nim grupują statystyki.

### Etap 3: `src-tauri/src/vlc/pipe.rs`
- `ServerOptions`: `first_pipe_instance(true)` tylko dla pierwszej instancji, `access_outbound(false)`, `reject_remote_clients(true)`. Następną instancję utworzyć, zanim zacznie się obsługa połączonego okna, żeby zawsze jedna czekała.
- Linia → `parse_status`, a `uri` → `address`. Jedna linia = jedna odpowiedź = 1 s dla silnika. Bez ponownego odpytywania i bez `LocationCache`.
- Po `TimedOut` zadanie czeka dalej; kończy je dopiero rozłączenie. Za długa lub zła linia → `Malformed`, nigdy `panic`.

### Etap 5: ostrzeżenia
- Śledzone okna VLC: liczba połączeń przez pipe, a bez nich 1, jeśli port odpowiada. Liczone z tego samego `Tracker`.
- VLC z jednym oknem i wyłączonym interfejsem Web: bez nowego ostrzeżenia, zostaje dzisiejszy komunikat statusu.
- Reguła „dwa kolejne sprawdzenia” dotyczy tylko nowego ostrzeżenia o kilku oknach.

### Etap 6: kontrakt
`Status.otherScrobbles: OtherScrobble[]` (Rust `other_scrobbles: Vec<OtherScrobble>`, camelCase):
`player` (`"vlc"`/`"mpv"`), `name` (tytuł, a bez niego nazwa pliku), `isPlaying` (bool), `scrobbleDuration` (liczba), `totalDuration` (liczba lub null), `saved` (bool, z uwzględnieniem kolejki zapisu jak w głównym statusie).
- Zawiera źródła grające lub zapauzowane, które mają scrobble, bez tego pokazanego głównie. Najpierw grające, potem ostatnio zmienione.
- Teksty w aplikacji po angielsku. Tooltip: `Vidzi (+2 more) — …`.
