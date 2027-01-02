# Obejrzane fragmenty zamiast odejmowania przy cofnięciu (#53)

**Przygotowanie**
- Osobny worktree, gałąź `fix/watched-ranges` od `origin/main` (`ea04cb7`, już z ustawieniami w oknie, #54); plan trafia tam do `.claude/.plans/Obejrzane fragmenty — plan.md`.
- Próg i pozostałe ustawienia mogą się teraz zmienić w trakcie oglądania (`EngineSettings` przy każdym kroku, `StatusState::set_settings`), a plan to uwzględnia.
- Bez zmian w bazie, skryptach Lua i `settings.json`; bez nowych zależności.

**Faza 1: liczenie (Rust)**
- Nowy `scrobbler/watched.rs`, czysty: posortowana lista zakresów (ułamki filmu) z funkcjami „dodaj i scal”, „łączna część”, „gdzie wypadnie próg, licząc od pozycji”.
- `engine.rs`: każda odpowiedź w stanie `playing` dodaje zakres od poprzedniej pozycji do obecnej. Cofnięcie nic nie dodaje i nic nie odejmuje.
- Ruch w przód o ponad 3,5 s między odpowiedziami to przewinięcie i się nie liczy. Działa to do prędkości ok. 3× i wyłapuje skoki o 3 s (VLC) i 5 s (mpv).
- Start do 1,5 s od początku pliku liczy się od zera, żeby krótkie pliki nie traciły pierwszej sekundy.
- O zapisie decyduje łączna obejrzana część, porównywana z bieżącym progiem. Obniżenie progu w trakcie może więc od razu dać scrobble, jak dziś. Próg powyżej 98% jest traktowany jak 98%, bo ostatniego ułamka sekundy nie da się zaobserwować.
- Osobny licznik sekund oglądania trafia do bazy, nadal najwyżej do długości pliku. Cofnięcie już go nie zmniejsza, więc powtórzony fragment liczy się do czasu w statystykach.
- Bez zmian: nowy scrobble po cofnięciu na początek po zapisie (Q6), transmisje na żywo, Stop, zamknięcie i zmiana pliku.
- Testy: sytuacja z issue, wyrywki, powtarzanie fragmentu, 2×, przewinięcie w pauzie, próg 100%, krótki plik, pętla. Dwa testy odejmowania (Q5) dostają nowe oczekiwania.

**Faza 2: pasek (Rust i Vue), po fazie 1**
- `Status` dostaje `progress`: `ranges`, `position`, `scrobbleAt` (albo `null`), `missingSeconds`. Całość to `null` przy transmisji i nieznanej długości. `scrobbleAt` i `missingSeconds` liczy `LiveStatus::apply` z bieżącego progu, więc znacznik przesuwa się po zmianie ustawienia, także w pauzie.
- `scrobbleDuration` w statusie (okno, tray) oznacza odtąd obejrzaną część w sekundach, zgodną z paskiem.
- `src/types/status.ts`: schemat Zod. Nowy `WatchedBar.vue` zastępuje `Progress` w `CurrentScrobble.vue`: odcinki, znacznik pozycji, znacznik progu.
- Gdy od bieżącej pozycji progu nie da się osiągnąć, znacznik znika, a pod paskiem jest np. „12:00 more needed, go back to an unwatched part”.
- Po zapisie znacznik progu znika, zostaje ✓, a fragmenty dalej się kolorują.
- Testy: `status.rs` (także zmiana progu w trakcie), schemat, pozycje odcinków i teksty.

**Na koniec**
- Aktualizacja `architectural_patterns.md`, opisu reguł w `engine.rs` i Q5 w planie migracji; przegląd Rust i Vue.
- Sprawdzenia: `cargo fmt --check`, `clippy`, `cargo test`, `pnpm lint`, `type-check`, `vitest`. Commit dopiero po Twojej zgodzie.
- Ręcznie w `pnpm tauri:dev`, w VLC i mpv: skok za połowę, cofnięcie, wypełnianie dziur, 2×, pauza, próg nieosiągalny, zmiana progu w zakładce Settings podczas oglądania.

**Decyzja**
- Po zapisie powrót do dziury w pierwszych 30% filmu zacznie nowy scrobble, jak dziś. Zostaje tak, bo inaczej trudno odróżnić dooglądanie od ponownego oglądania.
