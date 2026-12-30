# Widoki w stylu Last.fm — plan (#26)

Dni w historii, paski w Files i wykres po datach. Projekt UI: https://claude.ai/artifact/S89UfKgyaux8WGTVGTnGgL
Zatwierdzone przez użytkownika. Branch `feat/lastfm-views`, na końcu PR. Bez nowych zależności, bez zmian schematu bazy.

## Faza 1 — Rust (`src-tauri/`)

- `db/scrobbles.rs`:
  - `enum Period { Year, Month, Day }` (`Deserialize`, camelCase), `sql()` daje stały format `%Y` / `%Y-%m` / `%Y-%m-%d`. Nigdy tekst z frontendu w SQL.
  - `struct PeriodStats { period: String, count: i64, total_scrobble_duration: f64 }` i `struct ScrobblesByPeriod { periods: Vec<PeriodStats>, undated: i64 }` (`Serialize`, camelCase). `undated` = pasujące wiersze bez `played_at`.
  - `by_period(conn, &Filters, Period) -> Result<ScrobblesByPeriod, AppError>`: warunki z `build_where`, grupowanie po `strftime(<format>, played_at, 'localtime')`, rosnąco, tylko okresy z wpisami. Czas = `TOTAL(COALESCE(scrobble_duration, video_duration, 0))` jak w `total_time`.
- `commands.rs`: `get_scrobbles_by_period(filters, period)` przez `with_db`; rejestracja w `lib.rs`.
- `tauri.conf.json`: szerokość okna 1200 → 1400.
- Testy: rok/miesiąc/dzień, filtry (regex, daty, bez importów), `undated`, pusta baza, granica dnia i roku; oczekiwany okres liczony przez `chrono::Local` (testy muszą przejść w każdej strefie), w tym data letnia i zimowa.

## Faza 2 — Vue: dane i logika

- `types/`: `periodSchema` (`year`/`month`/`day`), `scrobblesByPeriodSchema`. `services/tauri.ts`: `getScrobblesByPeriod(filters, period)`.
- `lib/periods.ts` (czyste funkcje; `today` zawsze argumentem, liczenie na `CalendarDate`):
  - zakres z `Filters` (UTC → lokalne dni): wszystko (brak `fromDate`) / pełny rok / pełny miesiąc / N dni; brak `toDate` = dziś.
  - poziom: brak „od” albo > 366 dni → lata; > 31 dni → miesiące; inaczej dni.
  - uzupełnienie pustych okresów zerami: od początku zakresu (przy „wszystko”: od pierwszego zwróconego roku) do końca zakresu, ale nie dalej niż dziś.
  - przesunięcie o ±1: rok o rok, miesiąc o miesiąc, inne o N dni; w prawo niedostępne, gdy nowy początek > dziś; przy „wszystko” niedostępne w obie strony.
  - poziom wyżej: ≤ 31 dni → miesiąc początku; miesiąc → rok; reszta → wszystko.
  - podpisy: zakres („2026”, „December 2026”, „2026-12-03 – 2026-12-16”, jeden dzień „2026-12-30”, „All years”), etykiety pasków („2026”, „Dec 2026”, „Wed 30”).
- `lib/chartScale.ts`: najmniejszy okrągły krok (1/2/5·10ⁿ), najwyżej 5 kresek; plays: całkowite; time: godziny, a przy krótkich minuty (1, 5, 10, 15, 30). Zwraca maksimum skali, kreski z etykietami i nazwę osi („Plays”, „Hours watched”, „Minutes watched”). Maksimum 0 nie może się wywrócić.
- `stores/stats.ts`: czwarta część `periods` w `ALL_PARTS`; dane zapisywane razem z poziomem i filtrami, z którymi je wczytano. `measure` (`plays`/`time`, `localStorage` przez `lib/storage.ts`, schemat z `.catch('plays')`) i `setMeasure`: gdy Files (także w trwającym wczytywaniu) sortuje po `count` lub `totalScrobbleDuration`, przechodzi na kolumnę nowej miary z tym samym kierunkiem; inne sortowanie zostaje. Startowe sortowanie Files odpowiada zapisanej mierze.
- Testy: `lib/periods`, `lib/chartScale`, store (część `periods`, `setMeasure`).

## Faza 3 — Vue: UI

- `tailwind.css`: kolor `chart-bar` (jasny `rgba(37,125,224,.2)`, ciemny `rgba(51,140,237,.34)`).
- `pages/main/PeriodChart.vue` (czyta store, emituje `select` z zakresem lokalnych dni albo `null` = wszystko):
  - góra: ‹ nazwa zakresu ›; niżej przycisk poziomu wyżej (np. „↑ 2026”) i suma zakresu w wybranej mierze.
  - paski: przyciski z etykietą po lewej i bladym paskiem z liczbą w środku; `title`/`aria-label` „December 2026: 88 plays, 33:33:55”. Kliknięcie wybiera okres. Zero bez paska.
  - dół: skala, ledwo widoczne przerywane kreski w tle, nazwa osi.
  - „N scrobbles without a date are not in the chart.”, gdy `undated > 0`.
  - wąskie okno: belka „Chart” z zakresem i sumą, zwijana, domyślnie zwinięta, stan w `localStorage`. Szerokie: belki nie ma, wykres zawsze widoczny.
- `MeasureSwitch.vue` („Bars show: Plays | Time”, istniejący `ToggleGroup`, wzór w `ThemeSwitch.vue`) w wierszu z `TotalTime`, po prawej.
- `MainPage.vue`: od 1360 px szerokości siatka: tabela do 1152 px i panel 400 px po prawej, równo z zakładkami, przyklejony przy przewijaniu (`max-height` do okna, własne przewijanie). Poniżej: wykres nad zakładkami. Nagłówek, status i filtry na całą szerokość.
- `FiltersForm.vue`: stan zostaje w nim; `defineExpose({ setDays })`, a `useFiltersForm` dostaje `setDays(from, to)` (ustawia oba pola i stosuje raz). `MainPage` woła to po `select`.
- `columns.ts`: kolumny Files jako funkcja miary i największej wartości na stronie; pasek w „Plays” albo „Watched total”, liczba widoczna na pasku.
- `DataTable.vue`: opcjonalna funkcja etykiety grupy; wiersz nagłówka, gdy etykieta różni się od poprzedniego wiersza. History podaje ją tylko przy sortowaniu po `playedAt`: „Wed, 30 December 2026”, bez daty „No date”.
- Testy: `useFiltersForm.setDays`, etykiety dni, logika grup jako czysta funkcja.
- Dokumentacja: `architectural_patterns.md` (komenda, przepływ danych, skala i `localtime`), `frontend_conventions.md` (układ plików), `CLAUDE.md` tylko jeśli coś przestaje się zgadzać.

## Kryteria akceptacji

- Suma pasków = liczba wpisów z datą dla tych samych filtrów; kliknięcie paska daje w History dokładnie tyle wpisów, ile pokazywał.
- Checki z `CLAUDE.md` przechodzą. Bez nowych pakietów i crate'ów.
- Ręcznie w wersji dev: szerokie i wąskie okno, jasny i ciemny motyw, strzałki, poziom wyżej, przełącznik, nagłówki dni, odświeżanie na żywo.
