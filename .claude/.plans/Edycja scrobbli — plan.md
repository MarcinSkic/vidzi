# Edycja ścieżki scrobbla (rozszerzenie #18)

Na tej samej gałęzi, `feat/scrobble-editing`. Bez nowych zależności i bez migracji bazy.

## Pola i łańcuch
- W oknie „Edit…” dochodzi pole **Path** tuż pod **File name**. Łączy je przycisk z ikoną łańcucha, jak przy szerokości i wysokości w edytorach graficznych.
- **Łańcuch spięty:** nazwa jest końcówką ścieżki. Zmiana nazwy od razu zmienia końcówkę ścieżki, a zmiana ścieżki od razu zmienia nazwę.
- **Łańcuch rozpięty** (ikona przerwanego łańcucha): pola zmieniają się niezależnie.
- Na start jest spięty, gdy nazwa zgadza się z końcówką ścieżki, a rozpięty, gdy się różnią. Ponowne spięcie ustawia nazwę według ścieżki.
- Łańcucha nie ma, gdy nie ma czego łączyć: streamy, płyty i wpisy bez ścieżki. Wpisanie ścieżki do pliku tam, gdzie jej nie było, pokazuje go rozpiętego.
- Przycisk ma podpowiedź i etykietę dla czytników („Name and path change together” / „… separately”) i działa z klawiatury.
- „Choose…” otwiera systemowy wybór pliku i wpisuje ścieżkę. Przy spiętym łańcuchu zmienia też nazwę.
- Puste Path usuwa ścieżkę i zostawia nazwę. Vidzi nie zmienia pliku na dysku i nie sprawdza, czy istnieje.

## Wiele wpisów naraz (Files i checkbox w History)
- Gdy ścieżki są różne, pole Path jest nieaktywne i mówi „Different paths”, a obok jest „replace all of them”, jak przy tytułach.
- Spięty łańcuch działa też wtedy: nowa nazwa podmienia końcówkę osobno w każdej ścieżce, więc foldery zostają.
- Końcówka zmienia się tylko tam, gdzie była równa starej nazwie. We wpisach bez ścieżki, ze streamu lub z płyty zmienia się sama nazwa.

## Wpis AniList pliku
- Chodzi o wpisy ustawione dla pojedynczych plików. Wpisów folderów to nie rusza.
- **Edycja:** gdy zmienia się ścieżka pliku z własnym wpisem, pojawia się checkbox, domyślnie zaznaczony. Jego tekst mówi, co się stanie:
  - stara ścieżka zostaje w jakimś scrobblu → wpis jest **kopiowany** na nową,
  - żaden scrobble nie ma już starej ścieżki → wpis jest **przenoszony**.
- **Usuwanie:** gdy znikają wszystkie scrobble danej ścieżki, checkbox (też domyślnie zaznaczony) usuwa również jej wpis. Gdy część zostaje, wpis zostaje i nie ma o co pytać.
- Usunięcie samej ścieżki albo zmiana jej na stream działa jak usuwanie.
- „Wszystkie” liczy się w całej bazie, także poza filtrami. Przy różnych ścieżkach każda jest sprawdzana osobno, a checkbox jest jeden i podaje liczby.
- Nowa ścieżka ma już własny wpis → on zostaje, nie jest nadpisywany.
- Nowa ścieżka jest poza folderami z listy Discorda → wpis i tak przechodzi, a okno uprzedza, że zadziała dopiero po dodaniu folderu.

## Rust
- `db/editing.rs`: `ScrobbleChanges` dostaje `location` i `rename_in_path`, a `TargetSummary` wspólną ścieżkę i informację, czy ścieżki są różne i czy da się je spiąć z nazwą.
- Nowa ścieżka przechodzi przez istniejące `media_source::recognise`, jak przy imporcie CSV. Razem z nią zmienia się `source` (plik, stream, płyta).
- Błąd w oknie i brak zapisu, gdy nie da się rozpoznać ścieżki (np. samo `a.mkv`) albo gdy przy spiętym łańcuchu nazwa ma znak niedozwolony w Windows.
- Scrobble i wpisy AniList zmieniają się w jednej transakcji: albo wszystko, albo nic. Potem odświeża się `DiscordState` i idzie `discord-changed`.
- O kopiowaniu lub przeniesieniu decyduje Rust przy zapisie. Okno pyta go wcześniej tylko o tekst checkboxa. Ścieżki porównuje tak jak dziś Discord (bez wielkości liter i rodzaju ukośników).

