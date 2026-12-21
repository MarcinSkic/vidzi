# Dopracowanie okna i traya (#17)

Jedna gałąź `feat/ui-polish`, trzy etapy. Decyzje użytkownika są poniżej.

## Decyzje (zatwierdzone)

1. **Motyw:** wybór w oknie z trzech opcji: systemowy, jasny, ciemny. Domyślnie systemowy, zmienia się na żywo. Wybór w `localStorage`, bo `settings.json` należy do użytkownika i aplikacja go nie nadpisuje.
2. **Ikona w trayu:** bez ciemnego wariantu.
3. **Rozmiar okna:** 1200×750, minimum 800×600.
4. **Zapamiętywanie rozmiaru i położenia:** tak, przez `tauri-plugin-window-state` (jedyna nowa zależność, tylko crate).
5. **Lewy przycisk na ikonie w trayu:** dziś pojedynczy klik otwiera menu, co przeszkadza w dwukliku. Menu zostaje tylko pod prawym, a pojedynczy lewy klik nic nie robi.

## Etap 1: jasne, Rust

- **Sekundy** (`scrobbler/engine.rs`): oba teksty „Scrobble progress” zaokrąglane do pełnych sekund. Okno i tray biorą ten sam tekst, a porównanie z progiem zostaje dokładne. Test: 90 s × 0,7 daje `/63s`.
- **Tytuł z mpv** (`mpv/models.rs`): dla plików `media-title` równy `filename` daje brak tytułu. Strumienie bez zmian. Testy obu przypadków.
- **Dwuklik** (`tray.rs`): `show_menu_on_left_click(false)` i `DoubleClick` lewym → istniejące `show_main_window`, które już przywraca okno zminimalizowane.
- **Próg do Vue** (`status.rs`, `types/status.ts`): nowe pole `percentageRequiredToScrobble` w `Status`, stałe od startu. Serde, Zod i testy razem.

## Etap 2: jasne, Vue

- **Znacznik progu** (`StatusCard.vue`): pionowa kreska na pasku z podpowiedzią. Transmisje na żywo nie mają paska, więc i kreski.
- **Długie tytuły** (`columns.ts`, `DataTable.vue`): tytuł przycinany jak nazwa pliku, pełny w podpowiedzi. Stałe szerokości wąskich kolumn, „File” i „Title” dzielą resztę. Samo przycięcie do obecnych 384 px na kolumnę nie usunęłoby scrolla.
- **Folder importu** (`CsvImportButton.vue`, `services/tauri.ts`): folder wybranego pliku w `localStorage`, przekazywany jako `defaultPath`.
- **Filtry bez „Apply”** (`FiltersForm.vue`, `stores/stats.ts`): regex po 400 ms, Enter, daty i checkbox od razu. „Reset” zostaje.
  - Nowa komenda Rust `check_file_name_regex` zwraca treść błędu albo `null`. Błąd widać pod polem, bez toasta.
  - Przy błędnym regexie zostają poprzednie wyniki, także po zmianie daty.
  - Zmiana strony lub sortowania w trakcie ładowania nie może zgubić nowego filtra. Dziś by go zgubiła, więc poprawka w store i test.

## Etap 3: motyw i okno

- **Ciemny motyw:** przełącznik System / Light / Dark w nagłówku okna; klasa `.dark` ustawiana przed zamontowaniem aplikacji (`@vueuse/core` już jest). Pasek tytułu Windows zgodny z wyborem (`setTheme` okna w `services/tauri.ts`, jedno wąskie uprawnienie `core:window:allow-set-theme`). Do tego motyw toastów i kontrast czerwonych błędów oraz zielonego ✓.
- **Okno** (`tauri.conf.json`, `lib.rs`, `Cargo.toml`): rozmiary i wtyczka. Wtyczka nie odtwarza widoczności, żeby nie zmieniała startu w trayu.

## Sprawdzenie

- `cargo fmt --check`, `clippy`, `cargo test`, `pnpm lint`, `type-check`, `vitest`; potem przegląd zmian w Rust i Vue oraz aktualizacja dokumentacji.
- Ręcznie u Ciebie: dwuklik (też przy zminimalizowanym oknie), oba motywy, rozmiar po restarcie, import CSV, plik bez tytułu w mpv.
- Bez commita i bez zmian w issue, dopóki się nie zgodzisz.

## Uzupełnienia po przeglądzie (zrealizowane)

- Filtry bez zmian nie przeładowują danych (strona zostaje), chyba że poprzednie ładowanie się nie udało.
- Okno: bez tytułu „Scrobble progress: …”, gdy widać pasek z progiem.
- Tray: nazwa aplikacji, komunikat z ✓, tytuł, `+N more`; bez linii z czasem; skracany jest tylko tytuł.
- Gdy nic nie jest otwarte w żadnym odtwarzaczu: ogólne „Nothing is playing” (`scrobbler/tracker.rs`); komunikaty o problemach do naprawy zostają.
