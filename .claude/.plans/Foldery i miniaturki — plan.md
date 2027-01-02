# Miniaturki i grupowanie po folderach: plan (#24)

Branch `feat/folders`, na końcu PR. Bez zmian schematu bazy. Po akceptacji plan trafi do `.claude/.plans/`.

## Ustalenia
- **Wpis bez folderu** (brak ścieżki, stream, płyta) działa jak dotąd: bez miniaturki i poza zakładką Folders.
- **Źródło miniaturki:** okładka AniList (obecny wpis pliku lub folderu, potem wpis zapisany przy scrobblu). Gdy jej nie ma: miniatura Windows. Gdy i tej nie ma: puste miejsce.
- **Dlaczego Windows, a nie ffmpeg:** nic nie trzeba instalować. Sprawdzone na prawdziwych plikach: działa dla zdecydowanej większości.
- **Cache obrazków jest ogólny** i nie wie nic o AniList: dostaje adres obrazka, oddaje plik. Kluczem jest hash adresu, a katalogiem `%LOCALAPPDATA%\<id>\images\`. Każdy adres jest pobierany raz, po jednym naraz; po błędzie kolejna próba dopiero po restarcie.
- **Nowe źródło** (np. filmy i seriale z #41) = nowy wariant w wyborze obrazka, bez zmian w cache, protokole i oknie.
- Miniatury Windows nie dostają naszego cache, bo system ma własny. Pamiętamy tylko nieudane, do restartu.

## Faza 1: drobne rzeczy w oknie (Vue)
- **Files → History:** nazwa pliku w Files staje się przyciskiem. Kliknięcie otwiera History i wpisuje w filtr `^nazwa$` z wyescapowanymi znakami; daty i „Exclude imported” zostają. Zmiany: `MainPage.vue` (sterowane zakładki), `useFiltersForm.ts` (`setFileName`), `lib/filters.ts` (escapowanie dla regexów Rusta), `columns.ts`.
- **Menu w History:** „Add folder to Discord list…” pod wyszarzonym „Add AniList entry…”, gdy `addableFolders` coś zwraca. Otwiera istniejący `AddFolderDialog`. Zmiana w `ScrobbleMenu.vue`.

## Faza 2: grupowanie (Rust)
- `db/mod.rs`: funkcja SQL wyznaczająca folder ze ścieżki, tylko dla `source = 'file'`; wielkość liter bez znaczenia.
- `db/scrobbles.rs`: `group_by_folder_page` przez `build_where`, tryby `FullPath` i `Name`. Zwraca folder, liczbę plików, odtworzeń i czas, a także liczbę wpisów bez folderu. Sortowanie przez enum.
- Komenda `get_scrobbles_by_folder` i jej schemat Zod.

## Faza 3: zakładka Folders (Vue)
- Obok History i Files: tabela z paskami jak w Files, przełącznik „Full path / Folder name” (pamiętany w `localStorage`) i dopisek „N scrobbles without a folder”.
- `stores/stats.ts`: nowa część `folders` z własną stroną i sortowaniem.

## Faza 4: miniaturki (Rust + Vue)
- `image_cache.rs`: ogólny cache, adres → obrazek (pobranie, zapis, pamięć błędów). Przyjmuje tylko HTTPS i obrazki do ustalonego rozmiaru.
- `thumbnails.rs`: wybór źródła dla scrobbla, `enum ImageSource { Remote(url), WindowsThumbnail(path) }`. Tylko tu jest wiedza o AniList.
- Protokół `thumb` w `lib.rs`: okno podaje tylko id scrobbla, a Rust zwraca obrazek. Praca idzie poza głównym wątkiem, z limitem naraz, żeby odłączony dysk nie zawiesił okna.
- Crate `windows` jako bezpośrednia zależność (jest już w `Cargo.lock` przez Tauri); mały, opisany fragment `unsafe`.
- Miniaturki w History, Files i Folders; w Files i Folders z najnowszego pasującego wpisu. `loading="lazy"`, stały rozmiar, więc wiersze nie skaczą.
- Karta statusu i zakładka Discord zostają przy obecnym ładowaniu okładek.

## Sprawdzenie
- Testy Rust: oba tryby, filtry, wielkość liter, `\\nas`, wpisy bez folderu, wybór źródła, cache na zwykłych adresach, bez AniList (drugi odczyt bez pobierania). Vitest: escapowanie, menu, store.
- Ręcznie w `pnpm tauri:dev`: szybkie przewijanie, brakujący plik, praca bez sieci, zmiana wpisu AniList. Na koniec aktualizacja `CLAUDE.md` i docs.

## Poza zakresem
- Klatki z ffmpeg, `thumbnail` z yt-dlp oraz przejście z folderu do jego historii (wymagałoby nowego filtra).

## Szczegóły implementacji

Zatwierdzone przez użytkownika 2027-01-02. Fazy po kolei: 1 → 2 → 3 → 4.

### Faza 1
- `escapeForRegex(text)` w `lib/filters.ts` dla składni crate'a `regex`; filtr `^(nazwa)$` bez grupy, czyli `^nazwa$`. Regex jest wrażliwy na wielkość liter, tak jak grupowanie w Files.
- Zakładki History/Files sterowane przez `v-model`; przejście po zastosowaniu filtra, fokus nie może zginąć.
- `addFolder` w `MainPage.vue` przyjmuje też brak `opener` (pozycja menu już nie istnieje, gdy okno się zamyka).

### Faza 2
- Funkcja SQL `folder_path(location)` w Rust, rejestrowana obok `REGEXP`; `NULL`, gdy ścieżki nie da się użyć. Reguły jak w `discord/presence.rs` (te same części ścieżki), bez ich powielania. Warunek `source = 'file'` w zapytaniu.
- Klucz grupy bez rozróżniania wielkości liter także dla polskich znaków (`to_lowercase` w Rust, nie `NOCASE`). Pokazywana jest jedna pisownia, zawsze ta sama dla tych samych danych.
- Tryb `Name`: ostatnia część folderu; plik wprost na dysku ma folder `F:\`.
- `enum FolderGrouping { FullPath, Name }`, `struct GroupedByFolder { folder, file_count, count, total_scrobble_duration }`, `struct FoldersPage { items, total, without_folder }`, `enum FoldersColumn { Folder, FileCount, Count, TotalScrobbleDuration }`. Domyślnie najwięcej odtworzeń. `file_count` liczy różne ścieżki bez względu na wielkość liter.
- Czas jak w Files: `TOTAL(COALESCE(scrobble_duration, video_duration, 0))`.

### Faza 3
- `MeasureSwitch` działa też na Folders: zmiana miary zmienia kolumnę z paskami i sortowanie tak samo jak w Files.
- Zmiana trybu grupowania wraca na pierwszą stronę; zapis w `localStorage` przez `lib/storage.ts`.

### Faza 4
- Adres obrazka: protokół `thumb`, na Windows `http://thumb.localhost/<id scrobbla>`. Protokół asynchroniczny (`register_asynchronous_uri_scheme_protocol`). Id spoza bazy, brak folderu lub brak obrazka = 404 bez treści. Okno nie może podać ani adresu, ani ścieżki.
- `GroupedByFile` i `GroupedByFolder` dostają `thumbnail_scrobble_id: Option<String>`: najnowszy pasujący wpis ze ścieżką pliku, przy tych samych filtrach.
- Kolejność: wpis AniList pliku lub folderu teraz (`find_file`) → wpis zapisany przy scrobblu, o ile ma okładkę w `anilist_entries` → miniatura Windows. Gdy pobranie okładki się nie uda: miniatura Windows.
- Cache: klucz = hash adresu (stabilny między uruchomieniami, bez nowego crate'a, więc nie `DefaultHasher`; np. UUID v5 z crate'a `uuid`), zapis do pliku tymczasowego i zmiana nazwy. Tylko `https`, limit czasu i rozmiaru, sprawdzony typ obrazka. Jedno pobieranie naraz; ten sam adres w wielu wierszach = jedno pobranie.
- Odpowiedź każe przeglądarce sprawdzić obrazek ponownie, aby zmiana wpisu AniList była widoczna.
- Windows: `IShellItemImageFactory` z flagą tylko-miniatura, na osobnym wątku z inicjacją COM; bitmapa oddana jako BMP, bez crate'a do obrazków. Uchwyty zwalniane także po błędzie. Brakujący plik = brak miniatury, bez zapamiętania błędu na stałe.
- Logi bez ścieżek i nazw plików.
- Dokumentacja: `CLAUDE.md` (struktura, Runtime, katalog `images`) i `.claude/docs/`.