## Wydajność bazy
- Zmiana wielu wpisów to jedno `UPDATE` lub `DELETE`, także podmiana końcówki w różnych ścieżkach. Żadnych zapytań w pętli po scrobblach.
- Podsumowanie dla okna (liczba, tytuły, ścieżki) powstaje z jednego zapytania zgrupowanego po ścieżce, przez istniejące indeksy na `file_name` i `id`.
- Wpisy AniList są już w pamięci (`DiscordState`), więc powiązania znajduję w mapie po ujednoliconej ścieżce, bez pytania bazy o każdy plik.
- Czy stara ścieżka jeszcze gdzieś zostaje, sprawdzam tylko dla plików z własnym wpisem: jednym przejściem dla wszystkich naraz. Gdy żaden nie ma wpisu, tego kroku nie ma.
- Wpisy czytane są raz na otwarcie okna, nie przy każdym klawiszu. Zapis wysyła jedno `scrobbles-changed` i najwyżej jedno `discord-changed`.
- Indeksu na `location` na razie nie dodaję: spowalniałby każdy zapis, a porównanie bez wielkości liter (też `Ż`) i tak by z niego nie skorzystało. Dodam go tylko, jeśli pomiar pokaże potrzebę.
- Pomiar na wygenerowanej bazie ze 100 tys. scrobbli; cel: otwarcie okna i zapis poniżej 100 ms. Plan zapytań sprawdzę przez `EXPLAIN QUERY PLAN`.

## Frontend, testy, dokumentacja
- Logika łańcucha w osobnym pliku `.ts` z testami, pole w `EditScrobblesDialog.vue`, schematy Zod, wybór pliku w `services/tauri.ts`.
- Testy Rust: spięta zmiana w kilku folderach naraz, wpisy bez ścieżki, usunięcie i odrzucenie ścieżki, zmiana `source`.
- Testy wpisów AniList: kopia, przeniesienie, usunięcie, odznaczony checkbox, zajęta nowa ścieżka, kilka ścieżek naraz, scrobble poza filtrami.
- Przeklikanie w Edge na podstawionych danych i w `pnpm tauri:dev` na osobnej bazie testowej.
- Poprawki w `architectural_patterns.md` i `frontend_conventions.md`.

# Poprawki po review PR #49

Powyższe jest zrobione (commit 504f851). Ta część to drugi commit do tego samego PR. Bez nowych zależności i migracji. Komentarze w kodzie i teksty okna po angielsku.

