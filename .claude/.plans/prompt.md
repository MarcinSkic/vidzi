Zrealizuj plan, faza **F5 (sprzątanie, wydanie, przejście na Vidzi, merge)** z `.claude/.plans/Tauri — plan migracji.md`.

**Stan:** gałąź `refactor/tauri`, zrobione, zacommitowane i wypchnięte F0–F4 (F4 = `a16e9f4`, test instalatora zaliczony 2026-12-18 i posprzątany). Aplikacja nazywa się **Vidzi**, repo to `MarcinSkic/vidzi`, folder lokalny dalej `F:\repos\vlc-scrobbler`. Test równoległy pominięty (decyzja 2026-12-16). Po F5: merge na `main`, potem mpv.

**Zanim zaczniesz, przeczytaj w planie:** §0.3, D1, D6, D7, D8, D10, D12, całe F5, w §5 „Wersja pierwszego wydania Tauri”, a także `.claude/docs/build.md` i skill `github-release`.

**Do ustalenia ze mną na początku:**
1. **Kolejność wydania i merge'u.** Plan ma wydanie (pkt 4) przed merge'em (pkt 5), a skill `github-release` domyślnie wydaje z `main`. Propozycja: sprzątanie (pkt 2–3) → instalator z gałęzi i przejście na prawdziwą historię → merge → wydanie z `main`.
2. **Numer wersji** — propozycja `v1.0.0` (D10).

**Do F5:**
1. Pkt 2–3: usunięcie `VlcTracker.Service/`, `.config/dotnet-tools.json` i agenta `csharp-code-reviewer`, usunięcie odsyłaczy do C# z kodu, dokumentacja docelowa (`CLAUDE.md`, `architectural_patterns.md`, `build.md`, `plan-execution`). Wykrywanie starej wersji (`old_version.rs`, D12) zostaje.
2. **Przejście na prawdziwą historię** — każdy krok dopiero po mojej zgodzie, instrukcja krok po kroku:
   - zamknąć i odinstalować wersję C# **przed** konwersją, żeby po niej nic nie dopisała;
   - `convert_ef_db` z `G:\MyStuff\VlcTracker\tracker.db` do **nowego** pliku (ścieżkę ustal ze mną); oryginał zostaje nietknięty jako kopia na powrót; porównać liczbę wierszy i sumy;
   - zainstalować Vidzi **bez uruchamiania**, utworzyć `%APPDATA%\me.skic.vidzi\settings.json` z `dbPath` na nowy plik i `vlcPassword` (hasło można wziąć z ustawień dev — nie wypisuj go), dopiero potem pierwszy start;
   - sprawdzić historię w oknie, nowy scrobble i **start po wylogowaniu i zalogowaniu** (niesprawdzone w F4).
3. Po potwierdzeniu, że działa: usunięcie `examples/convert_ef_db.rs` i wzmianek o nim.
4. Merge `refactor/tauri` → `main` (merge commit, bez squasha); gałąź usuwana dopiero po moim potwierdzeniu.
5. Zasady stałe: nie commituj, nie merguj i nie wydawaj bez pytania; pliku na `G:` nigdy nie modyfikuj ani nie usuwaj; raport, który dotyka Rusta, kończy „Nowe w Rust”.

Uwagi do UI i updater czekają w §5 — nie realizujemy ich w F5.
