# Nieudany zapis scrobbla nie może przepaść

> Issue [#16](https://github.com/MarcinSkic/vidzi/issues/16). Plan zatwierdzony przez użytkownika 2026-12-19.

**Cel:** gdy zapis do bazy się nie uda, scrobble czeka w pamięci i zapisuje się później, dokładnie raz i z właściwym czasem oglądania.
**Gałąź:** `fix/failed-insert` od `main`. Silnik (`engine.rs`) i kontrakt z Vue zostają bez zmian.

## 1. Kolejka: nowy plik `src-tauri/src/scrobbler/write_queue.rs`
- `WriteQueue` to **jedyna droga** zapisu scrobbli z silnika do bazy. Każdy zapis najpierw trafia do niej, a nie dopiero po błędzie.
- Podział: silnik decyduje, *co* zapisać; kolejka pilnuje, żeby się zapisało; `service.rs` tylko je łączy i mierzy czas.
- Zapisy idą po kolei i znikają z kolejki dopiero po sukcesie. Pierwszy błąd zatrzymuje resztę, więc czas oglądania nigdy nie wyprzedzi wstawienia scrobbla.
- Nowy czas dla scrobbla, który jeszcze czeka, zastępuje poprzedni, więc kolejka nie rośnie co 20 s.
- Bez Tauri i bez zegara: dostaje połączenie z bazą, więc testuje się ją na bazie w pamięci.
- Import CSV zostaje poza kolejką: to jedna transakcja, a błąd od razu widzi użytkownik.

## 2. Baza: `db/mod.rs`, `db/scrobbles.rs`
- Czekanie na blokadę: 1 s zamiast domyślnych 5 s. Dotyczy też okna i importu CSV: przy zablokowanej bazie szybciej pokażą błąd.
- Kolejka wstawia scrobble nową funkcją: wstawia wiersz, a jeśli to `id` już jest, tylko ustawia czas. Dzięki temu nie ma duplikatu ani wiecznego błędu.
- `update_scrobble_duration`, które nie trafiło w żaden wiersz, zwraca błąd. Trafia on do logu, a zapis wypada z kolejki, bo ponawianie nic by nie dało.

## 3. Pętla: `scrobbler/service.rs`
- `Effect::Insert` i `Effect::UpdateDuration` → wstaw do kolejki i od razu ją opróżnij. Normalnie zapis jest więc natychmiastowy, jak dziś.
- Po błędzie kolejka czeka 30 s do następnej próby. Nowe zapisy w tym czasie tylko dołączają, żeby zablokowana baza nie wstrzymywała co chwilę odpytywania VLC.
- Ponawianie działa też, gdy VLC nic nie odtwarza. Po udanym zapisie: wpis w logu i odświeżenie okna.
- Przy zamykaniu aplikacji jedna ostatnia próba, mieszcząca się w obecnym limicie 3 s. Jeśli się nie uda, pełne dane czekających scrobbli trafiają do logu jako błąd.

## 4. Status: `status.rs`
- ✓ w oknie i trayu tylko wtedy, gdy scrobbla nie ma w kolejce.
- Gdy coś czeka, w oknie pojawia się ostrzeżenie „Cannot save to the database, N scrobble(s) waiting. Retrying every 30 s.” i znika po zapisie. Ostrzeżenia z `settings.json` zostają. Vue już potrafi je pokazać.

## 5. Testy
- Nieudany zapis, potem udany: jeden wiersz z ostatnim czasem oglądania. To samo po zmianie pliku i dla dwóch czekających scrobbli.
- Ponowienie, gdy wiersz już istnieje: brak duplikatu. Nieudane ponowienie: nic nie ginie z kolejki.
- Zapis czasu bez wiersza to błąd. ✓ i ostrzeżenie zgadzają się z kolejką.
- Błąd zapisu w testach wymusza `PRAGMA query_only` na bazie w pamięci.

## 6. Dokumentacja i koniec prac
- `architectural_patterns.md`: opis kolejki, błąd znika z „Known debt”. `CLAUDE.md`: nowy plik w drzewie. §5 planu migracji: punkt oznaczony jako zrobiony.
- Pełne testy i review Rust. **Pytam o commit**, a potem osobno o merge i wydanie poprawki (`v1.0.1`).

## Do sprawdzenia ręcznie (wersja dev, osobna baza)
- Zablokować bazę dev na czas odtwarzania: brak ✓ i ostrzeżenie w oknie. Po odblokowaniu scrobble pojawia się w historii raz. Blokadę zrobię skryptem, Ty włączysz plik w VLC.

## Poza zakresem
- Plik zapasowy na dysku: scrobble z kolejki przepada, jeśli baza jest niedostępna aż do awarii lub wylogowania z Windows.
- Ponowne otwieranie połączenia, gdy dysk z bazą zniknie i wróci.