### Faza 5 (dodana na prośbę użytkownika 2027-01-02): podgląd miniaturki
- Najechanie myszą na miniaturkę w History, Files lub Folders pokazuje ją w popupie: prawdziwe proporcje, naturalny rozmiar obrazka, najwyżej 1000 px na dłuższej krawędzi i nie więcej, niż mieści się w oknie. Bez powiększania małych obrazków.
- Ten sam adres co miniaturka, więc bez dodatkowego pobierania. Jeden popup na listę, nie jeden na wiersz.

### Faza 6 (uzgodniona z użytkownikiem 2027-01-02): regex po ścieżce lub nazwie
- Filtr pasuje, gdy regex pasuje do `file_name` **lub** do ścieżki (`location` przy `source = 'file'`). Adresy streamów i płyt nie są przeszukiwane.
- `fileNameRegex` → `fileRegex`, komenda `check_file_name_regex` → `check_file_regex`; ta sama zmiana po obu stronach kontraktu.
- Etykieta „Path or file name (regex)”. Kliknięcie nazwy w Files wpisuje nadal `^nazwa$`.
- Sam regex może teraz objąć tylko część wpisów pliku (ta sama nazwa w różnych folderach lub wpisy bez ścieżki), więc okna edycji i usuwania z Files mówią o filtrach także wtedy.