## Faza 1 — Rust (`src-tauri/`) i jego schemat Zod
1. **Ścieżka zakończona `\`** (`db/editing.rs`, `NewValues::from_changes`): ścieżka pliku kończąca się na `\` lub `/` to `InvalidLocation`, także sam dysk i adres `file:` po zamianie na ścieżkę. Przypadki `F:\Anime\a.mkv\`, `F:\Anime\`, `F:\` w teście `unusable_paths_and_names_change_nothing`. Wpisów już zapisanych w bazie to nie dotyczy: `count_by_key` ma liczyć także takie, z końcowym ukośnikiem (test).
2. **Ile wpisów naprawdę zmieni nazwę** (`OwnEntry`): zamiast `can_rename_in_path: bool` pole `renamable: i64`, liczba wybranych scrobbli tego pliku, których ścieżka kończy się dokładnie nazwą (`SUM` zamiast `MAX` w `summary_sql`). `TargetSummary::can_rename_in_path` zostaje. Schemat `ownEntrySchema` w `src/types/scrobbles.ts` w tej samej zmianie.
3. **Log** (`scrobbler/service.rs`): komunikat nie twierdzi, że scrobble został usunięty, tylko że nie ma go w bazie (być może usunięty w oknie).
4. **Czytelność** (`db/editing.rs`): w `move_entries` zagnieżdżone `if` i `taken.insert` w osobnym wierszu; w `summary` prosty `if titles.len() == 1 { … } else { None }` i tak samo dla ścieżek.
5. **Testy w `discord/state.rs`** przez `save_lists`: gdy zapis do `discord_files` się nie uda (istniejąca sztuczka z `CREATE TEMP TRIGGER`), scrobble i `snapshot().files` zostają bez zmian; po udanej edycji `snapshot().files` ma przeniesiony wpis.
6. **Dokumentacja** (`.claude/docs/architectural_patterns.md`, „Editing and deleting”): liczba w oknie pochodzi z chwili jego otwarcia, zapis wybiera scrobble jeszcze raz, więc nowe odtworzenie w międzyczasie też się liczy; prawdziwą liczbę podaje powiadomienie. Scrobble czekający w kolejce zapisu nie jest jeszcze objęty edycją.

## Faza 2 — Vue (`src/`), po fazie 1
1. **Wpisana ścieżka nie przepada** (`useScrobbleDraft.ts`, `scrobbleSelection.ts`): gdy po zaznaczeniu „Also change…” ścieżki okazują się różne, a użytkownik zmienił już Path, „replace all of them” zaznacza się samo. Po odznaczeniu „replace all” wracają ścieżka sprzed wpisywania (początkowa albo zmieniona razem z nazwą przez spięty łańcuch) oraz nazwa, o ile nazwa pochodziła ze ścieżki. Nazwa wpisana ręcznie zostaje.
2. **Puste pole przy „replace all”:** „Save” zablokowane i wyjaśnienie pod polem Path. Różnych ścieżek nie da się usunąć hurtem. Usunięcie jednej, wspólnej ścieżki pustym polem działa jak dotąd. Tytuły bez zmian.
3. **Pisanie ścieżki znak po znaku** (`pathLink.ts`): przy spiętym łańcuchu, gdy ścieżka nie kończy się nazwą pliku (jest pusta albo kończy się ukośnikiem), nazwa wraca do tej sprzed edycji ścieżki, a nie do ostatniego fragmentu. Test sekwencji klawiszy dla `G:\New\`, potem `G:\New\b.mkv`, i dla kasowania.
4. **Łańcuch:** gdy pole Path znów staje się edytowalne, a nazwa nie zgadza się ze ścieżką, łańcuch się rozpina.
5. **Błąd ścieżki pod polem:** te same zasady co w Rust (pełna ścieżka pliku bez końcowego ukośnika, znaków niedozwolonych i `..`, albo adres ze schematem), `aria-invalid`, `aria-describedby`, „Save” zablokowane. Tylko dla zmienionej ścieżki, nigdy dla starej. Błąd z Rust zostaje na dole jako zabezpieczenie.
6. **Tekst checkboxa AniList** (`entryEffects.ts`): przy zmianie nazwy w ścieżkach „Move” tylko, gdy `renamable >= total`, inaczej „Copy”; przy nowej ścieżce jak dotąd `count >= total`. Adres `file:///F:/x.mkv` liczy się jak ścieżka `F:\x.mkv`.
7. **Strona poza końcem** (`stores/stats.ts`): także przy `total: 0` wraca na pierwszą stronę.
8. **Otwieranie okna** (`useScrobbleDialog.ts`): liczy się tylko ostatnie kliknięcie; spóźniona odpowiedź dla wcześniejszego wiersza nic nie zmienia. Dotyczy też „Edit” i „Delete” klikniętych jedno po drugim.
9. **Testy:** nowy `useScrobbleDraft.spec.ts` z kolejnością klikania (punkty 1, 2, 4), `editScrobbles` i `total: 0` w `stats.spec.ts`, nakładające się otwarcia, mieszana pisownia i `file:` w `entryEffects.spec.ts`.
10. Opisy w `.claude/docs/` zgodne z nowym zachowaniem.

## Kryteria
- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm lint`, `pnpm type-check`, `pnpm vitest run` przechodzą.
- Ręcznie w oknie: kolejność „Path → Also change → replace all” w obie strony, pisanie ścieżki od zera przy spiętym łańcuchu.
